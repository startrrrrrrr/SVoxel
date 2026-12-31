//! 同机共享精修。先写不可变候选、必要的检查点及操作记录，最后只切换 state.json。
//! 窗口和请求都走此入口。锁只保护当前工作区的发布，不跨越用户交互或体素编码。
pub(crate) mod archive;
mod channel;
pub mod presence;
pub use channel::{connect, session};
mod geometry;
mod history;
pub(crate) use geometry::open_piece;
use history::History;
mod query;
mod replay;
mod request;
mod staging;
mod transaction;
use crate::{
    editor::{Area, Bounds, Counts, Edit, Lock, AIR},
    scene::Scene,
};
pub use request::run;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use svoxel::pair::{self, Pair};
use svoxel::sha256 as hash;
pub type Result<T> = std::result::Result<T, Fault>;
#[derive(Debug)]
pub struct Fault {
    pub code: &'static str,
    pub message: String,
    pub details: Value,
}
impl From<String> for Fault {
    fn from(s: String) -> Self {
        err("INVALID", s)
    }
}
impl From<std::io::Error> for Fault {
    fn from(e: std::io::Error) -> Self {
        err("IO", e.to_string())
    }
}
fn err(code: &'static str, s: impl Into<String>) -> Fault {
    Fault {
        code,
        message: s.into(),
        details: Value::Null,
    }
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}
fn key() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "{:x}-{:x}-{:x}",
        now(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
fn child(p: &Path, name: &str) -> Result<PathBuf> {
    if name.is_empty()
        || name.len() > 120
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(err("DAMAGED", "工作区记录引用无效"));
    }
    Ok(p.join(name))
}
fn bytes(p: &Path, limit: usize) -> Result<Vec<u8>> {
    let mut v = Vec::new();
    File::open(p)?.take(limit as u64 + 1).read_to_end(&mut v)?;
    if v.len() > limit {
        return Err(err("LIMIT", "输入文件过大"));
    }
    Ok(v)
}
fn read_base(p: &Path) -> Result<(Pair, [String; 2])> {
    let a = bytes(&p.join("building.schem"), 96 << 20)?;
    let b = bytes(&p.join("building.regions.json"), 128 << 20)?;
    let pair = pair::open(&a, &b)?;
    Ok((pair, [hash(&a), hash(&b)]))
}

// 空白工作区只持久化建筑标识，第一次保留前支持选区、锁区和预览。
fn read_initial(base: &Path) -> Result<(Pair, [String; 2])> {
    let marker = base.join("blank.json");
    if !marker.try_exists()? {
        return read_base(base);
    }
    let bytes = bytes(&marker, 512)?;
    let id: String = serde_json::from_slice(&bytes).map_err(|_| err("DAMAGED", "空白底稿损坏"))?;
    Ok((blank(id), [hash(b"SVoxel.blank.v1"), hash(&bytes)]))
}
fn blank(id: String) -> Pair {
    Pair {
        info: pair::Regions {
            schema: "svoxel.regions.v1".into(),
            revision: "base".into(),
            pair_id: format!("{id}@base"),
            building_id: id,
            schematic_sha256: String::new(),
            size: [1; 3],
            schematic_offset: [0; 3],
            data_version: svoxel::DATA_VERSION,
            status: pair::Status::Unassigned,
            levels: vec![],
        },
        palette: vec![pair::Material {
            state: AIR.into(),
            rgb: [0; 3],
        }],
        data: vec![0],
        non_air: 0,
        enhanced: true,
        opening_warning: None,
    }
}
fn load<T: DeserializeOwned>(p: &Path) -> Result<T> {
    serde_json::from_slice(&bytes(p, 128 << 20)?)
        .map_err(|e| err("DAMAGED", format!("工作区数据无法解析，{e}")))
}
fn persist(path: &Path, b: &[u8]) -> Result<()> {
    let mut f = OpenOptions::new().create_new(true).write(true).open(path)?;
    if let Err(e) = f.write_all(b).and_then(|_| f.sync_all()) {
        drop(f);
        let _ = fs::remove_file(path);
        return Err(e.into());
    }
    Ok(())
}
fn store(path: &Path, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value).map_err(|e| err("SERIALIZE", e.to_string()))?;
    if bytes.len() > 128 << 20 {
        return Err(err("LIMIT", "工作区记录过大"));
    }
    let (_lease, tmp) =
        staging::Lease::auxiliary(path.parent().ok_or_else(|| err("IO", "状态目录无效"))?)?;
    let res = persist(&tmp, &bytes).and_then(|_| Ok(svoxel::replace_file(&tmp, path)?));
    if res.is_err() {
        let _ = fs::remove_file(tmp);
    }
    res
}
#[derive(Serialize, Deserialize, Clone)]
struct Receipt {
    id: String,
    fingerprint: String,
    reply: Value,
}
const FORMAT: &str = "svoxel.workspace.v4";

impl Receipt {
    fn belongs_to(&self, workspace: &str) -> bool {
        self.reply["workspace_id"] == workspace
            && self.reply["workspace_schema"] == FORMAT
            && self.reply["request_id"] == self.id
            && self.reply["ok"].is_boolean()
    }

    fn check(&self, workspace: &str, id: &str, fp: &str) -> Result<()> {
        if !self.belongs_to(workspace) || self.id != id {
            return Err(err(
                "DAMAGED",
                "回执不属于当前工作区或请求，请恢复同一份完整备份",
            ));
        }
        if self.fingerprint != fp {
            return Err(err("REQUEST_REUSED", "请求号已用于不同内容"));
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Head {
    schema: String,
    // 即使格式未变，也不允许其他发行版本重写此工作区。
    workbench_version: String,
    pub workspace_id: String,
    pub rev: u64,
    pub seq: u64,
    // 当前逻辑稿号。base 和完整修订位于 revisions，d- 开头的稿号由历史还原。
    pub snapshot: String,
    pub candidate_id: Option<String>,
    pub last_actor: String,
    pub last_action: String,
    pub source_pair: String,
    // 窗口另存时稿号会重建。绑定实际写入的两份字节，不能只比较方块数或导入前的稿号。
    pub base_sha256: [String; 2],
    // 新工作区要求版本匹配，旧工具不能跳过回执索引。
    #[serde(rename = "active_record")]
    pub record: String,
    archive: archive::Archive,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    actor: String,
    before: String,
    after: String,
    batch: Option<String>,
    diff: Option<Counts>,
    // 操作编号会被每份回执引用。完整校验值仅保存在历史中，保持外部编号简短。
    digest: String,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Ledger {
    // 绑定本次发布的全部头字段，包括归档尾指针和等候归档的事件。
    head_digest: String,
    pub locks: Vec<Lock>,
    pub grant: Option<Area>,
    pub undo: History,
    pub redo: History,
    pub candidate_actor: Option<String>,
    pub counts: Option<Counts>,
    last_diff: Option<Counts>,
    pub committed: usize,
    previous: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    discarded: Option<String>,
    receipt: Option<Receipt>,
}
impl Ledger {
    // 当目标是完整快照时无需重放，但其栈顶必须与下一次打开工作区时的检查一致。
    fn check_snapshot(&self, snapshot: &str) -> Result<()> {
        if self.undo.last().map_or("base", |s| &s.after) != snapshot {
            return Err(err("DAMAGED", "工作稿与撤销栈指向不同版本"));
        }
        if let Some(step) = self.undo.last() {
            step.check()?;
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct Batch {
    nonce: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    geometry: Option<geometry::Source>,
    bounds: Bounds,
    changes: Vec<Edit>,
}
const MAX_BATCH_BYTES: usize = 128 << 20;

impl Batch {
    // 批次只保存一次。小笔保留原 JSON，较大批次只有在确实变小时才采用 gzip。
    fn encode(&self) -> Result<Vec<u8>> {
        use flate2::{write::GzEncoder, Compression};
        let data = serde_json::to_vec(self).map_err(|e| err("INVALID", e.to_string()))?;
        if data.len() > MAX_BATCH_BYTES {
            return Err(err("LIMIT", "展开后的批次过大，请分批"));
        }
        if data.len() >= 1024 {
            let mut z = GzEncoder::new(Vec::new(), Compression::default());
            z.write_all(&data)?;
            let encoded = z.finish()?;
            if encoded.len() < data.len() {
                return Ok(encoded);
            }
        }
        Ok(data)
    }

    fn decode(mut data: Vec<u8>, limit: usize) -> Result<(Self, usize)> {
        if data.starts_with(&[0x1f, 0x8b]) {
            let mut z = flate2::bufread::GzDecoder::new(data.as_slice());
            let mut plain = Vec::new();
            (&mut z)
                .take(limit as u64 + 1)
                .read_to_end(&mut plain)
                .map_err(|_| err("DAMAGED", "差异解压失败"))?;
            if !z.get_ref().is_empty() {
                return Err(err("DAMAGED", "批次尾部有额外数据"));
            }
            data = plain;
        }
        if data.len() > limit {
            return Err(err("LIMIT", "历史差异超过回放上限"));
        }
        let b = serde_json::from_slice(&data).map_err(|e| err("DAMAGED", e.to_string()))?;
        Ok((b, data.len()))
    }
}

pub enum Change {
    Preview(Bounds, Vec<Edit>),
    Geometry(Bounds, geometry::Source),
    Commit(String),
    Discard(String),
    History(bool, String),
    Protect(Area, bool),
    Unlock(usize),
    Grant(Option<Area>),
    Confirm,
}
impl Change {
    fn name(&self) -> &'static str {
        match self {
            Self::Preview(..) | Self::Geometry(..) => "preview",
            Self::Commit(_) => "commit",
            Self::Discard(_) => "discard",
            Self::History(true, _) => "redo",
            Self::History(false, _) => "undo",
            Self::Protect(..) => "lock",
            Self::Unlock(_) => "unlock",
            Self::Grant(_) => "grant",
            Self::Confirm => "confirm",
        }
    }
}
/// 锁外只生成这笔操作独占的临时文件。发布失败或同号重试提前返回时，
/// 回收自己的产物，不扫描目录，也不触碰别的进程或已发布的历史。
struct Prepared {
    path: PathBuf,
    target: PathBuf,
    pair: bool,
    published: bool,
    _lease: staging::Lease,
}

impl Prepared {
    fn batch(target: PathBuf, data: &[u8]) -> Result<Self> {
        let (_lease, path) = staging::Lease::reserve(
            target
                .parent()
                .ok_or_else(|| err("INVALID", "缺少批次目录"))?,
        )?;
        persist(&path, data)?;
        Ok(Self {
            path,
            target,
            pair: false,
            _lease,
            published: false,
        })
    }

    fn snapshot(dir: &Path, pair: &Pair) -> Result<(String, Self)> {
        let (_lease, path) = staging::Lease::reserve(dir)?;
        let pair_id = pair.save_copy(&path)?;
        // 交换文件对内部一致还不够。检查点也要与这笔历史所指的独立稿号相符。
        let id = format!("s-{}", hash(pair_id.as_bytes()));
        let target = dir.join(&id);
        Ok((
            id,
            Self {
                path,
                target,
                pair: true,
                _lease,
                published: false,
            },
        ))
    }

    fn install(&mut self) -> Result<()> {
        if self.target.try_exists()? {
            return Err(err("EXISTS", "发布位置已存在"));
        }
        fs::rename(&self.path, &self.target)?;
        std::mem::swap(&mut self.path, &mut self.target);
        Ok(())
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if self.published {
            return;
        }
        if self.pair {
            let _ = staging::remove_pair(&self.path);
        } else {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[derive(Clone)]
pub struct Workspace {
    pub dir: PathBuf,
    pub head: Head,
    pub book: Ledger,
}
impl Head {
    fn supported(&self) -> bool {
        self.schema == FORMAT && self.workbench_version == env!("CARGO_PKG_VERSION")
    }

    fn signature(&self) -> Result<String> {
        Ok(hash(&serde_json::to_vec(self).map_err(|e| e.to_string())?))
    }
}

const MOD_REFRESH: &str = "mods-refresh.json";
impl Workspace {
    // 信号独立于建筑版本，不记录进撤销栈。
    pub fn signal_mod_refresh(&self) -> Result<()> {
        store(&self.dir.join(MOD_REFRESH), &key())
    }
    pub fn peek(dir: &Path) -> Result<Head> {
        let data = bytes(&dir.join("state.json"), 1 << 20)?;
        match serde_json::from_slice::<Head>(&data) {
            Ok(h) if h.supported() => Ok(h),
            Err(_)
                if !serde_json::from_slice::<Value>(&data).is_ok_and(|v| {
                    v.get("record").is_some() && v.get("schema").is_none()
                        || v.get("schema").is_some_and(|s| s != FORMAT)
                }) =>
            {
                Err(err(
                    "DAMAGED",
                    "工作区头损坏或缺失必填字段，请从完整备份恢复",
                ))
            }
            _ => Err(err(
                "UNSUPPORTED_WORKSPACE",
                "工作区格式或工作台版本不匹配。请使用同稿的 .schem 与 .regions.json 创建新工作区。",
            )),
        }
    }
    pub fn open(dir: &Path) -> Result<Self> {
        let head = Self::peek(dir)?;
        let w = if transaction::pending(dir)? {
            let _lock = Self::guard(dir)?;
            Self::read_current(dir)?
        } else {
            Self::from_head(dir, head)?
        };
        w.reap_staging();
        Ok(w)
    }
    fn read_current(dir: &Path) -> Result<Self> {
        Self::from_head(dir, Self::peek(dir)?)
    }
    pub fn from_head(dir: &Path, head: Head) -> Result<Self> {
        let book: Ledger = load(&child(&dir.join("events"), &head.record)?)?;
        if book.head_digest != head.signature()? {
            return Err(err("DAMAGED", "工作区头与事件不匹配，归档和历史保持原样"));
        }
        book.undo.validate()?;
        book.redo.validate()?;
        book.check_snapshot(&head.snapshot)?;
        for area in book.locks.iter().map(|l| &l.area).chain(book.grant.iter()) {
            area.bounds.validate()?;
        }
        if head.candidate_id.is_some() != book.candidate_actor.is_some() {
            return Err(err("DAMAGED", "候选与操作记录不一致"));
        }
        Ok(Self {
            dir: dir.to_path_buf(),
            head,
            book,
        })
    }
    fn guard(dir: &Path) -> Result<File> {
        let f = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("writer.lock"))?;
        let start = std::time::Instant::now();
        loop {
            match f.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
                Err(std::fs::TryLockError::WouldBlock)
                    if start.elapsed() < std::time::Duration::from_secs(4) =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(10))
                }
                Err(_) => return Err(err("BUSY", "工作区写入繁忙，当前操作未提交，请稍后重试")),
            }
        }
        if transaction::pending(dir)? {
            transaction::recover(&Self::read_current(dir)?)?;
        }
        Ok(f)
    }
    fn receipt_path(dir: &Path, id: &str) -> PathBuf {
        dir.join("receipts").join(hash(id.as_bytes()))
    }
    fn export_intent(dir: &Path, id: &str) -> PathBuf {
        dir.join("receipts")
            .join(format!(".export-{}", hash(id.as_bytes())))
    }
    // AI 事件本身即为请求号索引。人工事件保留随机编号，归档后仍按 ZIP 链定位。
    fn bind_request(&mut self, req: Option<(&str, &str)>, reply: &mut Value) {
        if let Some((id, fp)) = req {
            self.head.record = Self::event_id(id);
            reply["request_id"] = json!(id);
            self.book.receipt = Some(Receipt {
                id: id.into(),
                fingerprint: fp.into(),
                reply: reply.clone(),
            });
        }
    }
    fn event_id(id: &str) -> String {
        format!("q-{}", hash(id.as_bytes()))
    }

    // 历史回执可以早于当前稿。只比较身份和内容，不能把历史序号当作当前状态。
    fn receipt(&self, id: &str, fp: &str) -> Result<Option<Value>> {
        let path = Self::receipt_path(&self.dir, id);
        let r = if path.try_exists()? {
            load(&path)?
        } else if let Some(r) = self.book.receipt.as_ref().filter(|r| r.id == id) {
            r.clone()
        } else if let Some(r) = self.archived_receipt(id)? {
            r
        } else if let Some(r) = self.aux_receipt(id)? {
            r
        } else {
            // 普通回执和导出凭据可能在无锁预读期间切换，真正提交前还会在锁内复查。
            let intent = Self::export_intent(&self.dir, id);
            if !intent.try_exists()? {
                return Ok(None);
            }
            let r: Receipt = match load(&intent) {
                Ok(r) => r,
                Err(_) if path.try_exists()? => load(&path)?,
                Err(e) => return Err(e),
            };
            r.check(&self.head.workspace_id, id, fp)?;
            let dest = Path::new(
                r.reply["destination"]
                    .as_str()
                    .ok_or_else(|| err("DAMAGED", "缺少导出路径"))?,
            );
            if !dest.try_exists()? {
                return Ok(None);
            }
            let (pair, sha) =
                read_base(dest).map_err(|_| err("DAMAGED", "未完成导出的文件对不可用"))?;
            if r.reply["exported_sha256"] != json!(sha)
                || r.reply["exported_pair_id"] != pair.info.pair_id
            {
                return Err(err("DAMAGED", "另存目标与原请求不一致，拒绝接管"));
            }
            return Ok(Some(r.reply));
        };
        r.check(&self.head.workspace_id, id, fp)?;
        Ok(Some(r.reply))
    }

    // 只在持锁、完成事务恢复后检查旧事件，避免把发布中的文件误判为回执丢失。
    fn locked_receipt(&self, id: &str, fp: &str) -> Result<Option<Value>> {
        if let Some(reply) = self.receipt(id, fp)? {
            return Ok(Some(reply));
        }
        let event = self.dir.join("events").join(Self::event_id(id));
        if event.try_exists()? {
            let archived: Ledger = load(&event)?;
            if let Some(r) = archived.receipt {
                r.check(&self.head.workspace_id, id, fp)?;
            }
            // 旧事件不是当前头直接核验过的事件。无法核实原回执时不凭它伪造成功。
            return Err(err("DAMAGED", "已提交的请求缺少原始回执，请从完整备份恢复"));
        }
        Ok(None)
    }
    fn check_head(&self, next: &Head) -> Result<()> {
        if next != &self.head {
            return Err(err("STALE", "工作区已更新，请重读并确认候选和版本"));
        }
        Ok(())
    }
    // 事务摘要和落盘使用同一份序列化结果，避免两次构造历史记录。
    fn event_bytes(&mut self) -> Result<Vec<u8>> {
        self.book.head_digest = self.head.signature()?;
        Ok(serde_json::to_vec(&self.book).map_err(|e| e.to_string())?)
    }
    fn publish(&self, bytes: &[u8]) -> Result<u64> {
        let event = child(&self.dir.join("events"), &self.head.record)?;
        if event.try_exists()? {
            return Err(err("EXISTS", "操作记录已存在"));
        }
        transaction::write(&self.dir, &event, bytes)?;
        if let Err(e) =
            transaction::store_locked(&self.dir, &self.dir.join("state.json"), &self.head)
        {
            let _ = fs::remove_file(&event);
            return Err(e);
        }
        Ok(now())
    }
    fn flush_receipt(&self) -> Result<()> {
        if let Some(r) = &self.book.receipt {
            let p = Self::receipt_path(&self.dir, &r.id);
            if !p.try_exists()? {
                transaction::store_locked(&self.dir, &p, r)?
            }
        }
        Ok(())
    }
    pub fn info(&self) -> Value {
        json!({"ok":true,"workspace_id":self.head.workspace_id,"rev":self.head.rev,"seq":self.head.seq,
            "workspace_schema":FORMAT,"workbench_version":self.head.workbench_version,"base_binding":"sha256","pair_id":self.head.source_pair,"candidate_id":self.head.candidate_id,"candidate_actor":self.book.candidate_actor,
            "diff":self.book.counts,"last_diff":self.book.last_diff,"committed_non_air":self.book.committed,"last_actor":self.head.last_actor,"last_action":self.head.last_action,
            "undo_id":self.book.undo.last().map(|s|&s.id),"redo_id":self.book.redo.last().map(|s|&s.id),
            "access":if self.book.grant.is_some(){"scoped"}else{"preview_only"}})
    }
    pub fn create_blank(dir: &Path, req: Option<(&str, &str)>) -> Result<Value> {
        Ok(Self::create(dir, &blank(key()), vec![], None, req)?.1)
    }

    pub fn create(
        dir: &Path,
        pair: &Pair,
        locks: Vec<Lock>,
        source: Option<(&[u8], &[u8])>,
        req: Option<(&str, &str)>,
    ) -> Result<(Self, Value)> {
        let parent = Pair::check_destination(dir)?;
        if dir.try_exists()? {
            if dir.join("state.json").is_file() {
                let w = Self::open(dir)?;
                if let Some((id, fp)) = req {
                    if let Some(r) = w.receipt(id, fp)? {
                        return Ok((w, r));
                    }
                }
                return Err(err("EXISTS", "此工作区已存在，请打开原工作区或使用新目录"));
            }
            if !staging::regular(dir, true) || fs::read_dir(dir)?.next().is_some() {
                return Err(err("EXISTS", "请选择新目录或空目录"));
            }
        }
        // 先在同一父目录完整写入并回读，最后一次改名才让窗口和其他进程看到工作区。
        let dest = dir;
        let draft = staging::Initial::new(parent)?;
        let dir = draft.path();
        for part in ["events", "revisions", "batches", "receipts"] {
            fs::create_dir(dir.join(part))?
        }
        let base = dir.join("revisions/base");
        if pair.non_air == 0 && source.is_none() {
            // 空白底稿仅用于工作区，绝不产生空投影，也不在模型中插入占位方块。
            fs::create_dir(&base)?;
            persist(
                &base.join("blank.json"),
                &serde_json::to_vec(&pair.info.building_id).map_err(|e| e.to_string())?,
            )?;
        } else if let Some((a, b)) = source {
            fs::create_dir(&base)?;
            persist(&base.join("building.schem"), a)?;
            persist(&base.join("building.regions.json"), b)?;
        } else {
            pair.save_copy(&base)?;
        }
        let (copied, digests) = read_initial(&base)?;
        if copied.non_air != pair.non_air
            || source.is_some_and(|(a, b)| digests != [hash(a), hash(b)])
        {
            return Err(err("DAMAGED", "工作区初始化校验失败"));
        }
        let mut w = Self {
            dir: dir.to_path_buf(),
            head: Head {
                schema: FORMAT.into(),
                workbench_version: env!("CARGO_PKG_VERSION").into(),
                workspace_id: key(),
                rev: 0,
                seq: 0,
                snapshot: "base".into(),
                candidate_id: None,
                last_actor: if req.is_some() { "ai" } else { "human" }.into(),
                last_action: if pair.non_air == 0 {
                    "open_blank"
                } else {
                    "open_pair"
                }
                .into(),
                source_pair: pair.info.pair_id.clone(),
                base_sha256: digests,
                record: key(),
                archive: Default::default(),
            },
            book: Ledger {
                locks,
                committed: pair.non_air,
                ..Default::default()
            },
        };
        let mut reply = w.info();
        reply["workspace"] = json!(dest);
        w.bind_request(req, &mut reply);
        w.register_pages(&Default::default())?;
        let event = w.event_bytes()?;
        w.publish(&event)?;
        draft.publish(dest)?;
        w.dir = dest.to_owned();
        Ok((w, reply))
    }
    fn committed(&self) -> Result<(Pair, replay::Span)> {
        let (pair, span) = self.restore()?;
        if pair.non_air != self.book.committed {
            return Err(err("DAMAGED", "工作稿方块数不一致"));
        }
        Ok((pair, span))
    }
    fn pair(&self) -> Result<Pair> {
        Ok(self.committed()?.0)
    }
    fn load_batch(&self, id: &str, limit: usize) -> Result<(Batch, usize)> {
        let data = bytes(&child(&self.dir.join("batches"), id)?, limit)?;
        if id != format!("c-{}", hash(&data)) {
            return Err(err("DAMAGED", "候选内容与编号不符，拒绝继续处理"));
        }
        Batch::decode(data, limit)
    }
    fn batch(&self, id: &str) -> Result<Batch> {
        Ok(self.load_batch(id, MAX_BATCH_BYTES)?.0)
    }
    fn editable(&self) -> Result<(Scene, replay::Span)> {
        let (pair, span) = self.committed()?;
        let mut s = Scene::data(pair);
        s.edit.locks = self.book.locks.clone();
        s.edit.revision = self.head.rev;
        Ok((s, span))
    }
    pub fn scene(&self, candidate: Option<&str>) -> Result<Scene> {
        let mut s = self.data_scene(candidate)?;
        s.build_mesh();
        Ok(s)
    }
    fn data_scene(&self, candidate: Option<&str>) -> Result<Scene> {
        let (mut s, _) = self.editable()?;
        if let Some(id) = candidate {
            self.match_id(id)?;
            let b = self.batch(id)?;
            s.preview(b.bounds, b.changes)?;
        }
        Ok(s)
    }
    fn match_id(&self, id: &str) -> Result<()> {
        if self.head.candidate_id.as_deref() != Some(id) {
            return Err(err("CANDIDATE", "候选号不同或已处理，请重新读取"));
        }
        Ok(())
    }

    /// 同一份已提交快照上，候选出现和消失都可复用视口的体素与区块缓存。
    pub fn refresh_candidate(&self, s: &mut Scene) -> Result<()> {
        match &self.head.candidate_id {
            Some(id) => {
                let b = self.batch(id)?;
                s.preview(b.bounds, b.changes)?;
            }
            None if s.edit.pending() => s.discard()?,
            _ => (),
        }
        s.edit.revision = self.head.rev;
        Ok(())
    }

    fn require_grant(&self) -> Result<&Area> {
        self.book
            .grant
            .as_ref()
            .ok_or_else(|| err("FORBIDDEN", "AI 仅有预览权限，需在工作台复核或显式授权范围"))
    }
    // 记录可用于定位的前几处冲突，M2 还会核对新状态、体积和空建筑。
    fn verify(&self, pair: &Pair, b: &Batch, reverse: bool, scoped: bool) -> Result<()> {
        let grant = if scoped {
            Some(self.require_grant()?)
        } else {
            None
        };
        let mut seen = std::collections::HashSet::new();
        let mut total = 0;
        let mut examples = vec![];
        for e in &b.changes {
            let p = e.at;
            let current = pair.at(p).unwrap_or(AIR);
            let reason = if !seen.insert(p) {
                "duplicate"
            } else if current != if reverse { &e.after } else { &e.before } {
                "before"
            } else if !b.bounds.contains(p) {
                "outside"
            } else if grant.is_some_and(|a| !a.contains(p)) {
                "grant"
            } else if let Some(l) = self
                .book
                .locks
                .iter()
                .find(|l| l.area.contains(p) != l.only)
            {
                if l.only {
                    "only"
                } else {
                    "protected"
                }
            } else {
                continue;
            };
            total += 1;
            if total <= 4 {
                examples.push(json!({"at":p,"current":current,"reason":reason}))
            }
        }
        if total > 0 {
            return Err(Fault {
                code: "CONFLICT",
                message: format!(
                    "整笔未写入，{total} 处冲突。首个位置 {}，原因 {}",
                    examples[0]["at"], examples[0]["reason"]
                ),
                details: json!({"conflict_count":total,"conflicts":examples}),
            });
        }
        Ok(())
    }
    fn commit_scene(
        &mut self,
        s: &Scene,
        batch: Option<String>,
        actor: &str,
        mut span: replay::Span,
        bytes: usize,
    ) -> Result<Option<Prepared>> {
        // 候选已经在 batches 内，普通提交只需引用它。阶段性快照仍走成对写入与回读。
        let (id, prepared) = if span.checkpoint(bytes) {
            let (id, copy) = Prepared::snapshot(&self.dir.join("revisions"), &s.pair)?;
            (id, Some(copy))
        } else {
            (format!("d-{}", key()), None)
        };
        self.book.last_diff = self.book.counts;
        let mut step = Step {
            id: format!("op-{}", key()),
            digest: String::new(),
            actor: actor.into(),
            before: self.head.snapshot.clone(),
            after: id.clone(),
            batch,
            diff: self.book.last_diff,
        };
        step.digest = step.signature()?;
        self.book.undo.push(step, &self.head.record)?;
        self.book.redo = History::default();
        self.head.snapshot = id;
        self.book.committed = s.pair.non_air;
        Ok(prepared)
    }
    fn clear_candidate(&mut self) {
        self.head.candidate_id = None;
        self.book.candidate_actor = None;
        self.book.counts = None;
    }
    fn apply(&mut self, cmd: Change, ai: bool) -> Result<Option<Prepared>> {
        let mut staged = None;
        let actor = if ai { "ai" } else { "human" };
        let name = cmd.name();
        self.book.discarded = None;
        if self.head.candidate_id.is_some()
            && !matches!(
                cmd,
                Change::Commit(_) | Change::Discard(_) | Change::Grant(None)
            )
        {
            return Err(err("PENDING", "请先处理当前候选，不能覆盖"));
        }
        match cmd {
            Change::Preview(..) | Change::Geometry(..) => {
                let mut s = self.data_scene(None)?;
                let (bounds, edits, geometry) = match cmd {
                    Change::Preview(b, e) => (b, e, None),
                    Change::Geometry(b, source) => (b, source.diff(&s.pair, b)?, Some(source)),
                    _ => unreachable!(),
                };
                if edits.len() > crate::editor::MAX_EDITS {
                    return Err(err(
                        "LIMIT",
                        format!("单笔最多 {} 格，请分批提交", crate::editor::MAX_EDITS),
                    ));
                }
                bounds.validate()?;
                let mut b = Batch {
                    geometry,
                    nonce: key(),
                    bounds,
                    changes: edits,
                };
                self.verify(&s.pair, &b, false, false)?;
                let counts = s
                    .preview_diff(bounds, b.changes)?
                    .ok_or_else(|| err("NO_CHANGE", "选中范围没有实际变化"))?;
                b.changes = s.edit.changes(&s.pair)?;
                let bytes = b.encode()?;
                let id = format!("c-{}", hash(&bytes));
                staged = Some(Prepared::batch(
                    child(&self.dir.join("batches"), &id)?,
                    &bytes,
                )?);
                self.head.candidate_id = Some(id);
                self.book.candidate_actor = Some(actor.into());
                self.book.counts = Some(counts);
            }
            Change::Commit(id) => {
                self.match_id(&id)?;
                if ai && self.book.candidate_actor.as_deref() != Some("ai") {
                    return Err(err("FORBIDDEN", "AI 不能提交人工候选"));
                }
                let (mut s, span) = self.editable()?;
                let (b, bytes) = self.load_batch(&id, MAX_BATCH_BYTES)?;
                self.verify(&s.pair, &b, false, ai)?;
                if Some(s.preview(b.bounds, b.changes)?) != self.book.counts {
                    return Err(err("DAMAGED", "候选差异数量不符"));
                }
                s.accept()?;
                staged = self.commit_scene(&s, Some(id), actor, span, bytes)?;
                self.clear_candidate();
            }
            Change::Discard(id) => {
                self.match_id(&id)?;
                if ai && self.book.candidate_actor.as_deref() != Some("ai") {
                    return Err(err("FORBIDDEN", "AI 不能放弃人工候选"));
                }
                if self.head.last_action == "preview" {
                    self.book.discarded = Some(id);
                }
                self.clear_candidate();
            }
            Change::History(redo, target) => {
                // 当前稿的恢复需要完整的原撤销栈。先通过历史目标和权限校验。
                let step = (if redo {
                    &self.book.redo
                } else {
                    &self.book.undo
                })
                .last()
                .ok_or_else(|| err("HISTORY", "没有该历史操作"))?;
                step.check()?;
                if target != step.id
                    || self.head.snapshot != if redo { &step.before } else { &step.after }.as_str()
                {
                    return Err(err("HISTORY", "目标操作不在当前栈顶，请重新查看历史"));
                }
                if ai && step.actor != "ai" {
                    return Err(err("FORBIDDEN", "AI 无权撤销或重做人工操作"));
                }
                let pair = self.pair()?;
                let step = if redo {
                    self.book.redo.pop(&self.dir, true)?
                } else {
                    self.book.undo.pop(&self.dir, false)?
                };
                self.book.last_diff = step.diff.map(|mut d| {
                    if !redo {
                        std::mem::swap(&mut d.add, &mut d.remove)
                    }
                    d
                });
                if let Some(id) = &step.batch {
                    self.verify(&pair, &self.batch(id)?, !redo, ai)?;
                } else if ai {
                    return Err(err("FORBIDDEN", "分区确认需要人工处理"));
                }
                self.head.snapshot = if redo {
                    step.after.clone()
                } else {
                    step.before.clone()
                };
                if redo {
                    self.book.undo.push(step, &self.head.record)?
                } else {
                    self.book.redo.push(step, &self.head.record)?
                }
                // 发布索引前先恢复目标稿，缺失检查点或差异时原工作区不动。
                self.book.check_snapshot(&self.head.snapshot)?;
                let restored = self.restore()?.0;
                let delta = self.book.last_diff.unwrap_or_default();
                if pair
                    .non_air
                    .checked_add(delta.add)
                    .and_then(|n| n.checked_sub(delta.remove))
                    != Some(restored.non_air)
                {
                    return Err(err("DAMAGED", "回退目标方块数与历史不符"));
                }
                self.book.committed = restored.non_air;
            }
            Change::Confirm => {
                if ai {
                    return Err(err("FORBIDDEN", "需要人工确认"));
                }
                let (mut s, span) = self.editable()?;
                s.confirm_zones()?;
                staged = self.commit_scene(&s, None, actor, span, 0)?;
            }
            Change::Protect(area, only) => {
                if ai {
                    let g = self.require_grant()?;
                    if only
                        || g.tiles.is_some()
                        || !g.contains(area.bounds.min)
                        || !g.contains(area.bounds.max)
                    {
                        return Err(err("FORBIDDEN", "只能在已授权的长方体内增加保护区"));
                    }
                }
                let mut ed = crate::editor::Editor::default();
                ed.locks = std::mem::take(&mut self.book.locks);
                ed.area = Some(area);
                ed.set_lock(only)?;
                self.book.locks = ed.locks;
            }
            Change::Unlock(i) => {
                if ai {
                    return Err(err("FORBIDDEN", "只能由窗口解除锁区"));
                }
                if i >= self.book.locks.len() {
                    return Err(err("STALE", "锁区已变化"));
                }
                self.book.locks.remove(i);
            }
            Change::Grant(a) => {
                if ai {
                    return Err(err("FORBIDDEN", "只能由窗口授权"));
                }
                self.book.grant = a;
            }
        }
        self.head.seq = self
            .head
            .seq
            .checked_add(1)
            .ok_or_else(|| err("LIMIT", "工作区序号超限"))?;
        if !matches!(name, "preview" | "discard") {
            self.head.rev = self
                .head
                .rev
                .checked_add(1)
                .ok_or_else(|| err("LIMIT", "工作区版本超限"))?
        }
        self.head.last_actor = actor.into();
        self.head.last_action = name.into();
        self.book.previous = Some(std::mem::replace(&mut self.head.record, key()));
        self.book.receipt = None;
        Ok(staged)
    }
    // req 只能由命令入口创建；窗口保留本地已显示的 seq，避免误批后来替换的候选。
    fn mutate(&self, cmd: Change, req: Option<(&str, &str)>) -> Result<Value> {
        let mut next = self.clone();
        if req.is_none() {
            self.reap_staging();
        }
        let mut staged = next.apply(cmd, req.is_some())?;
        let mut reply = next.info();
        next.bind_request(req, &mut reply);
        let _lock = Self::guard(&self.dir)?;
        let current = Self::read_current(&self.dir)?;
        if let Some((id, fp)) = req {
            if let Some(reply) = current.locked_receipt(id, fp)? {
                return Ok(reply);
            }
        }
        self.check_head(&current.head)?;
        current.check_archive()?;
        self.flush_receipt()?;
        let stamp = next.publish_edit(self, staged.as_mut())?;
        // 在持锁期间补记索引改名完成的时刻。若此时中断，事件内仍有完整业务回执。
        if let Some(r) = next.book.receipt.as_mut() {
            r.reply["published_ns"] = json!(stamp.to_string());
            if transaction::store_locked(&self.dir, &Self::receipt_path(&self.dir, &r.id), r)
                .is_ok()
            {
                return Ok(r.reply.clone());
            }
        }
        Ok(reply)
    }
    pub fn human(&self, change: Change) -> Result<()> {
        self.mutate(change, None).map(drop)
    }
    pub fn export(&self, dest: &Path) -> Result<String> {
        let copy = self.pair()?.prepare_copy(dest)?;
        let _guard = Self::guard(&self.dir)?;
        self.check_head(&Self::peek(&self.dir)?)?;
        Ok(copy.publish()?)
    }
}
