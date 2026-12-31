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
    directory: PathBuf,
    latest: Option<String>,
    stamp: Option<(u64, SystemTime)>,
    packs: BTreeMap<String, String>,
}
thread_local! {static INDEX:RefCell<Index> = RefCell::default();}
impl Index {
    fn refresh(&mut self, dir: &Path, latest: &str) -> Result<()> {
        let path = location(dir, latest)?;
        let meta = fs::metadata(&path).map_err(|_| damaged())?;
        let stamp = Some((meta.len(), meta.modified().map_err(|_| damaged())?));
        // 切换到目录副本或替换归档后，不能复用上一份目录的回执结论。
        if self.directory != dir || (self.latest.as_deref() == Some(latest) && self.stamp != stamp)
        {
            *self = Self {
                directory: dir.to_path_buf(),
                ..Default::default()
            };
        }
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
            self.stamp = stamp;
            self.latest = Some(latest.into());
        }
        Ok(())
    }
    fn find(&mut self, dir: &Path, latest: &str, name: &str) -> Result<Option<Receipt>> {
        self.refresh(dir, latest)?;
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
    fn prepare(w: &Workspace, ids: &[String]) -> Result<Pack> {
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
        if location(&w.dir, &id)?.try_exists()? {
            return Err(damaged());
        }
        Ok(Pack { id, raw, bundle })
    }
}

pub(super) struct Pack {
    pub(super) id: String,
    raw: Vec<u8>,
    bundle: Bundle,
}
impl Pack {
    pub(super) fn install(&self, dir: &Path) -> Result<()> {
        let path = location(dir, &self.id)?;
        if path.try_exists()? {
            return Err(damaged());
        }
        transaction::write(dir, &path, &self.raw)?;
        let mut archive = checked(dir, &self.id)?;
        for (name, expected) in &self.bundle.data {
            let mut found = Vec::new();
            archive
                .by_name(name)
                .map_err(|_| damaged())?
                .take(expected.len() as u64 + 1)
                .read_to_end(&mut found)?;
            if found != *expected {
                return Err(damaged());
            }
        }
        Ok(())
    }
    pub(super) fn retire(self, dir: &Path) -> Result<()> {
        for (key, value) in self.bundle.data {
            retire_one(dir, &key, &value)?;
        }
        Ok(())
    }
}

// 即使归档成功，也只能删除与归档内容逐字节相同的原件。
fn retire_one(dir: &Path, name: &str, data: &[u8]) -> Result<()> {
    let (group, id) = name.split_once('/').ok_or_else(damaged)?;
    if !matches!(group, "receipts" | "events" | "batches") {
        return Err(damaged());
    }
    let parent = dir.join(group);
    let path = child(&parent, id)?;
    if !path.try_exists()? {
        return Ok(());
    }
    if !staging::regular(&parent, true)
        || !staging::regular(&path, false)
        || bytes(&path, data.len())? != data
    {
        return Err(damaged());
    }
    fs::remove_file(path)?;
    Ok(())
}

// 仅当提交点已经切换才继续回收被归档替代的散件。
pub(super) fn finish(w: &Workspace, id: &str) -> Result<()> {
    if w.head.archive.last.as_deref() != Some(id) {
        return Err(damaged());
    }
    let mut z = checked(&w.dir, id)?;
    let mut left = LIMIT;
    for i in 0..z.len() {
        let mut entry = z.by_index(i).map_err(|_| damaged())?;
        let name = entry.name().map_err(|_| damaged())?.into_owned();
        if name.starts_with("prior-") {
            continue;
        }
        let mut data = Vec::new();
        (&mut entry).take(left as u64 + 1).read_to_end(&mut data)?;
        left = left.checked_sub(data.len()).ok_or_else(damaged)?;
        retire_one(&w.dir, &name, &data)?;
    }
    Ok(())
}
pub(super) fn rollback(dir: &Path, prior: &Archive, id: &str) -> Result<()> {
    let path = location(dir, id)?;
    if !path.try_exists()? {
        return Ok(());
    }
    if prior.last.as_deref() == Some(id)
        || !staging::regular(&dir.join("receipts"), true)
        || !staging::regular(&path, false)
    {
        return Err(damaged());
    }
    let z = checked(dir, id)?;
    let mut links = z
        .file_names()
        .filter_map(|x| x.ok()?.strip_prefix("prior-").map(str::to_owned));
    if links.next().as_deref() != prior.last.as_deref() || links.next().is_some() {
        return Err(damaged());
    }
    fs::remove_file(path)?;
    Ok(())
}

impl Workspace {
    pub(super) fn check_archive(&self) -> Result<()> {
        if let Some(last) = &self.head.archive.last {
            INDEX.with(|c| c.borrow_mut().refresh(&self.dir, last))?;
        }
        Ok(())
    }
    pub(super) fn archived_receipt(&self, id: &str) -> Result<Option<Receipt>> {
        let Some(latest) = &self.head.archive.last else {
            return Ok(None);
        };
        INDEX.with(|c| c.borrow_mut().find(&self.dir, latest, &hash(id.as_bytes())))
    }

    // 归档失败只影响节省的空间。原事件、批次和回执均保留。
    pub(super) fn plan_archive(&mut self, old: &Workspace) -> Option<Pack> {
        if self.head.last_action == "preview"
            && old.head.last_action == "discard"
            && old.book.discarded.is_some()
        {
            let a = &mut self.head.archive;
            a.waiting.push(old.head.record.clone());
            if a.waiting.len() >= GROUP {
                let ids = std::mem::take(&mut a.waiting);
                let pack = Bundle::prepare(old, &ids).ok()?;
                a.last = Some(pack.id.clone());
                return Some(pack);
            }
        }
        None
    }
}
