//! 楼层按 XZ 格网分区。分界与建墙是两个动作，虚拟线和开放线不写方块。
use crate::{curves, frame, voxel, Cell, Model, Result, Spec, MAX_VOLUME};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
type Tile = [i32; 2];
type Tiles = BTreeSet<Tile>;

#[derive(Deserialize)]
pub struct Floor {
    pub(crate) id: String,
    pub(crate) height: i32,
    block: Option<crate::Block>,
    outline: Vec<String>,
    #[serde(default)]
    voids: Vec<Vec<String>>,
    #[serde(default)]
    boundaries: Vec<Boundary>,
    #[serde(default)]
    spaces: Vec<Space>,
}

// 与文件对读取使用相同标签规则。空编号保留给未命名的自动分区。
pub(super) fn valid_label(s: &str) -> bool {
    !s.trim().is_empty() && !s.chars().any(char::is_control)
}

pub(super) fn validate_labels(floors: &[Floor]) -> Result<()> {
    let mut levels = BTreeSet::new();
    for f in floors {
        if !valid_label(&f.id) || !levels.insert(&f.id) {
            return Err(format!("楼层编号 {:?} 无效或重复", f.id));
        }
        let mut edges = BTreeSet::new();
        for b in &f.boundaries {
            if !valid_label(&b.id) || !edges.insert(&b.id) {
                return Err(format!("楼层 {} 的边界编号 {:?} 无效或重复", f.id, b.id));
            }
        }
        let mut ids = BTreeSet::new();
        for (i, s) in f.spaces.iter().enumerate() {
            if !valid_label(&s.id)
                || !ids.insert(&s.id)
                || !valid_label(&s.function)
                || s.room.as_deref().is_some_and(|r| !valid_label(r))
            {
                return Err(format!("楼层 {} spaces[{i}] 区域 {:?} 的编号重复、为空或标签含控制字符，请检查 id、function 和 room", f.id, s.id));
            }
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct Space {
    id: String,
    function: String,
    seed: String,
    #[serde(default)]
    room: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Construction {
    Exterior,
    Partition,
    Virtual,
    Open,
    Existing,
}

#[derive(Deserialize)]
struct Boundary {
    id: String,
    edges: Vec<String>,
    construction: Construction,
    block: Option<crate::Block>,
    #[serde(default)]
    openings: Vec<Opening>,
}

#[derive(Deserialize)]
struct Opening {
    at: String,
    width: usize,
    height: i32,
    #[serde(default)]
    sill: i32,
}

#[derive(Debug, Serialize)]
pub struct Level {
    pub id: String,
    pub y: i32,
    pub regions: Vec<Region>,
    pub boundaries: Vec<Divider>,
    pub slab_cells: usize,
    pub void_cells: Tiles,
}

#[derive(Debug, Serialize)]
pub struct Region {
    pub id: String,
    pub room: String,
    pub function: String,
    pub cells: Tiles,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Divider {
    pub(crate) id: String,
    pub(crate) construction: Construction,
    pub(crate) adjacent: Vec<String>,
    pub(crate) line: Vec<Tile>,
    pub(crate) openings: Vec<Cell>,
    pub(crate) occupied_openings: Vec<Cell>,
}
impl Divider {
    // 设计洞口不随修订改变。生产端和工作台只从最终占格派生占用列表。
    pub(crate) fn occupied(&self, solid: impl Fn(Cell) -> bool) -> Vec<Cell> {
        self.openings
            .iter()
            .copied()
            .filter(|&p| solid(p))
            .collect()
    }
}
#[derive(Debug, Serialize)]
pub struct Fill {
    pub(crate) level: String,
    pub(crate) part: String,
    pub(crate) block: String,
    pub(crate) cells: Vec<Cell>,
}

fn neighbors([x, z]: Tile) -> [Tile; 4] {
    [[x - 1, z], [x + 1, z], [x, z - 1], [x, z + 1]]
}
fn flood(seed: Tile, free: &mut Tiles) -> Tiles {
    let mut result = Tiles::new();
    let mut stack = vec![seed];
    while let Some(p) = stack.pop() {
        if free.remove(&p) {
            result.insert(p);
            stack.extend(neighbors(p));
        }
    }
    result
}

fn charge(budget: &mut usize, n: usize) -> Result<()> {
    *budget = budget.checked_sub(n).ok_or("楼层范围或累计填充格数过大")?;
    Ok(())
}

struct Lines<'a> {
    spec: &'a Spec,
    grid: voxel::Grid,
    index: BTreeMap<&'a str, usize>,
    cache: BTreeMap<usize, Vec<Cell>>,
    steps: usize,
    samples: usize,
    budget: usize,
}

impl Lines<'_> {
    fn point(&self, name: &str, y: i32) -> Result<Tile> {
        let [x, py, z] = self
            .spec
            .points
            .get(name)
            .ok_or_else(|| format!("找不到点 {name}"))?
            .cell();
        if y != py {
            return Err(format!("点 {name} 必须落在楼层 Y={y}"));
        }
        Ok([x, z])
    }
    fn chain(
        &mut self,
        refs: &[String],
        floor: Option<i32>,
        closed: bool,
    ) -> Result<(i32, Vec<Tile>)> {
        let mut points = Vec::new();
        let mut y = floor;
        for id in refs {
            let key = id.strip_prefix('-').unwrap_or(id);
            let i = *self
                .index
                .get(key)
                .ok_or_else(|| format!("找不到曲线 {id}"))?;
            if let std::collections::btree_map::Entry::Vacant(slot) = self.cache.entry(i) {
                let tr = curves::trace(self.spec, &self.spec.curves[i], &mut self.samples)?;
                slot.insert(voxel::rasterize(self.grid, &tr.samples, &mut self.steps)?);
            }
            let cells = &self.cache[&i];
            charge(&mut self.budget, cells.len())?;
            for n in 0..cells.len() {
                let [x, py, z] = cells[if id.starts_with('-') {
                    cells.len() - 1 - n
                } else {
                    n
                }];
                if *y.get_or_insert(py) != py {
                    return Err(format!("楼层线 {id} 不在同一标高"));
                }
                if points.last() != Some(&[x, z]) {
                    if n == 0 && !points.is_empty() {
                        return Err(format!("边界在 {id} 处断开，请检查方向"));
                    }
                    points.push([x, z]);
                }
            }
        }
        if points.len() < 2 || (closed && points.first() != points.last()) {
            return Err("楼板或洞口轮廓未闭合，或分界没有长度".into());
        }
        Ok((y.unwrap(), points))
    }

    // 从包围盒外侧漫灌，剩余内部格不含轮廓，凹形与反向边共用该算法。
    fn interior(&mut self, ring: &[Tile]) -> Result<Tiles> {
        let (lo, hi) = bounds(ring.iter().copied());
        let [x, z] = lo;
        let [u, v] = hi;
        charge(
            &mut self.budget,
            ((u - x + 3) as usize).saturating_mul((v - z + 3) as usize),
        )?;
        let mut free: Tiles = (x - 1..=u + 1)
            .flat_map(|a| (z - 1..=v + 1).map(move |b| [a, b]))
            .collect();
        for p in ring {
            free.remove(p);
        }
        flood([x - 1, z - 1], &mut free);
        Ok(free)
    }
}

fn bounds<const N: usize>(pts: impl Iterator<Item = [i32; N]>) -> ([i32; N], [i32; N]) {
    pts.fold(([i32::MAX; N], [i32::MIN; N]), |(mut lo, mut hi), p| {
        for i in 0..N {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
        (lo, hi)
    })
}

struct Infill<'a> {
    model: &'a mut Model,
    enabled: bool,
    fills: Vec<Fill>,
}
impl Infill<'_> {
    fn add(
        &mut self,
        level: &str,
        part: &str,
        color: frame::Swatch,
        points: impl Iterator<Item = Cell>,
    ) {
        if !self.enabled {
            return;
        }
        let mut cells = Vec::new();
        for p in points {
            // 主体已有梁柱和梯段优先，同一格只能属于一份填充记录。
            if let std::collections::btree_map::Entry::Vacant(e) = self.model.blocks.entry(p) {
                e.insert(color.clone());
                cells.push(p);
            }
        }
        if !cells.is_empty() {
            self.fills.push(Fill {
                level: level.into(),
                part: part.into(),
                block: color.0.to_string(),
                cells,
            });
        }
    }
}

fn divide(f: &Floor, lines: &mut Lines, build: &mut Infill) -> Result<(Level, Vec<Tile>)> {
    if !(0..=32767).contains(&f.height) {
        return Err(format!("楼层 {} 高度越界", f.id));
    }
    let (y, outline) = lines.chain(&f.outline, None, true)?;
    let mut free = lines.interior(&outline)?;
    let mut holes = Tiles::new();
    for refs in &f.voids {
        let (_, ring) = lines.chain(refs, Some(y), true)?;
        holes.extend(lines.interior(&ring)?);
    }
    free.retain(|pt| !holes.contains(pt));
    let slab_cells = free.len() + outline.iter().copied().collect::<Tiles>().len();
    build.add(
        &f.id,
        "slab",
        frame::material(f.block.as_ref(), "floor"),
        free.iter().chain(outline.iter()).map(|&[x, z]| [x, y, z]),
    );
    let mut dividers = Vec::new();
    for b in &f.boundaries {
        let (_, line) = lines.chain(&b.edges, Some(y), false)?;
        let wall = matches!(
            b.construction,
            Construction::Exterior | Construction::Partition
        );
        if !wall && b.block.is_some() {
            return Err(format!("分界 {} 不生成实体墙，无法指定 block", b.id));
        }
        let mut openings = BTreeSet::new();
        for p in &line {
            free.remove(p);
        }
        for o in &b.openings {
            let at = lines.point(&o.at, y)?;
            let i = line
                .iter()
                .position(|&p| p == at)
                .ok_or_else(|| format!("洞口 {} 未落在边界 {}", o.at, b.id))?;
            if o.width == 0
                || o.width > line.len()
                || o.height < 1
                || o.sill < 0
                || o.height.saturating_add(o.sill) >= f.height
            {
                return Err(format!("{} 洞口尺寸超出当前墙面", b.id));
            }
            let start = i.checked_sub((o.width - 1) / 2).ok_or("洞口越过边界起点")?;
            let cols = line.get(start..start + o.width).ok_or("洞口越过边界终点")?;
            charge(&mut lines.budget, o.width * o.height as usize)?;
            for &[x, z] in cols {
                for h in 1..=o.height {
                    openings.insert([x, y + o.sill + h, z]);
                }
            }
        }
        if wall {
            charge(
                &mut lines.budget,
                line.len().saturating_mul(f.height as usize),
            )?;
            let role = if b.construction == Construction::Exterior {
                "exterior"
            } else {
                "partition"
            };
            let volume = line
                .iter()
                .flat_map(|&[x, z]| (1..f.height).map(move |d| [x, y + d, z]));
            build.add(
                &f.id,
                &b.id,
                frame::material(b.block.as_ref(), role),
                volume.filter(|p| !openings.contains(p)),
            );
        }
        dividers.push(Divider {
            id: b.id.clone(),
            construction: b.construction,
            adjacent: vec![],
            line,
            openings: openings.into_iter().collect(),
            occupied_openings: vec![],
        });
    }
    let mut regions = Vec::new();
    let mut owner = BTreeMap::new();
    for space in &f.spaces {
        let seed = lines.point(&space.seed, y)?;
        if !free.contains(&seed) {
            return Err(format!(
                "区域 {} 种子点未处于独立的可分区域，请检查边界及梯洞",
                space.id
            ));
        }
        let cells = flood(seed, &mut free);
        for &p in &cells {
            owner.insert(p, regions.len());
        }
        regions.push(Region {
            id: space.id.clone(),
            room: space.room.clone().unwrap_or_else(|| space.id.clone()),
            function: space.function.clone(),
            cells,
        });
    }
    // 未指明功能的区域不推断用途，由复核者决定是否补充。
    if !free.is_empty() {
        regions.push(Region {
            id: String::new(),
            room: String::new(),
            function: if f.height == 0 {
                "整面覆盖"
            } else {
                "未分配"
            }
            .into(),
            cells: free,
        });
    }
    for div in &mut dividers {
        // 只取每一小段的两侧。端点正前方属于另一分区时，不把它误认作邻居。
        let mut ids = BTreeSet::new();
        for pair in div.line.windows(2) {
            let dx = pair[1][0] - pair[0][0];
            let dz = pair[1][1] - pair[0][1];
            for &[x, z] in pair {
                for tile in [[x - dz, z + dx], [x + dz, z - dx]] {
                    if let Some(id) = owner.get(&tile) {
                        ids.insert(id);
                    }
                }
            }
        }
        div.adjacent = ids.into_iter().map(|&i| regions[i].id.clone()).collect();
    }
    Ok((
        Level {
            id: f.id.clone(),
            y,
            regions,
            boundaries: dividers,
            slab_cells,
            void_cells: holes,
        },
        outline,
    ))
}

pub(super) fn construct(
    spec: &Spec,
    grid: voxel::Grid,
    floors: &[Floor],
    model: &mut Model,
    enabled: bool,
    draw_sheet: bool,
) -> Result<(Vec<Level>, Vec<Fill>, String)> {
    // 无楼层时不建分区索引，也不复制主体格点。旧线框允许省略曲线 id，
    // 测量使用已生成的边名；独立曲面仍由后续 surface::apply 处理。
    if floors.is_empty() {
        return Ok((Vec::new(), Vec::new(), String::new()));
    }
    let mut lines = Lines {
        spec,
        grid,
        index: spec
            .curves
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.id.as_deref().map(|id| (id, i)))
            .collect(),
        cache: spec
            .curves
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.plan_only)
            .zip(&model.edges)
            .map(|((i, _), e)| (i, e.cells.clone()))
            .collect(),
        steps: 400_000,
        samples: 200_000,
        budget: 1_000_000,
    };
    let mut output = Infill {
        model,
        enabled,
        fills: vec![],
    };
    let mut levels = vec![];
    let mut diagrams = Vec::new();
    for f in floors {
        let (level, ring) = divide(f, &mut lines, &mut output)?;
        if draw_sheet {
            diagrams.push((panel_height(&level), draw(&level, &ring)?));
        }
        levels.push(level);
    }
    let svg = if diagrams.is_empty() {
        String::new()
    } else {
        sheet(diagrams)
    };
    Ok((levels, output.fills, svg))
}

pub(super) fn openings(levels: &[Level]) -> impl Iterator<Item = Cell> + '_ {
    levels
        .iter()
        .flat_map(|l| &l.boundaries)
        .flat_map(|b| b.openings.iter().copied())
}

pub(super) fn finish(levels: &mut [Level], m: &mut Model) -> Result<()> {
    refresh_openings(levels, &m.blocks);
    if m.block_count != m.blocks.len() {
        refresh_bounds(m)?;
    }
    Ok(())
}

pub(super) fn refresh_openings(levels: &mut [Level], blocks: &BTreeMap<Cell, frame::Swatch>) {
    for d in levels.iter_mut().flat_map(|l| &mut l.boundaries) {
        d.occupied_openings = d.occupied(|p| blocks.contains_key(&p));
    }
}

pub(super) fn refresh_bounds(m: &mut Model) -> Result<()> {
    if m.blocks.is_empty() {
        return Err("单格修订后没有可预览或导出的方块".into());
    }
    m.block_count = m.blocks.len();
    let (min, max) = bounds(m.blocks.keys().copied());
    m.min = min;
    m.size = std::array::from_fn(|i| (max[i] - min[i] + 1) as usize);
    if m.size.iter().any(|n| *n > 32767) || m.size.iter().product::<usize>() > MAX_VOLUME {
        return Err("实体化超出投影尺寸或总体积预算".into());
    }
    Ok(())
}

// 先按原文限制长度，再转义，避免在 &amp; 等 XML 实体中间截断。
fn label(s: &str, limit: usize) -> String {
    s.chars()
        .filter(|&c| !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'))
        .take(limit)
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn panel_height(level: &Level) -> usize {
    620.max(128 + 36 * level.regions.len())
}
fn draw(level: &Level, outline: &[Tile]) -> Result<String> {
    use std::fmt::Write;
    let ([x0, z0], [x1, z1]) = bounds(outline.iter().copied());
    if x0 == x1 || z0 == z1 {
        return Err("楼层轮廓无面积".into());
    }
    let scale = (744. / (x1 - x0 + 1) as f64).min(495. / (z1 - z0 + 1) as f64);
    let xy = |[x, z]: Tile| ((x - x0) as f64 * scale + 55., (z - z0) as f64 * scale + 89.);
    let mut svg=format!("<rect x='12' y='8' width='1176' height='{}' rx='15' fill='white'/><text x='46' y='51' font-size='24' font-weight='bold'>{}　·　Y = {}</text><text x='681' y='49' font-size='15'>北 ↑　东 →</text>",panel_height(level)-16,label(&level.id, 44),level.y);
    let palette = [
        "#9bd9ce", "#f7d594", "#a9c9ed", "#ecb7a7", "#c8b8e9", "#c2df9f", "#c0dbe5",
    ];
    let mut labels = String::new();
    for (i, r) in level.regions.iter().enumerate() {
        let color = if r.id.is_empty() {
            "#e5eaed"
        } else {
            palette[i % palette.len()]
        };
        let mut d = String::new();
        for &p in &r.cells {
            let (x, z) = xy(p);
            write!(d, "M{x:.2} {z:.2}h{scale:.2}v{scale:.2}h-{scale:.2}Z").unwrap();
        }
        write!(
            svg,
            "<path fill='{color}' stroke='{color}' stroke-width='0.6' d='{d}'/>"
        )
        .unwrap();
        let (sx, sz) = r
            .cells
            .iter()
            .fold((0., 0.), |(a, b), p| (a + p[0] as f64, b + p[1] as f64));
        let dist = |p: Tile| {
            (p[0] as f64 - sx / r.cells.len() as f64).powi(2)
                + (p[1] as f64 - sz / r.cells.len() as f64).powi(2)
        };
        let m = *r
            .cells
            .iter()
            .min_by(|a, b| dist(**a).total_cmp(&dist(**b)))
            .unwrap();
        let (x, z) = xy(m);
        let n = i + 1;
        write!(labels,"<text x='{:.2}' y='{:.2}' font-size='17' font-weight='bold' text-anchor='middle' dominant-baseline='central'>{n}</text>",x+scale/2.,z+scale/2.).unwrap();
        write!(labels,"<g transform='translate(825 {})'><rect width='26' height='24' rx='6' fill='{color}'/><text x='13' y='17' text-anchor='middle'>{n}</text><text x='36' y='18'>{}</text><text x='317' y='18' text-anchor='end'>{} 格</text></g>",91+i*36,label(&r.function, 11),r.cells.len()).unwrap();
    }
    let mut path = |line: &[Tile], color: &str, width: f64, dash: &str| {
        let mut d = String::new();
        for (i, &p) in line.iter().enumerate() {
            let (x, z) = xy(p);
            write!(
                d,
                "{}{:.2} {:.2}",
                if i == 0 { "M" } else { "L" },
                x + scale / 2.,
                z + scale / 2.
            )
            .unwrap();
        }
        write!(svg,"<path d='{d}' fill='none' stroke='{color}' stroke-width='{width:.1}' stroke-dasharray='{dash}' stroke-linejoin='round'/>").unwrap();
    };
    path(outline, "#7f96a3", 2., "none");
    for b in &level.boundaries {
        let (color, dash, w) = match b.construction {
            Construction::Virtual => ("#616d84", "7 6", 2.),
            Construction::Open => ("#0f997f", "4 5", 3.),
            Construction::Existing => ("#8395a4", "none", 3.),
            _ => ("#193849", "none", scale.clamp(3., 8.)),
        };
        path(&b.line, color, w, dash);
    }
    for &p in &level.void_cells {
        let (x, z) = xy(p);
        write!(
            svg,
            "<rect x='{x}' y='{z}' width='{scale}' height='{scale}' fill='url(#hatch)'/>"
        )
        .unwrap();
    }
    for b in &level.boundaries {
        let mut bottom = BTreeMap::new();
        for &[x, y, z] in &b.openings {
            let v = bottom.entry([x, z]).or_insert(y);
            *v = (*v).min(y);
        }
        for (p, y) in bottom {
            let (x, z) = xy(p);
            let paint = if y == level.y + 1 {
                "#f6ac44"
            } else {
                "#61b3dc"
            };
            write!(
                svg,
                "<rect x='{x}' y='{z}' width='{scale}' height='{scale}' fill='{paint}'/>"
            )
            .unwrap();
        }
    }
    svg.push_str(&labels);
    Ok(svg)
}
fn sheet(diagrams: Vec<(usize, String)>) -> String {
    use std::fmt::Write;
    let h = 98 + diagrams.iter().map(|d| d.0).sum::<usize>();
    let mut svg=format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 1200 {h}' width='1200' height='{h}' font-family='Microsoft YaHei, sans-serif' fill='#193849'><defs><pattern id='hatch' width='8' height='8' patternUnits='userSpaceOnUse'><path d='M0 8L8 0' stroke='#8496a8'/></pattern></defs><rect width='1200' height='{h}' fill='#edf2f6'/><text x='38' y='40' font-size='23' font-weight='bold'>SVoxel　功能分区与边界</text><text x='38' y='75'>深色实线　墙体　　 灰色虚线　功能分界　　 绿色虚线　开放　　 橙色　落地洞口　　 蓝色　窗洞　　 斜线　楼板留空　　 数量为分区内部格数</text>");
    let mut top = 90;
    for (height, body) in diagrams {
        write!(svg, "<g transform='translate(0 {top})'>{body}</g>").unwrap();
        top += height;
    }
    svg.push_str("</svg>");
    svg
}
