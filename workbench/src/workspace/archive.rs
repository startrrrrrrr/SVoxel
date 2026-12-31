//! 只收纳「直接预览 → 放弃 → 再次预览」中已经结束的一对事件。
//! 这两步均未向栈中压入历史，且下一步没有引用它们。完整归档事件、批次与原始回执。
use super::*;
use std::{cell::RefCell, collections::BTreeMap, io::Cursor};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

pub(crate) const GROUP: usize = 32;
const LIMIT: usize = 8 << 20;

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Archive {
    last: Option<String>,
    waiting: Vec<String>,
}
impl Archive {
    pub(super) fn empty(&self) -> bool {
        self.last.is_none() && self.waiting.is_empty()
    }
}

fn damaged() -> Fault {
    err(
        "DAMAGED",
        "放弃记录归档缺失或损坏，请从同一份工作区备份恢复",
    )
}
fn location(dir: &Path, id: &str) -> Result<PathBuf> {
    if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(damaged());
    }
    Ok(dir.join("receipts").join(format!("discarded-{id}.zip")))
}
fn checked(dir: &Path, id: &str) -> Result<ZipArchive<Cursor<Vec<u8>>>> {
    let raw = bytes(&location(dir, id)?, LIMIT + 1024 * 1024).map_err(|_| damaged())?;
    if hash(&raw) != id {
        return Err(damaged());
    }
    ZipArchive::new(Cursor::new(raw)).map_err(|_| damaged())
}

// 仅缓存一份工作区的索引。键来自已核验的不可变归档，实际返回的回执仍从磁盘校验读取。
#[derive(Default)]
struct Index {
    latest: Option<String>,
    packs: BTreeMap<String, String>,
}
thread_local! {static INDEX:RefCell<Index> = RefCell::default();}
impl Index {
    fn find(&mut self, dir: &Path, latest: &str, name: &str) -> Result<Option<Receipt>> {
        if self.latest.as_deref() != Some(latest) {
            let mut cursor = latest.to_owned();
            let mut additions = BTreeMap::new();
            while Some(&cursor) != self.latest.as_ref() {
                let z = checked(dir, &cursor)?;
                let mut prior = None;
                for path in z.file_names() {
                    let path = path.map_err(|_| damaged())?;
                    if let Some(key) = path.strip_prefix("receipts/") {
                        additions.insert(key.to_owned(), cursor.clone());
                    } else if let Some(key) = path.strip_prefix("prior-") {
                        prior = Some(key.to_owned());
                    }
                }
                let Some(next) = prior else {
                    self.packs.clear();
                    break;
                };
                cursor = next;
            }
            self.packs.extend(additions);
            self.latest = Some(latest.into());
        }
        let Some(id) = self.packs.get(name) else {
            return Ok(None);
        };
        let mut z = checked(dir, id)?;
        let entry = z
            .by_name(&format!("receipts/{name}"))
            .map_err(|_| damaged())?;
        serde_json::from_reader(entry.take(1 << 20))
            .map(Some)
            .map_err(|_| damaged())
    }
}

struct Bundle {
    data: BTreeMap<String, Vec<u8>>,
    total: usize,
}
impl Bundle {
    fn file(&mut self, dir: &Path, group: &str, id: &str) -> Result<&[u8]> {
        let parent = dir.join(group);
        let path = child(&parent, id)?;
        if !staging::regular(&parent, true) || !staging::regular(&path, false) {
            return Err(damaged());
        }
        let raw = bytes(&path, LIMIT - self.total)?;
        self.total += raw.len();
        Ok(self.data.entry(format!("{group}/{id}")).or_insert(raw))
    }
    fn event(&mut self, w: &Workspace, id: &str, action: &str) -> Result<Ledger> {
        let raw = self.file(&w.dir, "events", id)?;
        let event: Ledger = serde_json::from_slice(raw).map_err(|_| damaged())?;
        if let Some(r) = &event.receipt {
            let raw = self.file(&w.dir, "receipts", &hash(r.id.as_bytes()))?;
            let saved: Receipt = serde_json::from_slice(raw).map_err(|_| damaged())?;
            if saved.id != r.id
                || saved.fingerprint != r.fingerprint
                || saved.reply["workspace_id"] != w.head.workspace_id
                || saved.reply["last_action"] != action
                || saved.reply["seq"] != r.reply["seq"]
            {
                return Err(damaged());
            }
        }
        Ok(event)
    }
    fn prepare(w: &Workspace, ids: &[String]) -> Result<(String, Self)> {
        let mut bundle = Self {
            data: BTreeMap::new(),
            total: 0,
        };
        for id in ids {
            let drop = bundle.event(w, id, "discard")?;
            let candidate = drop.discarded.ok_or_else(damaged)?;
            let prev = drop.previous.ok_or_else(damaged)?;
            let preview = bundle.event(w, &prev, "preview")?;
            if preview.candidate_actor.is_none()
                || drop.candidate_actor.is_some()
                || preview
                    .receipt
                    .as_ref()
                    .is_some_and(|r| r.reply["candidate_id"] != candidate)
                || w.head.candidate_id.as_deref() == Some(&candidate)
            {
                return Err(damaged());
            }
            // 超大批次沿用原文件，归档中的放弃事件仍按原编号指向它。
            // 防止一笔大改动使同组其他小文件长期无法合并。
            let path = child(&w.dir.join("batches"), &candidate)?;
            if fs::metadata(path)?.len() > (LIMIT / GROUP / 2) as u64 {
                continue;
            }
            let batch = bundle.file(&w.dir, "batches", &candidate)?;
            if candidate != format!("c-{}", hash(batch)) {
                return Err(damaged());
            }
        }
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(1));
        if let Some(prior) = &w.head.archive.last {
            zip.start_file(format!("prior-{prior}"), options)
                .map_err(|_| damaged())?;
        }
        for (name, contents) in &bundle.data {
            zip.start_file(name, options).map_err(|_| damaged())?;
            zip.write_all(contents)?;
        }
        let raw = zip.finish().map_err(|_| damaged())?.into_inner();
        let id = hash(&raw);
        let dest = location(&w.dir, &id)?;
        if !dest.try_exists()? {
            persist(&dest, &raw)?;
        }
        // 只在归档落盘、校验摘要、回读每一项且发布新 state 成功后回收散件。
        let mut archive = checked(&w.dir, &id)?;
        for (key, expected) in &bundle.data {
            let mut found = Vec::new();
            archive
                .by_name(key)
                .map_err(|_| damaged())?
                .take(expected.len() as u64 + 1)
                .read_to_end(&mut found)?;
            if found != *expected {
                return Err(damaged());
            }
        }
        Ok((id, bundle))
    }
}

impl Workspace {
    pub(super) fn archived_receipt(&self, id: &str) -> Result<Option<Receipt>> {
        let Some(latest) = &self.head.archive.last else {
            return Ok(None);
        };
        INDEX.with(|c| c.borrow_mut().find(&self.dir, latest, &hash(id.as_bytes())))
    }

    // 归档失败只影响节省的空间。原事件、批次和回执均保留。
    pub(super) fn publish_with_archive(&mut self, old: &Workspace) -> Result<u64> {
        let mut cleanup = None;
        if self.head.last_action == "preview"
            && old.head.last_action == "discard"
            && old.book.discarded.is_some()
        {
            let a = &mut self.head.archive;
            a.waiting.push(old.head.record.clone());
            if a.waiting.len() >= GROUP {
                let ids = std::mem::take(&mut a.waiting);
                if let Ok((id, files)) = Bundle::prepare(old, &ids) {
                    a.last = Some(id);
                    cleanup = Some(files);
                }
            }
        }
        let stamp = self.publish()?;
        if let Some(files) = cleanup {
            for (key, data) in files.data {
                let path = self.dir.join(key);
                if staging::regular(&path, false)
                    && bytes(&path, data.len()).is_ok_and(|b| b == data)
                {
                    let _ = fs::remove_file(path);
                }
            }
        }
        Ok(stamp)
    }
}
