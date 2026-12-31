//! 只收纳「直接预览 → 放弃 → 再次预览」中已经结束的一对事件。
//! 这两步均未向栈中压入历史，且下一步没有引用它们。完整归档事件、批次与原始回执。
use super::*;
use crate::watch::DirectoryWatch;
use std::{cell::RefCell, collections::HashMap, io::Cursor, rc::Rc, sync::atomic::AtomicUsize};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE,
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

pub(crate) const GROUP: usize = 32;
const STRIDE: usize = 8;
const MAX_ANCHORS: usize = 2048 / STRIDE;
const LIMIT: usize = 8 << 20;
const BATCH_LIMIT: u64 = (LIMIT / GROUP / 2) as u64;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Archive {
    last: Option<String>,
    waiting: Vec<String>,
    // 每八包只保存一个链内位置。冷启动可并行读取，常驻客户端仅追赶新增部分。
    anchors: Vec<String>,
    tail: usize,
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
    let (file, len) = source_file(&location(dir, id)?).map_err(|_| damaged())?;
    let limit = (LIMIT + 1024 * 1024) as u64;
    if len > limit {
        return Err(damaged());
    }
    let mut raw = Vec::with_capacity(len as usize);
    file.take(limit + 1)
        .read_to_end(&mut raw)
        .map_err(|_| damaged())?;
    if hash(&raw) != id {
        return Err(damaged());
    }
    ZipArchive::new(Cursor::new(raw)).map_err(|_| damaged())
}

// 仅已提交头沿 prior 回溯的归档可参与索引。目录中的无关 ZIP 不参与预读。
type Stamp = (u64, SystemTime, SystemTime);
fn stamp(m: fs::Metadata) -> Result<Stamp> {
    use std::os::windows::fs::MetadataExt;
    if !m.is_file() || m.file_attributes() & 0x400 != 0 {
        return Err(damaged());
    }
    Ok((m.len(), m.modified()?, m.created()?))
}
struct Page {
    stamp: Stamp,
    prior: Option<String>,
    receipts: Vec<String>,
}

impl Page {
    fn read(dir: &Path, id: &str) -> Result<Self> {
        let stamp = stamp(fs::symlink_metadata(location(dir, id)?).map_err(|_| damaged())?)?;
        let z = checked(dir, id)?;
        let mut prior = None;
        let mut receipts = Vec::with_capacity(GROUP * 2);
        for path in z.file_names() {
            let path = path.map_err(|_| damaged())?;
            if let Some(key) = path.strip_prefix("receipts/") {
                receipts.push(key.to_owned());
            } else if let Some(key) = path.strip_prefix("prior-") {
                if prior.replace(key.to_owned()).is_some() {
                    return Err(damaged());
                }
            }
        }
        Ok(Self {
            stamp,
            prior,
            receipts,
        })
    }

    fn prefetch(dir: &Path, anchors: &[String]) -> Result<HashMap<String, Self>> {
        if anchors.len() < 2 {
            return Ok(HashMap::new());
        }
        let groups = groups(anchors, |chunk| {
            let mut pages = Vec::with_capacity(chunk.len() * STRIDE);
            for anchor in chunk {
                let mut next = Some(anchor.clone());
                for _ in 0..STRIDE {
                    let id = next.ok_or_else(damaged)?;
                    let page = Self::read(dir, &id)?;
                    next = page.prior.clone();
                    pages.push((id, page));
                }
            }
            Ok(pages)
        })?;
        Ok(groups.into_iter().flatten().collect())
    }
}

// 仅缓存一份工作区的索引。键来自已核验的不可变归档，实际返回的回执仍从磁盘校验读取。
#[derive(Default)]
struct Index {
    directory: PathBuf,
    latest: Option<String>,
    writes: DirectoryWatch,
    names: DirectoryWatch,
    stamps: HashMap<Rc<str>, Stamp>,
    packs: HashMap<String, Rc<str>>,
}
thread_local! {static INDEX:RefCell<Index> = RefCell::default();}
impl Index {
    // 回执通过目录外的暂存文件改名落盘。普通改名只比对已索引 ZIP 元数据，
    // 内容写入（即使时间戳被还原）或监听失效则重新校验整条链。
    fn unchanged(&self, root: &Path) -> bool {
        let Ok(entries) = fs::read_dir(root) else {
            return false;
        };
        let mut count = 0;
        for entry in entries {
            let Ok(entry) = entry else {
                return false;
            };
            let name = entry.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|s| s.strip_prefix("discarded-")?.strip_suffix(".zip"))
            else {
                continue;
            };
            if let Some(old) = self.stamps.get(id) {
                if entry.metadata().ok().and_then(|m| stamp(m).ok()).as_ref() != Some(old) {
                    return false;
                }
                count += 1;
            }
        }
        count == self.stamps.len()
    }

    fn refresh(&mut self, w: &Workspace, latest: &str) -> Result<()> {
        let dir = &w.dir;
        let root = dir.join("receipts");
        if !staging::regular(&root, true) {
            return Err(damaged());
        }
        let written = self.writes.changed(
            &root,
            FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_ATTRIBUTES,
        );
        // 小回执改名落盘也可能产生 SIZE 通知。尺寸变化先与已索引条目比对，
        // 内容写入通知始终独立处理，不能用相同尺寸或时间戳替代内容校验。
        let renamed = self.names.changed(
            &root,
            FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE,
        );
        if self.directory != *dir || written || (renamed && !self.unchanged(&root)) {
            self.directory = dir.clone();
            self.latest = None;
            self.stamps.clear();
            self.packs.clear();
        }
        if self.latest.as_deref() == Some(latest) {
            return Ok(());
        }
        let archive = &w.head.archive;
        if archive.tail >= STRIDE
            || archive.anchors.len() > MAX_ANCHORS
            || archive.anchors.len() * STRIDE + archive.tail
                > (w.head.seq / (GROUP * 2) as u64) as usize
        {
            return Err(damaged());
        }
        let mut cursor = latest.to_owned();
        let mut pending = if self.latest.is_none() {
            Page::prefetch(dir, &archive.anchors)?
        } else {
            HashMap::new()
        };
        let mut additions = HashMap::new();
        let mut stamps = HashMap::new();
        while Some(&cursor) != self.latest.as_ref() {
            let page = match pending.remove(&cursor) {
                Some(page) => page,
                None => Page::read(dir, &cursor)?,
            };
            let id: Rc<str> = cursor.into();
            if stamps.insert(id.clone(), page.stamp).is_some() {
                return Err(damaged());
            }
            for key in page.receipts {
                additions.insert(key, id.clone());
            }
            let Some(next) = page.prior else {
                self.packs.clear();
                self.stamps.clear();
                break;
            };
            cursor = next;
        }
        if !pending.is_empty() {
            return Err(damaged());
        }
        self.packs.extend(additions);
        self.stamps.extend(stamps);
        self.latest = Some(latest.into());
        Ok(())
    }
    fn find(&mut self, w: &Workspace, latest: &str, name: &str) -> Result<Option<Receipt>> {
        self.refresh(w, latest)?;
        let dir = &w.dir;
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

// 归档每批只有 32 对。限制并发数，按输入顺序合并，所有线程结束后才可切换工作区头。
// 只处理有边界的数据块，不按文件数量创建线程，也不让后台任务越过工作区写锁。
fn groups<T: Sync, V: Send>(
    items: &[T],
    visit: impl Fn(&[T]) -> Result<V> + Sync,
) -> Result<Vec<V>> {
    std::thread::scope(|scope| {
        let visit = &visit;
        let jobs = items
            .chunks(items.len().div_ceil(4).max(1))
            .map(|chunk| std::thread::Builder::new().spawn_scoped(scope, move || visit(chunk)))
            .collect::<std::io::Result<Vec<_>>>()?;
        jobs.into_iter()
            .map(|job| job.join().map_err(|_| damaged())?)
            .collect()
    })
}

// 只打开普通文件。同一个句柄提供长度和内容，超过单批阈值的原件仍留在磁盘。
fn source_file(path: &Path) -> Result<(File, u64)> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(damaged());
    }
    Ok((file, meta.len()))
}

type Files = Vec<(String, Vec<u8>)>;

struct Bundle<'a> {
    data: Files,
    used: &'a AtomicUsize,
}

impl Bundle<'_> {
    fn file(&mut self, dir: &Path, group: &str, id: &str) -> Result<&[u8]> {
        let path = child(&dir.join(group), id)?;
        let (file, len) = source_file(&path)?;
        if len == 0 {
            return Err(damaged());
        }
        if group == "batches" && len > BATCH_LIMIT {
            return Ok(&[]);
        }
        // 所有分组共用 8 MiB，先预留再分配，避免并行后放大内存上限。
        let n = usize::try_from(len).map_err(|_| damaged())?;
        if n > LIMIT || self.used.fetch_add(n, Ordering::Relaxed) > LIMIT - n {
            return Err(damaged());
        }
        let mut bytes = Vec::with_capacity(n);
        file.take(len + 1).read_to_end(&mut bytes)?;
        if bytes.len() != n {
            return Err(damaged());
        }
        self.data.push((format!("{group}/{id}"), bytes));
        Ok(&self.data.last().unwrap().1)
    }
    fn event(&mut self, w: &Workspace, id: &str, action: &str) -> Result<Ledger> {
        let raw = self.file(&w.dir, "events", id)?;
        let event: Ledger = serde_json::from_slice(raw).map_err(|_| damaged())?;
        if let Some(r) = &event.receipt {
            let raw = self.file(&w.dir, "receipts", &hash(r.id.as_bytes()))?;
            let saved: Receipt = serde_json::from_slice(raw).map_err(|_| damaged())?;
            if saved.id != r.id
                || saved.fingerprint != r.fingerprint
                || !saved.belongs_to(&w.head.workspace_id)
                || saved.reply["ok"] != true
                || saved.reply["last_action"] != action
                || saved.reply["seq"] != r.reply["seq"]
            {
                return Err(damaged());
            }
        }
        Ok(event)
    }
    fn collect(&mut self, w: &Workspace, ids: &[String]) -> Result<()> {
        for id in ids {
            let drop = self.event(w, id, "discard")?;
            let candidate = drop.discarded.ok_or_else(damaged)?;
            let prev = drop.previous.ok_or_else(damaged)?;
            let preview = self.event(w, &prev, "preview")?;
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
            let batch = self.file(&w.dir, "batches", &candidate)?;
            if !batch.is_empty() && candidate != format!("c-{}", hash(batch)) {
                return Err(damaged());
            }
        }
        Ok(())
    }
}

pub(super) struct Pack {
    pub(super) id: String,
    raw: Vec<u8>,
    files: Files,
}
impl Pack {
    fn prepare(w: &Workspace, ids: &[String]) -> Result<Self> {
        for group in ["events", "receipts", "batches"] {
            if !staging::regular(&w.dir.join(group), true) {
                return Err(damaged());
            }
        }
        let used = AtomicUsize::new(0);
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(1));
        let parts = groups(ids, |chunk| {
            let mut bundle = Bundle {
                data: Vec::with_capacity(chunk.len() * 5),
                used: &used,
            };
            bundle.collect(w, chunk)?;
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            for (name, contents) in &bundle.data {
                zip.start_file(name, options).map_err(|_| damaged())?;
                zip.write_all(contents)?;
            }
            Ok((
                bundle.data,
                zip.finish_into_readable().map_err(|_| damaged())?,
            ))
        })?;
        let mut files = Vec::with_capacity(ids.len() * 5);
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        if let Some(prior) = &w.head.archive.last {
            zip.start_file(format!("prior-{prior}"), options)
                .map_err(|_| damaged())?;
        }
        for (entries, part) in parts {
            files.extend(entries);
            zip.merge_archive(part).map_err(|_| damaged())?;
        }
        let raw = zip.finish().map_err(|_| damaged())?.into_inner();
        let id = hash(&raw);
        if location(&w.dir, &id)?.try_exists()? {
            return Err(damaged());
        }
        Ok(Self { id, raw, files })
    }
    pub(super) fn install(&self, dir: &Path) -> Result<()> {
        let path = location(dir, &self.id)?;
        if path.try_exists()? {
            return Err(damaged());
        }
        transaction::write(dir, &path, &self.raw)?;
        let mut archive = checked(dir, &self.id)?;
        let mut found = Vec::new();
        for (name, expected) in &self.files {
            found.clear();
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
        groups(&self.files, |files| {
            for (key, value) in files {
                retire_one(dir, key, value)?;
            }
            Ok(())
        })?;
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
    if !staging::regular(&parent, true) {
        return Err(damaged());
    }
    let (file, len) = match source_file(&path) {
        Err(_) if !path.try_exists()? => return Ok(()),
        other => other?,
    };
    let mut original = Vec::with_capacity(data.len());
    if len != data.len() as u64 {
        return Err(damaged());
    }
    file.take(len + 1).read_to_end(&mut original)?;
    if original != data {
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

// 拒绝与导出不改变 seq。共用一套有上限的分页存储，保留旧文件名便于故障排查。
// 读者只跟随登记表。中断留下的未提交页不能提供回执，缺页不能视为首次提交。
const PAGE_LIMIT: usize = 64 << 10;
const REGISTER: &str = "rejections.json";
type Pages = std::collections::BTreeMap<String, (String, usize)>;
struct ReceiptPage {
    pages: Pages,
    prefix: String,
    items: Vec<Receipt>,
}
fn corrupt() -> Fault {
    err(
        "DAMAGED",
        "回执页或登记表缺失、损坏，请从同一份工作区备份恢复",
    )
}
fn rejection_path(dir: &Path, id: &str) -> Result<PathBuf> {
    if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(corrupt());
    }
    Ok(dir.join("receipts").join(format!("rejected-{id}.zlib")))
}
const NEXT: &str = ".rejections.next";
const SEAL: &str = "rejections.head";
const MAX_REGISTER: usize = 16 << 20;

pub(super) fn pending(dir: &Path) -> Result<bool> {
    Ok(dir.join(NEXT).try_exists()?)
}

fn register_bytes(path: &Path) -> Result<Vec<u8>> {
    if !staging::regular(path, false) {
        return Err(corrupt());
    }
    bytes(path, MAX_REGISTER).map_err(|_| corrupt())
}

impl Workspace {
    // 登记表不能靠自己的摘要识别同一工作区的旧备份。独立的 head 是这笔操作的提交点。
    pub(super) fn register_pages(&self, pages: &Pages) -> Result<()> {
        let data =
            serde_json::to_vec(&(&self.head.workspace_id, pages)).map_err(|e| e.to_string())?;
        if data.len() > MAX_REGISTER {
            return Err(err("LIMIT", "回执登记表已满"));
        }
        let next = self.dir.join(NEXT);
        transaction::write(&self.dir, &next, &data)?;
        transaction::write(&self.dir, &self.dir.join(SEAL), hash(&data).as_bytes())?;
        Ok(svoxel::replace_file(&next, &self.dir.join(REGISTER))?)
    }

    fn seal(&self) -> Result<Vec<u8>> {
        let path = self.dir.join(SEAL);
        if !staging::regular(&path, false) {
            return Err(corrupt());
        }
        bytes(&path, 64).map_err(|_| corrupt())
    }

    // 只在写锁内收尾。切换前中断保留旧表，切换后中断按已提交摘要安装新表。
    pub(super) fn recover_register(&self) -> Result<()> {
        let next = self.dir.join(NEXT);
        if !next.try_exists()? {
            return Ok(());
        }
        let raw = register_bytes(&next)?;
        let (workspace, _): (String, Pages) =
            serde_json::from_slice(&raw).map_err(|_| corrupt())?;
        if workspace != self.head.workspace_id {
            return Err(corrupt());
        }
        if self.seal()? == hash(&raw).as_bytes() {
            svoxel::replace_file(&next, &self.dir.join(REGISTER))?;
        } else {
            self.pages()?;
            fs::remove_file(next)?;
        }
        Ok(())
    }

    fn pages(&self) -> Result<Pages> {
        if !staging::regular(&self.dir.join("receipts"), true) {
            return Err(corrupt());
        }
        let raw = register_bytes(&self.dir.join(REGISTER))?;
        if self.seal()? != hash(&raw).as_bytes() {
            return Err(corrupt());
        }
        let (workspace, pages): (String, Pages) =
            serde_json::from_slice(&raw).map_err(|_| corrupt())?;
        if workspace != self.head.workspace_id {
            return Err(corrupt());
        }
        Ok(pages)
    }
    fn receipt_page(&self, id: &str, pages: Pages) -> Result<ReceiptPage> {
        let key = hash(id.as_bytes());
        for i in 1..=key.len() {
            let prefix = key[..i].to_string();
            let Some((sum, size)) = pages.get(&prefix) else {
                return Ok(ReceiptPage {
                    pages,
                    prefix,
                    items: Vec::new(),
                });
            };
            let path = rejection_path(&self.dir, sum)?;
            let (file, len) = source_file(&path).map_err(|_| corrupt())?;
            if *size > MAX_BATCH_BYTES || len > MAX_BATCH_BYTES as u64 {
                return Err(corrupt());
            }
            let mut data = Vec::with_capacity(len as usize);
            file.take(len + 1)
                .read_to_end(&mut data)
                .map_err(|_| corrupt())?;
            if hash(&data) != *sum {
                return Err(corrupt());
            }
            let mut decoder = flate2::Decompress::new(true);
            let mut raw = Vec::with_capacity(size + 1);
            let status = decoder
                .decompress_vec(&data, &mut raw, flate2::FlushDecompress::Finish)
                .map_err(|_| corrupt())?;
            if status != flate2::Status::StreamEnd
                || decoder.total_in() != len
                || raw.len() != *size
            {
                return Err(corrupt());
            }
            let items: Vec<Receipt> = serde_json::from_slice(&raw).map_err(|_| corrupt())?;
            if items.is_empty()
                || items.len() > 64
                || items.iter().any(|r| {
                    !hash(r.id.as_bytes()).starts_with(&prefix)
                        || !r.belongs_to(&self.head.workspace_id)
                        || (r.reply["ok"] == true && !r.reply["destination"].is_string())
                })
            {
                return Err(corrupt());
            }
            if (items.len() < 64 && raw.len() < PAGE_LIMIT) || items.iter().any(|r| r.id == id) {
                return Ok(ReceiptPage {
                    pages,
                    prefix,
                    items,
                });
            }
        }
        Err(err("LIMIT", "回执页容量不足"))
    }
    pub(super) fn aux_receipt(&self, id: &str) -> Result<Option<Receipt>> {
        // 预读没有写锁。并发写者切换登记表、回收旧页时，重读当前登记表。
        let page = self
            .receipt_page(id, self.pages()?)
            .or_else(|_| self.receipt_page(id, self.pages()?))?;
        Ok(page.items.into_iter().find(|r| r.id == id))
    }
    pub(super) fn store_aux(&self, r: Receipt) -> Result<()> {
        let mut page = self.receipt_page(&r.id, self.pages()?)?;
        page.items.push(r);
        let raw = serde_json::to_vec(&page.items).map_err(|e| e.to_string())?;
        if raw.len() > MAX_BATCH_BYTES {
            return Err(err("LIMIT", "单组回执过大"));
        }
        let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        out.write_all(&raw)?;
        let data = out.finish()?;
        let sum = hash(&data);
        let dest = rejection_path(&self.dir, &sum)?;
        let old = page.pages.insert(page.prefix, (sum, raw.len()));
        if dest.try_exists()? {
            if !staging::regular(&dest, false) || bytes(&dest, data.len())? != data {
                return Err(corrupt());
            }
        } else {
            transaction::write(&self.dir, &dest, &data)?;
        }
        self.register_pages(&page.pages)?;
        if let Some((prior, _)) = old {
            let path = rejection_path(&self.dir, &prior)?;
            if staging::regular(&path, false) {
                let _ = fs::remove_file(path);
            }
        }
        Ok(())
    }

    pub(super) fn check_archive(&self) -> Result<()> {
        if let Some(last) = &self.head.archive.last {
            INDEX.with(|c| c.borrow_mut().refresh(self, last))?;
        }
        Ok(())
    }
    pub(super) fn archived_receipt(&self, id: &str) -> Result<Option<Receipt>> {
        let Some(latest) = &self.head.archive.last else {
            return Ok(None);
        };
        INDEX.with(|c| c.borrow_mut().find(self, latest, &hash(id.as_bytes())))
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
                let pack = Pack::prepare(old, &ids).ok()?;
                a.last = Some(pack.id.clone());
                a.tail += 1;
                if a.tail == STRIDE {
                    if a.anchors.len() == MAX_ANCHORS {
                        a.anchors.remove(0);
                    }
                    a.anchors.push(pack.id.clone());
                    a.tail = 0;
                }
                return Some(pack);
            }
        }
        None
    }
}
