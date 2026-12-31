//! 日志只描述当前写锁保护的一笔操作。仅在异常恢复时核查既有事件引用。
//! state.json 是唯一提交点。旧头回滚本次产物，新头只继续归档善后。
use super::*;

const JOURNAL: &str = ".svx-publish.json";
const TEMP: &str = ".svx-publish.tmp";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Publication {
    previous: String,
    head: Head,
    event_hash: String,
    // 新归档的原件只有在工作区头切换完成后才可以清理。
    pack: Option<String>,
}

fn damaged() -> Fault {
    err(
        "DAMAGED",
        "发布记录与当前工作区不符，已停止清理，请核对备份",
    )
}

pub(super) fn pending(dir: &Path) -> Result<bool> {
    Ok(dir.join(JOURNAL).try_exists()? || dir.join(TEMP).try_exists()? || archive::pending(dir)?)
}

// 仅在独占 writer.lock 内调用。临时文件不和心跳、只读请求或并发准备阶段共用。
pub(super) fn write(dir: &Path, dest: &Path, data: &[u8]) -> Result<()> {
    if data.len() > MAX_BATCH_BYTES {
        return Err(err("LIMIT", "工作区记录过大"));
    }
    let temp = dir.join(TEMP);
    persist(&temp, data)?;
    if let Err(e) = svoxel::replace_file(&temp, dest) {
        let _ = fs::remove_file(&temp);
        let (code, hint) = match e.raw_os_error() {
            Some(32 | 33) => ("BUSY", "文件正被占用，关闭占用程序后"),
            Some(5) => ("IO", "请检查文件写入权限或关闭占用程序，再"),
            _ => ("IO", "请检查目录和磁盘后"),
        };
        return Err(err(
            code,
            format!(
                "无法替换 {}，{e}。{hint}使用相同请求号和相同内容重试",
                dest.display()
            ),
        ));
    }
    Ok(())
}

pub(super) fn store_locked(dir: &Path, dest: &Path, value: &impl Serialize) -> Result<()> {
    write(
        dir,
        dest,
        &serde_json::to_vec(value).map_err(|e| e.to_string())?,
    )
}

impl Publication {
    fn begin(old: &Workspace, next: &Workspace, event: &[u8], pack: Option<String>) -> Result<()> {
        let record = Self {
            previous: old.head.record.clone(),
            head: next.head.clone(),
            event_hash: hash(event),
            pack,
        };
        let dest = old.dir.join(JOURNAL);
        if dest.try_exists()? {
            return Err(damaged());
        }
        let raw = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
        store_locked(&old.dir, &dest, &(hash(&raw), record))
    }

    // 只在未公布的事务中走此分支。检查原件内容、文件类型与目录边界。
    fn rollback(&self, current: &Workspace) -> Result<()> {
        let dir = &current.dir;
        let h = &self.head;
        if current.head.record != self.previous
            || current.head.seq.checked_add(1) != Some(h.seq)
            || current.head.base_sha256 != h.base_sha256
            || current.head.record == h.record
        {
            return Err(damaged());
        }
        let events = dir.join("events");
        let event = child(&events, &h.record)?;
        if !staging::regular(&events, true) {
            return Err(damaged());
        }
        if event.try_exists()? {
            if !staging::regular(&event, false)
                || hash(&bytes(&event, MAX_BATCH_BYTES)?) != self.event_hash
            {
                return Err(damaged());
            }
            let book: Ledger = load(&event)?;
            if book.previous.as_ref() != Some(&self.previous)
                || book.head_digest != h.signature()?
            {
                return Err(damaged());
            }
        }
        // 撤销/重做会再次指向已有稿号，不能按头部差异直接删除目标。
        let item = match h.last_action.as_str() {
            "preview" => Some(("batches", h.candidate_id.as_ref().ok_or_else(damaged)?)),
            "commit" | "confirm" if h.snapshot.starts_with("s-") => {
                Some(("revisions", &h.snapshot))
            }
            _ => None,
        };
        if let Some((part, id)) = item {
            let parent = dir.join(part);
            let path = child(&parent, id)?;
            if !staging::regular(&parent, true) {
                return Err(damaged());
            }
            if path.try_exists()? {
                // 正常操作不会扫描历史。只在异常退出后核实没有旧事件引用此对象。
                if id == &current.head.snapshot || current.head.candidate_id.as_ref() == Some(id) {
                    return Err(damaged());
                }
                for row in fs::read_dir(&events)? {
                    let file = row?.path();
                    if file == event {
                        continue;
                    }
                    if !staging::regular(&file, false)
                        || bytes(&file, MAX_BATCH_BYTES)?
                            .windows(id.len())
                            .any(|v| v == id.as_bytes())
                    {
                        return Err(damaged());
                    }
                }
                if part == "batches" {
                    if !staging::regular(&path, false)
                        || *id != format!("c-{}", hash(&bytes(&path, MAX_BATCH_BYTES)?))
                    {
                        return Err(damaged());
                    }
                    fs::remove_file(path)?;
                } else {
                    if !staging::regular(&path, true)
                        || !staging::regular(&path.join("building.schem"), false)
                        || !staging::regular(&path.join("building.regions.json"), false)
                        || fs::read_dir(&path)?.count() != 2
                    {
                        return Err(damaged());
                    }
                    let (pair, _) = read_base(&path)?;
                    if *id != format!("s-{}", hash(pair.info.pair_id.as_bytes())) {
                        return Err(damaged());
                    }
                    // 先移回保留的暂存位，清理再次中断时仍可安全重试。
                    let (_lease, temp) = staging::Lease::reserve(&parent)?;
                    fs::rename(&path, &temp)?;
                    staging::remove_pair(&temp)?;
                }
            }
        }
        if let Some(id) = &self.pack {
            archive::rollback(dir, &current.head.archive, id)?;
        }
        if event.try_exists()? {
            fs::remove_file(event)?;
        }
        Ok(())
    }
}

pub(super) fn recover(current: &Workspace) -> Result<()> {
    let dir = &current.dir;
    let temp = dir.join(TEMP);
    if temp.try_exists()? {
        if !staging::regular(&temp, false) {
            return Err(damaged());
        }
        fs::remove_file(temp)?;
    }
    current.recover_register()?;
    let journal = dir.join(JOURNAL);
    if !journal.try_exists()? {
        return Ok(());
    }
    if !staging::regular(&journal, false) {
        return Err(damaged());
    }
    let (digest, tx): (String, Publication) =
        serde_json::from_slice(&bytes(&journal, 1 << 20)?).map_err(|_| damaged())?;
    if digest != hash(&serde_json::to_vec(&tx).map_err(|e| e.to_string())?)
        || !tx.head.supported()
        || tx.head.workspace_id != current.head.workspace_id
        || tx.head.record.is_empty()
        || tx
            .head
            .candidate_id
            .as_ref()
            .is_some_and(|c| c.len() != 66 || !c.starts_with("c-"))
    {
        return Err(damaged());
    }
    if current.head.record == tx.head.record {
        if current.head != tx.head {
            return Err(damaged());
        }
        if let Some(id) = tx.pack {
            archive::finish(current, &id)?;
        }
    } else {
        tx.rollback(current)?;
    }
    fs::remove_file(journal)?;
    current.reap_staging();
    Ok(())
}

impl Workspace {
    pub(super) fn publish_edit(
        &mut self,
        old: &Workspace,
        mut staged: Option<&mut Prepared>,
    ) -> Result<u64> {
        let pack = self.plan_archive(old);
        let event = self.event_bytes()?;
        if child(&self.dir.join("events"), &self.head.record)?.try_exists()?
            || staged.as_ref().is_some_and(|s| s.target.exists())
        {
            return Err(err("EXISTS", "发布对象已存在"));
        }
        Publication::begin(old, self, &event, pack.as_ref().map(|p| p.id.clone()))?;
        let result = (|| {
            if let Some(s) = staged.as_mut() {
                s.install()?;
            }
            if let Some(p) = &pack {
                p.install(&self.dir)?;
            }
            self.publish(&event)
        })();
        if result.is_ok() {
            if let Some(s) = staged {
                s.published = true
            }
            if let Some(p) = pack {
                if p.retire(&self.dir).is_err() {
                    return result;
                }
            }
            let _ = fs::remove_file(self.dir.join(JOURNAL));
        } else {
            // 保留原错误；若介质暂不可用，日志由下一进程在写锁内接管。
            let _ = recover(old);
        }
        result
    }
}

// 固定在提交点两侧模拟进程退出，不在生产程序中保留故障注入入口。
#[cfg(test)]
impl Workspace {
    pub(crate) fn stop_publish_for_test(&self, cmd: Change, visible: bool) -> String {
        let _lock = Self::guard(&self.dir).unwrap();
        let mut next = self.clone();
        let mut staged = next.apply(cmd, false).unwrap().unwrap();
        let pack = next.plan_archive(self);
        let event = next.event_bytes().unwrap();
        Publication::begin(self, &next, &event, pack.as_ref().map(|p| p.id.clone())).unwrap();
        staged.install().unwrap();
        staged.published = true;
        if let Some(p) = pack {
            p.install(&self.dir).unwrap()
        }
        if visible {
            next.publish(&event).unwrap();
        } else {
            write(
                &self.dir,
                &self.dir.join("events").join(&next.head.record),
                &event,
            )
            .unwrap();
        }
        next.head.record
    }
}
