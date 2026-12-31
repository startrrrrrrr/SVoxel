//! Exercise the real multi-stage CLI and its on-disk transactions.
mod common;
use common::Job;
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs};

const PLAN: &str = "design.json";
const FACTS: &str = ".svoxel/SVoxel_flow.geometry.json";
const STATE: &str = ".svoxel/SVoxel_flow.json";
const SVG: &str = ".svoxel/SVoxel_levels.svg";
const HOUSE: &str = include_str!("../examples/space_house.json");

fn init() -> (Job, Value) {
    let j = Job::new();
    let drawing_id = j.drawing();
    let mut d: Value = serde_json::from_str(HOUSE).unwrap();
    d["session"] = j.read(STATE)["session"].clone();
    d["drawing_id"] = drawing_id;
    (j, d)
}
fn stage(j: &Job, d: &Value, stage: &str) -> Value {
    j.write(PLAN, d.clone());
    assert!(j.exec(&["--plan", PLAN]));
    assert!(j.exec(&["--preview"]));
    let g = j.read(FACTS);
    assert_eq!(g["building"]["stage"], stage);
    assert_eq!(&g["building"]["source"], d);
    g
}
fn review(j: &Job, decision: &str) {
    j.write("review.json",json!({"revision":j.read(FACTS)["revision"],"reason":"检查本稿几何与填充关系","decision":decision}));
    assert!(j.submit());
}
fn grid(g: &Value) -> BTreeMap<[i32; 3], String> {
    let mut result = BTreeMap::new();
    for item in g["edges"]
        .as_array()
        .unwrap()
        .iter()
        .chain(g["building"]["fills"].as_array().unwrap())
    {
        for p in item["cells"].as_array().unwrap() {
            let point: [i32; 3] = serde_json::from_value(p.clone()).unwrap();
            result
                .entry(point)
                .or_insert_with(|| item["block"].as_str().unwrap().to_owned());
        }
    }
    assert_eq!(result.len(), g["block_count"].as_u64().unwrap() as usize);
    result
}

#[test]
fn level_labels_limit_visible_text_before_xml_escaping() {
    let (j, mut d) = init();
    let floor = &mut d["floors"][0];
    floor["id"] = json!("甲&乙<厅>\u{fffe}\u{ffff}");
    floor["spaces"][0]["function"] = json!("Reception & Desk");
    floor["spaces"][1]["function"] = json!("南侧接待大厅区&值守");
    floor["spaces"][2]["function"] = json!("七八九十甲乙丙丁壬<窗外");
    floor["spaces"][3]["function"] = json!("七八九十甲乙丙丁壬>窗外");
    stage(&j, &d, "frame");
    for expected in ["frame", "structure"] {
        assert_eq!(j.read(FACTS)["building"]["stage"], expected);
        let svg = fs::read_to_string(j.0.join(SVG)).unwrap();
        assert!(svg.contains("甲&amp;乙&lt;厅&gt;　·　Y = "));
        assert!(svg.contains(">Reception &amp;</text>"));
        assert!(svg.contains(">南侧接待大厅区&amp;值守</text>"));
        assert!(svg.contains(">七八九十甲乙丙丁壬&lt;窗</text>"));
        assert!(svg.contains(">七八九十甲乙丙丁壬&gt;窗</text>"));
        review(&j, "approve");
    }
    assert!(j.exec(&["--verify"]));
}

#[test]
fn two_approvals_one_design_no_unreviewed_export() {
    let (j, d) = init();
    let wire = stage(&j, &d, "frame");
    assert!(!grid(&wire).contains_key(&[12, 2, 4]));
    assert!(wire["building"]["fills"].as_array().unwrap().is_empty());
    assert!(!wire["edges"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["id"] == "divide0"));
    assert_eq!(
        wire["building"]["levels"][0]["regions"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    assert_eq!(
        wire["building"]["levels"][1]["void_cells"]
            .as_array()
            .unwrap()
            .len(),
        18
    );
    review(&j, "approve");
    assert!(!j.0.join("output").exists());
    assert!(!j.submit());
    let solid = j.read(FACTS);
    assert_ne!(solid["revision"], wire["revision"]);
    assert_eq!(solid["frame_review"]["revision"], wire["revision"]);
    assert_eq!(solid["edges"], wire["edges"]);
    assert_eq!(solid["building"]["stage"], "structure");
    assert_eq!(
        solid["building"]["levels"][0]["boundaries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["id"] == "客餐分界")
            .unwrap()["adjacent"],
        json!(["dine", "live"])
    );
    let layers = &solid["building"]["levels"];
    for (f, name, neighbors) in [
        (0, "中墙", json!(["entry", "stair", "dine", "live"])),
        (1, "卧室与书桌", json!(["sleep", "study"])),
    ] {
        let border = layers[f]["boundaries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == name)
            .unwrap();
        assert_eq!(border["adjacent"], neighbors);
    }
    let cells = grid(&solid);
    // 本样例的连续性回归，不作为其他设计的强制约束。
    let mut remaining: std::collections::BTreeSet<_> = cells.keys().copied().collect();
    let mut todo = vec![remaining.pop_first().unwrap()];
    while let Some(p) = todo.pop() {
        for i in 0..3 {
            for d in [-1, 1] {
                let mut q = p;
                q[i] += d;
                if remaining.remove(&q) {
                    todo.push(q);
                }
            }
        }
    }
    assert!(
        remaining.is_empty(),
        "仍有 {} 格没有与主体按面连接",
        remaining.len()
    );

    assert_eq!(cells[&[12, 2, 4]], "minecraft:green_concrete");
    assert_eq!(cells[&[1, 2, 0]], "minecraft:white_concrete");
    for y in 1..=4 {
        for z in 7..=9 {
            assert!(!cells.contains_key(&[12, y, z]));
        }
        for x in [8, 18] {
            assert!(!cells.contains_key(&[x, y, 8]));
        }
        for x in 4..=8 {
            assert!(!cells.contains_key(&[x, y, 16]));
        }
        assert!(!cells.contains_key(&[4, y, 20]));
    }
    assert!(cells.contains_key(&[12, 5, 8]));
    for x in 3..=5 {
        for z in 4..=9 {
            assert!(!cells.contains_key(&[x, 6, z]));
        }
    }
    for p in [[2, 6, 3], [7, 6, 5], [6, 12, 7], [20, 0, 17]] {
        assert!(cells.contains_key(&p));
    }
    for lvl in solid["building"]["levels"].as_array().unwrap() {
        for b in lvl["boundaries"].as_array().unwrap() {
            assert_eq!(b["occupied_openings"], json!([]));
            for p in b["openings"].as_array().unwrap() {
                let coord: [i32; 3] = serde_json::from_value(p.clone()).unwrap();
                assert!(!cells.contains_key(&coord));
            }
        }
    }
    review(&j, "approve");
    let audit = j.read("output/SVoxel_frame.audit.json");
    assert_eq!(audit["review"]["revision"], solid["revision"]);
    assert_eq!(audit["building"], solid["building"]);
    assert_eq!(audit["frame_review"], solid["frame_review"]);
    assert_eq!(fs::read_dir(j.0.join("output")).unwrap().count(), 3);
    fs::remove_file(j.0.join(PLAN)).unwrap();
    assert!(j.exec(&["--verify"]));
    assert!(!j.exec(&["--preview"]));
}

#[test]
fn approved_wire_revisions_follow_the_frame_but_never_a_different_design() {
    let (j, mut d) = init();
    let mut bad = d.clone();
    bad["block_edits"] = json!([{"at":[1,1,1],"from":"minecraft:air","to":"minecraft:stone"}]);
    j.write(PLAN, bad);
    assert!(!j.exec(&["--plan", PLAN]));
    let wire = stage(&j, &d, "frame");
    let revise = |edits: Value| {
        j.write("review.json",json!({"revision":j.read(FACTS)["revision"],"decision":"revise","reason":"按图调整单格","block_edits":edits}));
        assert!(j.submit());
    };
    revise(json!([
        {"at":[0,1,0],"from":"minecraft:brown_concrete","to":"minecraft:oak_log[axis=z]"},
        {"at":[0,2,0],"from":"minecraft:brown_concrete","to":"minecraft:air"}
    ]));
    let edited = j.read(FACTS);
    assert_eq!(wire["edges"], edited["edges"]);
    assert_eq!(edited["block_revisions"][0]["stage"], "frame");
    let reformat = || {
        let edits = j.read(FACTS)["block_revisions"].clone();
        let text = serde_json::to_string_pretty(&d)
            .unwrap()
            .replace('\n', "\r\n");
        fs::write(j.0.join(PLAN), text).unwrap();
        assert!(j.exec(&["--plan", PLAN]));
        assert!(j.exec(&["--preview"]));
        let next = j.read(FACTS);
        assert_eq!(next["block_revisions"], edits);
        next
    };
    let edited = reformat();
    review(&j, "approve");
    assert_eq!(j.read(".svoxel/SVoxel_wire.geometry.json"), edited);
    assert_eq!(
        j.read(FACTS)["frame_review"]["revision"],
        edited["revision"]
    );
    revise(json!([{"at":[0,1,0],"from":"minecraft:oak_log[axis=z]","to":"minecraft:stone"}]));
    assert_eq!(j.read(FACTS)["block_revisions"][1]["stage"], "structure");
    reformat();
    assert_eq!(
        stage(&j, &d, "structure")["block_revisions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    d["points"]["mn0"]["t"] = json!(0.625);
    d["points"]["ms0"]["t"] = json!(0.375);
    let moved = stage(&j, &d, "structure");
    assert_eq!(moved["block_revisions"], edited["block_revisions"]);
    // 新的结构稿仍可对已批准的线框格继续返修。被删除的格子不会被墙体补回。
    revise(json!([
        {"at":[0,1,0],"from":"minecraft:oak_log[axis=z]","to":"minecraft:stone"},
        {"at":[0,2,0],"from":"minecraft:air","to":"minecraft:glass"}
    ]));
    review(&j, "revise");
    assert_eq!(
        stage(&j, &d, "structure")["block_revisions"],
        edited["block_revisions"]
    );
    d["paths"][0]["block"] = json!("minecraft:birch_log");
    let changed = stage(&j, &d, "frame");
    assert!(changed.get("block_revisions").is_none());
    assert!(changed.get("frame_review").is_none());
}

#[test]
fn moving_partition_keeps_frame_moving_shared_control_reopens_it() {
    let (j, mut d) = init();
    let a = stage(&j, &d, "frame");
    review(&j, "approve");
    review(&j, "revise");
    d["points"]["mn0"]["t"] = json!(0.625);
    d["points"]["ms0"]["t"] = json!(0.375);
    let b = stage(&j, &d, "structure");
    assert_eq!(b["frame_review"]["revision"], a["revision"]);
    let cells = grid(&b);
    assert!(cells.contains_key(&[15, 2, 4]));
    assert!(!cells.contains_key(&[12, 2, 4]));
    assert!(!cells.contains_key(&[15, 2, 8]));
    d["points"]["B0"][0] = json!(32);
    d["points"]["dining"]["offset"][0] = json!(-6);
    j.write(PLAN, d.clone());
    assert!(!j.submit());
    let c = stage(&j, &d, "frame");
    assert!(c.get("frame_review").is_none());
    let p = &c["building"]["resolved_points"];
    assert_eq!(p["door0"], json!([20., 0., 8.]));
    assert_eq!(p["C1"], json!([32., 6., 16.]));
    assert_eq!(p["north0"], json!([24., 0., 0.]));
    review(&j, "approve");
    assert!(!j.0.join("output").exists());
    let cells = grid(&j.read(FACTS));
    assert!(cells.contains_key(&[20, 2, 4]));
    assert!(!cells.contains_key(&[20, 2, 8]));
    assert!(cells.contains_key(&[31, 6, 8]));
    assert!(!cells.contains_key(&[24, 2, 0]));
    review(&j, "approve");
    assert!(j.exec(&["--verify"]));
}

#[test]
fn frame_only_stays_terminal_and_plan_is_reviewed() {
    let (j, mut d) = init();
    d["target"] = json!("frame");
    let wire = stage(&j, &d, "frame");
    j.write(
        "review.json",
        json!({"revision":wire["revision"],"decision":"approve","reason":"本次仅需线框"}),
    );
    let path = j.0.join(SVG);
    let svg = fs::read_to_string(&path).unwrap();
    assert!(svg.contains("客厅") && svg.contains("楼梯过厅"));
    fs::write(&path, "altered").unwrap();
    assert!(!j.submit());
    fs::write(&path, svg).unwrap();
    assert!(j.submit());
    assert_eq!(
        j.read("output/SVoxel_frame.audit.json")["building"]["stage"],
        "frame"
    );
    assert!(j.exec(&["--verify"]));
    assert!(!j.exec(&["--start"]));
}

#[test]
fn invalid_references_and_broken_contours_do_not_produce_artifacts() {
    let (j, d) = init();
    for point in [
        json!({"from":"A0","offset":[0,0,0]}),
        json!({"curve":"edge00","t":0.5}),
        json!({"from":"missing","offset":[0,0,0]}),
    ] {
        let mut bad = d.clone();
        bad["points"]["A0"] = point;
        j.write(PLAN, bad);
        assert!(!j.exec(&["--plan", PLAN]));
    }
    let mut bad = d.clone();
    bad["floors"][1]["outline"] = json!(["edge10", "edge11"]);
    j.write(PLAN, bad);
    assert!(j.exec(&["--plan", PLAN]));
    assert!(!j.exec(&["--preview"]));
    assert!(!j.0.join("output").exists());
    stage(&j, &d, "frame");
}

#[test]
fn curved_anchor_uses_length_and_reverse_references_keep_the_same_area() {
    let (j, mut d) = init();
    d["points"]["top"] = json!([12, 0, -12]);
    d["points"]["midArc"] = json!({"curve":"arc","t":0.5});
    d["curves"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"arc","type":"arc3","points":["A0","top","B0"],"plan_only":true}));
    d["floors"][1]["outline"] = json!(["-edge13", "-edge12", "-edge11", "-edge10"]);
    let g = stage(&j, &d, "frame");
    let v = &g["building"]["resolved_points"]["midArc"];
    assert!((v[0].as_f64().unwrap() - 12.).abs() < 1e-7);
    assert!((v[2].as_f64().unwrap() + 12.).abs() < 1e-7);
    assert_eq!(g["building"]["levels"][1]["slab_cells"], 407);
}

#[test]
fn legacy_frame_cannot_gain_extra_stage_and_is_still_exportable() {
    let (j, d) = init();
    j.start();
    j.preview(include_str!("../examples/house.json"));
    j.write(PLAN, d);
    assert!(!j.exec(&["--plan", PLAN]));
    assert!(j.submit());
    assert!(j.exec(&["--verify"]));
    assert!(j
        .read("output/SVoxel_frame.audit.json")
        .get("building")
        .is_none());
}

#[test]
fn surface_edits_keep_the_first_review_but_new_control_points_reopen_it() {
    let (j, old) = init();
    let mut d: Value =
        serde_json::from_str(include_str!("../examples/surfaces/04_coons.json")).unwrap();
    d["session"] = old["session"].clone();
    d["drawing_id"] = old["drawing_id"].clone();
    let wire = stage(&j, &d, "frame");
    review(&j, "approve");
    review(&j, "revise");
    d["faces"][0]["block"] = json!("minecraft:cyan_concrete");
    let solid = stage(&j, &d, "structure");
    assert_eq!(wire["revision"], solid["frame_review"]["revision"]);
    d["points"]["C1"][1] = json!(2.5);
    let updated = stage(&j, &d, "frame");
    assert!(updated.get("frame_review").is_none());
    assert_eq!(updated["building"]["fills"], json!([]));
    d["faces"][0]["v1"] = json!("ridge");
    stage(&j, &d, "frame");
    j.write("review.json",json!({"revision":j.read(FACTS)["revision"],"decision":"approve","reason":"缺少反向标识时不可发布"}));
    assert!(!j.submit());
    assert!(!j.0.join("output").exists());
    assert_eq!(j.read(FACTS)["building"]["stage"], "frame");
    d["faces"][0]["v1"] = json!("-ridge");
    stage(&j, &d, "frame");
    review(&j, "approve");
    review(&j, "approve");
    assert!(j.exec(&["--verify"]));
}

#[test]
fn legacy_entry_does_not_drop_faces_silently() {
    let j = Job::new();
    j.start();
    let mut d: Value =
        serde_json::from_str(include_str!("../examples/surfaces/02_ruled.json")).unwrap();
    d["schema"] = json!("svoxel.surfaces.v1");
    d["drawing_id"] = j.read(STATE)["drawing"]["id"].clone();
    d["session"] = j.read(STATE)["session"].clone();
    j.write(PLAN, d);
    assert!(!j.exec(&["--plan", PLAN]));
    assert!(!j.exec(&["--preview", PLAN]));
    assert!(!j.0.join("output").exists());
}

#[test]
fn parameter_edit_recomputes_derived_points_and_reopens_frame_review() {
    let (j, old) = init();
    let mut d: Value =
        serde_json::from_str(include_str!("../examples/surfaces/06_parametric_eave.json")).unwrap();
    d["session"] = old["session"].clone();
    d["drawing_id"] = old["drawing_id"].clone();
    let wire = stage(&j, &d, "frame");
    assert_eq!(
        wire["building"]["resolved_points"]["row.2.C3"],
        json!([2.0, 0.0, 6.0])
    );
    review(&j, "approve");
    review(&j, "revise");
    d["parameters"]["ratio"] = json!(1.5);
    let changed = stage(&j, &d, "frame");
    assert_eq!(
        changed["building"]["resolved_points"]["row.2.C3"],
        json!([3.0, 0.0, 6.0])
    );
    assert!(changed.get("frame_review").is_none());
    review(&j, "approve");
    let structure = j.read(FACTS);
    let b = &structure["building"];
    assert_eq!(b["stage"], "structure");
    for face in b["faces"].as_array().unwrap() {
        assert_eq!(face["algorithm"], "triangle_aabb_sat");
        assert!(face.get("coverage").is_none());
        assert!(
            face["mesh_error_bound"].as_f64().unwrap() <= structure["tolerance"].as_f64().unwrap()
        );
    }
    let all = grid(&structure);
    for (pt, color) in grid(&changed) {
        assert_eq!(all[&pt], color);
    }
    review(&j, "approve");
    assert!(j.exec(&["--verify"]));
    assert_eq!(grid(&j.read("output/SVoxel_frame.audit.json")), all);
}

#[test]
fn drawing_version_controls_submission_both_reviews_and_delivery() {
    let j = Job::new();
    assert!(j.exec(&["--start"]));
    let mut d: Value = serde_json::from_str(HOUSE).unwrap();
    d["session"] = j.read(STATE)["session"].clone();
    j.write(PLAN, d.clone());
    assert!(!j.exec(&["--plan", PLAN]));
    assert!(!j.exec(&["--drawing"]));
    let original =
        r#"<svg xmlns="http://www.w3.org/2000/svg"><rect width="34" height="12"/></svg>"#;
    let path = j.0.join("规划图.svg");
    for bad in [
        "",
        "<svg>",
        r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg"><text>未画图</text></svg>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg"><defs><rect width="10" height="10"/></defs></svg>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg"><rect width="8" height="9"/><script/></svg>"#,
        &original.replace("</svg>", ""),
    ] {
        fs::write(&path, bad).unwrap();
        assert!(!j.exec(&["--drawing"]));
    }
    fs::write(&path, original).unwrap();
    assert!(!j.exec(&["--plan", PLAN]));
    let first = j.drawing();
    assert!(!j.exec(&["--plan", PLAN]));
    d["drawing_id"] = first.clone();
    let draft = stage(&j, &d, "frame");
    assert_eq!(draft["design"]["drawing_id"], first);
    assert_eq!(j.drawing(), first);
    assert_eq!(j.read(STATE)["draft"]["revision"], draft["revision"]);
    review(&j, "approve");
    let old = j.read(FACTS)["revision"].clone();
    let other = original.replace("34", "44");
    fs::write(&path, &other).unwrap();
    j.write(
        "review.json",
        json!({"revision":old,"decision":"approve","reason":"旧意见"}),
    );
    assert!(!j.submit());
    assert!(!j.exec(&["--preview"]));
    assert!(!j.exec(&["--plan", PLAN]));
    assert!(!j.0.join("output").exists());
    let next = j.drawing();
    assert_ne!(first, next);
    assert!(j.read(STATE)["frame_review"].is_null());
    assert!(!j.submit());
    assert!(!j.exec(&["--plan", PLAN]));
    d["drawing_id"] = next.clone();
    stage(&j, &d, "frame");
    assert!(!j.submit());
    review(&j, "approve");
    assert!(!j.0.join("output").exists());
    review(&j, "approve");
    assert_eq!(
        j.read("output/SVoxel_frame.audit.json")["design"]["drawing_id"],
        next
    );
    assert!(j.exec(&["--verify"]));
    fs::write(&path, original).unwrap();
    assert!(!j.exec(&["--verify"]));
    assert!(!j.exec(&["--drawing"]));
    fs::write(&path, other).unwrap();
    assert!(j.exec(&["--verify"]));
}

#[test]
fn explicit_schema_and_structural_keys_never_fall_back_to_a_frame() {
    let (j, d) = init();
    let attempt = |value: &Value| {
        j.write(PLAN, value.clone());
        std::process::Command::new(j.0.join("SVoxel.exe"))
            .current_dir(&j.0)
            .args(["--plan", PLAN])
            .output()
            .unwrap()
    };
    for schema in [None, Some("svoxel.buidling.v1"), Some("svoxel.frame.v1")] {
        let mut bad = d.clone();
        bad.as_object_mut().unwrap().remove("schema");
        if let Some(s) = schema {
            bad["schema"] = json!(s);
        }
        assert!(!attempt(&bad).status.success());
    }
    let mut blank = d.clone();
    blank["concept"] = json!("\u{200b}");
    assert!(!attempt(&blank).status.success());
    for (container, field, wrong, expected) in [
        ("", "floors", "flors", "flors"),
        ("", "faces", "facse", "facse"),
        (
            "/floors/0",
            "boundaries",
            "boundries",
            "floors[0].boundries",
        ),
        ("/floors/0", "spaces", "sapces", "floors[0].sapces"),
        ("/floors/1", "voids", "viods", "floors[1].viods"),
        (
            "/floors/0/boundaries/0",
            "openings",
            "opennings",
            "floors[0].boundaries[0].opennings",
        ),
        (
            "/floors/0/boundaries/0",
            "openings",
            "doors",
            "floors[0].boundaries[0].doors",
        ),
        ("/curves/0", "plan_only", "plan_ony", "curves[0].plan_ony"),
    ] {
        let mut bad = d.clone();
        let obj = bad.pointer_mut(container).unwrap().as_object_mut().unwrap();
        let v = obj.remove(field).unwrap_or(json!([]));
        obj.insert(wrong.to_string(), v);
        let result = attempt(&bad);
        let diag = String::from_utf8(result.stderr).unwrap();
        assert!(
            !result.status.success() && diag.contains(expected) && diag.contains(field),
            "{diag}"
        );
    }
    let mut bad = d.clone();
    bad["floors"][0]["boundaries"][0]["openings"] =
        json!([{"at":"A0","width":2,"height":2,"sil":1}]);
    let r = attempt(&bad);
    assert!(!r.status.success());
    assert!(String::from_utf8(r.stderr)
        .unwrap()
        .contains("floors[0].boundaries[0].openings[0].sil"));
    assert!(j.read(STATE)["plan"].is_null());
    let mut good = d.clone();
    good["annotation"] = json!("说明");
    good["floors"][0]["note"] = json!("临海");
    let r = attempt(&good);
    assert!(r.status.success());
    let warnings = String::from_utf8(r.stderr).unwrap();
    assert!(warnings.contains("annotation") && warnings.contains("floors[0].note"));
    assert!(j.exec(&["--preview"]));
    let revision = j.read(FACTS)["revision"].clone();
    j.write(
        "review.json",
        json!({"revision":revision,"decision":"approve","reason":"\u{200b}"}),
    );
    assert!(!j.submit());
}

#[test]
fn explicit_legacy_preview_never_accepts_floor_or_target_data() {
    let j = Job::new();
    j.start();
    let f: Value = serde_json::from_str(include_str!("../examples/house.json")).unwrap();
    for field in ["floors", "faces", "target", "schema"] {
        let mut bad = f.clone();
        if field == "schema" {
            bad.as_object_mut().unwrap().remove("schema");
        } else {
            bad[field] = if field == "target" {
                json!("structure")
            } else {
                json!([])
            };
        }
        j.write("frame.json", bad);
        assert!(!j.exec(&["--preview", "frame.json"]));
        assert!(!j.exec(&["frame.json"]));
    }
    assert!(!j.0.join("output").exists());
}

#[test]
fn unified_snapshot_is_shared_and_old_snapshots_remain_verifiable() {
    let (j, d) = init();
    stage(&j, &d, "frame");
    let mut old = j.read(STATE);
    assert!(old["draft"].get("frame").is_none());
    // 旧版在 plan 和 draft.frame 两处写入了同一份 Source。
    old["draft"]["frame"] = old["plan"].clone();
    j.write(STATE, old.clone());
    review(&j, "approve");
    let mut solid = j.read(STATE);
    assert!(solid["draft"].get("frame").is_none());
    assert!(j.0.join(SVG).is_file());
    // 同一稿号下，旧版两份正文冲突时不能擅自选取一份并通过复核。
    solid["draft"]["frame"] = old["plan"].clone();
    solid["draft"]["frame"]["text"] = json!("{}");
    j.write(STATE, solid.clone());
    j.write("review.json", json!({"revision":solid["draft"]["revision"],"decision":"approve","reason":"测试旧快照冲突"}));
    assert!(!j.submit());
    assert!(!j.0.join("output").exists());
    solid["draft"]["frame"] = old["plan"].clone();
    j.write(STATE, solid);
    review(&j, "approve");
    let mut done = j.read(STATE);
    assert!(done["draft"].get("frame").is_none());
    // 核验只读，既能读取旧终态，也能脱离已移走的设计原文件。
    fs::remove_file(j.0.join(PLAN)).unwrap();
    assert!(j.exec(&["--verify"]));
    done["draft"]["frame"] = done["plan"].clone();
    j.write(STATE, done.clone());
    assert!(j.exec(&["--verify"]));
    assert_eq!(j.read(STATE), done);
}

#[test]
fn bad_path_refs_and_bad_floor_labels_are_rejected_before_preview() {
    let (j, d) = init();
    for (pointer, value) in [
        ("/paths/0/edges/0", json!("pillarAa")),
        ("/paths/0/edges/0", json!("-pillarAa")),
        ("/paths/0/id", d["paths"][1]["id"].clone()),
        ("/floors/1/id", d["floors"][0]["id"].clone()),
        (
            "/floors/0/boundaries/1/id",
            d["floors"][0]["boundaries"][0]["id"].clone(),
        ),
        ("/floors/0/spaces/0/function", json!("一层\n楼梯厅")),
        ("/floors/0/spaces/0/id", json!("  ")),
    ] {
        let mut bad = d.clone();
        *bad.pointer_mut(pointer).unwrap() = value;
        j.write(PLAN, bad);
        assert!(!j.exec(&["--plan", PLAN]), "{pointer}");
        assert!(j.read(STATE)["plan"].is_null());
    }
    let mut good = d;
    good["paths"][0]["edges"][0] = json!("-pillarA");
    good["paths"][0]["block"] = json!("minecraft:oak_log[axis=y]");
    good["floors"][0]["spaces"][0]["function"] = json!("未分配");
    let frame = stage(&j, &good, "frame");
    assert_eq!(grid(&frame)[&[0, 3, 0]], "minecraft:oak_log[axis=y]");
    review(&j, "approve");
    review(&j, "approve");
    let r = j.read(&format!(
        "建筑库/建筑__{}/workbench/building.regions.json",
        good["session"].as_str().unwrap()
    ));
    assert_eq!(r["levels"][0]["regions"][0]["function"], "未分配");
    assert_eq!(
        r["levels"][0]["regions"].as_array().unwrap().len(),
        good["floors"][0]["spaces"].as_array().unwrap().len()
    );
    assert!(j.exec(&["--verify"]));
}

#[test]
fn same_drawing_keeps_target_in_both_directions() {
    for (start, end) in [("structure", "frame"), ("frame", "structure")] {
        let (j, mut d) = init();
        d["target"] = json!(start);
        stage(&j, &d, "frame");
        let original = j.read(STATE);
        d["target"] = json!(end);
        j.write(PLAN, d);
        assert!(!j.exec(&["--plan", PLAN]));
        assert_eq!(j.read(STATE), original);
    }
}

#[test]
fn replacing_a_missing_mod_restarts_at_the_frame_without_a_new_drawing() {
    for approved in [false, true] {
        let (j, mut d) = init();
        let jar = panel(&j.0);
        d["paths"][0]["block"] = json!("svcheck:panel");
        stage(&j, &d, "frame");
        if approved {
            review(&j, "approve");
        }
        let old = j.read(STATE);
        fs::remove_file(jar).unwrap();
        assert!(!j.exec(&["--plan", PLAN]));
        assert_eq!(j.read(STATE), old);
        d["paths"][0]["block"] = json!("minecraft:oak_log");
        stage(&j, &d, "frame");
        let current = j.read(STATE);
        assert_eq!(current["drawing"], old["drawing"]);
        assert_eq!(current["previous"]["revision"], old["draft"]["revision"]);
        assert!(current["frame_review"].is_null());
        assert!(current["wire_sha256"].is_null());
        review(&j, "approve");
        assert!(!j.0.join("output").exists());
        review(&j, "approve");
        assert!(j.exec(&["--verify"]));
    }
}

fn panel(dir: &std::path::Path) -> std::path::PathBuf {
    use std::io::Write;
    let jar = dir.join("mods/panel.jar");
    let mut z = zip::ZipWriter::new(fs::File::create(&jar).unwrap());
    z.start_file(
        "assets/svcheck/blockstates/panel.json",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    z.write_all(br#"{"variants":{"":{"model":"other:block/panel"}}}"#)
        .unwrap();
    drop(z.finish().unwrap());
    jar
}

#[test]
fn replan_preserves_unavailable_revisions_and_skips_superseded_materials() {
    for undo in [false, true] {
        let (j, d) = init();
        let jar = panel(&j.0);
        stage(&j, &d, "frame");
        let revise = |from: &str, to: &str| {
            j.write("review.json",json!({"revision":j.read(FACTS)["revision"],"decision":"revise","reason":"单格材质核验","block_edits":[{"at":[0,1,0],"from":from,"to":to}]}));
            assert!(j.submit());
        };
        let oak = "minecraft:brown_concrete";
        revise(oak, "svcheck:panel");
        review(&j, "approve");
        if undo {
            revise("svcheck:panel", oak);
            review(&j, "approve");
            fs::remove_file(jar).unwrap();
        } else {
            fs::remove_file(jar).unwrap();
            let state = j.read(STATE);
            assert!(!j.exec(&["--preview"]));
            assert_eq!(j.read(STATE), state);
            let facts = stage(&j, &d, "frame");
            assert!(facts["block_revisions"].is_null());
            let backup = fs::read_dir(j.0.join(".svoxel"))
                .unwrap()
                .flatten()
                .find(|f| {
                    f.file_name()
                        .to_string_lossy()
                        .starts_with("SVoxel_before_replan-")
                })
                .unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&fs::read(backup.path()).unwrap()).unwrap(),
                state
            );
            review(&j, "approve");
            review(&j, "approve");
        }
        assert!(j.exec(&["--verify"]));
    }
}
