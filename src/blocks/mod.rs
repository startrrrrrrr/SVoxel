//! 与导出器共用的方块状态。原版来自 1.21.1 数据报告，模组只解析本地资源。
mod jars;
mod preview;
use crate::{frame::Swatch, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, OnceLock},
};

type Props = BTreeMap<String, Vec<String>>;
type State = BTreeMap<String, String>;

fn vanilla() -> &'static BTreeMap<String, Props> {
    static BLOCKS: OnceLock<BTreeMap<String, Props>> = OnceLock::new();
    BLOCKS.get_or_init(|| {
        serde_json::from_str(include_str!("../../data/blocks-1.21.1.json")).expect("原版方块表格式")
    })
}

pub fn mods_dir() -> Result<std::path::PathBuf> {
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|e| e.to_string())?;
    let root = exe.parent().ok_or("无法定位程序目录")?.join("mods");
    crate::output::plain_path(&root, true).map_err(|e| e.to_string())?;
    Ok(root)
}

static MODS: OnceLock<Mutex<jars::Catalog>> = OnceLock::new();
static SCAN: Mutex<()> = Mutex::new(());
fn index() -> Result<std::sync::MutexGuard<'static, jars::Catalog>> {
    MODS.get_or_init(Default::default)
        .lock()
        .map_err(|_| "无法读取方块索引".into())
}
fn mods() -> Result<std::sync::MutexGuard<'static, jars::Catalog>> {
    if MODS.get().is_none() {
        refresh_mods(false)?;
    }
    let current = index()?;
    if let Some(error) = &current.fault {
        return Err(format!("模组目录暂不可用，请重新读取，{error}"));
    }
    Ok(current)
}

pub struct ModReport {
    pub jars: usize,
    pub candidates: usize,
    pub warnings: Vec<String>,
}

/// 背景扫描时旧目录仍能查询，只有替换索引时短暂持锁。手动刷新可忽略时间戳。
pub fn refresh_mods(force: bool) -> Result<Option<ModReport>> {
    refresh(force, false)
}

/// 目录通知可能重复到达，只解析已变更的归档。显式刷新仍调用 refresh_mods(true)。
pub fn sync_mods(notified: bool) -> Result<Option<ModReport>> {
    refresh(false, notified)
}

fn refresh(force: bool, notified: bool) -> Result<Option<ModReport>> {
    let _guard = SCAN.lock().map_err(|_| "无法刷新方块索引")?;
    let result = scan(force, notified);
    if let Err(error) = &result {
        // 不能让失效索引参与新修改。原版材料、已保存的方块状态和历史恢复仍可用。
        index()?.fault = Some(error.clone());
    }
    result
}

fn scan(force: bool, notified: bool) -> Result<Option<ModReport>> {
    let root = mods_dir()?;
    let files = jars::Catalog::files(&root)?;
    let (cached, same) = if !force && MODS.get().is_some() {
        let old = index()?;
        let same = old.fault.is_none() && old.files == files && !old.recovered();
        if !notified && same {
            return Ok(None);
        }
        (old.cache(), same)
    } else {
        (BTreeMap::new(), false)
    };
    let mut fresh = jars::Catalog::scan(files, &cached);
    if fresh.files != jars::Catalog::files(&root)? {
        return Err("模组文件仍在变化，请稍后刷新".into());
    }
    if same && fresh.unchanged(&cached) {
        return Ok(None);
    }
    fresh.owners();
    let summary = ModReport {
        jars: fresh.sources.values().filter(|&&count| count != 0).count(),
        candidates: fresh.ids.len(),
        warnings: fresh.warnings.clone(),
    };
    let previous = std::mem::replace(&mut *index()?, fresh);
    drop(previous);
    Ok(Some(summary))
}

pub fn reload_mods() -> Result<()> {
    refresh_mods(true).map(|_| ())
}

pub use jars::ModBatch;

fn atom(v: &str) -> bool {
    !v.is_empty()
        && v != "."
        && v != ".."
        && v.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(&c))
}

fn valid_id(v: &str) -> bool {
    v.len() <= 256
        && v.split_once(':')
            .is_some_and(|(ns, name)| atom(ns) && name.split('/').all(atom))
}

fn split(text: &str) -> Result<(&str, State)> {
    if text.len() > 1024 {
        return Err("方块名和状态过长".into());
    }
    let mut p = State::new();
    let id = if let Some((id, b)) = text.split_once('[') {
        let b = b.strip_suffix(']').ok_or("方块状态缺少 ]")?;
        for pair in b.split(',') {
            let (k, v) = pair.split_once('=').ok_or("方块状态请写成 属性=值")?;
            if !atom(k) || !atom(v) || p.insert(k.into(), v.into()).is_some() {
                return Err(format!("方块属性重复或非法 {pair}"));
            }
        }
        id
    } else {
        text
    };
    if !valid_id(id) {
        return Err(format!(
            "方块 ID {id} 应为 namespace:block，例如 minecraft:oak_planks"
        ));
    }
    Ok((id, p))
}

// 只读视口使用投影内的状态。即使没有安装对应的模组也能检查其原始 ID。
pub(crate) fn display_color(state: &str) -> Result<[u8; 3]> {
    let (id, props) = split(state)?;
    if let Some(known) = vanilla().get(id) {
        validate(id, known, &props)?;
    } else if !id.starts_with("minecraft:") {
        // 缺少本地 JAR 或资源属性不全时仍须能打开原稿，不能改写状态。
        if let Ok(info) = mods().and_then(|mut m| m.inspect(id, &props)) {
            return Ok(info.preview_rgb);
        }
    }
    Ok(preview::vanilla(id).0)
}

fn state_id(id: &str, p: &State) -> String {
    if p.is_empty() {
        id.to_owned()
    } else {
        format!(
            "{id}[{}]",
            p.iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(",")
        )
    }
}

fn validate(id: &str, props: &Props, p: &State) -> Result<()> {
    for (k, v) in p {
        let values = props
            .get(k)
            .ok_or_else(|| format!("{id} 未找到属性 {k}，请用 --block 查询"))?;
        if !values.contains(v) {
            return Err(format!("{id} 不支持 {k}={v}，可见值 {}", values.join(", ")));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize)]
struct Info {
    id: String,
    state: String,
    source: String,
    properties: Props,
    defaults: Option<State>,
    preview_rgb: [u8; 3],
    texture: Option<String>,
    basis: &'static str,
    usable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

fn inspect(text: &str) -> Result<Info> {
    let (id, mut p) = split(text)?;
    if !id.starts_with("minecraft:") {
        return mods()?.inspect(id, &p);
    }
    let props = vanilla()
        .get(id)
        .ok_or_else(|| format!("Java 1.21.1 原版不存在方块 {id}"))?;
    validate(id, props, &p)?;
    let defaults: State = props
        .iter()
        .map(|(k, v)| (k.clone(), v[0].clone()))
        .collect();
    for (k, v) in &defaults {
        p.entry(k.clone()).or_insert_with(|| v.clone());
    }
    let usable = !matches!(
        id,
        "minecraft:air"
            | "minecraft:water"
            | "minecraft:lava"
            | "minecraft:cave_air"
            | "minecraft:void_air"
            | "minecraft:structure_void"
            | "minecraft:bubble_column"
            | "minecraft:light"
    );
    let (rgb, basis) = preview::vanilla(id);
    Ok(Info {
        id: id.to_owned(),
        state: state_id(id, &p),
        source: "minecraft:1.21.1".into(),
        properties: props.clone(),
        defaults: Some(defaults),
        preview_rgb: rgb,
        texture: None,
        basis,
        usable,
        note: (!usable).then(|| "此方块不能用作占格的结构材料".into()),
    })
}

// 在实例展开之前校验一次。共享字符串，避免按方块数量复制完整状态文本。
#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "String")]
pub struct Block(pub(crate) Swatch);

impl TryFrom<String> for Block {
    type Error = String;
    fn try_from(s: String) -> Result<Self> {
        let i = inspect(&s)?;
        if !i.usable {
            return Err(format!("{} 不能作为结构方块", i.id));
        }
        Ok(Self((Arc::from(i.state), i.preview_rgb)))
    }
}

impl Serialize for Block {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let (name, _) = &self.0;
        s.serialize_str(name)
    }
}

pub fn query(text: &str) -> Result<Value> {
    serde_json::to_value(inspect(text)?).map_err(|e| e.to_string())
}

pub fn list(filter: &str, offset: usize) -> Result<Value> {
    let mods = mods()?;
    // 原版 ID 排在前面。即使当前页全是原版，也能按资源命名空间继续查模组。
    let mut namespaces = BTreeMap::<&str, usize>::new();
    for id in mods.ids.keys() {
        if let Some((namespace, _)) = id.split_once(':') {
            *namespaces.entry(namespace).or_default() += 1;
        }
    }
    let matches: Vec<_> = vanilla()
        .keys()
        .chain(mods.ids.keys())
        .filter(|id| {
            if filter.ends_with(':') && filter.len() > 1 {
                id.starts_with(filter)
            } else {
                id.contains(filter)
            }
        })
        .collect();
    let batch: Vec<_> = matches.iter().skip(offset).take(64).collect();
    let next = offset.saturating_add(batch.len());
    Ok(
        json!({"schema":"svoxel.blocks.v1","minecraft":crate::MINECRAFT_VERSION,"vanilla":vanilla().len(),
        "mod_candidates":mods.ids.len(),"mod_namespaces":namespaces,
        "sources":mods.sources,"warnings":mods.warnings,
        "matches":matches.len(),"offset":offset,"next":(next<matches.len()).then_some(next),"ids":batch,
        "note":"模组 ID 来自资源声明。请用 --block 查看可见属性，目标游戏中仍须安装注册该方块的匹配模组。"}),
    )
}

#[cfg(test)]
mod tests;
