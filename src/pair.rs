//! 交换文件只携带实体和功能区，不具备还原原生设计或批准记录的语义。
mod nbt;
mod revision;
pub use revision::PreparedCopy;

use crate::{layout::Divider, Cell, Model, Result, DATA_VERSION};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, fs::File, io::Read, path::Path};

const SCHEMA: &str = "svoxel.regions.v1";
const MAX_SCHEM: usize = 96 << 20;
const MAX_JSON: usize = 128 << 20;

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ready,
    NeedsReview,
    Unassigned,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Regions {
    pub schema: String,
    pub building_id: String,
    pub revision: String,
    pub pair_id: String,
    pub schematic_sha256: String,
    pub size: [usize; 3],
    pub schematic_offset: Cell,
    pub data_version: i32,
    pub status: Status,
    pub levels: Vec<Level>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Level {
    pub id: String,
    pub y: i32,
    pub regions: Vec<Region>,
    pub boundaries: Vec<Divider>,
    pub void_cells: Vec<[i32; 2]>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub id: String,
    pub room: String,
    pub function: String,
    pub cells: Vec<[i32; 2]>,
}

#[derive(Debug)]
pub struct Material {
    pub state: String,
    pub rgb: [u8; 3],
}

#[derive(Debug)]
pub struct Pair {
    pub info: Regions,
    pub palette: Vec<Material>,
    pub data: Vec<u32>,
    pub non_air: usize,
    /// 旧版交换对只绑定稿号和投影摘要，不含分区内容摘要。
    pub enhanced: bool,
    /// 只在编辑旧稿时记录已核实的洞口偏差。不会写回原件或混入交换格式。
    pub opening_warning: Option<String>,
}

impl Pair {
    pub fn index(&self, at: Cell) -> Option<usize> {
        grid_index(self.info.size, self.info.schematic_offset, at)
    }

    pub fn refresh_openings(&mut self) {
        self.info.update_openings(&self.data);
    }

    pub fn cell(&self, index: usize) -> Cell {
        let [w, _, d] = self.info.size;
        let [x, y, z] = self.info.schematic_offset;
        [
            x + (index % w) as i32,
            y + (index / w / d) as i32,
            z + ((index / w) % d) as i32,
        ]
    }

    pub fn at(&self, at: Cell) -> Option<&str> {
        self.index(at)
            .map(|i| self.palette[self.data[i] as usize].state.as_str())
    }
}

fn grid_index(size: [usize; 3], origin: Cell, at: Cell) -> Option<usize> {
    let delta: [i64; 3] = std::array::from_fn(|i| at[i] as i64 - origin[i] as i64);
    if (0..3).any(|i| !(0..size[i] as i64).contains(&delta[i])) {
        return None;
    }
    let [x, y, z] = delta.map(|v| v as usize);
    Some(x + size[0] * (z + size[2] * y))
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn label(s: &str) -> bool {
    !s.trim().is_empty() && !s.chars().any(char::is_control)
}

impl Regions {
    // 必须使用当前体素数组的原点和尺寸，在另存裁边和生成摘要之前调用。
    fn update_openings(&mut self, data: &[u32]) -> Option<String> {
        let (size, origin) = (self.size, self.schematic_offset);
        let solid = |p| grid_index(size, origin, p).is_some_and(|i| data[i] != 0);
        let mut mismatch = None;
        for level in &mut self.levels {
            for b in &mut level.boundaries {
                let actual = b.occupied(solid);
                if actual == b.occupied_openings {
                    continue;
                }
                if mismatch.is_none() {
                    // 不把列表顺序当作几何差异。
                    let mut listed: HashSet<_> = b.occupied_openings.iter().copied().collect();
                    let at = actual
                        .iter()
                        .find(|p| !listed.remove(*p))
                        .copied()
                        .or_else(|| listed.into_iter().next())
                        .or_else(|| {
                            (actual.len() != b.occupied_openings.len())
                                .then(|| b.occupied_openings[0])
                        });
                    if let Some(p) = at {
                        mismatch = Some(format!(
                            "{} / {} {p:?} 的 occupied_openings 与实际方块不符",
                            level.id, b.id
                        ));
                    }
                }
                b.occupied_openings = actual;
            }
        }
        mismatch
    }

    // 只对结构化内容取摘要，不依赖 JSON 的空白或成员顺序，也不形成双向文件哈希循环。
    fn content_digest(&self) -> Result<String> {
        let mut h = Sha256::new();
        serde_json::to_writer(&mut h, &(self.status, &self.levels)).map_err(|e| e.to_string())?;
        Ok(format!("{:x}", h.finalize()))
    }

    fn validate(&self) -> Result<()> {
        if self.schema != SCHEMA {
            return Err("分区 schema 不支持".into());
        }
        if [&self.building_id, &self.revision]
            .iter()
            .any(|s| !label(s) || s.contains('@'))
            || self.pair_id != format!("{}@{}", self.building_id, self.revision)
        {
            return Err("pair_id 与 building_id、revision 不符".into());
        }
        if (self.status == Status::Unassigned) != self.levels.is_empty() {
            return Err("分区 status 与 levels 不符".into());
        }
        let min = self.schematic_offset;
        let inside = |p: Cell| {
            (0..3).all(|i| (0..self.size[i] as i64).contains(&(p[i] as i64 - min[i] as i64)))
        };
        let mut floors = HashSet::new();
        // 尺寸已在 NBT 读取时限制并和 JSON 比对。密集分区不再逐格建立哈希表。
        let [width, height, depth] = self.size;
        let mut used = vec![false; width * height * depth];
        let mut claim = |p: Cell| {
            if !inside(p) {
                return false;
            }
            let [x, y, z]: [usize; 3] = std::array::from_fn(|i| (p[i] - min[i]) as usize);
            !std::mem::replace(&mut used[x + width * (z + depth * y)], true)
        };
        for l in &self.levels {
            if !label(&l.id)
                || !floors.insert(&l.id)
                || !inside([min[0], l.y, min[2]])
                || l.regions.is_empty()
            {
                return Err(format!("楼层 {} 的 id、y 或 regions 无效", l.id));
            }
            let cell = |&[x, z]: &[i32; 2]| [x, l.y, z];
            let mut ids = HashSet::new();
            for r in &l.regions {
                if !label(&r.id)
                    || !label(&r.function)
                    || !label(&r.room)
                    || !ids.insert(&r.id)
                    || r.cells.is_empty()
                {
                    return Err(format!("{} 区域 {} 的编号、用途或覆盖无效", l.id, r.id));
                }
                for p in &r.cells {
                    if !claim(cell(p)) {
                        return Err(format!("{} 区域 {} 格点 {p:?} 越界或重复", l.id, r.id));
                    }
                }
            }
            for p in &l.void_cells {
                if !claim(cell(p)) {
                    return Err(format!("{} 洞口 {p:?} 越界或重叠", l.id));
                }
            }
            let mut boundaries = HashSet::new();
            for b in &l.boundaries {
                if !label(&b.id)
                    || !boundaries.insert(&b.id)
                    || b.line.is_empty()
                    || b.line.iter().any(|p| !inside(cell(p)))
                    || b.adjacent.iter().any(|id| !ids.contains(id))
                    || b.openings
                        .iter()
                        .chain(&b.occupied_openings)
                        .any(|&p| !inside(p))
                {
                    return Err(format!("{} 边界 {} 的编号、坐标或关联不符", l.id, b.id));
                }
            }
        }
        Ok(())
    }
}

pub fn read(schematic: &Path, regions: &Path) -> Result<Pair> {
    read_files(schematic, regions, false)
}

/// 仅编辑入口可恢复旧版过时的派生数据。任何摘要或坐标校验失败仍拒绝载入。
pub fn read_for_edit(schematic: &Path, regions: &Path) -> Result<Pair> {
    read_files(schematic, regions, true)
}

fn read_files(schematic: &Path, regions: &Path, for_edit: bool) -> Result<Pair> {
    fn bytes(p: &Path, cap: usize) -> Result<Vec<u8>> {
        let mut b = Vec::new();
        File::open(p)
            .and_then(|f| f.take(cap as u64 + 1).read_to_end(&mut b))
            .map_err(|e| {
                format!(
                    "{} 读取失败，{e}",
                    p.file_name().unwrap_or_default().to_string_lossy()
                )
            })?;
        if b.len() > cap {
            return Err(format!("文件超过 {} MiB", cap >> 20));
        }
        Ok(b)
    }
    decode_pair(
        &bytes(schematic, MAX_SCHEM)?,
        &bytes(regions, MAX_JSON)?,
        for_edit,
    )
}

pub fn open(schematic: &[u8], json: &[u8]) -> Result<Pair> {
    decode_pair(schematic, json, false)
}

fn decode_pair(schematic: &[u8], json: &[u8], for_edit: bool) -> Result<Pair> {
    if schematic.len() > MAX_SCHEM || json.len() > MAX_JSON {
        return Err("交换文件过大".into());
    }
    let mut info: Regions =
        serde_json::from_slice(json.strip_prefix(b"\xef\xbb\xbf").unwrap_or(json))
            .map_err(|e| format!("分区 JSON 无效，{e}"))?;
    let s = nbt::decode(schematic)?;
    if s.id != info.pair_id {
        return Err("pair_id 不同，请选择同一栋、同一稿的文件".into());
    }
    if info.schematic_sha256 != digest(schematic) {
        return Err("schematic_sha256 不符，投影文件已变化".into());
    }
    if info.size != s.size {
        return Err("size 与投影尺寸不符".into());
    }
    if info.schematic_offset != s.offset {
        return Err("schematic_offset 与投影坐标不符".into());
    }
    if info.data_version != DATA_VERSION {
        return Err("data_version 与投影版本不符".into());
    }
    info.validate()?;
    if let Some(expected) = &s.binding {
        if info.content_digest()? != *expected {
            return Err("regions_sha256 不符，分区内容已变化".into());
        }
    }
    let non_air = s.non_air;
    if non_air == 0 {
        return Err("投影中没有实体方块".into());
    }
    let opening_warning = info.update_openings(&s.data);
    if let Some(reason) = &opening_warning {
        if !for_edit || s.binding.is_none() {
            return Err(reason.clone());
        }
        info.status = Status::NeedsReview;
    }
    Ok(Pair {
        info,
        opening_warning,
        palette: s.palette,
        data: s.data,
        non_air,
        enhanced: s.binding.is_some(),
    })
}

/// 从本次批准的实体提取。无名自由格和整面屋盖不能作为可用房间交给下游。
pub(crate) fn encode(
    model: &Model,
    building_id: &str,
    revision: &str,
    mut review: bool,
) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut levels = vec![];
    for l in &model.building.as_ref().ok_or("缺少实体设计")?.levels {
        let mut regions = vec![];
        for r in &l.regions {
            if !label(&r.id) || !label(&r.function) || r.function == "未分配" {
                review |= r.function != "整面覆盖";
                continue;
            }
            regions.push(Region {
                id: r.id.clone(),
                room: if label(&r.room) {
                    r.room.clone()
                } else {
                    r.id.clone()
                },
                function: r.function.clone(),
                cells: r.cells.iter().copied().collect(),
            });
        }
        if regions.is_empty() {
            continue;
        }
        let mut boundaries = l.boundaries.clone();
        for b in &mut boundaries {
            b.adjacent.retain(|id| regions.iter().any(|r| r.id == *id));
        }
        levels.push(Level {
            id: l.id.clone(),
            y: l.y,
            regions,
            boundaries,
            void_cells: l.void_cells.iter().copied().collect(),
        });
    }
    let mut info = Regions {
        schema: SCHEMA.into(),
        building_id: building_id.into(),
        revision: revision.into(),
        pair_id: format!("{building_id}@{revision}"),
        schematic_sha256: String::new(),
        size: model.size,
        schematic_offset: model.min,
        data_version: model.data_version,
        status: if levels.is_empty() {
            Status::Unassigned
        } else if review {
            Status::NeedsReview
        } else {
            Status::Ready
        },
        levels,
    };
    let schem = model.schematic_with_binding(Some((&info.pair_id, &info.content_digest()?)))?;
    info.schematic_sha256 = digest(&schem);
    Ok((schem, serde_json::to_vec(&info).map_err(|e| e.to_string())?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::encode_grid;
    use std::collections::BTreeMap;

    #[test]
    fn even_a_bound_pair_must_match_the_actual_opening_cells() {
        let window = [-1, 3, 4];
        let mut info: Regions = serde_json::from_value(serde_json::json!({
            "schema": SCHEMA, "building_id":"test", "revision":"1", "pair_id":"test@1",
            "schematic_sha256":"", "size":[2,1,1], "schematic_offset":[-2,3,4],
            "data_version":DATA_VERSION, "status":"ready",
            "levels":[{"id":"L1","y":3,"void_cells":[],
                "regions":[{"id":"hall","room":"hall","function":"room","cells":[[-2,4]]}],
                "boundaries":[{"id":"west","construction":"exterior","adjacent":["hall"],
                    "line":[[-1,4]],"openings":[window],"occupied_openings":[]}]
            }]
        }))
        .unwrap();
        let palette = BTreeMap::from([("minecraft:air", 0), ("minecraft:glass", 1)]);
        // 模拟旧工作台输出，内容摘要和文件摘要都能通过，只有洞口占用错误。
        let raw = encode_grid(
            info.size,
            info.schematic_offset,
            &palette,
            [1, 1],
            Some((&info.pair_id, &info.content_digest().unwrap())),
        )
        .unwrap();
        info.schematic_sha256 = digest(&raw);
        let json = serde_json::to_vec(&info).unwrap();
        assert!(open(&raw, &json).unwrap_err().contains("[-1, 3, 4]"));
        let p = decode_pair(&raw, &json, true).unwrap();
        assert!(p.opening_warning.is_some());
        assert_eq!(p.info.status, Status::NeedsReview);
        assert_eq!(p.info.levels[0].boundaries[0].occupied_openings, [window]);
        info.levels[0].regions[0].function = "changed".into();
        assert!(decode_pair(&raw, &serde_json::to_vec(&info).unwrap(), true)
            .unwrap_err()
            .contains("regions_sha256"));
    }
}
