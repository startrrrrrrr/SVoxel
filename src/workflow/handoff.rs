//! 一个程序可承接多个委托。已核对的归档可整体移动，内部不保存机器路径。
use super::{drawing, output, Action, Flow, Model, Result, Target};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

pub(super) fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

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

pub(super) struct Task<'a> {
    pub root: PathBuf,
    library: PathBuf,
    name: &'a str,
}

impl<'a> Task<'a> {
    pub fn open(app: &Path, project: Option<&'a str>, action: &mut Action) -> Result<Self> {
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
        Ok(Self {
            root,
            name: project.unwrap_or("建筑"),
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
fn measurements(root: &Path, state: &Flow, unified: bool) -> Result<Option<Vec<u8>>> {
    let path = root.join("query.json");
    if !output::plain_path(&path, false).map_err(|e| e.to_string())? {
        return Ok(None);
    }
    let query = super::read(&path, 256 << 10)?;
    let response = state.measure(&query, unified)?;
    let item = json!({"request": super::decode::<Value>(&query)?, "response":super::decode::<Value>(&response)?});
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
    p
}

pub(super) fn publish(
    task: &Task<'_>,
    dest: &Path,
    state: &Flow,
    model: &Model,
    levels: Option<&[u8]>,
    artifacts: &[(PathBuf, Vec<u8>); 4],
) -> io::Result<()> {
    directory(&task.library, true)?;
    if output::plain_path(dest, true)? {
        return Err(io::Error::other(format!(
            "同一任务已有归档，已保留 {}",
            dest.display()
        )));
    }
    let review = state
        .approved
        .as_ref()
        .ok_or_else(|| io::Error::other("没有批准记录"))?;
    let work = task.root.join(".svoxel");
    // 每项任务持有独立锁。在建筑库之外组装，确保扫描方看不到半份清单。
    let tmp = work.join(".handoff.pending");
    fs::create_dir(&tmp)?;
    let result = (|| {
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
        match measurements(&task.root, state, model.building.is_some()) {
            Ok(Some(bytes)) => {
                assets.add(&tmp, "measurements", "measurements.json".into(), &bytes)?
            }
            Err(e) => eprintln!("未归档可选测量，{e}"),
            Ok(None) => (),
        }
        let namespaces: BTreeSet<_> = model
            .blocks
            .values()
            .filter_map(|(id, _)| id.split_once(':').map(|v| v.0))
            .filter(|&s| s != "minecraft")
            .collect();
        let manifest = json!({
            "schema":"svoxel.handoff.v1","status":"verified","building_id":state.session,
            "name":task.name,"revision":review.revision,"svoxel_version":model.version,
            "stage":model.building.as_ref().map_or(Target::Frame, |b|b.stage),
            "minecraft":{"edition":"java","version":crate::MINECRAFT_VERSION,
                "data_version":model.data_version,"schematic_version":crate::SCHEMATIC_VERSION},
            "coordinates":{"order":["x","y","z"],"up":"+y","unit":"block","size":model.size,
                "schematic_offset":model.min},
            "non_air_blocks":model.block_count,"required_mod_namespaces":namespaces,
            "audit_pointers":pointers(model,state),"files":assets.files,"sha256":assets.hashes,
            "measurements":assets.files.get("measurements")
        });
        write(
            &tmp.join("manifest.json"),
            &serde_json::to_vec_pretty(&manifest)?,
        )?;
        fs::rename(&tmp, dest)
    })();
    if result.is_err() {
        // 仅清理本次成功独占创建的暂存目录，不接管已存在的目录。
        let _ = fs::remove_dir_all(tmp);
    }
    result.map_err(|e| io::Error::other(format!("建筑归档失败，{e}")))
}
