//! 只轮询小索引。发布切换时按模型坐标保留本地视角、剖切、拾取与选区。
use crate::{
    scene::Scene,
    ui::App,
    workspace::{self, Change, Workspace},
};
use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::Path,
};

pub struct Session {
    pub ws: Workspace,
    pub monitor: workspace::presence::Monitor,
    pub copied_until: Option<std::time::Instant>,
    painted: Option<u64>,
    pub preview_error: Option<String>,
    trace: Option<File>,
}
impl Session {
    pub fn ready(&self) -> bool {
        self.painted == Some(self.ws.head.seq)
    }
    pub fn target(&self, redo: bool) -> Result<String, String> {
        let stack = if redo {
            &self.ws.book.redo
        } else {
            &self.ws.book.undo
        };
        stack
            .last()
            .map(|r| r.id.clone())
            .ok_or_else(|| "没有对应的历史操作".to_string())
    }
    pub fn candidate(&self) -> Result<String, String> {
        self.ws
            .head
            .candidate_id
            .clone()
            .ok_or_else(|| "候选已变化，请重新核对".into())
    }
}

impl App {
    pub fn retry_candidate(&mut self) -> Result<(), String> {
        let link = self.session.as_mut().ok_or("尚未连接工作区")?;
        if link.preview_error.is_none() {
            return Err("没有需要重试的候选".into());
        }
        let head = Workspace::peek(&link.ws.dir).map_err(|e| e.message)?;
        if head.record != link.ws.head.record || head.workspace_id != link.ws.head.workspace_id {
            return Err("工作区已更新，请先同步".into());
        }
        let scene = self.scene.as_mut().ok_or("工作区未载入")?;
        link.ws.refresh_candidate(scene).map_err(|e| e.message)?;
        link.preview_error = None;
        link.painted = None;
        self.dirty = true;
        Ok(())
    }

    pub fn connect(&mut self, dir: &Path, trace: bool) -> Result<(), String> {
        let ws = Workspace::open(dir).map_err(|e| e.message)?;
        let mut s = ws.scene(None).map_err(|e| e.message)?;
        ws.reap_staging();
        // 先打开已提交稿。缺失的资源可在刷新后重新预览，绝不自动保留或替换方块。
        let preview_error = ws.refresh_candidate(&mut s).err().map(|e| e.message);
        let trace = if trace {
            Some(
                OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(dir.join(format!("frames-{}.jsonl", std::process::id())))
                    .map_err(|e| e.to_string())?,
            )
        } else {
            None
        };
        self.import.cancel();
        self.editing = true;
        self.note = if ws.head.base_sha256.is_none() {
            "旧工作区 · 初始快照来源未核实"
        } else {
            "已连接共享工作区"
        }
        .into();
        self.session = Some(Session {
            monitor: workspace::presence::Monitor::new(&ws),
            copied_until: None,
            ws,
            trace,
            painted: None,
            preview_error,
        });
        self.scene = Some(s);
        self.drag = None;
        self.dirty = true;
        Ok(())
    }

    // 模型正在发布或编辑对话框未关闭时，连接状态仍需按时失效。
    pub fn poll_presence(&mut self) -> bool {
        let Some(link) = self.session.as_mut() else {
            return false;
        };
        let expired = link
            .copied_until
            .is_some_and(|end| std::time::Instant::now() >= end);
        if expired {
            link.copied_until = None;
        }
        let activity = link.monitor.poll(&link.ws);
        expired || activity
    }

    pub fn sync(&mut self) -> Result<bool, String> {
        let Some(link) = self.session.as_mut() else {
            return Ok(false);
        };
        let dir = &link.ws.dir;
        let head = Workspace::peek(dir).map_err(|e| e.message)?;
        if head.workspace_id != link.ws.head.workspace_id || head.seq < link.ws.head.seq {
            return Err("工作区被替换或回退，请重新打开".into());
        }
        if head.seq == link.ws.head.seq {
            return Ok(false);
        }
        let next = Workspace::from_head(dir, head).map_err(|e| e.message)?;
        let old = self.scene.as_mut().ok_or("工作区场景未载入")?;
        if next.head.rev == link.ws.head.rev
            && next.head.snapshot == link.ws.head.snapshot
            && (next.head.candidate_id.is_none() || link.ws.head.candidate_id.is_none())
        {
            link.preview_error = next.refresh_candidate(old).err().map(|e| e.message);
        } else {
            let mut s = next.scene(None).map_err(|e| e.message)?;
            link.preview_error = next.refresh_candidate(&mut s).err().map(|e| e.message);
            keep_view(old, &mut s);
            *old = s;
        }
        let ai = next.head.last_actor == "ai";
        if link.preview_error.is_some() || (ai && old.edit.pending()) {
            self.editing = true;
        }
        self.note = if ai {
            format!("已同步 AI 操作 · 序号 {}", next.head.seq)
        } else {
            "已同步人工操作".into()
        };
        self.dirty = true;
        link.ws = next;
        Ok(true)
    }

    pub fn change(&mut self, op: Change) -> Result<(), String> {
        if self
            .session
            .as_ref()
            .is_some_and(|l| l.preview_error.is_some())
            && !matches!(op, Change::Discard(_) | Change::Grant(None))
        {
            return Err("候选无法载入，当前只读".into());
        }
        self.queue_write(move |ws| {
            ws.human(op).map_err(|e| e.message)?;
            Ok(String::new())
        })
    }

    // 后台线程只持有已绘制的工作区版本。提交前仍在锁内检查版本和候选号。
    pub fn queue_write(
        &mut self,
        write: impl FnOnce(Workspace) -> Result<String, String> + Send + 'static,
    ) -> Result<(), String> {
        let link = self.session.as_ref().ok_or("尚未连接工作区")?;
        if self.writing.is_some() || !link.ready() {
            return Err("正在同步工作稿，请稍后重试".into());
        }
        let ws = link.ws.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let hwnd = self.hwnd;
        std::thread::Builder::new()
            .name("workbench-write".into())
            .spawn(move || {
                let _ = tx.send(write(ws));
                // 不调用任何窗口状态。主线程接到通知后重新读取已发布的索引。
                use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_TIMER};
                if hwnd != 0 {
                    unsafe {
                        PostMessageW(hwnd as _, WM_TIMER, 1, 0);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        self.writing = Some(rx);
        Ok(())
    }

    pub fn completed_write(&mut self) -> Option<Result<String, String>> {
        use std::sync::mpsc::TryRecvError;
        let result = match self.writing.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("写入意外中断，请先检查工作区版本".into()),
            Ok(r) => r,
        };
        self.writing = None;
        Some(result)
    }

    /// 只在实际完成 WM_PAINT 后记一次，避免把轮询到索引当作首帧。
    pub fn frame_presented(&mut self) {
        let (Some(link), Some(s)) = (&mut self.session, &self.scene) else {
            return;
        };
        if link.ready() {
            return;
        }
        let h = &link.ws.head;
        link.painted = Some(h.seq);
        if let Some(f) = &mut link.trace {
            let event = serde_json::json!({"first_frame_ns":workspace::now().to_string(),"workspace_id":h.workspace_id,
                "seq":h.seq,"rev":h.rev,"actor":h.last_actor,"op":h.last_action,"candidate_id":h.candidate_id,
                "non_air":s.pair.non_air,"cut":[s.view.axis as i32,s.view.limit],"zoom":s.view.zoom,"pan":s.view.pan,
                "pitch":s.view.pitch,"yaw":s.view.yaw,"selected":s.edit.area.as_ref().map(|a|a.count()),
                "preview_error":link.preview_error,"locks":s.edit.locks.len(),"diff":s.edit.counts()});
            let _ = writeln!(f, "{event}");
        }
    }
}
fn keep_view(old: &Scene, s: &mut Scene) {
    s.view = old.view;
    let (a, b) = s.range(s.view.axis);
    s.view.limit =
        if old.view.limit == old.range(old.view.axis).1 && !old.view.single && !old.show_zones {
            b
        } else {
            s.view.limit.clamp(a, b)
        };
    s.edit.area = old.edit.area.clone();
    s.picked = old.picked.and_then(|i| s.pair.index(old.pair.cell(i)));
    s.anchor = old.anchor.and_then(|i| s.pair.index(old.pair.cell(i)));
    if old.show_zones && old.floor < s.pair.info.levels.len() {
        s.show_zones = true;
        s.floor = old.floor;
        s.filter = old
            .filter
            .filter(|&id| id < s.pair.info.levels[s.floor].regions.len());
        s.first_region = old.first_region;
        s.refresh_colors();
    }
}
