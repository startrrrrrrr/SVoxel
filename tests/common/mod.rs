use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

pub struct Job(pub PathBuf);
impl Job {
    pub fn drawing(&self) -> Value {
        assert!(self.exec(&["--start"]));
        let path = self.0.join("规划图.svg");
        if !path.exists() {
            fs::write(path,r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="90"><path d="M5 42 L40 8 L75 42 V80 H5Z"/></svg>"#).unwrap();
        }
        assert!(self.exec(&["--drawing"]));
        self.read(".svoxel/SVoxel_flow.json")["drawing"]["id"].clone()
    }
    pub fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "svoxel-{}-{id}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        // 测试运行实际二进制，每个任务独占 EXE 目录以验证固定输出路径。
        fs::copy(env!("CARGO_BIN_EXE_svoxel"), dir.join("SVoxel.exe")).unwrap();
        Self(dir)
    }
    pub fn write(&self, name: &str, v: Value) {
        fs::write(self.0.join(name), v.to_string()).unwrap()
    }
    pub fn read(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.0.join(name)).unwrap()).unwrap()
    }
    pub fn exec(&self, args: &[&str]) -> bool {
        let out = Command::new(self.0.join("SVoxel.exe"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        if !out.status.success() {
            eprintln!("{}", String::from_utf8_lossy(&out.stderr))
        }
        out.status.success()
    }
    pub fn start(&self) {
        let drawing_id = self.drawing();
        let session = self.read(".svoxel/SVoxel_flow.json")["session"].clone();
        self.write("plan.json",json!({"schema":"svoxel.frame.v1","drawing_id":drawing_id,"session":session,"request":"线框测试","concept":"保留原设计","plan":"检查输入与输出是否一致"}));
        assert!(self.exec(&["--plan", "plan.json"]));
    }
    pub fn preview(&self, frame: &str) {
        fs::write(self.0.join("house.json"), frame).unwrap();
        assert!(self.exec(&["--preview", "house.json"]));
        let revision = self.read(".svoxel/SVoxel_flow.geometry.json")["revision"].clone();
        self.write(
            "review.json",
            json!({"revision":revision,"decision":"approve","reason":"测试复核意见"}),
        );
    }
    pub fn submit(&self) -> bool {
        self.exec(&["--review", "review.json"])
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        if self.0.parent() == Some(std::env::temp_dir().as_path())
            && self
                .0
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("svoxel-")
        {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
