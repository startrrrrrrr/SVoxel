mod common;
use common::Job;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

const STATE: &str = ".svoxel/SVoxel_flow.json";
const FACTS: &str = ".svoxel/SVoxel_flow.geometry.json";
const HOUSE: &str = include_str!("../examples/house.json");

fn read(path: impl AsRef<Path>) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn verify_archive(path: &Path, root: &Path) -> Value {
    let m = read(path.join("manifest.json"));
    assert_eq!(m["schema"], "svoxel.handoff.v1");
    assert_eq!(m["status"], "verified");
    let audit = read(path.join(m["files"]["audit"].as_str().unwrap()));
    assert_eq!(m["svoxel_version"], audit["version"]);
    assert_eq!(m["revision"], audit["review"]["revision"]);
    assert_eq!(m["building_id"], audit["design"]["session"]);
    assert_eq!(m["coordinates"]["schematic_offset"], audit["min"]);
    assert_eq!(m["coordinates"]["size"], audit["size"]);
    assert_eq!(m["non_air_blocks"], audit["block_count"]);
    for p in m["audit_pointers"].as_object().unwrap().values() {
        assert!(audit.pointer(p.as_str().unwrap()).is_some(), "{p}");
    }
    for (key, p) in m["files"].as_object().unwrap() {
        let rel = p.as_str().unwrap();
        assert!(!Path::new(rel).is_absolute() && !rel.contains(".."));
        let bytes = fs::read(path.join(rel)).unwrap();
        assert_eq!(m["sha256"][key], format!("{:x}", Sha256::digest(&bytes)));
        if rel.starts_with("output/") {
            assert_eq!(bytes, fs::read(root.join(rel)).unwrap());
        }
    }
    assert!(!path.join(".svoxel").exists() && !path.join("mods").exists());
    m
}

#[test]
fn shared_installation_keeps_projects_separate_and_only_publishes_after_final_approval() {
    let j = Job::new();
    assert!(j.exec(&["--project", "画廊", "--start"]));
    let other = j.0.join("workspace/画廊");
    let before = read(other.join(STATE));
    let run = |args: &[&str]| j.exec(&[&["--project", "海湾_House"][..], args].concat());
    assert!(run(&["--start"]));
    assert!(j.0.join("mods").is_dir());
    let root = j.0.join("workspace/海湾_House");
    assert!(!root.join("mods").exists());
    fs::write(root.join("规划图.svg"),r#"<svg xmlns="http://www.w3.org/2000/svg"><rect x="2" y="1" width="18" height="8"/></svg>"#).unwrap();
    assert!(run(&["--drawing"]));
    let flow = read(root.join(STATE));
    let mut d: Value = serde_json::from_str(include_str!("../examples/space_house.json")).unwrap();
    d["drawing_id"] = flow["drawing"]["id"].clone();
    d["session"] = flow["session"].clone();
    let archive = j.0.join(format!(
        "建筑库/海湾_House__{}",
        d["session"].as_str().unwrap()
    ));
    fs::write(root.join("design.json"), d.to_string()).unwrap();
    assert!(run(&["--plan", "./design.json"]));
    assert!(run(&["--preview"]));
    let approve = || {
        let r = json!({"decision":"approve","revision":read(root.join(FACTS))["revision"],"reason":"核对批准稿和层间关系"});
        fs::write(root.join("review.json"), r.to_string()).unwrap();
        run(&["--review", "review.json"])
    };
    assert!(approve());
    assert!(!archive.exists() && !root.join("output").exists());
    let query = json!({"queries":[{"op":"list"}],"revision":read(root.join(FACTS))["revision"]});
    fs::write(root.join("query.json"), query.to_string()).unwrap();
    let wire = root.join(".svoxel/SVoxel_wire.png");
    let bytes = fs::read(&wire).unwrap();
    fs::write(&wire, b"damaged").unwrap();
    assert!(!approve());
    assert!(!archive.exists());
    fs::write(wire, &bytes).unwrap();
    assert!(approve());
    let m = verify_archive(&archive, &root);
    assert_eq!(m["stage"], "structure");
    assert_eq!(m["name"], "海湾_House");
    assert_eq!(m["files"].as_object().unwrap().len(), 9);
    let a = archive.join("workbench/building.schem");
    let b = archive.join("workbench/building.regions.json");
    let pair = svoxel::pair::read(&a, &b).unwrap();
    assert_eq!(pair.info.levels.len(), 2);
    assert!(pair.enhanced);
    assert_eq!(pair.info.status, svoxel::pair::Status::Ready);
    assert!(
        svoxel::pair::read(&archive.join("output/SVoxel_frame.schem"), &b)
            .unwrap_err()
            .contains("pair_id")
    );
    assert_eq!(
        pair.info.pair_id,
        format!(
            "{}@{}",
            d["session"].as_str().unwrap(),
            m["revision"].as_str().unwrap()
        )
    );
    let mut changed = read(&b);
    changed["levels"][0]["regions"][0]["function"] = json!("其他用途");
    assert!(
        svoxel::pair::open(&fs::read(&a).unwrap(), changed.to_string().as_bytes())
            .unwrap_err()
            .contains("regions_sha256")
    );
    assert_eq!(
        fs::read(archive.join("drawings/线框图.png")).unwrap(),
        bytes
    );
    let results = read(archive.join("measurements.json"));
    assert_eq!(results["request"], query);
    assert_eq!(results["response"]["revision"], m["revision"]);
    // 任务目录中的 query.json 不再决定已批准的测量内容。
    fs::write(root.join("query.json"), "changed").unwrap();
    assert!(run(&["--verify"]));
    #[cfg(windows)]
    assert!(j.exec(&["--project", "海湾_house", "--verify"]));
    let file = archive.join("manifest.json");
    for (pointer, value) in [
        ("/coordinates/up", json!("+z")),
        ("/coordinates/order", json!(["x", "z", "y"])),
        ("/minecraft/data_version", json!(0)),
        ("/svoxel_version", json!("0.0.0")),
        ("/audit_pointers/levels", json!("/wrong")),
        ("/required_mod_namespaces", json!(["ghost"])),
    ] {
        let mut bad = m.clone();
        *bad.pointer_mut(pointer).unwrap() = value;
        fs::write(&file, bad.to_string()).unwrap();
        assert!(!run(&["--verify"]), "{pointer}");
    }
    let measure_file = archive.join("measurements.json");
    let original = fs::read(&measure_file).unwrap();
    for pointer in [
        "/response/revision",
        "/response/stage",
        "/response/results",
        "/request/queries",
    ] {
        let mut wrong = results.clone();
        *wrong.pointer_mut(pointer).unwrap() = json!("wrong");
        let data = wrong.to_string();
        let mut forged = m.clone();
        forged["sha256"]["measurements"] = json!(format!("{:x}", Sha256::digest(data.as_bytes())));
        fs::write(&measure_file, data).unwrap();
        fs::write(&file, forged.to_string()).unwrap();
        assert!(!run(&["--verify"]), "{pointer}");
    }
    fs::write(&measure_file, original).unwrap();
    fs::write(&file, m.to_string()).unwrap();
    assert!(run(&["--verify"]));
    assert_eq!(fs::read_dir(j.0.join("建筑库")).unwrap().count(), 1);
    assert_eq!(read(other.join(STATE)), before);
    assert!(!j.0.join(STATE).exists() && !j.0.join("output").exists());
}

#[test]
fn an_archive_collision_preserves_existing_files_and_rolls_back_approval() {
    let j = Job::new();
    j.start();
    j.preview(HOUSE);
    let before = j.read(STATE);
    let archive = j.0.join(format!(
        "建筑库/建筑__{}",
        before["session"].as_str().unwrap()
    ));
    fs::create_dir_all(&archive).unwrap();
    let sentinel = archive.join("manifest.json");
    fs::write(&sentinel, b"previous").unwrap();
    assert!(!j.submit());
    assert_eq!(j.read(STATE), before);
    assert_eq!(fs::read(&sentinel).unwrap(), b"previous");
    assert_eq!(fs::read_dir(j.0.join("output")).unwrap().count(), 0);
    fs::rename(&archive, j.0.join("original")).unwrap();
    j.write(
        "query.json",
        json!({"revision":"old","queries":[{"op":"list"}]}),
    );
    assert!(j.submit());
    let m = verify_archive(&archive, &j.0);
    assert_eq!(m["stage"], "frame");
    assert_eq!(m["files"].as_object().unwrap().len(), 4);
    assert!(!archive.join("workbench").exists());
    assert!(m["measurements"].is_null());
    assert!(!archive.join("measurements.json").exists());
    assert!(j.exec(&["--verify"]));
}

#[test]
fn project_and_input_names_cannot_redirect_storage() {
    let j = Job::new();
    for name in [
        "", ".", "..", "../x", "x/y", "x\\y", "D:x", "COM1", "NuL", "lpt²", "-option",
    ] {
        assert!(!j.exec(&["--project", name, "--start"]));
    }
    assert!(!j.exec(&["--project", "新建", "--verify"]));
    assert!(!j.0.join("workspace").exists());
    assert!(j.exec(&["--project", "新建", "--start"]));
    assert!(!j.exec(&["--project", "新建", "--plan", "../plan.json"]));
    assert!(!j.exec(&["--project", "新建", "--review", "x:alternate"]));
    assert!(!j.0.join("建筑库").exists());
}

#[test]
fn revised_voxels_keep_their_states_and_flag_existing_zones_for_review() {
    let j = Job::new();
    let mut d: Value = serde_json::from_str(include_str!("../examples/space_house.json")).unwrap();
    d["drawing_id"] = j.drawing();
    d["session"] = j.read(STATE)["session"].clone();
    j.write("design.json", d.clone());
    assert!(j.exec(&["--plan", "design.json"]));
    assert!(j.exec(&["--preview"]));
    for step in ["approve", "revise", "approve"] {
        let mut r = json!({"decision":step,"revision":j.read(FACTS)["revision"],"reason":"测试单格状态与分区标记"});
        if step == "revise" {
            r["block_edits"] = json!([{"at":[0,1,0],"from":"minecraft:brown_concrete","to":"minecraft:oak_log[axis=z]"}]);
        }
        j.write("review.json", r);
        assert!(j.submit());
    }
    let dir = j.0.join(format!(
        "建筑库/建筑__{}/workbench",
        d["session"].as_str().unwrap()
    ));
    let p = svoxel::pair::read(
        &dir.join("building.schem"),
        &dir.join("building.regions.json"),
    )
    .unwrap();
    assert_eq!(p.at([0, 1, 0]), Some("minecraft:oak_log[axis=z]"));
    assert_eq!(p.info.status, svoxel::pair::Status::NeedsReview);
    assert_eq!(p.info.levels.len(), 2);
    assert!(j.exec(&["--verify"]));
}

#[test]
fn verify_restores_interrupted_handoff_but_never_replaces_an_archive() {
    let j = Job::new();
    j.start();
    j.preview(HOUSE);
    let prior = fs::read(j.0.join(STATE)).unwrap();
    assert!(j.submit());
    let state = j.read(STATE);
    let archive = j.0.join(format!(
        "建筑库/建筑__{}",
        state["session"].as_str().unwrap()
    ));
    let plan = read(archive.join("manifest.json"));
    let backup = j.0.join("backup");
    fs::rename(&archive, &backup).unwrap();
    // 用户主动移动的完整归档不会被核验命令偷偷复制回来。
    assert!(!j.exec(&["--verify"]));
    assert!(!archive.exists());
    let pending = j.0.join(".svoxel/.SVoxel_flow.pending");
    fs::create_dir(&pending).unwrap();
    fs::write(pending.join("old.3"), prior).unwrap();
    let staged = j.0.join(".svoxel/.handoff.pending");
    fs::create_dir(&staged).unwrap();
    fs::write(staged.join("preserve"), b"prior").unwrap();
    assert!(j.exec(&["--verify"]));
    assert_eq!(read(archive.join("manifest.json")), plan);
    assert_eq!(j.read(STATE), state);
    assert!(j.exec(&["--verify"]));
    assert_eq!(fs::read(staged.join("preserve")).unwrap(), b"prior");
    assert_eq!(fs::read_dir(j.0.join("建筑库")).unwrap().count(), 1);
    let a = archive.join("output/SVoxel_frame.schem");
    fs::write(&a, b"damaged").unwrap();
    assert!(!j.exec(&["--verify"]));
    assert_eq!(fs::read(&a).unwrap(), b"damaged");
}

#[test]
fn interrupted_state_install_only_resumes_the_exact_approved_files() {
    let j = Job::new();
    j.start();
    j.preview(HOUSE);
    let prior = fs::read(j.0.join(STATE)).unwrap();
    assert!(j.submit());
    let s = j.read(STATE);
    let pending = j.0.join(".svoxel/.SVoxel_flow.pending");
    fs::create_dir(&pending).unwrap();
    fs::rename(j.0.join(STATE), pending.join("new.3")).unwrap();
    let audit = j.0.join("output/SVoxel_frame.audit.json");
    fs::rename(&audit, pending.join("new.2")).unwrap();
    fs::write(pending.join("old.3"), b"{}").unwrap();
    assert!(!j.exec(&["--verify"]));
    assert!(!audit.exists());
    fs::write(pending.join("old.3"), prior).unwrap();
    assert!(j.exec(&["--verify"]));
    assert!(audit.exists());
    assert_eq!(j.read(STATE), s);
    assert!(j.exec(&["--verify"]));
}
