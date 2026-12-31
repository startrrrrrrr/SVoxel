use crate::{
    build,
    building::{render, Target},
    parse, Point3D as P,
};
use serde_json::{json, Value};

const ROOF: &str = include_str!("../../examples/surfaces/06_parametric_eave.json");
fn draw(d: &Value) -> crate::Result<crate::Model> {
    render(&d.to_string(), Target::Frame, true).map(|v| v.0)
}
fn eave() -> Value {
    let mut d: Value = serde_json::from_str(include_str!("../../examples/eave_17.json")).unwrap();
    d["schema"] = json!("svoxel.building.v1");
    d["target"] = json!("frame");
    d["curves"][0]["id"] = json!("e1");
    d["curves"][1]["id"] = json!("e2");
    d
}

#[test]
fn both_inputs_use_the_same_tangent_and_the_same_dda() {
    let mut d = eave();
    let expected = draw(&d).unwrap();
    d["parameters"] = json!({"k":1,"half":6});
    d["points"]["J"] = json!(["$half", 0, 0]);
    d["points"]["C3"] = json!({"tangent":["J","C2"],"ratio":"$k"});
    let m = draw(&d).unwrap();
    assert_eq!(m.blocks, expected.blocks);
    assert_eq!(m.building.unwrap().resolved_points["C3"], P(8., 0., 0.));
    d["points"]["C3"] = json!({"source":"C2","transform":{"center":"J"}});
    assert_eq!(draw(&d).unwrap().blocks, expected.blocks);
    d["schema"] = json!("svoxel.frame.v1");
    assert_eq!(
        build(&parse(&d.to_string()).unwrap()).unwrap().blocks,
        expected.blocks
    );
    d["points"]["C3"] = json!({"tangent":["J","C2"],"ratio":"$k"});
    d["parameters"] = json!({"half":7,"k":0.5});
    let m = draw(&d).unwrap();
    assert_eq!(m.building.unwrap().resolved_points["C3"], P(8.5, 0., 0.));
    assert_ne!(m.blocks, expected.blocks);
    d["points"]["C2"] = json!([3, 2, 0]);
    assert_eq!(
        draw(&d).unwrap().building.unwrap().resolved_points["C3"],
        P(9., -1., 0.)
    );
}

#[test]
fn right_handed_local_axes_directional_offsets_and_reversed_attachment() {
    let mut d = eave();
    d["parameters"] = json!({"h":4});
    d["frames"] = json!({"wing":{"origin":"o","x":[0,0,2],"y":[0,1,0]}});
    for (key, value) in [
        ("o", json!([-8, -1, 0])),
        ("u", json!({"frame":"wing","local":[2,"$h",3]})),
        ("v", json!({"from":"u","direction":[0,0,4],"distance":"$h"})),
        (
            "w",
            json!({"from":"v","parallel":["u","v"],"normal":[0,1,0],"distance":-2}),
        ),
        ("r", json!({"curve":"-e1","t":0.25})),
        ("s", json!({"curve":"e1","t":0.75})),
        ("p", json!({"curve":"-vw","distance":0.5})),
    ] {
        d["points"][key] = value;
    }
    d["curves"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"vw","type":"line","points":["v","w"]}));
    let p = draw(&d).unwrap().building.unwrap().resolved_points;
    assert_eq!(p["u"], P(-11., 3., 2.));
    assert_eq!(p["v"], P(-11., 3., 6.));
    assert_eq!(p["w"], P(-13., 3., 6.));
    assert_eq!(p["r"], p["s"]);
    assert_eq!(p["p"], P(-12.5, 3., 6.));
}

#[test]
fn translated_shared_eave_matches_explicit_inputs() {
    let d: Value = serde_json::from_str(ROOF).unwrap();
    let m = render(ROOF, Target::Structure, true).unwrap().0;
    let p = &m.building.as_ref().unwrap().resolved_points;
    assert_eq!(p["row.1.J"], P(0., 0., 0.));
    assert_eq!(p["row.2.C3"], P(2., 0., 6.));
    assert_eq!(m.edges.len(), 6);
    assert_eq!(m.paths[2].edges, ["row.2.e1", "row.2.e2"]);
    let mut explicit = d;
    explicit.as_object_mut().unwrap().remove("instances");
    explicit["points"] = json!(p);
    explicit["curves"] = Value::Array(
        m.edges
            .iter()
            .map(|e| {
                let pre = e.id.trim_end_matches("e1").trim_end_matches("e2");
                let pts = if e.id.ends_with("e1") {
                    ["A", "C1", "C2", "J"]
                } else {
                    ["J", "C3", "C4", "B"]
                };
                json!({"type":"bezier3","id":e.id,"points":pts.map(|s|format!("{pre}{s}"))})
            })
            .collect(),
    );
    explicit["paths"] = json!(m.paths);
    let manual = render(&explicit.to_string(), Target::Structure, true)
        .unwrap()
        .0;
    assert_eq!(m.blocks, manual.blocks);
    assert_eq!(m.schematic().unwrap(), manual.schematic().unwrap());
}

#[test]
fn full_turn_instances_preserve_half_grid_lines_at_large_radius() {
    let mut d = json!({"target":"frame",
        "points":{"O":[0,0,0],"H":[0,3,0],"A":[0.5,0,30000000],"B":[0.5,3,30000000]},
        "curves":[{"type":"line","id":"ab","points":["A","B"]}],
        "instances":[{"id":"r","curves":["ab"],"count":2,
          "transform":{"rotate":{"axis":["O","H"],"angle_deg":360}}}]});
    for angle in [360, -360, 720, 1_474_560] {
        d["instances"][0]["transform"]["rotate"]["angle_deg"] = json!(angle);
        let m = draw(&d).unwrap();
        let p = &m.building.as_ref().unwrap().resolved_points;
        assert_eq!(p["r.1.A"], p["A"]);
        assert_eq!(p["r.2.B"], p["B"]);
        assert_eq!(m.block_count, 4);
        assert!((0..4).all(|y| m.blocks.contains_key(&[1, y, 30_000_000])));
    }
}

#[test]
fn right_angles_keep_both_half_grid_signs_without_snapping_nearby_angles() {
    let mut d = json!({"target":"frame",
        "points":{"O":[0,0,0],"H":[0,3,0],"A":[-30000000,0,0.5],"B":[-30000000,3,-0.5],
        "C":{"source":"A","transform":{"rotate":{"axis":["O","H"],"angle_deg":"$a"}}},
        "D":{"source":"B","transform":{"rotate":{"axis":["O","H"],"angle_deg":"$a"}}}},
        "curves":[{"type":"line","id":"cd","points":["C","D"]}]});
    for angle in [90, -270, 450] {
        d["parameters"] = json!({"a":angle});
        let p = draw(&d).unwrap().building.unwrap().resolved_points;
        assert_eq!(p["C"], P(0.5, 0., 30_000_000.));
        assert_eq!(p["D"], P(-0.5, 3., 30_000_000.));
        assert_eq!(p["C"].cell()[0], 1);
        assert_eq!(p["D"].cell()[0], 0);
    }
    // 偏离直角时给旋转后的 Z 留出余量，避免触碰世界边界。
    d["points"]["A"][0] = json!(-10_000_000);
    d["points"]["B"][0] = json!(-10_000_000);
    d["parameters"] = json!({"a":89.999999});
    let p = draw(&d).unwrap().building.unwrap().resolved_points;
    assert!((0.325..0.326).contains(&p["C"].0));
}

#[test]
fn rotation_and_mirroring_preserve_helix_handedness_and_signed_paths() {
    let d = json!({"target":"frame","parameters":{"a":90,"n":2},
    "points":{"O":[0,0,0],"U":[0,4,0],"A":[3,0,0],"B":[0,4,-3]},
    "curves":[{"type":"helix","id":"h","axis":["O","U"],"turns":0.25,"points":["A","B"]}],
    "paths":[{"id":"rev","edges":["-h"]}],
    "instances":[{"id":"m","paths":["rev"],"transform":{"mirror":{"origin":"O","normal":[1,0,0]}}},
      {"id":"r","curves":["h"],"count":"$n","transform":{"rotate":{"axis":["O","U"],"angle_deg":"$a"}}}]});
    let m = draw(&d).unwrap();
    assert_eq!(m.paths[1].edges, ["-m.1.h"]);
    assert_eq!(m.edges[1].reversed_references, 1);
    assert_eq!(
        m.edges[0]
            .cells
            .iter()
            .map(|&[x, y, z]| [-x, y, z])
            .collect::<Vec<_>>(),
        m.edges[1].cells
    );
    let p = m.building.unwrap().resolved_points;
    assert!((p["r.1.A"] - P(0., 0., -3.)).norm() < 1e-9);
    assert!((p["r.2.A"] - P(-3., 0., 0.)).norm() < 1e-9);
}

#[test]
fn contradictions_and_missing_inputs_name_the_point() {
    for def in [
        json!({"tangent":["J","J"],"ratio":1}),
        json!({"tangent":["J","C2"],"ratio":0}),
        json!({"from":"C3","offset":[0,0,1]}),
        json!({"from":"no","offset":[1,2,3]}),
        json!({"curve":"e2","t":0.2}),
        json!([0, "$unknown", 2]),
        json!({"from":"J","direction":[0,0,0],"distance":1}),
        json!({"from":"J","offset":[0,1,0],"tangent":["A","B"],"ratio":1}),
        json!({"frame":"no","local":[0,0,0]}),
        json!({"source":"B","transform":{"rotate":{"axis":["J","J"],"angle_deg":30}}}),
    ] {
        let mut d = eave();
        d["points"]["C3"] = def;
        let err = draw(&d).unwrap_err();
        assert!(err.contains("C3"), "{err}");
    }
    let mut d = eave();
    d["points"]["C3"] = json!([8, 1, 0]);
    assert!(draw(&d).unwrap_err().contains("接点 J"));
    d["paths"][0]["smooth_at"] = json!([]);
    assert!(draw(&d).is_ok());
    d["paths"][0]["closed"] = json!(true);
    assert!(draw(&d).unwrap_err().contains("上翘檐线"));
    assert!(parse(r#"{"points":{"A":[1,2,3],"A":[4,5,6]},"curves":[]}"#)
        .unwrap_err()
        .contains("A"));
}

#[test]
fn limits_and_instance_name_collisions_are_reported_before_copying() {
    let mut d: Value = serde_json::from_str(ROOF).unwrap();
    d["instances"][0]["count"] = json!(50000);
    assert!(draw(&d).unwrap_err().contains("row"));
    d["instances"][0]["count"] = json!(2);
    d["points"]["row.1.A"] = json!([1, 1, 1]);
    assert!(draw(&d).unwrap_err().contains("row.1.A"));
    let mut looped = eave();
    for i in 0..110 {
        looped["points"][format!("D{i:03}")] =
            json!({"from":format!("D{:03}",i+1),"offset":[1,0,0]});
    }
    assert!(draw(&looped).unwrap_err().contains("引用过深"));
}

// 同一个层高参数应能同时驱动楼板控制点和墙高。
#[test]
fn parameters_drive_storeys_openings_and_sweep_without_changing_material_ids() {
    let original = include_str!("../../examples/space_house.json");
    let reference = render(original, Target::Structure, true).unwrap().0;
    let mut d: Value = serde_json::from_str(original).unwrap();
    let mut n = 0;
    for floor in d["floors"].as_array_mut().unwrap() {
        if floor["height"] == 6 {
            floor["height"] = json!("$h");
        }
        for b in floor
            .get_mut("boundaries")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            for o in b
                .get_mut("openings")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                if o["height"] == 3 {
                    o["height"] = json!("$opening");
                    n += 1
                }
            }
        }
    }
    assert!(n > 0);
    d["parameters"] = json!({"h":6,"opening":3});
    d["points"]["A1"]["offset"][1] = json!("$h");
    assert_eq!(
        render(&d.to_string(), Target::Structure, true)
            .unwrap()
            .0
            .blocks,
        reference.blocks
    );
    d["parameters"]["h"] = json!(6.5);
    assert!(draw(&d).unwrap_err().contains("$h"));
    let mut dome: Value =
        serde_json::from_str(include_str!("../../examples/surfaces/03_revolve.json")).unwrap();
    let full = render(&dome.to_string(), Target::Structure, true)
        .unwrap()
        .0;
    dome["parameters"] = json!({"angle":90});
    dome["faces"][0]["sweep_deg"] = json!("$angle");
    assert!(
        render(&dome.to_string(), Target::Structure, true)
            .unwrap()
            .0
            .block_count
            < full.block_count
    );
}

#[test]
fn skipping_the_sheet_preserves_geometry_materials_and_bounds() {
    for (src, has_floors) in [
        (include_str!("../../examples/space_house.json"), true),
        (
            include_str!("../../examples/surfaces/03_revolve.json"),
            false,
        ),
    ] {
        for stage in [Target::Frame, Target::Structure] {
            let (preview, sheet) = render(src, stage, true).unwrap();
            let (verified, omitted) = render(src, stage, false).unwrap();
            assert_eq!(!sheet.is_empty(), has_floors);
            assert!(omitted.is_empty());
            assert_eq!(preview.blocks, verified.blocks);
            assert_eq!(
                serde_json::to_vec(&preview).unwrap(),
                serde_json::to_vec(&verified).unwrap()
            );
            // 逐轴独立复算，覆盖实体向初始线框以外扩展的情况。
            for i in 0..3 {
                let min = verified.blocks.keys().map(|p| p[i]).min().unwrap();
                let max = verified.blocks.keys().map(|p| p[i]).max().unwrap();
                assert_eq!(verified.min[i], min);
                assert_eq!(verified.size[i], (max - min + 1) as usize);
            }
        }
    }
}

#[test]
fn workbench_uses_the_production_grid_and_materials_for_all_surface_examples() {
    for source in [
        include_str!("../../examples/surfaces/01_planar.json"),
        include_str!("../../examples/surfaces/02_ruled.json"),
        include_str!("../../examples/surfaces/03_revolve.json"),
        include_str!("../../examples/surfaces/04_coons.json"),
        include_str!("../../examples/surfaces/05_shared_roof.json"),
        ROOF,
    ] {
        let mut local: Value = serde_json::from_str(source).unwrap();
        for key in [
            "schema",
            "target",
            "session",
            "drawing_id",
            "request",
            "concept",
            "plan",
        ] {
            local.as_object_mut().unwrap().remove(key);
        }
        for stage in [Target::Structure, Target::Frame] {
            if stage == Target::Frame {
                local.as_object_mut().unwrap().remove("faces");
            }
            let expected = render(source, stage, false).unwrap().0;
            let cells = crate::rasterize_local(&local.to_string()).unwrap();
            assert_eq!(cells.len(), expected.block_count);
            for (position, block) in cells {
                assert_eq!(expected.cell_state(position), block.as_ref());
            }
        }
    }
}
