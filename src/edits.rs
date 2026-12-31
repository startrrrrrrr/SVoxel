//! 复核只改最终格点。保留原始边和填充，供几何测量、重放和下游还原。
use crate::{building::Target, Block, Cell, Model, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const AIR: &str = "minecraft:air";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Edit {
    at: Cell,
    from: String,
    to: String,
}

// 缺省表示普通复核，显式写入空列表或 null 不能误退整稿。
pub(crate) fn read<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<Edit>, D::Error> {
    let edits = Vec::<Edit>::deserialize(d)?;
    if !(1..=32).contains(&edits.len()) {
        return Err(serde::de::Error::custom(
            "block_edits 每次需要 1 至 32 个独立格点",
        ));
    }
    Ok(edits)
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Batch {
    pub stage: Target,
    pub revision: String,
    pub reason: String,
    pub block_edits: Vec<Edit>,
}

impl Model {
    pub(crate) fn cell_state(&self, at: Cell) -> &str {
        self.blocks.get(&at).map_or(AIR, |b| b.0.as_ref())
    }
}

pub(crate) fn check_cell(at: Cell) -> Result<()> {
    if at.iter().any(|n| n.unsigned_abs() > 30_000_000) {
        return Err(format!("方块坐标 {at:?} 越界，请使用设计坐标系中的整数格"));
    }
    Ok(())
}

impl Batch {
    // 所有 from 对照同一份待审预览，不能利用数组顺序重复覆盖一个格点。
    pub fn prepare(&mut self, model: &Model) -> Result<()> {
        let mut seen = BTreeSet::new();
        for edit in &mut self.block_edits {
            let at = edit.at;
            check_cell(at)?;
            if !seen.insert(at) {
                return Err(format!("block_edits 中坐标 {at:?} 重复"));
            }
            let current = model.cell_state(at);
            if current != edit.from {
                return Err(format!(
                    "格点 {at:?} 实际为 {current}，与 from 不符，请用 cell 重新核对"
                ));
            }
            // 线框只能修订原边上的格点，也可恢复先前删去的格点。
            if self.stage == Target::Frame
                && current == AIR
                && !model.edges.iter().any(|e| e.cells.contains(&at))
            {
                return Err(format!(
                    "格点 {at:?} 不在线框轨迹上。新增实体方块请在实体预览时提交"
                ));
            }
            if edit.to != AIR {
                let block =
                    Block::try_from(edit.to.clone()).map_err(|e| format!("格点 {at:?}，{e}"))?;
                let (name, _) = block.0;
                edit.to = name.to_string();
            }
            if current == edit.to {
                return Err(format!("格点 {at:?} 修改前后相同，请核对目标状态"));
            }
        }
        Ok(())
    }
}

// 只在内存模型上重放。先走完原有共边、墙面和曲面占格逻辑，
// 再按复核顺序处理，避免刚删除的线框格被墙面补回。
pub(crate) fn apply(model: &mut Model, batches: &[Batch], solid: bool) -> Result<()> {
    let mut occupancy_changed = false;
    for batch in batches {
        if !solid && batch.stage == Target::Structure {
            continue;
        }
        for edit in &batch.block_edits {
            check_cell(edit.at)?;
            if model.cell_state(edit.at) != edit.from {
                return Err(format!(
                    "无法重放稿件 {} 的格点 {:?}，原方块已变化",
                    batch.revision, edit.at
                ));
            }
            if edit.to == AIR {
                occupancy_changed = true;
                model.blocks.remove(&edit.at);
            } else {
                occupancy_changed |= edit.from == AIR;
                model
                    .blocks
                    .insert(edit.at, Block::try_from(edit.to.clone())?.0);
            }
        }
    }
    // 一删一补的总数可能不变，投影原点和尺寸仍须按最终格点求值。
    if occupancy_changed {
        crate::layout::refresh_bounds(model)?;
        if let Some(report) = &mut model.building {
            crate::layout::refresh_openings(&mut report.levels, &model.blocks);
        }
    }
    Ok(())
}
