//! 所有入口先生成完整差异，再一次性试改。仅保留一个候选。
//! 窗口中的 Pair 是当前可见稿，存在候选时禁止另存或写入第二笔。
use crate::{chunks::Mesh, scene::Scene};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::Read,
    path::Path,
    sync::Arc,
};
use svoxel::{
    pair::{Material, Pair, Status},
    Cell,
};

pub type Result<T> = std::result::Result<T, String>;
pub const AIR: &str = "minecraft:air";
pub(crate) const MAX_EDITS: usize = 65536;
const MAX_HISTORY: usize = 128;
const MAX_RECORDS: usize = 524288;

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    pub min: Cell,
    pub max: Cell,
}
impl Bounds {
    pub fn validate(self) -> Result<Self> {
        Pair::dimensions(self.min, self.max)?;
        Ok(self)
    }
    pub fn contains(&self, p: Cell) -> bool {
        (0..3).all(|k| (self.min[k]..=self.max[k]).contains(&p[k]))
    }
    pub fn count(&self) -> usize {
        (0..3)
            .map(|k| (self.max[k] - self.min[k] + 1) as usize)
            .product()
    }
    fn of(pair: &Pair) -> Self {
        Self {
            min: pair.info.schematic_offset,
            max: pair.cell(pair.data.len() - 1),
        }
    }
    fn extend(&mut self, p: Cell) {
        for (k, n) in p.into_iter().enumerate() {
            self.min[k] = self.min[k].min(n);
            self.max[k] = self.max[k].max(n);
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Area {
    pub bounds: Bounds,
    pub name: String,
    pub tiles: Option<Arc<HashSet<[i32; 2]>>>,
}
impl Area {
    pub fn from_box(bounds: Bounds) -> Result<Self> {
        Ok(Self {
            bounds: bounds.validate()?,
            tiles: None,
            name: if bounds.count() == 1 {
                "单格"
            } else {
                "长方体"
            }
            .into(),
        })
    }
    pub fn contains(&self, p: Cell) -> bool {
        self.bounds.contains(p)
            && self
                .tiles
                .as_ref()
                .is_none_or(|cells| cells.contains(&[p[0], p[2]]))
    }
    pub fn count(&self) -> usize {
        self.tiles.as_ref().map_or_else(
            || self.bounds.count(),
            |cells| cells.len() * (self.bounds.max[1] - self.bounds.min[1] + 1) as usize,
        )
    }
    fn enumerate(&self) -> Vec<Cell> {
        let mut list = Vec::with_capacity(self.count());
        let Bounds {
            min: [x0, y0, z0],
            max: [x1, y1, z1],
        } = self.bounds;
        for y in y0..=y1 {
            if let Some(mask) = &self.tiles {
                list.extend(mask.iter().map(|&[x, z]| [x, y, z]));
            } else {
                for z in z0..=z1 {
                    for x in x0..=x1 {
                        list.push([x, y, z]);
                    }
                }
            }
        }
        list.sort_unstable();
        list
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Lock {
    pub only: bool,
    pub area: Area,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub at: Cell,
    pub before: String,
    pub after: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    schema: String,
    pair_id: Option<String>,
    r#box: Bounds,
    edits: Vec<Edit>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Counts {
    pub add: usize,
    pub remove: usize,
    pub replace: usize,
}
impl Counts {
    pub fn total(self) -> usize {
        self.add + self.remove + self.replace
    }
}
#[derive(Clone, Copy)]
struct Delta {
    at: Cell,
    from: u32,
    to: u32,
}
struct Record {
    delta: Vec<Delta>,
    prior: Bounds,
    next: Bounds,
    old_status: Status,
    new_status: Status,
    palette_len: usize,
    from_id: u64,
    to_id: u64,
    counts: Counts,
}

#[derive(Default)]
pub struct Editor {
    pub area: Option<Area>,
    pub locks: Vec<Lock>,
    pending: Option<Record>,
    undo: Vec<Record>,
    redo: Vec<Record>,
    pub revision: u64,
    current: u64,
    saved: u64,
    // 候选非空气格仅用于差异着色。挖掉的格子保持透明，可检查真实开口。
    pub markers: HashMap<Cell, u32>,
}
impl Editor {
    pub fn changes(&self, pair: &Pair) -> Result<Vec<Edit>> {
        let r = self.pending.as_ref().ok_or("没有候选")?;
        Ok(r.delta
            .iter()
            .map(|d| Edit {
                at: d.at,
                before: pair.palette[d.from as usize].state.clone(),
                after: pair.palette[d.to as usize].state.clone(),
            })
            .collect())
    }
    pub fn counts(&self) -> Option<Counts> {
        self.pending.as_ref().map(|r| r.counts)
    }
    pub fn unsaved(&self) -> bool {
        self.saved != self.current || self.pending.is_some()
    }
    pub fn depths(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
    fn idle(&self) -> Result<()> {
        if self.pending() {
            return Err("请先保留或放弃当前候选".into());
        }
        Ok(())
    }
    pub fn set_lock(&mut self, only: bool) -> Result<()> {
        self.idle()?;
        let area = self.area.clone().ok_or("请先设置选区")?;
        if only && self.locks.iter().any(|l| l.only) {
            return Err("请先在锁区列表中解除已有的“只改这里”".into());
        }
        if self
            .locks
            .iter()
            .any(|l| l.only == only && l.area.bounds == area.bounds && l.area.tiles == area.tiles)
        {
            return Err("此范围已经锁定".into());
        }
        self.locks.push(Lock { only, area });
        self.revision += 1;
        Ok(())
    }
    pub fn unlock(&mut self, id: usize) -> Result<()> {
        self.idle()?;
        if id >= self.locks.len() {
            return Err("锁区已变化".into());
        }
        self.locks.remove(id);
        self.revision += 1;
        Ok(())
    }
    pub fn denied(&self, p: Cell) -> Option<&'static str> {
        self.locks
            .iter()
            .find(|l| l.area.contains(p) != l.only)
            .map(|l| {
                if l.only {
                    "超出只改范围"
                } else {
                    "触及保护区"
                }
            })
    }
    fn remember(&mut self, r: Record) {
        self.revision += 1;
        self.current = r.to_id;
        self.redo.clear();
        self.undo.push(r);
        while self.undo.len() > MAX_HISTORY
            || self.undo.iter().map(|r| r.delta.len()).sum::<usize>() > MAX_RECORDS
        {
            self.undo.remove(0);
        }
    }
}

fn index(pair: &Pair, at: Cell) -> u32 {
    pair.index(at).map_or(0, |i| pair.data[i])
}
fn value(pair: &Pair, at: Cell) -> &str {
    pair.at(at).unwrap_or(AIR)
}

#[derive(Default)]
struct Conflicts {
    n: usize,
    samples: Vec<String>,
}
impl Conflicts {
    fn push(&mut self, at: Cell, reason: &str, current: &str) {
        self.n += 1;
        if self.n <= 4 {
            self.samples
                .push(format!("{at:?}  {reason}  当前 {current}"));
        }
    }
    fn check(&self) -> Result<()> {
        if self.n > 0 {
            return Err(format!(
                "整笔未写入，{} 个冲突\n{}",
                self.n,
                self.samples.join("\n")
            ));
        }
        Ok(())
    }
}

impl Scene {
    pub fn region_area(&self, y0: i32, y1: i32) -> Result<Area> {
        let id = self.filter.ok_or("请在分区页点选一个功能区")?;
        let r = &self.pair.info.levels[self.floor].regions[id];
        let [x, z] = r.cells[0];
        let mut bounds = Bounds {
            min: [x, y0, z],
            max: [x, y1, z],
        };
        if y0 > y1 {
            return Err("最低 Y 不能高于最高 Y".into());
        }
        for &[x, z] in &r.cells {
            bounds.extend([x, y1, z]);
        }
        Ok(Area {
            bounds: bounds.validate()?,
            name: r.function.clone(),
            tiles: Some(Arc::new(r.cells.iter().copied().collect())),
        })
    }
    pub fn select_area(&mut self, area: Area) {
        self.anchor = None;
        self.picked = None;
        self.edit.area = Some(area);
    }
    pub fn fill_edits(&self, state: &str) -> Result<(Bounds, Vec<Edit>)> {
        self.edit.idle()?;
        let area = self.edit.area.as_ref().ok_or("请先点击方块或设置选区")?;
        if area.count() > MAX_EDITS {
            return Err(format!("单笔填充最多 {MAX_EDITS} 格，请缩小选区"));
        }
        if state.is_empty() || state.len() > 1024 {
            return Err("请填写完整方块状态".into());
        }
        let cells = area.enumerate();
        let edits = cells
            .into_iter()
            .map(|at| Edit {
                at,
                before: value(&self.pair, at).into(),
                after: state.into(),
            })
            .collect();
        Ok((area.bounds, edits))
    }
    #[cfg(test)]
    #[cfg(test)]
    pub fn fill_selection(&mut self, state: &str) -> Result<Counts> {
        let (bounds, edits) = self.fill_edits(state)?;
        self.preview(bounds, edits)
    }
    pub fn patch_edits(&self, path: &Path) -> Result<(Bounds, Vec<Edit>)> {
        self.edit.idle()?;
        let mut data = Vec::new();
        let limit = 16 << 20;
        File::open(path)
            .and_then(|f| f.take(limit + 1).read_to_end(&mut data))
            .map_err(|e| e.to_string())?;
        if data.len() as u64 > limit {
            return Err("修改清单超过 16 MiB".into());
        }
        let p: Patch = serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data))
            .map_err(|e| format!("修改清单格式无效，{e}"))?;
        match p.schema.as_str() {
            "svoxel.workbench.fixture.v1" => (),
            "svoxel.workbench.patch.v1" if p.pair_id.is_some() => (),
            _ => return Err("仅支持交接样例或含 pair_id 的本地修改清单".into()),
        }
        if p.pair_id.is_some_and(|v| v != self.pair.info.pair_id) {
            return Err("清单的 pair_id 与载入稿不同".into());
        }
        Ok((p.r#box, p.edits))
    }
    #[cfg(test)]
    pub fn patch(&mut self, path: &Path) -> Result<Counts> {
        let (bounds, edits) = self.patch_edits(path)?;
        self.preview(bounds, edits)
    }

    pub fn preview(&mut self, bounds: Bounds, edits: Vec<Edit>) -> Result<Counts> {
        self.preview_diff(bounds, edits)?
            .ok_or_else(|| "选中范围没有实际变化".into())
    }

    pub(crate) fn preview_diff(
        &mut self,
        bounds: Bounds,
        edits: Vec<Edit>,
    ) -> Result<Option<Counts>> {
        self.edit.idle()?;
        bounds.validate()?;
        if !(1..=MAX_EDITS).contains(&edits.len()) {
            return Err(format!("修改清单需含 1 至 {MAX_EDITS} 个格点"));
        }
        let pair = &self.pair;
        let prior = Bounds::of(pair);
        let mut next = prior;
        let mut delta = Vec::new();
        let mut seen = HashSet::new();
        let mut conflicts = Conflicts::default();
        let mut known: HashMap<String, u32> = pair
            .palette
            .iter()
            .enumerate()
            .map(|(i, m)| (m.state.clone(), i as u32))
            .collect();
        let mut materials = vec![];
        let mut counts = Counts::default();
        for Edit { at, before, after } in edits {
            let current = value(pair, at);
            let issue = if !seen.insert(at) {
                Some("重复坐标")
            } else if current != before {
                Some("修改前值不符")
            } else if !bounds.contains(at) {
                Some("超出清单范围")
            } else {
                self.edit.denied(at)
            };
            if let Some(e) = issue {
                conflicts.push(at, e, current);
                continue;
            }
            let from = index(pair, at);
            // 已加载的模组状态可以原样复用。新状态须经原版/模组表验证。
            let to = if let Some(&id) = known.get(&after) {
                id
            } else {
                let m = Material::resolve(&after).map_err(|e| format!("{at:?}  {e}"))?;
                let id = if let Some(&id) = known.get(&m.state) {
                    id
                } else {
                    let id = pair.palette.len() + materials.len();
                    if id >= 65536 {
                        return Err("调色板超过上限".into());
                    }
                    known.insert(m.state.clone(), id as u32);
                    materials.push(m);
                    id as u32
                };
                known.insert(after, id);
                id
            };
            if from == to {
                continue;
            }
            if from == 0 {
                if pair.non_air == 0 && counts.add == 0 {
                    next = Bounds { min: at, max: at };
                }
                counts.add += 1;
                next.extend(at);
            } else if to == 0 {
                counts.remove += 1;
            } else {
                counts.replace += 1;
            }
            delta.push(Delta { at, from, to });
        }
        conflicts.check()?;
        if counts.remove > 0 {
            // 绝对坐标保存在 delta 中，撤销先恢复原范围，再写回被裁掉的外层。
            let removed: HashSet<_> = delta
                .iter()
                .filter(|d| d.to == 0)
                .filter_map(|d| pair.index(d.at))
                .collect();
            let retained = pair
                .occupied_cells()
                .filter(|(i, _)| !removed.contains(i))
                .map(|(i, _)| pair.cell(i));
            let added = delta.iter().filter(|d| d.from == 0).map(|d| d.at);
            let (min, max) = pair.delivery_bounds(retained.chain(added));
            next = Bounds { min, max };
        }
        next.validate()?;
        if delta.is_empty() {
            return Ok(None);
        }
        if pair.non_air + counts.add <= counts.remove {
            return Err("不能清空整栋建筑".into());
        }
        let old_status = pair.info.status;
        let record = Record {
            delta,
            prior,
            next,
            old_status,
            new_status: if old_status == Status::Unassigned {
                old_status
            } else {
                Status::NeedsReview
            },
            palette_len: pair.palette.len(),
            from_id: self.edit.current,
            to_id: self.edit.revision + 1,
            counts,
        };
        self.pair.palette.extend(materials);
        for d in &record.delta {
            self.edit.markers.insert(
                d.at,
                if d.from == 0 {
                    0x12C391
                } else if d.to == 0 {
                    0xE56754
                } else {
                    0xFCAD37
                },
            );
        }
        self.apply(&record, true);
        self.edit.pending = Some(record);
        Ok(Some(counts))
    }

    pub fn accept(&mut self) -> Result<()> {
        let r = self.edit.pending.take().ok_or("没有待保留的候选")?;
        // 候选显示期间所有写入口（含锁）均冻结，内容已经一次性写入内存视图。
        self.edit.markers.clear();
        self.edit.remember(r);
        Ok(())
    }
    pub fn discard(&mut self) -> Result<()> {
        let r = self.edit.pending.take().ok_or("没有待放弃的候选")?;
        self.apply(&r, false);
        self.pair.palette.truncate(r.palette_len);
        self.edit.markers.clear();
        Ok(())
    }
    pub fn history(&mut self, redo: bool) -> Result<()> {
        self.edit.idle()?;
        let r = if redo {
            self.edit.redo.last()
        } else {
            self.edit.undo.last()
        }
        .ok_or("没有对应的历史操作")?;
        if self.edit.current != if redo { r.from_id } else { r.to_id } {
            return Err("历史操作与当前稿不符".into());
        }
        let mut conflicts = Conflicts::default();
        for d in &r.delta {
            let expected = if redo { d.from } else { d.to };
            if let Some(msg) = self
                .edit
                .denied(d.at)
                .or_else(|| (index(&self.pair, d.at) != expected).then_some("历史前值不符"))
            {
                conflicts.push(d.at, msg, value(&self.pair, d.at));
            }
        }
        conflicts.check()?;
        let r = if redo {
            self.edit.redo.pop()
        } else {
            self.edit.undo.pop()
        }
        .unwrap();
        self.apply(&r, redo);
        self.edit.revision += 1;
        if redo {
            self.edit.current = r.to_id;
            self.edit.undo.push(r);
        } else {
            self.edit.current = r.from_id;
            self.edit.redo.push(r);
        }
        Ok(())
    }
    pub fn confirm_zones(&mut self) -> Result<()> {
        self.edit.idle()?;
        if self.pair.info.status != Status::NeedsReview {
            return Err("没有待复核的功能区".into());
        }
        let b = Bounds::of(&self.pair);
        self.edit.remember(Record {
            delta: vec![],
            prior: b,
            next: b,
            old_status: Status::NeedsReview,
            new_status: Status::Ready,
            palette_len: self.pair.palette.len(),
            from_id: self.edit.current,
            to_id: self.edit.revision + 1,
            counts: Counts::default(),
        });
        self.pair.info.status = Status::Ready;
        Ok(())
    }
    pub fn save_as(&mut self, dest: &Path) -> Result<String> {
        self.edit.idle()?;
        let id = self.pair.save_copy(dest)?;
        self.edit.saved = self.edit.current;
        Ok(id)
    }

    fn apply(&mut self, r: &Record, forward: bool) {
        let target = if forward { r.next } else { r.prior };
        let resize = target != Bounds::of(&self.pair);
        if resize {
            self.resize(target);
        }
        for d in &r.delta {
            if let Some(i) = self.pair.index(d.at) {
                self.pair.data[i] = if forward { d.to } else { d.from };
            }
        }
        let c = r.counts;
        self.pair.non_air = if forward {
            self.pair.non_air + c.add - c.remove
        } else {
            self.pair.non_air + c.remove - c.add
        };
        if c.add != 0 || c.remove != 0 {
            self.pair.refresh_openings();
        }
        self.pair.info.status = if forward { r.new_status } else { r.old_status };
        if !self.mesh.enabled {
            return;
        }
        if resize {
            self.mesh = Mesh::new(&self.pair);
        } else {
            self.mesh.update(&self.pair, r.delta.iter().map(|d| d.at));
        }
    }

    fn resize(&mut self, bounds: Bounds) {
        // 保持选点的模型坐标。外扩或撤回外扩时才需要重排局部索引。
        let pick = self.picked.map(|i| self.pair.cell(i));
        let anchor = self.anchor.map(|i| self.pair.cell(i));
        let old_limit = self.range(self.view.axis).1;
        let size = std::array::from_fn(|k| (bounds.max[k] - bounds.min[k] + 1) as usize);
        let [w, h, d] = size;
        let mut data = vec![0; w * h * d];
        // 仅复制新旧范围的交集，沿 X 连续拷贝。移除很远的单格时无须再次扫完整个旧包围盒。
        let old = Bounds::of(&self.pair);
        let [x, y, z]: Cell = std::array::from_fn(|i| bounds.min[i].max(old.min[i]));
        let [x1, y1, z1]: Cell = std::array::from_fn(|i| bounds.max[i].min(old.max[i]));
        if x <= x1 {
            let len = (x1 - x + 1) as usize;
            for iy in y..=y1 {
                for iz in z..=z1 {
                    let at = [x, iy, iz];
                    let start = self.pair.index(at).expect("交集起点在旧范围内");
                    let [a, b, c]: [usize; 3] =
                        std::array::from_fn(|i| (at[i] - bounds.min[i]) as usize);
                    let to = a + w * (c + d * b);
                    data[to..to + len].copy_from_slice(&self.pair.data[start..start + len]);
                }
            }
        }
        self.pair.data = data;
        self.pair.info.size = size;
        self.pair.info.schematic_offset = bounds.min;
        self.picked = pick.and_then(|p| self.pair.index(p));
        self.anchor = anchor.and_then(|p| self.pair.index(p));
        let (lo, hi) = self.range(self.view.axis);
        self.view.limit = if self.view.limit == old_limit && !self.view.single && !self.show_zones {
            hi
        } else {
            self.view.limit.clamp(lo, hi)
        };
        if self.show_zones {
            self.refresh_colors();
        }
    }
}
