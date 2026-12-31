//! 用独立 EXE 验证测量没有写入或批准副作用，检查稿号、旧线框和实体。
mod common;
use common::Job;
use serde_json::{json, Value};
use std::{fs, process::Command};

const FLOW: &str = ".svoxel/SVoxel_flow.json";
const GEO: &str = ".svoxel/SVoxel_flow.geometry.json";
fn init(text: &str) -> (Job, Value) {
    let j = Job::new();
    let mut d: Value = serde_json::from_str(text).unwrap();
    d["drawing_id"] = j.drawing();
    d["session"] = j.read(FLOW)["session"].clone();
    (j, d)
}
fn show(j: &Job, d: &Value) {
    j.write("design.json", d.clone());
    assert!(j.exec(&["--plan", "design.json"]));
    assert!(j.exec(&["--preview"]));
}
fn read(j: &Job, queries: Value) -> Value {
    let rev = j.read(GEO)["revision"].clone();
    j.write("q.json", json!({"revision":rev,"queries":queries}));
    let output = Command::new(j.0.join("SVoxel.exe"))
        .current_dir(&j.0)
        .args(["--measure", "q.json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let v: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(v["schema"], "svoxel.measure.v1");
    assert_eq!(v["revision"], rev);
    v
}
fn review(j: &Job, decision: &str) {
    j.write(
        "review.json",
        json!({"revision":j.read(GEO)["revision"],"decision":decision,"reason":"核对测试样例"}),
    );
    assert!(j.submit());
}
#[test]
fn read_only_revision_guard_history_and_final_delivery() {
    let (j, mut d) = init(include_str!("../examples/measure/eave.json"));
    let cmd = ["--measure", "q.json"];
    let q: Value = serde_json::from_str(include_str!("../examples/measure/query.json")).unwrap();
    j.write("q.json", q.clone());
    assert!(!j.exec(&cmd));
    show(&j, &d);
    let snapshot =
        || [FLOW, GEO, ".svoxel/SVoxel_flow.png"].map(|f| fs::read(j.0.join(f)).unwrap());
    let before = snapshot();
    let v = read(&j, q["queries"].clone());
    assert_eq!(v["stage"], "frame");
    assert_eq!(v["results"][2]["min_distance"], 1.5);
    assert_eq!(snapshot(), before);
    assert!(!j.0.join("output").exists());
    for bad in [
        json!({"queries":[{"op":"changes"}]}),
        json!({"revision":"stale","queries":[{"op":"list"}]}),
        json!({"queries":[{"op":"solid"}]}),
        json!({"queries":[{"op":"describe","object":"point:A","extra":true}]}),
        json!({"queries":[{"op":"relate","a":"point:Q","b":"edge:eave"}]}),
        json!({"queries":[{"op":"list"},{"op":"generate"}]}),
        json!({"queries":[]}),
    ] {
        j.write("q.json", bad);
        assert!(!j.exec(&cmd));
    }
    assert_eq!(snapshot(), before);
    review(&j, "revise");
    j.write("q.json", q);
    assert!(!j.exec(&cmd));
    d["parameters"]["z"] = json!(14);
    show(&j, &d);
    let c = read(
        &j,
        json!([{"op":"changes"},{"op":"changes","objects":["face:roof","edge:eave"]}]),
    );
    assert_eq!(c["results"][0]["previous_revision"], v["revision"]);
    let detail = &c["results"][1]["details"];
    assert!((detail["face:roof"]["area_delta"].as_f64().unwrap() - 4.).abs() < 1e-9);
    assert!((detail["edge:eave"]["centroid_delta"][2].as_f64().unwrap() - 0.5).abs() < 1e-9);
    review(&j, "approve");
    let g = j.read(GEO);
    let r = read(&j, json!([{"op":"solid"},{"op":"changes"}]));
    assert_eq!(r["stage"], "structure");
    assert_eq!(r["results"][0]["occupied_volume"], g["block_count"]);
    assert!(r["results"][1].get("blocks").is_none());
    review(&j, "approve");
    assert!(j.exec(&["--verify"]));
    assert!(!j.exec(&cmd));
    assert_eq!(fs::read_dir(j.0.join("output")).unwrap().count(), 3);
}
#[test]
fn walk_uses_merge_instead_of_space_labels() {
    let (j, d) = init(include_str!("../examples/space_house.json"));
    show(&j, &d);
    let route = json!({"op":"walk","min":[1,1,1],"max":[23,1,15],"from":[10,1,8],"to":[14,1,8],"width":1,"height":2,"step":0});
    j.write("q.json", json!({"queries":[route]}));
    assert!(!j.exec(&["--measure", "q.json"]));
    review(&j, "approve");
    let v = read(
        &j,
        json!([route,{"op":"describe","object":"boundary:一层/中墙"},{"op":"list","prefix":"space:一层/"}]),
    );
    assert_eq!(v["results"][0]["reachable"], true);
    assert_eq!(v["results"][1]["detail"]["opening_cells"], 12);
    assert_eq!(v["results"][2]["total"], 5);
    let mut miss = route;
    miss.as_object_mut().unwrap().remove("height");
    j.write("q.json", json!({"queries":[miss]}));
    assert!(!j.exec(&["--measure", "q.json"]));
    fs::write(j.0.join("design.json"), "{}").unwrap();
    j.write("q.json", json!({"queries":[{"op":"list"}]}));
    assert!(!j.exec(&["--measure", "q.json"]));
}
#[test]
fn cell_revisions_drive_openings_walk_diff_and_archived_measurements() {
    let (j, d) = init(include_str!("../examples/space_house.json"));
    show(&j, &d);
    let cell = json!({"op":"cell","at":[12,1,8],"neighbors":true});
    let wall = json!({"op":"describe","object":"boundary:一层/中墙"});
    let walk = json!({"op":"walk","min":[11,1,8],"max":[13,1,8],"from":[11,1,8],
        "to":[13,1,8],"width":1,"height":2,"step":0});
    review(&j, "approve");
    let orig = read(&j, json!([cell, wall, walk]));
    assert_eq!(orig["results"][0]["block"], "minecraft:air");
    assert_eq!(orig["results"][0]["neighbors"].as_array().unwrap().len(), 6);
    assert_eq!(orig["results"][2]["reachable"], true);
    let edit = |from: &str, to: &str| {
        j.write(
            "review.json",
            json!({"decision":"revise","revision":j.read(GEO)["revision"],
            "reason":"按实际通路复核门洞","block_edits":[{"at":[12,1,8],"from":from,"to":to}]}),
        );
        assert!(j.submit());
    };
    edit("minecraft:air", "minecraft:glass");
    let queries = json!([cell,wall,walk,{"op":"changes"},{"op":"solid"}]);
    let mid = read(&j, queries.clone());
    let r = &mid["results"];
    assert_eq!(r[0]["block"], "minecraft:glass");
    assert_eq!(r[0]["neighbors"], orig["results"][0]["neighbors"]);
    assert_eq!(r[1]["detail"]["occupied_opening_cells"], 1);
    assert_eq!(r[2]["reachable"], false);
    assert_eq!(r[3]["previous_revision"], orig["revision"]);
    assert_eq!(
        r[3]["blocks"],
        json!({"added":1,"removed":0,"material_changed":0})
    );
    assert_eq!(r[4]["occupied_volume"], j.read(GEO)["block_count"]);
    let g = j.read(GEO);
    let door = g["building"]["levels"][0]["boundaries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["id"] == "中墙")
        .unwrap();
    assert_eq!(door["occupied_openings"], json!([[12, 1, 8]]));
    edit("minecraft:glass", "minecraft:air");
    let end = read(&j, queries.clone());
    assert_eq!(end["results"][0], orig["results"][0]);
    assert_eq!(end["results"][1]["detail"]["occupied_opening_cells"], 0);
    assert_eq!(end["results"][2]["reachable"], true);
    assert_eq!(end["results"][3]["previous_revision"], mid["revision"]);
    assert_eq!(
        end["results"][3]["blocks"],
        json!({"added":0,"removed":1,"material_changed":0})
    );
    j.write(
        "query.json",
        json!({"queries":queries, "revision":end["revision"]}),
    );
    review(&j, "approve");
    let dir = fs::read_dir(j.0.join("建筑库"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let asset = |name: &str| -> Value {
        serde_json::from_slice(&fs::read(dir.join(name)).unwrap()).unwrap()
    };
    let manifest = asset("manifest.json");
    assert_eq!(
        manifest["audit_pointers"]["block_revisions"],
        "/block_revisions"
    );
    assert_eq!(asset("measurements.json")["response"], end);
    assert_eq!(
        asset("output/SVoxel_frame.audit.json")["block_revisions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(j.exec(&["--verify"]));
}

#[test]
fn frame_measurement_cannot_bypass_workflow() {
    let j = Job::new();
    let args = ["--measure", "q.json"];
    j.write("q.json", json!({"queries":[{"op":"list"}]}));
    assert!(!j.exec(&args));
    assert!(!j.0.join(".svoxel").exists());
    j.start();
    j.preview(include_str!("../examples/house.json"));
    let v = read(&j, json!([{"op":"list","prefix":"edge:"}]));
    assert!(v["results"][0]["total"].as_u64().unwrap() > 0);
    assert!(j.submit());
    assert!(j.exec(&["--verify"]));
}

#[test]
fn unnamed_legacy_curve_uses_the_same_edge_name_in_measurement() {
    let j = Job::new();
    j.start();
    j.preview(r#"{"schema":"svoxel.frame.v1","points":{"A":[0,2,0],"B":[14,2,0]},"curves":[{"type":"line","points":["A","B"]}]}"#);
    assert_eq!(j.read(GEO)["edges"][0]["id"], "e1");
    assert!(j.read(FLOW)["draft"]["frame"]["text"].is_string());
    let v = read(
        &j,
        json!([{"op":"list","prefix":"edge:"},{"op":"describe","object":"edge:e1"}]),
    );
    assert_eq!(v["results"][0]["objects"], json!(["edge:e1"]));
    assert_eq!(v["results"][1]["length"], 14.0);
    assert!(j.submit());
    assert!(j.exec(&["--verify"]));
}
