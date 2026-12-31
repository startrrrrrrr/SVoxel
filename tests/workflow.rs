mod common;
use common::Job;
use serde_json::json;
use std::fs;

const HOUSE: &str = include_str!("../examples/house.json");
const PREVIEW: &str = ".svoxel/SVoxel_flow.png";
const RECORD: &str = ".svoxel/SVoxel_flow.geometry.json";
const SCHEM: &str = "output/SVoxel_frame.schem";

#[test]
fn start_guides_planning_before_geometry_and_resumes_the_current_draft() {
    let j = Job::new();
    let start = || {
        let out = std::process::Command::new(j.0.join("SVoxel.exe"))
            .current_dir(&j.0)
            .arg("--start")
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };
    let msg = start();
    let guide = include_str!("../使用说明.md");
    assert!(msg.starts_with(guide));
    let mut text = guide;
    for step in [
        "1. 需求解读",
        "2. 场地分析",
        "3. 概念构思与方案比选",
        "4. 功能组织",
        "5. 体量推演",
        "6. 结构设计",
        "7. 立面构思",
        "规划图.svg",
        "8. 方块库检索与材料设计",
        "--blocks",
        "mod_namespaces",
        "--block ",
        "9. 几何转译",
        "10. 预览复核",
        "material_counts",
        "block_edits",
        "review.reason",
    ] {
        text = text.split_once(step).expect("开工说明缺少有序步骤").1;
    }
    let next = msg.lines().last().unwrap();
    assert!(next.contains("先比选方案") && next.contains("规划图.svg"));
    assert!(next.contains("明确要求白模") && next.contains("原版与模组"));
    // 规划图由 AI 绘制，不允许初始化时抢先创建，也不属于三件交付物。
    let drawing = j.0.join("规划图.svg");
    assert!(!drawing.exists());
    fs::write(&drawing, "<svg/>").unwrap();
    assert!(!j.exec(&["--drawing"]));
    let diagram = r#"<svg xmlns="http://www.w3.org/2000/svg"><rect width="16" height="8"/></svg>"#;
    fs::write(&drawing, diagram).unwrap();
    // 首次交图、重复交图、从已有图纸恢复进度都应提醒先查库后建模。
    for arg in ["--drawing", "--drawing", "--start"] {
        let out = std::process::Command::new(j.0.join("SVoxel.exe"))
            .arg(arg)
            .output()
            .unwrap();
        assert!(out.status.success());
        let response = String::from_utf8(out.stdout).unwrap();
        let hint = response.lines().find(|s| s.contains("第 8 步，")).unwrap();
        assert!(hint.contains("明确要求白模") && hint.contains("mod_namespaces"));
        assert!(hint.find("--blocks").unwrap() < hint.find("--plan").unwrap());
    }
    j.start();
    assert!(start().lines().last().unwrap().contains("--preview"));
    j.preview(HOUSE);
    let resumed = start();
    let next = resumed.lines().last().unwrap();
    assert!(next.contains("--review") && !next.contains("新任务"));
    assert!(next.contains("用料") && next.contains("reason"));
    assert!(j.submit());
    assert!(j.exec(&["--verify"]));
    assert_eq!(fs::read_to_string(drawing).unwrap(), diagram);
    assert_eq!(fs::read_dir(j.0.join("output")).unwrap().count(), 3);
}

#[test]
fn no_legacy_command_can_export_without_review() {
    let j = Job::new();
    fs::write(j.0.join("house.json"), HOUSE).unwrap();
    assert!(j.exec(&[]));
    assert!(j.exec(&["--help"]));
    for args in [
        &["house.json"][..],
        &["--check", "house.json"],
        &["--preview", "house.json"],
        &["--review", "review.json"],
        &["--plan", "house.json"],
        &["--start", "house.json"],
    ] {
        assert!(!j.exec(args));
    }
    assert!(j.exec(&["--start"]));
    assert!(!j.exec(&["house.json"]));
    j.write(
        "plan.json",
        json!({"session":"other","request":"a","concept":"b","plan":"c"}),
    );
    assert!(!j.exec(&["--plan", "plan.json"]));
    j.start();
    assert!(!j.submit());
    assert!(j.exec(&["house.json"]));
    j.write("review.json", json!({"approved":true}));
    assert!(!j.submit());
    assert!(j.0.join(PREVIEW).exists());
    assert!(!j.0.join(SCHEM).exists());
}

#[test]
fn review_is_bound_to_session_plan_source_image_and_geometry() {
    let j = Job::new();
    j.start();
    j.preview(HOUSE);
    let stale = j.read("review.json");
    j.preview(HOUSE);
    let current = j.read("review.json");
    assert_ne!(stale, current);
    j.write("review.json", stale);
    assert!(!j.submit());
    let mut empty = current.clone();
    empty["reason"] = json!("  ");
    j.write("review.json", empty);
    assert!(!j.submit());
    j.write("review.json", current);
    for path in ["plan.json", "house.json", PREVIEW, RECORD] {
        let p = j.0.join(path);
        let saved = fs::read(&p).unwrap();
        fs::write(&p, b"changed").unwrap();
        assert!(!j.submit(), "{path}");
        fs::write(&p, saved).unwrap();
    }
    assert!(!j.0.join(SCHEM).exists());
    assert!(j.exec(&["--plan", "plan.json"]));
    assert!(!j.submit());
    j.preview(HOUSE);
    let pending = j.read(".svoxel/SVoxel_flow.json");
    assert!(j.exec(&["--start"]));
    assert_eq!(pending, j.read(".svoxel/SVoxel_flow.json"));
    assert!(j.exec(&["--plan", "plan.json"]));
    assert!(!j.submit());
    assert!(!j.0.join(SCHEM).exists());
}

#[test]
fn block_edits_are_revision_bound_and_atomic_and_keep_frames_on_their_lines() {
    let j = Job::new();
    j.start();
    j.preview(r#"{"schema":"svoxel.frame.v1","points":{"a":[0,0,0],"b":[1,0,0]},"curves":[{"type":"line","points":["a","b"]}],"paths":[{"role":"roof","edges":["e1"]}]}"#);
    let old = j.read("review.json");
    let valid = json!({"at":[0,0,0],"from":"minecraft:red_concrete","to":"minecraft:air"});
    let original =
        || [RECORD, PREVIEW, ".svoxel/SVoxel_flow.json"].map(|n| fs::read(j.0.join(n)).unwrap());
    let before = original();
    let attempt = |decision: &str, edits: serde_json::Value| {
        j.write("review.json",json!({"decision":decision,"reason":"核对线框格","revision":j.read(RECORD)["revision"],"block_edits":edits}));
        j.submit()
    };
    assert!(!attempt("approve", json!([valid])));
    for edits in [
        json!([]),
        json!(null),
        json!([valid, valid]),
        json!([valid,{"at":[1,0,0],"from":"minecraft:air","to":"minecraft:stone"}]),
        json!([valid,{"at":[1,0,0],"from":"minecraft:red_concrete","to":"minecraft:oak_log[axis=q]"}]),
        json!([valid,{"at":[1,0,0],"from":"minecraft:red_concrete","to":"minecraft:air"}]),
        json!([{"at":[1,0,1],"from":"minecraft:air","to":"minecraft:glass"}]),
        json!([{"at":[0,0,0],"from":"minecraft:red_concrete","to":"minecraft:red_concrete"}]),
        json!([{"at":[0,0,0],"from":"minecraft:red_concrete","to":"minecraft:stone","extra":0}]),
        json!([{"at":[0.5,0,0],"from":"minecraft:red_concrete","to":"minecraft:air"}]),
        json!([{"at":[i32::MIN,0,0],"from":"minecraft:air","to":"minecraft:stone"}]),
        json!(vec![valid.clone(); 33]),
    ] {
        assert!(!attempt("revise", edits));
        assert_eq!(original(), before);
    }
    assert!(attempt("revise", json!([valid])));
    assert_eq!(j.read(RECORD)["min"], json!([1, 0, 0]));
    j.write("review.json", old);
    assert!(!j.submit());
    assert!(attempt(
        "revise",
        json!([{"at":[0,0,0],"from":"minecraft:air","to":"minecraft:stone"}])
    ));
    assert_eq!(j.read(RECORD)["block_count"], 2);
    assert!(!j.0.join(SCHEM).exists());
    j.write(
        "review.json",
        json!({"decision":"approve","reason":"已重审","revision":j.read(RECORD)["revision"]}),
    );
    assert!(j.submit() && j.exec(&["--verify"]));
    assert!(!attempt("revise", json!([valid])));
}

#[test]
fn ai_can_revise_or_keep_the_same_unusual_geometry() {
    let j = Job::new();
    j.start();
    let frame = json!({"schema":"svoxel.frame.v1","points":{"A":[0,0,0],"B":[1,2,3],"C":[20,0,0],"D":[21,0,0]},
        "curves":[{"type":"line","points":["A","B"]},{"type":"line","points":["C","D"]}],
        "paths":[{"role":"column","edges":["e1"]},{"role":"自定义","edges":["e2"]}],
        "approved":true})
    .to_string();
    j.preview(&frame);
    let mut r = j.read("review.json");
    r["decision"] = json!("revise");
    j.write("review.json", r.clone());
    assert!(j.submit());
    r["decision"] = json!("approve");
    j.write("review.json", r);
    assert!(!j.submit());
    assert!(!j.0.join(SCHEM).exists());
    j.preview(&frame);
    let mut r = j.read("review.json");
    r["reason"] = json!("两段刻意分开，保留斜柱。");
    j.write("review.json", r.clone());
    assert!(j.submit());
    assert!(!j.submit());
    let mut record = j.read("output/SVoxel_frame.audit.json");
    assert_eq!(record["review"], r);
    record.as_object_mut().unwrap().remove("review");
    assert_eq!(record, j.read(RECORD));
    assert_eq!(
        fs::read(j.0.join(PREVIEW)).unwrap(),
        fs::read(j.0.join("output/SVoxel_frame.png")).unwrap()
    );
    assert!(j.0.join(SCHEM).is_file());
}

#[cfg(windows)]
#[test]
fn a_locked_state_file_does_not_publish_uncommitted_results() {
    use std::os::windows::fs::OpenOptionsExt;
    let j = Job::new();
    j.start();
    j.preview(HOUSE);
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(j.0.join(".svoxel/SVoxel_flow.json"))
        .unwrap();
    assert!(!j.submit());
    for suffix in ["schem", "png", "audit.json"] {
        assert!(!j.0.join(format!("output/SVoxel_frame.{suffix}")).exists());
    }
    drop(handle);
    assert!(j.submit());
    assert!(!j.submit());
}
