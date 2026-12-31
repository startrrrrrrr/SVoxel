mod common;
use common::Job;
use std::{fs, path::PathBuf, process::Command};

const HOUSE: &str = include_str!("../examples/house.json");
const STATE: &str = ".svoxel/SVoxel_flow.json";
const FILES: [&str; 3] = [
    "SVoxel_frame.schem",
    "SVoxel_frame.png",
    "SVoxel_frame.audit.json",
];

fn delivered() -> Job {
    let job = Job::new();
    job.start();
    job.preview(HOUSE);
    assert!(job.submit());
    job
}

fn targets(j: &Job) -> [PathBuf; 3] {
    FILES.map(|name| j.0.join("output").join(name))
}

#[test]
fn existing_files_and_directories_survive_and_a_pending_approval_can_retry() {
    let j = Job::new();
    j.start();
    j.preview(HOUSE);
    let before = j.read(STATE);
    let out = j.0.join("output");
    fs::create_dir(&out).unwrap();
    let [s, p, a] = targets(&j);
    fs::write(&s, b"original model").unwrap();
    fs::write(&p, b"original picture").unwrap();
    fs::create_dir(&a).unwrap();
    assert!(!j.submit());
    assert_eq!(j.read(STATE), before);
    assert_eq!(fs::read(&s).unwrap(), b"original model");
    assert_eq!(fs::read(&p).unwrap(), b"original picture");
    assert!(a.is_dir());
    fs::remove_file(s).unwrap();
    fs::remove_file(p).unwrap();
    fs::remove_dir(a).unwrap();
    assert!(j.submit());
    assert!(j.exec(&["--verify"]));
}

#[test]
fn only_fixed_output_beside_executable_regardless_of_cwd_and_input_name() {
    let j = Job::new();
    for args in [
        &["--start", "--out", "other"][..],
        &["--out=other", "--start"],
        &["--start", "--out", "output"],
        &["--start", "--help"],
        &["--verify"],
    ] {
        assert!(!j.exec(args));
    }
    assert!(!j.0.join("other").exists() && !j.0.join(".svoxel").exists());
    let elsewhere = j.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    j.start();
    j.preview(HOUSE);
    assert!(!j.exec(&["--review", "review.json", "--out", "other"]));
    let result = Command::new(j.0.join("SVoxel.exe"))
        .current_dir(&elsewhere)
        .arg("--review")
        .arg(j.0.join("review.json"))
        .output()
        .unwrap();
    assert!(result.status.success(), "{:?}", result.stderr);
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    assert_eq!(fs::read_dir(j.0.join("output")).unwrap().count(), 3);
    assert!(targets(&j).iter().all(|p| p.is_file()));
    assert!(j.exec(&["--verify"]));
}

#[test]
fn approval_closes_every_write_action_even_after_removing_the_output() {
    let j = delivered();
    let sealed = j.read(STATE);
    assert_eq!(sealed["approved"], j.read("review.json"));
    let files = targets(&j);
    let bytes = files.each_ref().map(|p| fs::read(p).unwrap());
    for args in [
        &["--start"][..],
        &["--plan", "plan.json"],
        &["--preview", "house.json"],
        &["house.json"],
        &["--review", "review.json"],
        &["--review", "review.json", "--start"],
    ] {
        assert!(!j.exec(args));
    }
    assert_eq!(files.each_ref().map(|p| fs::read(p).unwrap()), bytes);
    fs::rename(j.0.join("output"), j.0.join("archived")).unwrap();
    assert!(!j.exec(&["--start"]));
    assert!(!j.exec(&["--verify"]));
    assert!(!j.exec(&["house.json"]));
    assert!(!j.0.join("output").exists());
    assert_eq!(j.read(STATE), sealed);
}

#[test]
fn verification_replays_the_snapshot_and_never_repairs_or_edits_any_file() {
    let j = delivered();
    let state = fs::read(j.0.join(STATE)).unwrap();
    for name in ["plan.json", "house.json", "review.json"] {
        fs::remove_file(j.0.join(name)).unwrap();
    }
    assert!(j.exec(&["--verify"]));
    for file in targets(&j) {
        let mut bytes = fs::read(&file).unwrap();
        bytes[0] ^= 1;
        fs::write(&file, &bytes).unwrap();
        assert!(!j.exec(&["--verify"]));
        assert_eq!(fs::read(&file).unwrap(), bytes);
        fs::remove_file(&file).unwrap();
        assert!(!j.exec(&["--verify"]));
        assert!(!file.exists());
        bytes[0] ^= 1;
        fs::write(file, &bytes).unwrap();
    }
    for name in ["extra.schem", "preview.html", ".hidden"] {
        let p = j.0.join("output").join(name);
        fs::write(&p, b"extra").unwrap();
        assert!(!j.exec(&["--verify"]));
        assert_eq!(fs::read(&p).unwrap(), b"extra");
        fs::remove_file(p).unwrap();
    }
    let dir = j.0.join("output").join("second_stage");
    fs::create_dir(&dir).unwrap();
    assert!(!j.exec(&["--verify"]));
    fs::remove_dir(dir).unwrap();
    assert!(j.exec(&["--verify"]));
    assert_eq!(fs::read(j.0.join(STATE)).unwrap(), state);
}

#[test]
fn pending_transaction_is_never_reused_or_removed() {
    let j = Job::new();
    j.start();
    j.preview(HOUSE);
    let pending = j.0.join(".svoxel/.SVoxel_flow.pending");
    fs::create_dir(&pending).unwrap();
    let file = pending.join("old.0");
    fs::write(&file, b"preserve").unwrap();
    assert!(!j.submit());
    assert_eq!(fs::read(&file).unwrap(), b"preserve");
    assert!(targets(&j).iter().all(|p| !p.exists()));
    fs::remove_file(file).unwrap();
    fs::remove_dir(pending).unwrap();
    assert!(j.submit());
}

#[cfg(windows)]
#[test]
fn windows_read_locks_preserve_entire_preview_and_allow_retry() {
    use std::os::windows::fs::OpenOptionsExt;
    let j = Job::new();
    j.start();
    j.preview(HOUSE);
    let files = [
        STATE,
        ".svoxel/SVoxel_flow.png",
        ".svoxel/SVoxel_flow.geometry.json",
    ]
    .map(|p| j.0.join(p));
    let saved = files.each_ref().map(|p| fs::read(p).unwrap());
    for lock in &files {
        let handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(lock)
            .unwrap();
        assert!(!j.exec(&["--preview", "house.json"]));
        drop(handle);
        assert_eq!(files.each_ref().map(|p| fs::read(p).unwrap()), saved);
    }
    assert!(j.submit());
}

#[test]
fn unfinished_preview_backups_are_not_removed_by_a_restart() {
    let job = Job::new();
    let pending = job.0.join(".svoxel/.SVoxel_flow.pending");
    fs::create_dir_all(&pending).unwrap();
    let backup = pending.join("old.0");
    fs::write(&backup, b"saved").unwrap();
    assert!(!job.exec(&["--start"]));
    assert_eq!(fs::read(&backup).unwrap(), b"saved");
    assert!(!job.0.join(STATE).exists());
}

// 模拟文件移动前后各个落盘位置，避免依赖进程终止时序。另有真实进程中断复测。
#[test]
fn preview_recovery_checks_all_files_before_restoring_or_completing() {
    use serde_json::json;
    for moved in [0, 1, 2, 3, 4, 5, 6] {
        let j = Job::new();
        j.start();
        j.preview(HOUSE);
        let work = j.0.join(".svoxel");
        let pending = work.join(".SVoxel_flow.pending");
        fs::create_dir(&pending).unwrap();
        let state = j.read(STATE);
        let names = [
            "SVoxel_flow.json",
            "SVoxel_flow.png",
            "SVoxel_flow.geometry.json",
        ];
        let before = names.map(|n| fs::read(work.join(n)).unwrap());
        let mut after = before.clone();
        for data in &mut after {
            data.push(b' ');
        }
        let files:Vec<_>=(0..3).map(|i|json!({"name":names[i],"prior":svoxel::sha256(&before[i]),"next":svoxel::sha256(&after[i])})).collect();
        let log = json!({"root":work.canonicalize().unwrap(),"session":state["session"],"revision":state["draft"]["revision"],"files":files});
        fs::write(pending.join("transaction.json"), log.to_string()).unwrap();
        for i in 0..3 {
            let staged = pending.join(format!("new.{i}"));
            fs::write(&staged, &after[i]).unwrap();
            let current = work.join(names[i]);
            if i < moved {
                fs::rename(&current, pending.join(format!("old.{i}"))).unwrap();
            }
            if moved > i + 3 {
                fs::rename(&staged, current).unwrap();
            }
        }
        if moved == 1 {
            let last = pending.join("new.2");
            fs::write(&last, b"changed").unwrap();
            assert!(!j.exec(&["--start"]));
            assert!(!work.join(names[0]).exists());
            fs::write(last, &after[2]).unwrap();
        }
        assert!(j.exec(&["--start"]));
        assert!(!pending.exists());
        assert_eq!(
            names.map(|n| fs::read(work.join(n)).unwrap()),
            if moved > 3 { after } else { before }
        );
    }
}
