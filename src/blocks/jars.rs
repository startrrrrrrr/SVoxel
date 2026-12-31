//! 只在 JAR 里读取资源，永不解压到磁盘、加载类或执行模组。
use super::*;
use std::{
    fs::{self, File},
    io::{BufReader, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};
use zip::{read::ZipArchiveMetadata, ZipArchive};

type Stamp = (u64, Option<SystemTime>, Option<SystemTime>);
type Entry = (PathBuf, Stamp);
fn stamp(meta: &fs::Metadata) -> Stamp {
    (meta.len(), meta.modified().ok(), meta.created().ok())
}

// Windows 替换同名文件时要求目标未被占用。只保留目录，在读取资源时短暂打开文件。
pub(super) struct Archive {
    path: PathBuf,
    stamp: Stamp,
    revision: Option<Revision>,
    ids: Vec<String>,
    rejected: Vec<String>,
    directory: Arc<ZipArchiveMetadata>,
    entries: BTreeMap<String, usize>,
}
const JSON_LIMIT: u64 = 1024 * 1024;
const PNG_LIMIT: u64 = 4 * 1024 * 1024;

// 复制工具可能还原修改时间。通知到达后，再核对卷、文件编号和文件系统的变更时间。
// 无法证明是同一份内容时不复用。手动刷新始终重读，缓存不持有打开的 JAR。
type Revision = (u32, u32, u32, i64);
#[cfg(windows)]
fn revision(f: &File) -> Option<Revision> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileBasicInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
        BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO,
    };
    let mut basic = FILE_BASIC_INFO::default();
    let mut id = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: 文件句柄在两个同步调用期间有效，输出缓冲区类型与声明的长度一致。
    let valid = unsafe {
        GetFileInformationByHandle(f.as_raw_handle(), &mut id) != 0
            && GetFileInformationByHandleEx(
                f.as_raw_handle(),
                FileBasicInfo,
                std::ptr::from_mut(&mut basic).cast(),
                std::mem::size_of_val(&basic) as u32,
            ) != 0
    };
    (valid && basic.ChangeTime != 0).then_some((
        id.dwVolumeSerialNumber,
        id.nFileIndexHigh,
        id.nFileIndexLow,
        basic.ChangeTime,
    ))
}
#[cfg(not(windows))]
fn revision(_: &File) -> Option<Revision> {
    None
}

type Cache = BTreeMap<PathBuf, Arc<Archive>>;

#[derive(Default)]
pub(super) struct Catalog {
    pub(super) files: Vec<Entry>,
    pub(super) fault: Option<String>,
    blocked: Vec<PathBuf>,
    archives: Vec<(String, Arc<Archive>)>,
    declarations: usize,
    pub(super) ids: BTreeMap<String, Vec<usize>>,
    pub(super) warnings: Vec<String>,
    pub(super) sources: BTreeMap<String, usize>,
    colors: BTreeMap<String, [u8; 3]>,
    states: BTreeMap<String, Info>,
}

fn id_for_entry(entry: &str) -> Option<String> {
    let (ns, suffix) = entry.strip_prefix("assets/")?.split_once('/')?;
    if ns == "minecraft" {
        return None;
    }
    let name = suffix.strip_prefix("blockstates/")?.strip_suffix(".json")?;
    let id = format!("{ns}:{name}");
    valid_id(&id).then_some(id)
}
fn read_entry(z: &Archive, path: &str, limit: u64) -> Option<Vec<u8>> {
    let entry = z.directory.entry(*z.entries.get(path)?).ok()?;
    if !crate::output::plain_path(&z.path, false).ok()? {
        return None;
    }
    let source = File::open(&z.path).ok()?;
    if stamp(&source.metadata().ok()?) != z.stamp {
        return None;
    }
    let mut reader = BufReader::new(source);
    let file = entry.with_reader(&mut reader, Default::default()).ok()?;
    if file.size() > limit || file.compressed_size() > limit * 2 || !file.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

impl Archive {
    fn open(path: &Path, file: File, stamp: Stamp, revision: Option<Revision>) -> Result<Self> {
        let mut z = ZipArchive::new(BufReader::new(file)).map_err(|e| e.to_string())?;
        if z.len() > 250_000 {
            return Err("归档条目过多".into());
        }
        let mut entries = BTreeMap::new();
        let mut ids = Vec::new();
        let mut rejected = Vec::new();
        let mut budget = 128_u64 << 20;
        for i in 0..z.len() {
            let Some(Ok(s)) = z.name_for_index(i) else {
                continue;
            };
            if !s.starts_with("assets/") || !(s.ends_with(".json") || s.ends_with(".png")) {
                continue;
            }
            let id = id_for_entry(&s);
            if entries.insert(s.into_owned(), i).is_some() && id.is_some() {
                return Err("归档内有重复的方块状态路径".into());
            }
            let Some(id) = id else { continue };
            // 仅验证状态声明。共用打开的归档逐条限量解压，不在扫描时解码模型、贴图。
            let mut valid = || -> Result<()> {
                let entry = z.by_index(i).map_err(|e| e.to_string())?;
                if entry.size() > JSON_LIMIT
                    || entry.compressed_size() > JSON_LIMIT * 2
                    || !entry.is_file()
                {
                    return Err("方块状态资源不可读或超过大小限制".into());
                }
                let mut bytes = Vec::new();
                let read = entry.take(JSON_LIMIT + 1).read_to_end(&mut bytes);
                budget = budget.saturating_sub(bytes.len() as u64);
                read.map_err(|e| e.to_string())?;
                if bytes.len() as u64 > JSON_LIMIT {
                    return Err("方块状态资源超过大小限制".into());
                }
                let v: Value =
                    serde_json::from_slice(&bytes).map_err(|e| format!("无法解析方块状态，{e}"))?;
                select(&id, &v, &State::new())?;
                Ok(())
            };
            match valid() {
                Ok(()) => ids.push(id),
                Err(e) if rejected.len() < 64 => rejected.push(format!("{id}，{e}")),
                Err(_) => {}
            }
            if budget == 0 {
                return Err("方块状态解压总量达到 128 MiB 上限".into());
            }
        }
        Ok(Self {
            path: path.to_owned(),
            stamp,
            revision,
            ids,
            rejected,
            directory: z.metadata(),
            entries,
        })
    }
}

impl Catalog {
    // 检查阶段只枚举顶层文件元数据，不反复解压或丢弃材质缓存。
    pub(super) fn files(root: &Path) -> Result<Vec<Entry>> {
        let mut files = Vec::new();
        if !crate::output::plain_path(root, true).map_err(|e| e.to_string())? {
            return Ok(files);
        }
        for e in fs::read_dir(root).map_err(|e| e.to_string())? {
            let entry = e.map_err(|e| e.to_string())?;
            let p = entry.path();
            if p.extension().is_some_and(|v| v.eq_ignore_ascii_case("jar")) {
                let meta = entry.metadata().map_err(|e| e.to_string())?;
                files.push((p, stamp(&meta)));
                if files.len() > 1024 {
                    return Err("mods 中的 JAR 超过 1024 个".into());
                }
            }
        }
        files.sort_unstable();
        Ok(files)
    }

    // 复制期间文件可能被独占。只重试打不开的文件，恢复时再重建目录。
    pub(super) fn recovered(&self) -> bool {
        self.blocked
            .iter()
            .any(|p| crate::output::plain_path(p, false).unwrap_or(false) && File::open(p).is_ok())
    }
    pub(super) fn cache(&self) -> Cache {
        self.archives
            .iter()
            .map(|(_, a)| (a.path.clone(), a.clone()))
            .collect()
    }

    pub(super) fn scan(files: Vec<Entry>, cached: &Cache) -> Self {
        let mut data = Self::default();
        // 冷启动时最多四条读取通道。每条最多预读一个 JAR，按原目录顺序登记，
        // 所以重复 ID、总量限制和错误提示与串行一致。线程资源不足时由调用线程补读。
        let lanes = if cached.is_empty() && files.len() >= 8 {
            std::thread::available_parallelism().map_or(1, |n| n.get().min(4))
        } else {
            1
        };
        std::thread::scope(|scope| {
            let all = &files;
            let readers: Vec<_> = (1..lanes)
                .map(|lane| {
                    let (send, recv) = std::sync::mpsc::sync_channel(0);
                    std::thread::Builder::new()
                        .spawn_scoped(scope, move || {
                            for (p, _) in all.iter().skip(lane).step_by(lanes) {
                                let mut busy = false;
                                let row = Self::read(p, None, &mut busy);
                                if send.send((row, busy)).is_err() {
                                    break;
                                }
                            }
                        })
                        .ok()
                        .map(|_| recv)
                })
                .collect();
            for (i, (p, _)) in files.iter().enumerate() {
                let lane = i % lanes;
                let prefetched = lane
                    .checked_sub(1)
                    .and_then(|k| readers[k].as_ref())
                    .and_then(|rx| rx.recv().ok());
                let (row, busy) = prefetched.unwrap_or_else(|| {
                    let mut busy = false;
                    (Self::read(p, cached.get(p), &mut busy), busy)
                });
                if busy {
                    data.blocked.push(p.clone());
                }
                let filename = p.file_name().unwrap().to_string_lossy();
                if let Err(err) = row.and_then(|a| data.index(&filename, a)) {
                    data.warnings.push(format!("{filename} 已跳过，{err}"));
                }
            }
        });
        data.files = files;
        data
    }
    // 文件系统可能为同一次替换发送多个通知。全体归档都复用时保留现有 ID 表和颜色缓存。
    pub(super) fn unchanged(&self, cached: &Cache) -> bool {
        self.files.len() == cached.len()
            && self.archives.len() == cached.len()
            && self
                .archives
                .iter()
                .all(|(_, a)| cached.get(&a.path).is_some_and(|b| Arc::ptr_eq(a, b)))
    }

    pub(super) fn owners(&mut self) {
        // 每次按当前排序重算所有权。跨包贴图和解析状态不沿用旧的 owner 编号。
        for (n, (_, archive)) in self.archives.iter().enumerate() {
            for id in &archive.ids {
                self.ids.entry(id.clone()).or_default().push(n);
            }
        }
        for (id, owners) in &self.ids {
            if owners.len() > 1 && self.warnings.len() < 64 {
                self.warnings
                    .push(format!("{id} 有多个来源，须移除重复模组后再使用"))
            }
        }
    }
    fn read(p: &Path, cached: Option<&Arc<Archive>>, blocked: &mut bool) -> Result<Arc<Archive>> {
        if !crate::output::plain_path(p, false).map_err(|e| e.to_string())? {
            return Err("文件不可用".into());
        }
        let file = File::open(p).map_err(|e| {
            *blocked = true;
            e.to_string()
        })?;
        let stamp = stamp(&file.metadata().map_err(|e| e.to_string())?);
        if stamp.0 > 1024 * 1024 * 1024 {
            return Err("单个文件超过 1 GiB".into());
        }
        let token = revision(&file);
        let archive =
            match cached.filter(|a| token.is_some() && a.stamp == stamp && a.revision == token) {
                Some(a) => a.clone(),
                None => Arc::new(Archive::open(p, file, stamp, token)?),
            };
        Ok(archive)
    }

    fn index(&mut self, name: &str, archive: Arc<Archive>) -> Result<()> {
        if self.declarations + archive.ids.len() > 100_000 {
            return Err("方块资源过多".into());
        }
        for message in &archive.rejected {
            if self.warnings.len() >= 64 {
                break;
            }
            self.warnings
                .push(format!("{name} 已跳过无效方块，{message}"));
        }
        self.sources.insert(name.into(), archive.ids.len());
        // 缺少有效定义的包不参与 ID 竞争或贴图查询。
        if !archive.ids.is_empty() {
            self.declarations += archive.ids.len();
            self.archives.push((name.into(), archive));
        }
        Ok(())
    }
    fn resource(&mut self, owner: usize, path: &str, limit: u64) -> Option<Vec<u8>> {
        let own = &self.archives[owner].1;
        if own.entries.contains_key(path) {
            return read_entry(own, path, limit);
        }
        let mut found = None;
        for (i, (_, z)) in self.archives.iter().enumerate() {
            if z.entries.contains_key(path) && found.replace(i).is_some() {
                return None;
            }
        }
        read_entry(&self.archives[found?].1, path, limit)
    }
    fn texture(&mut self, owner: usize, model: &str) -> Option<(String, [u8; 3])> {
        let mut model = model.to_owned();
        let mut variables = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for _ in 0..12 {
            if !seen.insert(model.clone()) {
                break;
            }
            let Some(path) = asset(&model, "models", "json") else {
                break;
            };
            let Some(bytes) = self.resource(owner, &path, JSON_LIMIT) else {
                break;
            };
            let parsed: Value = serde_json::from_slice(&bytes).ok()?;
            if let Some(table) = parsed["textures"].as_object() {
                for (k, v) in table {
                    if let Some(v) = v.as_str() {
                        variables.entry(k.clone()).or_insert_with(|| v.to_owned());
                    }
                }
            }
            let Some(parent) = parsed["parent"].as_str() else {
                break;
            };
            model = parent.to_owned()
        }
        let primary = [
            "all", "side", "front", "texture", "wall", "top", "end", "particle",
        ];
        for k in primary
            .into_iter()
            .chain(variables.keys().map(String::as_str))
            .take(32)
        {
            let Some(mut v) = variables.get(k).map(String::as_str) else {
                continue;
            };
            for _ in 0..12 {
                let Some(key) = v.strip_prefix('#') else {
                    break;
                };
                let Some(other) = variables.get(key) else {
                    break;
                };
                v = other.as_str()
            }
            if let Some(t) = self.read_texture(owner, v) {
                return Some(t);
            }
        }
        None
    }

    fn read_texture(&mut self, owner: usize, texture: &str) -> Option<(String, [u8; 3])> {
        let path = asset(texture, "textures", "png")?;
        let key = format!("{owner}:{path}");
        if let Some(rgb) = self.colors.get(&key) {
            return Some((texture.into(), *rgb));
        }
        let rgb = preview::average(&self.resource(owner, &path, PNG_LIMIT)?)?;
        self.colors.insert(key, rgb);
        Some((texture.into(), rgb))
    }

    pub(super) fn inspect(&mut self, id: &str, p: &State) -> Result<Info> {
        let key = state_id(id, p);
        if let Some(info) = self.states.get(&key) {
            return Ok(info.clone());
        }
        let info = self.resolve(id, p)?;
        // 只缓存本次命令使用过的小定义。下一次启动会重新枚举 JAR。
        if self.states.len() < 2048 && info.properties.values().map(Vec::len).sum::<usize>() < 128 {
            self.states.insert(key, info.clone());
        }
        Ok(info)
    }

    fn resolve(&mut self, id: &str, p: &State) -> Result<Info> {
        let owners = self.ids.get(id).ok_or_else(|| {
            format!("未找到 {id} 的方块资源，请检查 EXE 同级 mods 目录和 --blocks 列表")
        })?;
        let &[owner] = owners.as_slice() else {
            let jars: Vec<_> = owners
                .iter()
                .map(|i| self.archives[*i].0.as_str())
                .collect();
            return Err(format!("{id} 来源冲突，涉及文件 {jars:?}"));
        };
        let (ns, name) = id.split_once(':').unwrap();
        let path = format!("assets/{ns}/blockstates/{name}.json");
        let bytes = read_entry(&self.archives[owner].1, &path, JSON_LIMIT)
            .ok_or_else(|| format!("{id} 方块状态资源不可读或超过大小限制"))?;
        let v: Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("{id} 无法解析方块状态，{e}"))?;
        let (props, model) = select(id, &v, p)?;
        let sample = model
            .and_then(|m| self.texture(owner, m))
            .or_else(|| self.read_texture(owner, &format!("{ns}:block/{name}")));
        let (texture, preview_rgb, basis) = match sample {
            Some((path, rgb)) => (Some(path), rgb, "texture_average"),
            None => (None, [155, 155, 155], "fallback"),
        };
        Ok(Info{id:id.into(),state:state_id(id,p),source:self.archives[owner].0.clone(),
        properties:props,defaults:None,preview_rgb,texture,basis,usable:true,
        note:Some("JAR 为静态资源声明，无法确认运行时注册、完整属性、默认方向或方块实体数据。仅写入明确指定的状态，预览采用代表色。".into())})
    }
}

fn resource(id: &str) -> Option<(&str, &str)> {
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    (ns.len() + path.len() < 256 && atom(ns) && path.split('/').all(atom)).then_some((ns, path))
}

fn asset(id: &str, kind: &str, ext: &str) -> Option<String> {
    let (ns, path) = resource(id)?;
    Some(format!("assets/{ns}/{kind}/{path}.{ext}"))
}

// 状态声明只验证引用形式，不要求模型和贴图与声明在同一个 JAR 中。
// 加权数组的每个分支都必须有模型，不能用首个可用分支掩盖其他坏数据。
fn model(v: &Value) -> Result<&str> {
    let choices = v.as_array().map_or(std::slice::from_ref(v), Vec::as_slice);
    let mut first = None;
    for choice in choices {
        let name = choice["model"]
            .as_str()
            .filter(|s| resource(s).is_some())
            .ok_or("缺少有效的模型引用")?;
        first.get_or_insert(name);
    }
    first.ok_or_else(|| "模型列表为空".into())
}

fn add_prop(props: &mut Props, k: &str, v: &str) -> Result<()> {
    if !atom(k) {
        return Err("方块属性名无效".into());
    }
    let values = props.entry(k.into()).or_default();
    for s in v.split('|') {
        if !atom(s) {
            return Err(format!("方块属性 {k} 的值无效"));
        }
        if !values.iter().any(|x| x == s) {
            values.push(s.into());
        }
    }
    Ok(())
}

// multipart 条件仅描述渲染，不从属性名称推断默认值。遍历所有分支以收集可见值。
fn condition(node: &Value, p: &State, props: &mut Props) -> Result<bool> {
    let mut ok = true;
    for (k, v) in node.as_object().ok_or("multipart 的 when 必须是对象")? {
        if matches!(k.as_str(), "OR" | "AND") {
            let clauses = v
                .as_array()
                .filter(|a| !a.is_empty())
                .ok_or("组合条件缺少子条件")?;
            let mut matches = k != "OR";
            for expr in clauses {
                let value = condition(expr, p, props)?;
                if k == "OR" {
                    matches |= value
                } else {
                    matches &= value
                }
            }
            ok &= matches;
        } else {
            let scalar;
            let text = match v {
                Value::String(s) => s.as_str(),
                Value::Bool(_) | Value::Number(_) => {
                    scalar = v.to_string();
                    &scalar
                }
                _ => return Err(format!("无效的 multipart 条件 {k}")),
            };
            let vals = text.strip_prefix('!').unwrap_or(text);
            add_prop(props, k, vals)?;
            if let Some(want) = p.get(k) {
                ok &= vals.split('|').any(|x| x == want) ^ text.starts_with('!');
            }
        }
    }
    Ok(ok)
}

fn select<'a>(id: &str, def: &'a Value, p: &State) -> Result<(Props, Option<&'a str>)> {
    let mut props = Props::new();
    let mut picked = None;
    if let Some(table) = def["variants"].as_object().filter(|x| !x.is_empty()) {
        let mut found = false;
        for (rule, v) in table {
            let mut ok = true;
            let choice = model(v)?;
            for part in rule.split(',').filter(|_| !rule.is_empty()) {
                let (k, val) = part
                    .split_once('=')
                    .ok_or_else(|| format!("{id} 变体规则非法"))?;
                add_prop(&mut props, k, val)?;
                if let Some(want) = p.get(k) {
                    ok &= val.split('|').any(|s| want == s)
                }
            }
            if ok {
                found = true;
                picked.get_or_insert(choice);
            }
        }
        validate(id, &props, p)?;
        if !found {
            return Err(format!("{id} 无匹配状态组合"));
        }
    } else if let Some(parts) = def["multipart"].as_array().filter(|x| !x.is_empty()) {
        for part in parts {
            let choice = model(&part["apply"])?;
            if part
                .get("when")
                .map(|v| condition(v, p, &mut props))
                .transpose()?
                .unwrap_or(true)
            {
                picked.get_or_insert(choice);
            }
        }
        validate(id, &props, p)?;
    } else {
        return Err(format!("{id} 没有可读取的 variants 或 multipart"));
    }
    Ok((props, picked))
}

/// 一批多选文件共用同一份已有 ID 集合，逐个预检时不重复扫描整个目录。
pub struct ModBatch {
    known: BTreeSet<String>,
    jars: usize,
}
impl ModBatch {
    pub fn begin() -> Result<Self> {
        refresh_mods(false)?;
        let current = mods()?;
        Ok(Self {
            known: current.ids.keys().cloned().collect(),
            jars: current.files.len(),
        })
    }

    /// 检查即将发布的临时副本，提交成功后才为本批下一项保留这些 ID。
    pub fn install(
        &mut self,
        staged: &Path,
        publish: impl FnOnce() -> Result<()>,
    ) -> Result<usize> {
        if self.jars >= 1024 {
            return Err("mods 中的 JAR 已达到 1024 个".into());
        }
        let mut one = Catalog::default();
        let a = Catalog::read(staged, None, &mut false)?;
        one.index("待导入文件", a)?;
        one.owners();
        if one.ids.is_empty() {
            return Err(one
                .warnings
                .into_iter()
                .next()
                .unwrap_or_else(|| "未找到非原版的 blockstates 方块资源".into()));
        }
        if one.ids.len() + self.known.len() > 100_000 {
            return Err("方块资源过多".into());
        }
        if let Some(id) = one.ids.keys().find(|id| self.known.contains(*id)) {
            return Err(format!("已有方块 {id}，为避免来源冲突已跳过"));
        }
        let count = one.ids.len();
        publish()?;
        self.known.extend(one.ids.into_keys());
        self.jars += 1;
        Ok(count)
    }
}
