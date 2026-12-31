//! 每个事件仅持有两个栈顶。前一层由压栈前的不可变事件指向。
//! 因此查看深度和顶部操作无需回放，出栈至多再读一个事件。
use super::{child, err, load, Ledger, Path, Result, Step};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum History {
    Array(Vec<Step>),
    Top {
        depth: usize,
        step: Box<Step>,
        older: Option<String>,
    },
}

impl Default for History {
    fn default() -> Self {
        Self::Array(Vec::new())
    }
}

impl History {
    pub fn len(&self) -> usize {
        match self {
            Self::Array(v) => v.len(),
            Self::Top { depth, .. } => *depth,
        }
    }

    pub fn last(&self) -> Option<&Step> {
        match self {
            Self::Array(v) => v.last(),
            Self::Top { step, .. } => Some(step),
        }
    }

    /// 首次读旧稿只在内存里折叠数组。后续利用原事件和长度取回旧栈的前缀。
    pub(super) fn normalize(&mut self, record: &str) -> Result<()> {
        match self {
            Self::Array(v) => {
                let depth = v.len();
                if let Some(step) = v.pop() {
                    *self = Self::Top {
                        depth,
                        step: Box::new(step),
                        older: (depth > 1).then(|| record.into()),
                    };
                }
            }
            Self::Top { depth, older, .. } if *depth == 0 || older.is_some() != (*depth > 1) => {
                return Err(err("DAMAGED", "历史层数与引用不一致"));
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn push(&mut self, step: Step, record: &str) -> Result<()> {
        let depth = self
            .len()
            .checked_add(1)
            .ok_or_else(|| err("LIMIT", "历史深度超限"))?;
        *self = Self::Top {
            depth,
            step: Box::new(step),
            older: (depth > 1).then(|| record.into()),
        };
        Ok(())
    }

    pub(super) fn pop(&mut self, dir: &Path, redo: bool) -> Result<Step> {
        let Self::Top { depth, step, older } = self else {
            return Err(err("HISTORY", "没有该历史操作"));
        };
        let mut prev = Self::default();
        if let Some(id) = older {
            let book: Ledger = load(&child(&dir.join("events"), id)?)?;
            prev = if redo { book.redo } else { book.undo };
            if let Self::Array(v) = &mut prev {
                v.truncate(*depth - 1);
            }
            prev.normalize(id)?;
            if prev.len() != *depth - 1 {
                return Err(err("DAMAGED", "历史记录层数不符"));
            }
        }
        let result = (**step).clone();
        *self = prev;
        Ok(result)
    }
}
