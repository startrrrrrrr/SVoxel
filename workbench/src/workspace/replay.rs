//! 共享稿的实体只来自一个检查点和它之后的已提交操作。
//! 沿撤销栈走，不能沿事件时间线走（其中有预览、放弃和已被撤销的分支）。
use super::{child, err, hash, Batch, Result, Step, Workspace};
use crate::editor::{Counts, AIR, MAX_EDITS};
use std::collections::{HashMap, HashSet};
use svoxel::{
    pair::{self, Pair, Status},
    Cell,
};

const INTERVAL: usize = 32;
const MAX_BYTES: usize = 4 << 20;

#[derive(Default)]
pub(super) struct Span {
    steps: usize,
    bytes: usize,
}

impl Span {
    // 只统计当前分支自最近完整稿起的实际回放成本。分区确认也占一个操作。
    pub(super) fn checkpoint(&mut self, bytes: usize) -> bool {
        self.steps += 1;
        self.bytes += bytes;
        self.steps >= INTERVAL || self.bytes >= MAX_BYTES
    }
}

fn damaged(reason: &str) -> super::Fault {
    err("DAMAGED", format!("共享历史不完整，{reason}"))
}

impl Step {
    // 把前后稿号、操作者和已校验的批次引用绑定起来。改写引用不能悄悄改变回放结果。
    pub(super) fn signature(&self) -> Result<String> {
        let data = serde_json::to_vec(&(
            &self.id,
            &self.before,
            &self.after,
            &self.actor,
            &self.batch,
            self.diff,
        ))
        .map_err(|e| err("SERIALIZE", e.to_string()))?;
        Ok(hash(&data))
    }
    pub(super) fn check(&self) -> Result<()> {
        if (!self.digest.is_empty() || self.after.starts_with("d-") || self.after.starts_with("s-"))
            && self.digest != self.signature()?
        {
            return Err(damaged("操作引用或差异摘要不符"));
        }
        Ok(())
    }
}

// 不在恢复时重建视口或重新执行当前的锁区规则。每一笔按提交时的前值检查，
// 同一坐标跨多笔修改只在最后一次性写入网格。
fn replay_batch(pair: &Pair, overlay: &mut HashMap<Cell, String>, b: Batch) -> Result<Counts> {
    if !(1..=MAX_EDITS).contains(&b.changes.len()) || b.bounds.validate().is_err() {
        return Err(damaged("历史批次范围无效"));
    }
    let mut seen = HashSet::with_capacity(b.changes.len());
    let mut counts = Counts::default();
    for e in b.changes {
        let before = overlay
            .get(&e.at)
            .map(String::as_str)
            .or_else(|| pair.at(e.at))
            .unwrap_or(AIR);
        if !seen.insert(e.at) || !b.bounds.contains(e.at) || before != e.before || before == e.after
        {
            return Err(damaged("历史批次坐标或前值不符"));
        }
        if before == AIR {
            counts.add += 1;
        } else if e.after == AIR {
            counts.remove += 1;
        } else {
            counts.replace += 1;
        }
        overlay.insert(e.at, e.after);
    }
    Ok(counts)
}

impl Workspace {
    /// 取得当前逻辑版本。旧版完整修订可直接用作检查点，不改写已有文件。
    pub(super) fn restore(&self) -> Result<(Pair, Span)> {
        let mut id = self.head.snapshot.clone();
        let mut stack = self.book.undo.clone();
        let mut path = Vec::new();
        while id.starts_with("d-") {
            if path.len() >= INTERVAL - 1 {
                return Err(damaged("超过回放长度上限"));
            }
            let step = stack.last().ok_or_else(|| damaged("缺少提交记录"))?;
            step.check()?;
            if step.after != id {
                return Err(damaged("历史稿号不连续"));
            }
            id = step.before.clone();
            path.push((step.batch.clone(), step.diff));
            if id.starts_with("d-") {
                stack
                    .pop(&self.dir, false)
                    .map_err(|_| damaged("无法读取前一笔操作"))?;
            }
        }
        let p = child(&self.dir.join("revisions"), &id)?;
        let mut pair =
            if let ("base", Some(expected)) = (id.as_str(), self.head.base_sha256.as_ref()) {
                let (pair, actual) = super::read_initial(&p)
                    .map_err(|e| damaged(&format!("初始快照读取失败，{}", e.message)))?;
                if &actual != expected {
                    return Err(damaged(
                        "初始快照与工作区创建时的文件摘要不符，请从同一份备份恢复",
                    ));
                }
                pair
            } else {
                pair::read_for_edit(&p.join("building.schem"), &p.join("building.regions.json"))
                    .map_err(|s| damaged(&format!("检查点 {id} 无法读取，{s}")))?
            };
        if let Some(expected) = id.strip_prefix("s-") {
            if hash(pair.info.pair_id.as_bytes()) != expected {
                return Err(damaged("检查点所含稿号与操作记录不符"));
            }
        }
        let mut span = Span::default();
        if path.is_empty() {
            return Ok((pair, span));
        }

        let mut overlay = HashMap::new();
        let mut count = pair.non_air;
        for (batch, diff) in path.into_iter().rev() {
            match (batch, diff) {
                (Some(id), Some(expected)) => {
                    let (batch, bytes) = self
                        .load_batch(&id, MAX_BYTES - span.bytes)
                        .map_err(|e| damaged(&e.message))?;
                    if span.checkpoint(bytes) {
                        return Err(damaged("超过回放数据上限"));
                    }
                    let actual = replay_batch(&pair, &mut overlay, batch)?;
                    if actual != expected || count + actual.add <= actual.remove {
                        return Err(damaged("修改数量与历史不符"));
                    }
                    count = count + actual.add - actual.remove;
                    if pair.info.status != Status::Unassigned {
                        pair.info.status = Status::NeedsReview;
                    }
                }
                (None, None) if pair.info.status == Status::NeedsReview => {
                    span.checkpoint(0);
                    pair.info.status = Status::Ready;
                }
                _ => return Err(damaged("分区确认或修改记录无效")),
            }
        }
        let pair = pair
            .replay_revision(&self.head.snapshot, overlay)
            .map_err(|s| damaged(&s))?;
        if pair.non_air != count {
            return Err(damaged("方块总数与回放不符"));
        }
        Ok((pair, span))
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn compressed_batch_limits_apply_to_plaintext() {
        use super::Batch;
        use crate::editor::Bounds;
        let batch = Batch {
            geometry: None,
            nonce: "x".repeat(4096),
            bounds: Bounds {
                min: [0; 3],
                max: [0; 3],
            },
            changes: Vec::new(),
        };
        let raw = serde_json::to_vec(&batch).unwrap();
        let packed = batch.encode().unwrap();
        assert!(packed.starts_with(&[31, 139]) && packed.len() < raw.len());
        let n = raw.len();
        assert!(Batch::decode(packed.clone(), n - 1).is_err());
        assert_eq!(Batch::decode(packed.clone(), n).unwrap().1, n);
        assert_eq!(Batch::decode(raw, n).unwrap().1, n);
        let mut bad = packed;
        bad.pop();
        assert!(Batch::decode(bad, n).is_err());
    }

    #[test]
    fn cumulative_size_or_depth_triggers_a_checkpoint() {
        let mut span = super::Span::default();
        assert!(!span.checkpoint(super::MAX_BYTES - 1));
        assert!(span.checkpoint(1));
        let mut span = super::Span::default();
        for _ in 1..super::INTERVAL {
            assert!(!span.checkpoint(0));
        }
        assert!(span.checkpoint(0));
    }
}
