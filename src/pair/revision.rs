//! 工作台另存只写新的交换目录，不接触原工程、审批或原始 NBT。
use super::{digest, read, Material, Pair, Result};
use crate::{export::encode_grid, Block, Cell, MAX_VOLUME};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::Write,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

impl Pair {
    /// 刷新当前调色板的显示颜色，不改变索引、方块状态、分区、候选或历史。
    pub fn refresh_mod_colors(&mut self) -> bool {
        let mut changed = false;
        for p in &mut self.palette {
            if !p.state.starts_with("minecraft:") {
                if let Ok(rgb) = crate::blocks::display_color(&p.state) {
                    if p.rgb != rgb {
                        p.rgb = rgb;
                        changed = true;
                    }
                }
            }
        }
        changed
    }
}

impl Material {
    /// 工作台写入新状态复用生产端原版/模组属性表，不让拼错的 ID 进入调色板。
    pub fn resolve(state: &str) -> Result<Self> {
        let Block((name, rgb)) = Block::try_from(state.to_owned())?;
        Ok(Self {
            state: name.to_string(),
            rgb,
        })
    }
}

fn stamp() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    format!(
        "wb-{:x}-{:x}-{:x}",
        now.as_nanos(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

fn persist(path: &Path, b: &[u8]) -> Result<()> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    f.write_all(b)
        .and_then(|_| f.sync_all())
        .map_err(|e| e.to_string())
}

/// 一份投影布局供成对另存和增量恢复共用。恢复时可直接重排内存，
/// 无须为每笔修改编码 NBT、压缩、写盘再解码。
struct Grid<'a> {
    lo: Cell,
    size: [usize; 3],
    palette: BTreeMap<&'a str, u32>,
    remap: Vec<u32>,
}

impl Pair {
    pub fn dimensions(min: Cell, max: Cell) -> Result<[usize; 3]> {
        let mut size = [0; 3];
        for i in 0..3 {
            let n = max[i] as i64 - min[i] as i64 + 1;
            if !(1..=32767).contains(&n)
                || min[i].unsigned_abs() > 30_000_000
                || max[i].unsigned_abs() > 30_000_000
            {
                return Err("模型坐标或跨度超出交换格式".into());
            }
            size[i] = n as usize;
        }
        if size.iter().product::<usize>() > MAX_VOLUME {
            return Err("模型体积超过 16,777,216 格".into());
        }
        Ok(size)
    }

    /// 按原始网格顺序返回非空气格。整段为空时一次跳过，末段可能不足 256 格。
    /// 历史重放可在 non_air 更新前调用，因此只以实际材料编号为准。
    pub fn occupied_cells(&self) -> impl Iterator<Item = (usize, u32)> + '_ {
        const AIR: [u32; 256] = [0; 256];
        self.data
            .chunks(AIR.len())
            .enumerate()
            .filter(|(_, page)| *page != &AIR[..page.len()])
            .flat_map(|(n, page)| {
                page.iter()
                    .enumerate()
                    .filter_map(move |(i, &id)| (id != 0).then_some((n * AIR.len() + i, id)))
            })
    }

    /// 预览、历史回放、成对另存共用同一份范围规则。调用方传入最终非空气格。
    pub fn delivery_bounds(&self, cells: impl Iterator<Item = Cell>) -> (Cell, Cell) {
        let mut lo = [i32::MAX; 3];
        let mut hi = [i32::MIN; 3];
        let mut include = |p: Cell| {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        };
        cells.for_each(&mut include);
        // 外墙拆除后仍需保留待复核的分区、洞口和边界坐标，禁止静默裁掉。
        for l in &self.info.levels {
            for &[x, z] in l
                .regions
                .iter()
                .flat_map(|r| &r.cells)
                .chain(&l.void_cells)
                .chain(l.boundaries.iter().flat_map(|b| &b.line))
            {
                include([x, l.y, z]);
            }
            for p in l.boundaries.iter().flat_map(|b| &b.openings) {
                include(*p);
            }
        }
        (lo, hi)
    }
    fn grid(&self, outside: &[(Cell, u32)]) -> Result<Grid<'_>> {
        let mut palette = BTreeMap::from([("minecraft:air", 0u32)]);
        let mut remap = vec![0; self.palette.len()];
        let placed = self
            .occupied_cells()
            .map(|(i, v)| (self.cell(i), v))
            .chain(outside.iter().copied())
            .map(|(at, id)| {
                let id = id as usize;
                if remap[id] == 0 {
                    let s = self.palette[id].state.as_str();
                    let next = palette.len() as u32;
                    remap[id] = *palette.entry(s).or_insert(next);
                }
                at
            });
        let (lo, hi) = self.delivery_bounds(placed);
        if palette.len() == 1 {
            return Err("没有实体可另存".into());
        }
        if palette.len() > 65536 {
            return Err("调色板超过上限".into());
        }
        Ok(Grid {
            lo,
            size: Self::dimensions(lo, hi)?,
            palette,
            remap,
        })
    }

    /// 已保留的历史状态与读入 .schem 一样可以来自不再安装的模组。
    /// 只接受调用方核对过批次摘要和逐格前值的最终差异。新候选仍用 Material::resolve。
    pub fn replay_revision(mut self, rev: &str, changes: HashMap<Cell, String>) -> Result<Self> {
        let mut known: HashMap<_, _> = self
            .palette
            .iter()
            .enumerate()
            .map(|(id, m)| (m.state.clone(), id as u32))
            .collect();
        let mut outside = Vec::new();
        for (at, state) in changes {
            let id = match known.get(&state) {
                Some(&id) => id,
                None => {
                    let rgb = crate::blocks::display_color(&state)?;
                    let id = self.palette.len() as u32;
                    known.insert(state.clone(), id);
                    self.palette.push(Material { state, rgb });
                    id
                }
            };
            if let Some(i) = self.index(at) {
                self.data[i] = id;
            } else if id != 0 {
                outside.push((at, id));
            }
        }
        outside.sort_unstable_by_key(|&([x, y, z], _)| (y, z, x));
        // 先合并差异再算边界，平移时不分配覆盖新旧两端的巨型空数组。
        let Grid {
            lo, size, remap, ..
        } = self.grid(&outside)?;
        let mut count = 0;
        // 尺寸与原点未变时不需要第二个稠密数组。0 始终是空气。
        let data =
            if self.info.size == size && self.info.schematic_offset == lo && outside.is_empty() {
                for id in &mut self.data {
                    if *id != 0 {
                        *id = remap[*id as usize];
                        count += 1;
                    }
                }
                std::mem::take(&mut self.data)
            } else {
                let mut data = vec![0; size.iter().product()];
                for (at, id) in self
                    .occupied_cells()
                    .map(|(i, v)| (self.cell(i), v))
                    .chain(outside)
                {
                    let i = super::grid_index(size, lo, at).ok_or("历史方块超出恢复范围")?;
                    data[i] = remap[id as usize];
                    count += 1;
                }
                data
            };
        // 与磁盘快照相同，只保留还在使用的材料，避免已移除状态绕过新输入验证。
        let mut materials: Vec<_> = self
            .palette
            .into_iter()
            .enumerate()
            .filter(|(i, _)| *i == 0 || remap[*i] != 0)
            .map(|(i, m)| (remap[i], m))
            .collect();
        materials.sort_unstable_by_key(|m| m.0);
        materials.dedup_by_key(|m| m.0);
        self.palette = materials.into_iter().map(|(_, m)| m).collect();
        self.data = data;
        self.non_air = count;
        self.info.revision = rev.into();
        self.info.pair_id = format!("{}@{rev}", self.info.building_id);
        self.info.schematic_sha256.clear();
        self.info.schematic_offset = lo;
        self.info.size = size;
        self.refresh_openings();
        self.info.validate()?;
        self.opening_warning = None;
        Ok(self)
    }

    fn revision_bytes(&self, rev: &str) -> Result<(Vec<u8>, Vec<u8>)> {
        let Grid {
            lo,
            size,
            palette,
            remap,
        } = self.grid(&[])?;
        let mut info = self.info.clone();
        info.update_openings(&self.data);
        info.revision = rev.into();
        info.pair_id = format!("{}@{}", info.building_id, rev);
        info.schematic_offset = lo;
        info.size = size;
        info.validate()?;
        let [w, h, d] = info.size;
        let indices = (0..w * h * d).map(|i| {
            let p = [
                lo[0] + (i % w) as i32,
                lo[1] + (i / w / d) as i32,
                lo[2] + ((i / w) % d) as i32,
            ];
            self.index(p).map_or(0, |j| remap[self.data[j] as usize])
        });
        let raw = encode_grid(
            info.size,
            lo,
            &palette,
            indices,
            Some((&info.pair_id, &info.content_digest()?)),
        )?;
        info.schematic_sha256 = digest(&raw);
        let json = serde_json::to_vec(&info).map_err(|e| e.to_string())?;
        Ok((raw, json))
    }

    /// 独立工作区和另存目录共用同一套原工程隔离规则。
    pub fn check_destination(dest: &Path) -> Result<&Path> {
        let parent = dest
            .parent()
            .filter(|_| dest.file_name().is_some())
            .ok_or("请选择新版本文件夹")?;
        // 跟随目录联接检查实际位置。任务输出只能有正式三件，归档必须可原样复核。
        let actual = fs::canonicalize(if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        })
        .map_err(|e| e.to_string())?;
        for path in actual.ancestors() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let reserved = name.eq_ignore_ascii_case(".svoxel")
                || (name.eq_ignore_ascii_case("output")
                    && path.parent().is_some_and(|p| p.join(".svoxel").is_dir()))
                || (path.join("manifest.json").is_file()
                    && path.join("output").is_dir()
                    && path.join("drawings").is_dir());
            if reserved {
                return Err("请将修订副本另存到正式任务和归档之外的新文件夹".into());
            }
        }
        Ok(parent)
    }

    pub fn save_copy(&self, dest: &Path) -> Result<String> {
        self.prepare_copy(dest)?.publish()
    }

    /// 编码、写入和回读在协作锁外完成。只把已经逐格核对的文件对交给发布方。
    pub fn prepare_copy(&self, dest: &Path) -> Result<PreparedCopy> {
        let parent = Self::check_destination(dest)?;
        check_new(dest)?;
        let rev = stamp();
        let tmp = parent.join(format!(".{rev}.pending"));
        let (schem, regions) = self.revision_bytes(&rev)?;
        fs::create_dir(&tmp).map_err(|e| format!("不能创建临时目录，{e}"))?;
        let mut copy = PreparedCopy {
            dest: dest.into(),
            tmp,
            published: false,
            pair_id: String::new(),
            digests: [digest(&schem), digest(&regions)],
        };
        let a = copy.tmp.join("building.schem");
        let b = copy.tmp.join("building.regions.json");
        persist(&a, &schem)?;
        persist(&b, &regions)?;
        if fs::read(&a).map_err(|e| e.to_string())? != schem
            || fs::read(&b).map_err(|e| e.to_string())? != regions
        {
            return Err("另存回读与写入字节不符".into());
        }
        let checked = read(&a, &b)?;
        if !checked.enhanced
            || checked.info.revision != rev
            || checked.info.status != self.info.status
            || checked.non_air != self.non_air
            || self.data.iter().enumerate().any(|(i, &id)| {
                id != 0
                    && checked.at(self.cell(i)) != Some(self.palette[id as usize].state.as_str())
            })
        {
            return Err("另存后逐格核对未通过".into());
        }

        copy.pair_id = checked.info.pair_id;
        Ok(copy)
    }
}
fn check_new(dest: &Path) -> Result<()> {
    match fs::symlink_metadata(dest) {
        Ok(_) => Err("目标已存在，请为副本选择新目录".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
pub struct PreparedCopy {
    dest: std::path::PathBuf,
    tmp: std::path::PathBuf,
    published: bool,
    pub pair_id: String,
    pub digests: [String; 2],
}
impl PreparedCopy {
    pub fn publish(mut self) -> Result<String> {
        check_new(&self.dest)?;
        fs::rename(&self.tmp, &self.dest).map_err(|e| format!("无法发布新目录，{e}"))?;
        self.published = true;
        Ok(std::mem::take(&mut self.pair_id))
    }
}
impl Drop for PreparedCopy {
    fn drop(&mut self) {
        if !self.published {
            for name in ["building.schem", "building.regions.json"] {
                let _ = fs::remove_file(self.tmp.join(name));
            }
            let _ = fs::remove_dir(&self.tmp);
        }
    }
}
