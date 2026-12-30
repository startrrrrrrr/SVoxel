use super::*;
use crate::building::{render, Target};
use crate::frame;
use serde_json::{json, Value};

const WALL: &str = include_str!("../../examples/surfaces/01_planar.json");
const ROOF: &str = include_str!("../../examples/surfaces/02_ruled.json");
const DOME: &str = include_str!("../../examples/surfaces/03_revolve.json");
const COONS: &str = include_str!("../../examples/surfaces/04_coons.json");

fn sample(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}
fn solid(d: &Value) -> Result<Model> {
    render(&d.to_string(), Target::Structure, true).map(|p| p.0)
}

#[test]
fn every_surface_preserves_the_approved_wire_and_has_unique_fills() {
    for (source, kind) in [
        (WALL, "planar"),
        (ROOF, "ruled"),
        (DOME, "revolve"),
        (COONS, "coons"),
    ] {
        let (wire, _) = render(source, Target::Frame, true).unwrap();
        assert!(wire.building.as_ref().unwrap().fills.is_empty());
        let d = sample(source);
        {
            let m = solid(&d).unwrap();
            let report = m.building.as_ref().unwrap();
            assert_eq!(report.faces[0].kind, kind);
            assert!(report.faces[0].added > 0);
            assert_eq!(wire.block_count + report.faces[0].added, m.block_count);
            for (p, b) in &wire.blocks {
                assert_eq!(m.blocks[p], *b);
            }
            assert_eq!(report.faces[0].algorithm, "triangle_aabb_sat");
        }
    }
}

#[test]
fn planar_hole_survives_tilt_and_negative_half_grid() {
    let mut wall = sample(WALL);
    let m = solid(&wall).unwrap();
    assert_eq!(m.block_count, 17 * 13 - 5 * 4);
    for p in wall["points"].as_object_mut().unwrap().values_mut() {
        let x = p[0].as_f64().unwrap() - 12.5;
        p[0] = json!(x);
        p[2] = json!(x);
    }
    {
        let m = solid(&wall).unwrap();
        assert!(!m.blocks.contains_key(&[-4, 6, -4]));
        assert!(m.blocks.contains_key(&[-10, 6, -10]));
        assert!(m.blocks.contains_key(&[-12, 0, -12]));
    }
    wall["points"]["window1"][2] = json!(9);
    assert!(solid(&wall).unwrap_err().contains("不共面"));
}

#[test]
fn turning_both_rails_around_preserves_the_same_grid() {
    for s in [ROOF, COONS] {
        let mut a = sample(s);
        let original = solid(&a).unwrap();
        a["faces"][0]["v0"] = json!("-eave");
        a["faces"][0]["v1"] = json!("ridge");
        if s == COONS {
            a["faces"][0]["u0"] = json!("right");
            a["faces"][0]["u1"] = json!("left");
        }
        assert_eq!(solid(&a).unwrap().blocks, original.blocks);
    }
}

#[test]
fn straight_side_coons_matches_ruled_and_rejects_mismatched_ids() {
    let mut coons = sample(COONS);
    coons["curves"][3] = json!({"type":"line","id":"e_left","points":["A","L"]});
    coons["curves"][4] = json!({"type":"line","id":"e_right","points":["B","R"]});
    let mut ruled = coons.clone();
    ruled["faces"] = sample(ROOF)["faces"].clone();
    assert_eq!(solid(&coons).unwrap().blocks, solid(&ruled).unwrap().blocks);
    coons["points"]["copy"] = coons["points"]["L"].clone();
    coons["curves"][3]["points"][1] = json!("copy");
    assert!(solid(&coons).unwrap_err().contains("角点"));
}

#[test]
fn two_panels_share_one_reversed_rail_and_preserve_the_cubic() {
    let d = sample(include_str!("../../examples/surfaces/05_shared_roof.json"));
    let m = solid(&d).unwrap();
    for z in 0..=8 {
        assert_eq!(m.blocks[&[6, 3, z]], frame::swatch("roof"));
        for x in 0..=12 {
            assert!((0..=3).any(|y| m.blocks.contains_key(&[x, y, z])));
        }
    }
    let mut bad = d.clone();
    bad["faces"][1]["v1"]["to"] = json!("e");
    assert!(solid(&bad).is_err());
}

#[test]
fn revolving_about_inclined_axes_and_partial_turns_leave_caps_open() {
    let mut d = json!({"target":"structure",
        "points":{"o":[0,0,0],"h":[0,8,8],"a":[6,0,0],"b":[6,8,8]},
        "curves":[{"id":"c","type":"line","points":["a","b"]}],"paths":[{"id":"p","edges":["c"]}],
        "faces":[{"type":"revolve","profile":"p","axis":["o","h"],"sweep_deg":90,"id":"arc","block":"minecraft:white_concrete"}]});
    let has = |m: &Model, pt: Cell| m.blocks.contains_key(&pt);
    let m = solid(&d).unwrap();
    assert!(has(&m, [0, 4, -4]) && !has(&m, [0, -4, 4]) && !has(&m, [0, 0, 0]));
    d["faces"][0]["sweep_deg"] = json!(-90);
    assert!(has(&solid(&d).unwrap(), [0, -4, 4]));
    d["faces"][0]["sweep_deg"] = json!(360);
    let m = solid(&d).unwrap();
    assert!(has(&m, [-6, 0, 0]) && has(&m, [6, 0, 0]) && !has(&m, [0, 0, 0]));
    d["faces"][0]["axis"] = json!(["o", "o"]);
    assert!(solid(&d).is_err());
}

#[test]
fn sealed_dome_blocks_outside_air_but_its_base_is_open() {
    let m = solid(&sample(DOME)).unwrap();
    assert!(m.blocks.contains_key(&[0, 8, 0]));
    assert!(!m.blocks.contains_key(&[0, 0, 0]));
    // 只在测试中封底，连棱和角的 26 向空气通路也计入。
    let mut seen = BTreeSet::new();
    let mut stack = vec![[0i32, 2, 0]];
    while let Some(p) = stack.pop() {
        if p[1] <= 0 || m.blocks.contains_key(&p) || !seen.insert(p) {
            continue;
        }
        assert!(p.iter().all(|n| n.abs() < 10), "发现穹顶漏孔 {p:?}");
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if [dx, dy, dz] != [0; 3] {
                        stack.push([p[0] + dx, p[1] + dy, p[2] + dz])
                    }
                }
            }
        }
    }
}

#[test]
fn protect_existing_windows_and_stairwell_from_face_overlay() {
    let mut d = sample(include_str!("../../examples/space_house.json"));
    let base = solid(&d).unwrap();
    d["faces"] = json!([
        {"id":"north","type":"ruled","v0":"edge00","v1":"edge10","block":"minecraft:white_concrete"},
        {"id":"slab","type":"ruled","v0":"edge10","v1":"-edge12","block":"minecraft:white_concrete"}]);
    let m = solid(&d).unwrap();
    assert_eq!(m.blocks, base.blocks);
    let report = m.building.unwrap();
    assert_eq!(report.faces[0].skipped_openings, 15);
    assert_eq!(report.faces[1].skipped_openings, 18);
}

#[test]
fn only_declared_geometry_can_be_used_and_work_is_bounded() {
    for (field, value) in [
        ("type", json!("freeform")),
        ("v0", json!("missing")),
        ("block", json!("minecraft:air")),
        ("coverage", json!("unknown")),
        ("extra", json!(true)),
    ] {
        let mut d = sample(ROOF);
        d["faces"][0][field] = value;
        assert!(solid(&d).is_err(), "{field}");
    }
    let mut d = sample(ROOF);
    d["curves"][2]["plan_only"] = json!(true);
    assert!(solid(&d).is_err());
    let mut d = sample(DOME);
    d["points"]["O"] = json!([2000000, 0, 0]);
    d["points"]["K"] = json!([2000000, 1, 0]);
    d["faces"][0]["axis"] = json!(["O", "K"]);
    assert!(solid(&d).is_err());
}

#[test]
fn misplaced_hole_cannot_create_a_second_wall() {
    for dx in [8, 20] {
        let mut wall = sample(WALL);
        for (id, pt) in wall["points"].as_object_mut().unwrap() {
            if id.starts_with("window") {
                pt[0] = json!(pt[0].as_i64().unwrap() + dx);
            }
        }
        assert!(solid(&wall).unwrap_err().contains("外环"));
    }
}

#[test]
fn coincident_faces_preserve_first_material_and_count_conflicts() {
    let mut d = sample(WALL);
    let mut other = d["faces"][0].clone();
    other["id"] = json!("other");
    other["block"] = json!("minecraft:yellow_concrete");
    d["faces"].as_array_mut().unwrap().push(other);
    let m = solid(&d).unwrap();
    assert_eq!(
        m.blocks[&[2, 3, 0]].0.as_ref(),
        "minecraft:light_blue_concrete"
    );
    let reports = m.building.unwrap().faces;
    assert_eq!(reports[1].overlap, m.block_count);
    assert_eq!(reports[1].added, 0);
}

// 固定网格覆盖和连续曲面逼近分开验收。
#[test]
fn sat_includes_face_edge_and_corner_contacts_at_negative_and_large_coordinates() {
    for shift in [0., -100., 29_999_990.] {
        let s = P(shift, shift, shift);
        let tri = [
            s + P(0.5, 0.5, 0.5),
            s + P(1., 0.5, 0.5),
            s + P(0.5, 1., 0.5),
        ];
        let m = Mesh {
            tris: vec![tri, [tri[2], tri[1], tri[0]]],
            ..Mesh::default()
        };
        let c = raster::voxelize(&m, &mut Budget::default()).unwrap();
        assert_eq!(c.len(), 8);
        for p in c {
            assert!(p.iter().all(|&q| (0..=1).contains(&(q - shift as i32))))
        }
    }
    let triangle = |z| Mesh {
        tris: vec![[P(0., 0., z), P(2., 0., z), P(0., 2., z)]],
        ..Mesh::default()
    };
    let c = raster::voxelize(&triangle(-0.5), &mut Budget::default()).unwrap();
    assert!(c.contains(&[1, 1, -1]) && c.contains(&[1, 1, 0]));
    assert!(!c.contains(&[2, 2, 0])); // 在包围盒内，但三角形与闭盒分离。
    let c = raster::voxelize(&triangle(-0.50001), &mut Budget::default()).unwrap();
    assert!(c.iter().all(|p| p[2] == -1));
}

#[test]
fn half_grid_hole_and_frame_priority_hold_in_final_blocks() {
    let mut wall = sample(WALL);
    for p in wall["points"].as_object_mut().unwrap().values_mut() {
        p[2] = json!(-0.5);
    }
    let m = solid(&wall).unwrap();
    for z in [-1, 0] {
        assert!(m.blocks.contains_key(&[2, 5, z]));
        assert!(!m.blocks.contains_key(&[8, 6, z]));
    }
    assert_eq!(m.block_count, 2 * (17 * 13 - 5 * 4));
    let b = m.building.unwrap();
    assert_eq!(b.faces[0].algorithm, "triangle_aabb_sat");
    assert_eq!(b.faces[0].mesh_error_bound, 0.);
}

#[test]
fn no_production_coverage_selector() {
    for obsolete in ["thin", "hybrid6", "cover", "k2", "k3"] {
        let mut d = sample(ROOF);
        d["faces"][0]["coverage"] = json!(obsolete);
        assert!(solid(&d).unwrap_err().contains("coverage"));
    }
}

#[test]
fn differently_sampled_reversed_and_aliased_rails_share_actual_triangle_vertices() {
    let text=json!({"target":"structure","tolerance":1.0,
      "points":{"a":[0,0,0],"b":[12,0,0],"c":[0,0,5],"d":[12,0,5],"e":[0,0,-6],"f":[15,0,-6]},
      "curves":[{"id":"one","type":"line","points":["a","b"]},{"id":"two","type":"line","points":["c","d"]},{"id":"three","type":"line","points":["e","f"]}],
      "paths":[{"id":"shared","edges":["one"]},{"id":"alias","edges":["-one"]},{"id":"north","edges":["three"]},{"id":"south","edges":["two"]}],
      "faces":[{"id":"s","type":"ruled","v0":"shared","v1":"south","block":"minecraft:cyan_concrete"},
        {"id":"n","type":"ruled","v0":"-north","v1":"alias","block":"minecraft:cyan_concrete"}]}).to_string();
    let d = crate::building::resolve(&text).unwrap();
    let wire = crate::build(&d.frame).unwrap();
    let paths = mesh::Paths::new(&d.frame, &wire.edges);
    let mut seams = seams::Seams::default();
    let mut budget = Budget::default();
    let faces: Vec<Face> = serde_json::from_value(sample(&text)["faces"].clone()).unwrap();
    let mut pieces: Vec<_> = faces
        .iter()
        .map(|f| paths.build(&f.shape, &mut seams, &mut budget).unwrap().1)
        .collect();
    let keys = |m: &Mesh| {
        m.tris
            .iter()
            .flatten()
            .filter(|p| p.2 == 0.)
            .map(|p| p.0.to_bits())
            .collect::<BTreeSet<_>>()
    };
    assert_ne!(keys(&pieces[0]), keys(&pieces[1]));
    let union = keys(&pieces[0])
        .union(&keys(&pieces[1]))
        .copied()
        .collect::<BTreeSet<_>>();
    let plan = seams.merge(&mut budget).unwrap();
    for piece in &mut pieces {
        let old = raster::voxelize(piece, &mut budget).unwrap();
        piece.stitch(&plan, &mut budget).unwrap();
        assert_eq!(keys(piece), union);
        assert_eq!(raster::voxelize(piece, &mut budget).unwrap(), old);
        assert!(piece.shared_splits > 0);
    }
    let mut flipped = sample(&text);
    flipped["faces"].as_array_mut().unwrap().reverse();
    assert_eq!(
        solid(&sample(&text)).unwrap().blocks,
        solid(&flipped).unwrap().blocks
    );
}

#[test]
fn adaptive_twisted_patch_meets_continuous_error_and_changes_coverage() {
    let at = |u: f64, v: f64| P(12. * u, 8. * u * v, 12. * v);
    let mut results = vec![];
    for tol in [3., 0.07, 0.005] {
        let (mut u, mut v) = (vec![0., 1.], vec![0., 1.]);
        let mut budget = Budget::default();
        let error = refine::refine(&mut u, &mut v, tol, 0., &at, &mut budget).unwrap();
        let mut mesh = Mesh::default();
        mesh.grid(u.len(), v.len(), &mut budget, |i, j| at(u[i], v[j]))
            .unwrap();
        let mut measured = 0f64;
        for &[a, b, c] in &mesh.tris {
            for i in 0..=4 {
                for j in 0..=4 - i {
                    let p = a + (b - a) * (i as f64 / 4.) + (c - a) * (j as f64 / 4.);
                    measured = measured.max((p - at(p.0 / 12., p.2 / 12.)).norm());
                }
            }
        }
        assert!((measured - error).abs() < 1e-10 && error <= tol);
        let cells = raster::voxelize(&mesh, &mut budget).unwrap();
        results.push((mesh.tris.len(), measured, cells));
    }
    assert!(results
        .windows(2)
        .all(|p| p[0].0 < p[1].0 && p[0].1 > p[1].1));
    assert_ne!(results[0].2, results[2].2);
}
#[test]
fn adaptive_revolution_preserves_poles_and_ordered_seam() {
    let mut last = 0;
    for tol in [0.2, 0.02, 0.002] {
        let mut d = sample(DOME);
        d["tolerance"] = json!(tol);
        let m = solid(&d).unwrap();
        assert!(m.blocks.contains_key(&[0, 8, 0]) && !m.blocks.contains_key(&[0, 0, 0]));
        let b = m.building.unwrap();
        assert!(b.faces[0].mesh_error_bound <= tol);
        assert!(b.faces[0].triangles > last);
        last = b.faces[0].triangles;
    }
}

#[test]
fn crossing_axis_splits_the_profile_at_the_interior_pole() {
    let text=json!({"target":"structure","points":{"a":[-3,0,0],"b":[5,8,0],"o":[0,0,0],"h":[0,1,0]},
      "curves":[{"id":"c","type":"line","points":["a","b"]}],"paths":[{"id":"p","edges":["c"]}],
      "faces":[{"id":"x","type":"revolve","axis":["o","h"],"sweep_deg":360,"profile":"p","block":"minecraft:white_concrete"}]}).to_string();
    let mut d = crate::building::resolve(&text).unwrap();
    d.frame.points.insert("o".into(), P(0., 0., 0.));
    d.frame.points.insert("h".into(), P(0., 1., 0.));
    let wire = crate::build(&d.frame).unwrap();
    let paths = mesh::Paths::new(&d.frame, &wire.edges);
    let f: Face = serde_json::from_value(sample(&text)["faces"][0].clone()).unwrap();
    let mesh = paths
        .build(
            &f.shape,
            &mut seams::Seams::default(),
            &mut Budget::default(),
        )
        .unwrap()
        .1;
    assert!(mesh.tris.iter().flatten().any(|p| *p == P(0., 3., 0.)));
    for t in &mesh.tris {
        assert!(!t.iter().any(|p| p.1 < 3.) || !t.iter().any(|p| p.1 > 3.));
    }
}
