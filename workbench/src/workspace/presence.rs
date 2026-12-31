//! 活动信息与建筑分开。访问、心跳和断线不改 rev、seq、权限、历史或候选。
//! 心跳只反映一个本机客户端，不能用来识别模型或颁发权限。
use super::*;
use std::time::{Duration, Instant};

const ACCESS: &str = ".svx-access.json";
const LIVE: &str = ".svx-session.json";
const OWNER: &str = ".svx-session.lock";
const READING: &str = ".svx-reading.lock";
const MEASURING: &str = ".svx-measuring.lock";

pub(super) const INTERVAL: Duration = Duration::from_secs(2);
pub(super) const TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Serialize, Deserialize)]
struct Stamp {
    workspace_id: String,
    at_ms: u64,
    op: String,
}

fn millis() -> u64 {
    now() / 1_000_000
}

fn stamp(dir: &Path, name: &str, workspace_id: &str, op: &str) -> Result<()> {
    let path = dir.join(name);
    let record = Stamp {
        workspace_id: workspace_id.into(),
        at_ms: millis(),
        op: op.into(),
    };
    // 复用原子替换；状态文件大小固定有界，不向事件历史追加访问记录。
    store(&path, &record)
}

fn get(dir: &Path, name: &str, id: &str) -> Option<Stamp> {
    let r: Stamp = serde_json::from_slice(&bytes(&dir.join(name), 2048).ok()?).ok()?;
    (r.workspace_id == id).then_some(r)
}

fn lock_file(dir: &Path, name: &str) -> std::io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(name))
}

// 多个读取者持共享锁，窗口只探测，从不等待。命令中止时由系统释放。
pub(super) fn busy(dir: &Path, op: &str) -> Option<File> {
    let f = lock_file(
        dir,
        match op {
            "read" => READING,
            "measure" => MEASURING,
            _ => return None,
        },
    )
    .ok()?;
    f.try_lock_shared().ok()?;
    Some(f)
}

fn held(dir: &Path, name: &str) -> bool {
    File::open(dir.join(name))
        .is_ok_and(|f| matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

pub(super) fn accessed(dir: &Path, id: &str, op: &str) -> Result<()> {
    stamp(dir, ACCESS, id, op)
}

pub(super) struct Live<'a> {
    dir: &'a Path,
    id: &'a str,
    _owner: File,
    pub analyzing: bool,
}

impl<'a> Live<'a> {
    pub fn reserve(dir: &'a Path, id: &'a str) -> Result<Self> {
        let file = lock_file(dir, OWNER)?;
        file.try_lock()
            .map_err(|_| err("SESSION_BUSY", "已有持续客户端或无法取得会话锁"))?;
        // 预留时不能沿用上次异常退出留下的在线记录。
        if get(dir, LIVE, id).is_some() {
            stamp(dir, LIVE, id, "offline")?;
        }
        Ok(Self {
            dir,
            id,
            _owner: file,
            analyzing: false,
        })
    }
    pub fn beat(&self) -> Result<()> {
        if Workspace::peek(self.dir)?.workspace_id != self.id {
            return Err(err("WORKSPACE", "工作区已更换，结束连接"));
        }
        stamp(
            self.dir,
            LIVE,
            self.id,
            if self.analyzing { "analyzing" } else { "idle" },
        )
    }
}

// 断开时进程锁立即失效。保留最后一次确认时间，不由后台进程猜测客户端活跃度。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct View {
    pub connection: &'static str,
    pub activity: &'static str,
    pub last: String,
}

fn age(ms: u64) -> String {
    match ms / 1000 {
        0..=9 => "刚刚".into(),
        s @ 10..=59 => format!("{} 秒前", s / 10 * 10),
        s @ 60..=3599 => format!("{} 分钟前", s / 60),
        s @ 3600..=86399 => format!("{} 小时前", s / 3600),
        s => format!("{} 天前", s / 86400),
    }
}

fn operation(op: &str) -> &'static str {
    match op {
        "connect" => "接入验证",
        "session" => "建立会话",
        "read" => "读取",
        "measure" => "测量",
        "preview" => "提交候选",
        "preview_geometry" => "提交局部几何",
        "read_geometry" => "读取局部几何",
        "open_blank" => "新建空白工作区",
        "commit" => "保留修改",
        "discard" => "放弃候选",
        "undo" => "撤销",
        "redo" => "重做",
        "lock" => "保护选区",
        "export_pair" => "另存",
        "open_pair" => "载入建筑",
        _ => "访问",
    }
}

impl View {
    fn sample(ws: &Workspace) -> Self {
        let dir = &ws.dir;
        let id = &ws.head.workspace_id;
        let contact = get(dir, ACCESS, id);
        let live = get(dir, LIVE, id);
        let now = millis();
        let online = live.as_ref().is_some_and(|s| {
            matches!(s.op.as_str(), "analyzing" | "idle")
                && now
                    .checked_sub(s.at_ms)
                    .is_some_and(|dt| dt < TIMEOUT.as_millis() as u64)
                && held(dir, OWNER)
        });
        let connection = if online {
            "已连接"
        } else if live.is_some() {
            "已断开"
        } else if contact.is_some() {
            "单次已验证"
        } else {
            "未接入"
        };
        let activity = if held(dir, MEASURING) {
            "测量中"
        } else if held(dir, READING) {
            "读取中"
        } else if online && live.is_some_and(|s| s.op == "analyzing") {
            "分析中"
        } else {
            "空闲"
        };
        let last = contact.map_or_else(
            || "尚无访问记录".into(),
            |s| {
                format!(
                    "{} · {}",
                    operation(&s.op),
                    age(now.saturating_sub(s.at_ms))
                )
            },
        );
        Self {
            connection,
            activity,
            last,
        }
    }
}

pub struct Monitor {
    pub view: View,
    sampled: Instant,
}

impl Monitor {
    pub fn new(ws: &Workspace) -> Self {
        Self {
            view: View::sample(ws),
            sampled: Instant::now(),
        }
    }
    pub fn poll(&mut self, ws: &Workspace) -> bool {
        if self.sampled.elapsed() < Duration::from_millis(220) {
            return false;
        }
        self.sampled = Instant::now();
        let updated = View::sample(ws);
        if updated == self.view {
            return false;
        }
        self.view = updated;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_and_heartbeat_are_independent_of_the_model() {
        // 用完整的真实小工作区测试文件锁释放和占用状态。
        let dir = std::env::temp_dir().join(format!("svx-presence-{}", key()));
        let w = Workspace::create(&dir, &crate::tests::sample().pair, vec![], None, None)
            .unwrap()
            .0;
        let id = &w.head.workspace_id;
        let initial = fs::read(dir.join("state.json")).unwrap();
        let sample = || View::sample(&w);
        assert_eq!(sample().connection, "未接入");
        assert_eq!(super::super::connect(&dir, "wrong")["code"], "WORKSPACE");
        assert_eq!(sample().connection, "未接入");
        assert_eq!(super::super::connect(&dir, id)["access"], "preview_only");
        assert_eq!(sample().connection, "单次已验证");
        {
            let a = busy(&dir, "read").unwrap();
            assert_eq!(sample().activity, "读取中");
            let b = busy(&dir, "measure").unwrap();
            assert_eq!(sample().activity, "测量中");
            drop(b);
            assert_eq!(sample().activity, "读取中");
            drop(a);
            let mut l = Live::reserve(&dir, id).unwrap();
            assert_eq!(sample().connection, "单次已验证");
            l.beat().unwrap();
            assert_eq!(sample().connection, "已连接");
            l.analyzing = true;
            l.beat().unwrap();
            assert_eq!(sample().activity, "分析中");
            assert!(matches!(Live::reserve(&dir,id),Err(f) if f.code=="SESSION_BUSY"));
            store(
                &dir.join(LIVE),
                &Stamp {
                    workspace_id: id.clone(),
                    at_ms: millis() - 12000,
                    op: "analyzing".into(),
                },
            )
            .unwrap();
            assert_eq!(sample().connection, "已断开");
            assert_eq!(sample().activity, "空闲");
            l.beat().unwrap();
            assert_eq!(sample().connection, "已连接");
        }
        assert_eq!(sample().connection, "已断开");
        assert_eq!(sample().activity, "空闲");
        assert_eq!(fs::read(dir.join("state.json")).unwrap(), initial);
        assert_eq!(fs::read_dir(dir.join("events")).unwrap().count(), 1);
        assert_eq!(fs::read_dir(dir.join("receipts")).unwrap().count(), 0);
        fs::remove_dir_all(dir).unwrap();
    }
}
