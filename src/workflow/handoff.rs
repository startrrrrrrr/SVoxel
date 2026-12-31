//! 一个程序可承接多个委托。已核对的归档可整体移动，内部不保存机器路径。
use super::{drawing, output, Action, Flow, Model, Result, Target};
use crate::{output::file_hash, sha256};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

fn directory(path: &Path, create: bool) -> io::Result<()> {
    if !output::plain_path(path, true)? {
        if !create {
            return Err(io::Error::other(
                "未找到项目，请先用相同的 --project 名称执行 --start",
            ));
        }
        match fs::create_dir(path) {
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists && output::plain_path(path, true)? => {}
            other => other?,
        }
    }
    Ok(())
}

fn valid_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let device = upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"));
    (1..=40).contains(&name.chars().count())
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        && !name.starts_with('-')
        && !matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !device.is_some_and(|s| s.chars().count() == 1 && s.chars().all(char::is_numeric))
}

pub(super) struct Task {
    pub root: PathBuf,
    pub(super) library: PathBuf,
    name: String,
}

impl Task {
    pub fn open(app: &Path, project: Option<&str>, action: &mut Action) -> Result<Self> {
        let mut root = app.to_path_buf();
        if let Some(name) = project {
            if !valid_name(name) {
                return Err("请用 1 至 40 个汉字、字母、数字、下划线或短横线作项目名，不能使用设备名、路径或开头的短横线".into());
            }
            for part in ["workspace", name] {
                root.push(part);
                directory(&root, matches!(action, Action::Start)).map_err(|e| e.to_string())?;
            }
            if let Action::Plan(file)
            | Action::Preview(file)
            | Action::Review(file)
            | Action::Measure(file) = action
            {
                if let Ok(relative) = file.strip_prefix(".") {
                    *file = relative.to_path_buf();
                }
                if file.file_name() != Some(file.as_os_str())
                    || file.to_string_lossy().contains([':', '\\', '/'])
                {
                    return Err("请将输入放在项目目录，参数只填写文件名".into());
                }
                *file = root.join(&*file);
                output::plain_path(file, false).map_err(|e| e.to_string())?;
            }
        }
        // Windows 允许同一目录用不同大小写打开，交付始终使用磁盘登记的拼写。
        let name = if project.is_some() {
            let actual = fs::canonicalize(&root).map_err(|e| e.to_string())?;
            let name = actual
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| valid_name(s))
                .ok_or("项目目录名称无效")?;
            name.to_owned()
        } else {
            "建筑".into()
        };
        Ok(Self {
            root,
            name,
            library: app.join("建筑库"),
        })
    }

    pub fn destination(&self, session: &str) -> Result<PathBuf> {
        // 任务号来自本地快照，不能让被改写的编号成为路径。
        if session.is_empty()
            || session.len() > 48
            || !session.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        {
            return Err("无效的归档任务号".into());
        }
        Ok(self.library.join(format!("{}__{session}", self.name)))
    }
}

#[derive(Default)]
struct Assets {
    files: BTreeMap<&'static str, String>,
    hashes: BTreeMap<&'static str, String>,
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::write(path, bytes)?;
    if !output::matches(path, bytes) {
        return Err(io::Error::other(format!(
            "归档回读失败，{}",
            path.display()
        )));
    }
    Ok(())
}

impl Assets {
    fn pair(&mut self, base: &Path, model: &Model, state: &Flow, revision: &str) -> io::Result<()> {
        let (schem, json) = crate::pair::encode(
            model,
            &state.session,
            revision,
            !state.block_revisions.is_empty(),
        )
        .map_err(io::Error::other)?;
        let a = "workbench/building.schem";
        let b = "workbench/building.regions.json";
        fs::create_dir(base.join("workbench"))?;
        self.add(base, "workbench_schematic", a.into(), &schem)?;
        self.add(base, "workbench_regions", b.into(), &json)?;
        drop((schem, json));
        // 通过工作台的同一条读取路径逐格核实，同数目的非空气格可排除多余方块。
        let pair = crate::pair::read(&base.join(a), &base.join(b)).map_err(io::Error::other)?;
        if !pair.enhanced
            || pair.non_air != model.block_count
            || model
                .blocks
                .iter()
                .any(|(&cell, (block, _))| pair.at(cell) != Some(block.as_ref()))
        {
            return Err(io::Error::other("工作台副本和批准实体不一致"));
        }
        Ok(())
    }

    fn add(
        &mut self,
        base: &Path,
        key: &'static str,
        path: String,
        bytes: &[u8],
    ) -> io::Result<()> {
        write(&base.join(&path), bytes)?;
        self.files.insert(key, path);
        self.hashes.insert(key, sha256(bytes));
        Ok(())
    }
}

// 只复算当前批准稿，绝不从历史、草稿或外部日志猜测测量结果。
pub(super) fn query(root: &Path) -> Result<Option<String>> {
    let path = root.join("query.json");
    if !output::plain_path(&path, false).map_err(|e| e.to_string())? {
        return Ok(None);
    }
    super::read(&path, 256 << 10).map(Some)
}

fn measurements(state: &Flow, unified: bool) -> Result<Option<Vec<u8>>> {
    let Some(query) = &state.approved_query else {
        return Ok(None);
    };
    let response = state.measure(query, unified)?;
    let item = json!({"request": super::decode::<Value>(query)?, "response":super::decode::<Value>(&response)?});
    Ok(Some(super::encode(&item)?))
}

fn pointers(model: &Model, state: &Flow) -> Value {
    let mut p = json!({"brief":"/design","review":"/review","edges":"/edges","paths":"/paths"});
    if let Some(b) = &model.building {
        p["design"] = json!("/building/source");
        p["points"] = json!("/building/resolved_points");
        p["levels"] = json!("/building/levels");
        p["fills"] = json!("/building/fills");
        if b.source.get("floors").is_some() {
            p["floors"] = json!("/building/source/floors");
        }
        if !b.faces.is_empty() {
            p["faces"] = json!("/building/faces");
        }
    }
    if state.frame_review.is_some() {
        p["frame_review"] = json!("/frame_review");
    }
    if !state.block_revisions.is_empty() {
        p["block_revisions"] = json!("/block_revisions");
    }
    p
}

// 交付前先查重，避免已知冲突时短暂写出正式文件。归档时再核对一次。
fn check_destination(task: &Task, dest: &Path) -> io::Result<()> {
    directory(&task.library, true)?;
    if output::plain_path(dest, true)? {
        return Err(io::Error::other(format!(
            "同一任务已有归档，已保留 {}",
            dest.display()
        )));
    }
    Ok(())
}

fn header(task: &Task, state: &Flow, model: &Model, revision: &str) -> Value {
    let namespaces: BTreeSet<_> = model
        .blocks
        .values()
        .filter_map(|(id, _)| id.split_once(':').map(|v| v.0))
        .filter(|&s| s != "minecraft")
        .collect();
    json!({
        "schema":"svoxel.handoff.v1","status":"verified","building_id":state.session,
        "name":task.name,"revision":revision,"svoxel_version":model.version,
        "stage":model.building.as_ref().map_or(Target::Frame, |b|b.stage),
        "minecraft":{"edition":"java","version":crate::MINECRAFT_VERSION,
            "data_version":model.data_version,"schematic_version":crate::SCHEMATIC_VERSION},
        "coordinates":{"order":["x","y","z"],"up":"+y","unit":"block","size":model.size,
            "schematic_offset":model.min},
        "non_air_blocks":model.block_count,"required_mod_namespaces":namespaces,
        "audit_pointers":pointers(model,state)
    })
}

#[derive(Clone, Copy)]
pub(super) struct Delivery<'a> {
    pub model: &'a Model,
    pub levels: Option<&'a [u8]>,
    pub artifacts: &'a [(PathBuf, Vec<u8>); 3],
}

// 摘要随批准状态原子落盘。先在任务目录建立副本，正式三件组回读后才改名发布。
pub(super) struct Prepared {
    pending: Option<PathBuf>,
    pub seal: String,
    pub measured: bool,
}
impl Prepared {
    pub fn publish(mut self, dest: &Path) -> io::Result<()> {
        if dest.try_exists()? {
            return Err(io::Error::other("建筑归档已存在"));
        }
        fs::rename(self.pending.as_ref().unwrap(), dest)?;
        self.pending = None;
        Ok(())
    }
}
impl Drop for Prepared {
    fn drop(&mut self) {
        if let Some(tmp) = &self.pending {
            let _ = fs::remove_dir_all(tmp);
        }
    }
}

pub(super) fn prepare(
    task: &Task,
    dest: &Path,
    state: &Flow,
    delivery: Delivery<'_>,
) -> io::Result<Prepared> {
    let Delivery {
        model,
        levels,
        artifacts,
    } = delivery;
    check_destination(task, dest)?;
    let review = state
        .approved
        .as_ref()
        .ok_or_else(|| io::Error::other("没有批准记录"))?;
    let work = task.root.join(".svoxel");
    // 每项任务持有独立锁。在建筑库之外组装，确保扫描方看不到半份清单。
    let mut tmp = work.join(".handoff.pending");
    if tmp.try_exists()? {
        tmp = work.join(format!(
            ".handoff-{}.pending",
            super::new_id().map_err(io::Error::other)?
        ));
    }
    fs::create_dir(&tmp)?;
    let mut prepared = Prepared {
        pending: Some(tmp.clone()),
        seal: String::new(),
        measured: false,
    };
    let result = (|| -> io::Result<String> {
        for dir in ["output", "drawings"] {
            fs::create_dir(tmp.join(dir))?;
        }
        let mut assets = Assets::default();
        for ((key, name), (_, bytes)) in ["schematic", "preview", "audit"]
            .into_iter()
            .zip(output::NAMES)
            .zip(artifacts)
        {
            assets.add(&tmp, key, format!("output/{name}"), bytes)?;
        }
        let plan = state.drawing().map_err(io::Error::other)?;
        assets.add(
            &tmp,
            "plan",
            format!("drawings/{}", drawing::NAME),
            plan.text.as_bytes(),
        )?;
        if let Some(svg) = levels {
            assets.add(&tmp, "floor_plan", "drawings/分层图.svg".into(), svg)?;
        }
        if let Some(hash) = state
            .wire_sha256
            .as_ref()
            .filter(|_| state.frame_review.is_some())
        {
            let path = work.join("SVoxel_wire.png");
            if !output::plain_path(&path, false)? {
                return Err(io::Error::other("缺少批准的线框图"));
            }
            let bytes = fs::read(path)?;
            if sha256(&bytes) != *hash {
                return Err(io::Error::other("线框图和批准时不一致"));
            }
            assets.add(&tmp, "wire_preview", "drawings/线框图.png".into(), &bytes)?;
        }
        match measurements(state, model.building.is_some()) {
            Ok(Some(bytes)) => {
                assets.add(&tmp, "measurements", "measurements.json".into(), &bytes)?;
                prepared.measured = true;
            }
            Err(e) => eprintln!("未归档可选测量，{e}"),
            Ok(None) => (),
        }
        if model
            .building
            .as_ref()
            .is_some_and(|b| b.stage == Target::Structure)
        {
            assets
                .pair(&tmp, model, state, &review.revision)
                .map_err(|e| {
                    io::Error::other(format!("项目 {} 工作台文件对生成失败，{e}", task.name))
                })?;
        }
        let mut manifest = header(task, state, model, &review.revision);
        manifest["files"] = json!(assets.files);
        manifest["sha256"] = json!(assets.hashes);
        manifest["measurements"] = json!(assets.files.get("measurements"));
        let seal = sha256(&serde_json::to_vec(&manifest)?);
        if state
            .delivery_seal
            .as_ref()
            .is_some_and(|saved| *saved != seal)
        {
            return Err(io::Error::other("恢复的交付清单与批准时不一致"));
        }
        write(
            &tmp.join("manifest.json"),
            &serde_json::to_vec_pretty(&manifest)?,
        )?;
        Ok(seal)
    })();
    prepared.seal = result.map_err(|e| io::Error::other(format!("建筑归档失败，{e}")))?;
    Ok(prepared)
}

pub(super) fn verify_stored(task: &Task, dest: &Path, state: &Flow, out: &Path) -> io::Result<()> {
    output::check_dir(out, true)?;
    if !output::plain_path(&task.library, true)? || !output::plain_path(dest, true)? {
        return Err(io::Error::other("建筑库目录缺失"));
    }
    verify(task, dest, state, None)
}

/// 只按协议中的固定路径读取，不用清单提供的字符串拼接磁盘路径。
pub(super) fn verify(
    task: &Task,
    dest: &Path,
    state: &Flow,
    rebuilt: Option<Delivery<'_>>,
) -> io::Result<()> {
    let bad = || io::Error::other("归档清单、文件或批准稿不一致");
    let path = dest.join("manifest.json");
    if !output::plain_path(&path, false)? {
        return Err(bad());
    }
    let m: Value = serde_json::from_str(&super::read(&path, 1 << 20).map_err(io::Error::other)?)?;
    let revision = &state.approved.as_ref().ok_or_else(bad)?.revision;
    let structure = state.frame_review.is_some();
    if m["schema"] != "svoxel.handoff.v1"
        || m["status"] != "verified"
        || m["name"] != task.name
        || m["building_id"] != state.session
        || m["revision"] != *revision
        || m["stage"] != if structure { "structure" } else { "frame" }
    {
        return Err(bad());
    }
    if let Some(delivery) = rebuilt {
        let expected = header(task, state, delivery.model, revision);
        for (key, value) in expected.as_object().unwrap() {
            if m.get(key) != Some(value) {
                return Err(io::Error::other(format!(
                    "归档清单字段 {key} 与批准稿不一致"
                )));
            }
        }
    }
    let digest = sha256(&serde_json::to_vec(&m)?);
    if state
        .delivery_seal
        .as_ref()
        .is_some_and(|saved| *saved != digest)
    {
        return Err(io::Error::other("交付清单摘要与批准时不一致"));
    }
    let files = m["files"].as_object().ok_or_else(bad)?;
    let hashes = m["sha256"].as_object().ok_or_else(bad)?;
    let mut n = 0;
    let mut check = |key: &str, rel: &str, expected: Option<String>| -> io::Result<()> {
        let path = dest.join(rel);
        if files.get(key).and_then(Value::as_str) != Some(rel)
            || !output::plain_path(path.parent().ok_or_else(bad)?, true)?
            || !output::plain_path(&path, false)?
        {
            return Err(bad());
        }
        let actual = file_hash(&path)?;
        if hashes.get(key).and_then(Value::as_str) != Some(&actual)
            || expected.is_some_and(|e| e != actual)
        {
            return Err(io::Error::other(format!("{rel} 摘要不一致")));
        }
        n += 1;
        Ok(())
    };
    for (i, (k, name)) in ["schematic", "preview", "audit"]
        .into_iter()
        .zip(output::NAMES)
        .enumerate()
    {
        let expected = if let Some(delivery) = rebuilt {
            sha256(&delivery.artifacts[i].1)
        } else {
            file_hash(&task.root.join("output").join(name))?
        };
        check(k, &format!("output/{name}"), Some(expected))?;
    }
    check(
        "plan",
        &format!("drawings/{}", drawing::NAME),
        Some(sha256(
            state.drawing().map_err(io::Error::other)?.text.as_bytes(),
        )),
    )?;
    let levels = rebuilt.and_then(|d| d.levels);
    if levels.is_some() || (rebuilt.is_none() && files.contains_key("floor_plan")) {
        check("floor_plan", "drawings/分层图.svg", levels.map(sha256))?;
    }
    if let Some(hash) = state
        .wire_sha256
        .as_ref()
        .filter(|_| state.frame_review.is_some())
    {
        check("wire_preview", "drawings/线框图.png", Some(hash.clone()))?;
    }
    if files.contains_key("measurements") || !m["measurements"].is_null() {
        if m["measurements"] != "measurements.json" {
            return Err(bad());
        }
        // 新任务从批准时保存的原始请求复算，不重新解析、格式化浮点请求。
        // 依赖缺失时核对已绑定的清单及实物摘要，绝不冒充复算成功。
        let expected = match rebuilt {
            Some(d) if state.delivery_seal.is_some() => Some(sha256(
                &measurements(state, d.model.building.is_some())
                    .map_err(io::Error::other)?
                    .ok_or_else(bad)?,
            )),
            _ => None,
        };
        check("measurements", "measurements.json", expected)?;
        if state.delivery_seal.is_none() {
            // 旧任务尚未保存请求，核对归档记录的稿号、阶段和可复算的结果。
            let text =
                super::read(&dest.join("measurements.json"), 16 << 20).map_err(io::Error::other)?;
            let item: Value = serde_json::from_str(&text)?;
            if item["response"]["revision"] != *revision
                || item["response"]["stage"] != m["stage"]
                || item["request"]
                    .get("revision")
                    .is_some_and(|id| !id.is_null() && id != revision)
            {
                return Err(io::Error::other("测量稿号或阶段与批准稿不一致"));
            }
            if let Some(d) = rebuilt {
                let result = state
                    .measure(&item["request"].to_string(), d.model.building.is_some())
                    .map_err(io::Error::other)?;
                if item["response"] != serde_json::from_str::<Value>(&result)? {
                    return Err(io::Error::other("测量结果与批准稿复算不一致"));
                }
            }
        }
    }
    if state.require_pair
        || files.contains_key("workbench_schematic")
        || files.contains_key("workbench_regions")
    {
        if !structure {
            return Err(bad());
        }
        let expected = rebuilt
            .map(|d| {
                crate::pair::encode(
                    d.model,
                    &state.session,
                    revision,
                    !state.block_revisions.is_empty(),
                )
            })
            .transpose()
            .map_err(io::Error::other)?;
        let a = "workbench/building.schem";
        let b = "workbench/building.regions.json";
        check(
            "workbench_schematic",
            a,
            expected.as_ref().map(|v| sha256(&v.0)),
        )?;
        check(
            "workbench_regions",
            b,
            expected.as_ref().map(|v| sha256(&v.1)),
        )?;
        if rebuilt.is_none() {
            let pair = crate::pair::read(&dest.join(a), &dest.join(b)).map_err(io::Error::other)?;
            if pair.info.building_id != state.session
                || pair.info.revision != *revision
                || m["non_air_blocks"] != pair.non_air
                || !pair.enhanced
            {
                return Err(bad());
            }
        }
    }
    if files.len() != n || hashes.len() != n {
        return Err(bad());
    }
    Ok(())
}
