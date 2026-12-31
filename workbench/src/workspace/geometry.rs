//! L2 只把局部几何转成一次完整的方块差异，后续仍由共享工作区发布候选。
use super::*;
use serde_json::value::RawValue;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Clear {
    r#box: Bounds,
    states: BTreeSet<String>,
}

// 只在候选批次内保存一次。回放读取变化格，不依赖原工程、模组或几何内核版本。
#[derive(Deserialize, Serialize)]
pub(crate) struct Source {
    pub(super) geometry: Box<RawValue>,
    pub(super) clear: Vec<Clear>,
}

impl Source {
    pub(crate) fn diff(&self, pair: &Pair, scope: Bounds) -> Result<Vec<Edit>> {
        scope.validate()?;
        if self.clear.len() > 128 {
            return Err(err("LIMIT", "最多 128 个清除范围"));
        }
        // 先求出所有明确允许清除的旧格，再叠合新体素。同坐标同状态不会先删后写。
        let mut budget = 1_048_576usize;
        let mut plan = BTreeMap::new();
        let limit = crate::editor::MAX_EDITS;
        for clear in &self.clear {
            let b = clear.r#box.validate()?;
            if !scope.contains(b.min) || !scope.contains(b.max) {
                return Err(err("OUTSIDE", "清除范围超出本次 box"));
            }
            if clear.states.is_empty() || clear.states.contains(AIR) {
                return Err(err("INVALID", "清除必须列出明确的非空气旧方块状态"));
            }
            budget = budget
                .checked_sub(b.count())
                .ok_or_else(|| err("LIMIT", "清除扫描范围超过 1,048,576 格"))?;
            let mut matched = BTreeSet::new();
            for x in b.min[0]..=b.max[0] {
                for y in b.min[1]..=b.max[1] {
                    for z in b.min[2]..=b.max[2] {
                        let at = [x, y, z];
                        if let Some(old) = pair.at(at).filter(|s| clear.states.contains(*s)) {
                            plan.insert(at, None);
                            matched.insert(old);
                        }
                    }
                }
            }
            if matched.len() != clear.states.len() {
                return Err(err(
                    "CONFLICT",
                    "清除范围中有未匹配的旧方块状态，请重读范围和完整状态",
                ));
            }
        }
        let new = svoxel::rasterize_local(self.geometry.get())?;
        for (at, state) in new {
            if !scope.contains(at) {
                return Err(err(
                    "OUTSIDE",
                    format!("体素 {at:?} 超出本次 box，整笔取消"),
                ));
            }
            let old = pair.at(at).unwrap_or(AIR);
            if old == state.as_ref() {
                plan.remove(&at);
            } else {
                if old != AIR && !plan.contains_key(&at) {
                    return Err(Fault {
                        code: "CONFLICT",
                        message: format!(
                            "新构件与未指定清除的 {old} 冲突，位置 {at:?}。请检查原稿或调整构件"
                        ),
                        details: json!({"conflicts":[{"at":at,"current":old,"after":state,"reason":"occupied"}]}),
                    });
                }
                plan.insert(at, Some(state));
            }
        }
        if plan.is_empty() {
            return Err(err("NO_CHANGE", "局部构件与现稿一致，没有实际变化"));
        }
        if plan.len() > limit {
            return Err(err(
                "LIMIT",
                format!("共 {} 格变化，超过单次 {limit} 格上限", plan.len()),
            ));
        }
        Ok(plan
            .into_iter()
            .map(|(at, after)| Edit {
                at,
                before: pair.at(at).unwrap_or(AIR).to_owned(),
                after: after.as_deref().unwrap_or(AIR).to_owned(),
            })
            .collect())
    }
}

impl Workspace {
    // 只允许查看本工作区当前候选或撤销栈顶。不能按用户给的文件名读取任意历史文件。
    pub(super) fn read_geometry(
        &self,
        candidate: Option<&str>,
        target: Option<&str>,
    ) -> Result<Value> {
        let id = match (candidate, target) {
            (Some(id), None) => {
                self.match_id(id)?;
                id
            }
            (None, Some(step)) => self
                .book
                .undo
                .last()
                .filter(|s| s.id == step)
                .and_then(|s| s.batch.as_deref())
                .ok_or_else(|| err("HISTORY", "请指定当前 undo_id"))?,
            _ => return Err(err("INVALID", "请指定 candidate_id 或当前 undo_id，二选一")),
        };
        let batch = self.batch(id)?;
        let source = batch
            .geometry
            .ok_or_else(|| err("NO_GEOMETRY", "本次操作不含局部几何定义"))?;
        let mut reply = self.info();
        reply["box"] = json!(batch.bounds);
        reply["geometry"] = json!(source.geometry);
        reply["clear"] = json!(source.clear);
        Ok(reply)
    }
}

// 人工从菜单选择独立构件文件。文件只描述局部形状和明确的清除范围，不能携带命令。
pub(crate) fn open_piece(path: &Path) -> std::result::Result<(Bounds, Source), String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Piece {
        r#box: Bounds,
        geometry: Box<RawValue>,
        #[serde(default)]
        clear: Vec<Clear>,
    }
    let raw = bytes(path, 16 << 20).map_err(|e| e.message)?;
    let p: Piece = serde_json::from_slice(raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw))
        .map_err(|e| format!("局部几何文件有误，{e}"))?;
    Ok((
        p.r#box,
        Source {
            geometry: p.geometry,
            clear: p.clear,
        },
    ))
}
