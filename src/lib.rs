//! One immutable trace per edge. Paths, audits, preview and schematic all
//! refer to the same lattice positions, even when a path is reversed.
mod curves;
mod export;
mod point;
mod preview;
mod spec;
mod voxel;
pub use point::{Cell, Point3D};
use serde::Serialize;
pub use spec::{parse, Kind, Spec};
use std::collections::{BTreeMap, BTreeSet};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DATA_VERSION: i32 = 3955;
const MAX_VOLUME: usize = 16_777_216;
type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Serialize)]
pub struct Edge {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub start: String,
    pub end: String,
    pub block: String,
    pub sample_count: usize,
    pub references: usize,
    pub reversed_references: usize,
    pub start_dir: Point3D,
    pub end_dir: Point3D,
    pub cells: Vec<Cell>,
}
#[derive(Debug, Serialize)]
pub struct PathAudit {
    pub id: String,
    pub edges: Vec<String>,
    pub closed: bool,
    pub smooth_at: Vec<String>,
}
#[derive(Debug, Serialize)]
pub struct Model {
    pub schema: &'static str,
    pub version: &'static str,
    pub data_version: i32,
    pub tolerance: f64,
    pub point_count: usize,
    pub edges: Vec<Edge>,
    pub paths: Vec<PathAudit>,
    pub min: Cell,
    pub size: [usize; 3],
    pub block_count: usize,
    pub shared_edges: usize,
    pub overlap_visits: usize,
    pub mixed_material_visits: usize,
    pub warnings: Vec<String>,
    #[serde(skip)]
    blocks: BTreeMap<Cell, usize>,
}

fn check_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.starts_with('-')
        || id.len() > 128
        || id.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!(
            "ID 不能为空、含空格、超过 128 字节或以 - 开头，收到 {id:?}"
        ));
    }
    Ok(())
}

// A signed reference borrows its edge. No second voxel walk is calculated.
pub struct Directed<'a> {
    pub edge: &'a Edge,
    pub reverse: bool,
}
impl<'a> Directed<'a> {
    pub fn start(&self) -> &'a str {
        if self.reverse {
            &self.edge.end
        } else {
            &self.edge.start
        }
    }
    pub fn end(&self) -> &'a str {
        if self.reverse {
            &self.edge.start
        } else {
            &self.edge.end
        }
    }
    pub fn cell(&self, i: usize) -> Cell {
        let cells = &self.edge.cells;
        cells[if self.reverse { cells.len() - 1 - i } else { i }]
    }
    fn enter(&self) -> Point3D {
        if self.reverse {
            self.edge.end_dir * (-1.)
        } else {
            self.edge.start_dir
        }
    }
    fn exit(&self) -> Point3D {
        if self.reverse {
            self.edge.start_dir * (-1.)
        } else {
            self.edge.end_dir
        }
    }
}

fn check_path(path: &spec::PathSpec, edges: &[Edge], refs: &[(usize, bool)]) -> Result<PathAudit> {
    let segment = |i: usize| Directed {
        edge: &edges[refs[i].0],
        reverse: refs[i].1,
    };
    let last = refs.len() - 1;
    let closed = segment(last).end() == segment(0).start();
    if path.closed.is_some_and(|expected| expected != closed) {
        return Err(format!(
            "闭合声明不符，末端 {} 与起点 {}",
            segment(last).end(),
            segment(0).start()
        ));
    }
    let smooth: BTreeSet<_> = path.smooth_at.iter().map(String::as_str).collect();
    let mut checked = BTreeSet::new();
    for i in 0..last + usize::from(closed) {
        let a = segment(i);
        let b = segment((i + 1) % refs.len());
        if a.end() != b.start() {
            return Err(format!(
                "{} 终点 {} 和 {} 起点 {} 未共用点 ID",
                a.edge.id,
                a.end(),
                b.edge.id,
                b.start()
            ));
        }
        if a.cell(a.edge.cells.len() - 1) != b.cell(0) {
            return Err(format!("共用点 {} 方块错位", a.end()));
        }
        if smooth.contains(a.end()) {
            if (a.exit() - b.enter()).norm() > 1e-6 {
                return Err(format!("{} 的两侧切向不一致", a.end()));
            }
            checked.insert(a.end());
        }
    }
    if let Some(id) = smooth.difference(&checked).next() {
        return Err(format!("指定相切的 {id} 不是分段接点"));
    }
    Ok(PathAudit {
        id: path.id.clone(),
        edges: path.edges.clone(),
        closed,
        smooth_at: path.smooth_at.clone(),
    })
}

pub fn build(spec: &Spec) -> Result<Model> {
    if spec.schema != spec::SCHEMA {
        return Err(format!("未知 schema，要求 {}", spec::SCHEMA));
    }
    if !(0.001..=0.25).contains(&spec.tolerance) {
        return Err("tolerance 必须在 0.001 至 0.25 格之间".into());
    }
    if !(1..=4096).contains(&spec.curves.len())
        || spec.points.len() > 65536
        || spec.paths.len() > 4096
    {
        return Err("要求 1 至 4096 条边，最多 65536 个点、4096 条路径".into());
    }
    for (id, p) in &spec.points {
        check_id(id)?;
        if !p.valid() {
            return Err(format!("点 {id} 坐标无效或越界"));
        }
    }
    let mut edges = Vec::new();
    let mut names = BTreeMap::new();
    let mut blocks = BTreeMap::new();
    let mut warnings = vec![];
    let mut min = [i32::MAX; 3];
    let mut max = [i32::MIN; 3];
    let mut remaining_samples = 200_000;
    let mut remaining_steps = 400_000;
    let mut overlaps = 0;
    let mut mixed = 0;
    for (i, curve) in spec.curves.iter().enumerate() {
        let id = curve.id.clone().unwrap_or_else(|| format!("e{}", i + 1));
        check_id(&id)?;
        if names.insert(id.clone(), i).is_some() {
            return Err(format!("重复边 ID {id}"));
        }
        let material = export::material(&curve.block)
            .ok_or_else(|| format!("边 {id} 不支持方块 {}", curve.block))?;
        let trace = curves::trace(spec, curve, &mut remaining_samples)
            .map_err(|e| format!("边 {id}，{e}"))?;
        let cells = voxel::rasterize(&trace.samples, &mut remaining_steps)
            .map_err(|e| format!("边 {id}，{e}"))?;
        if cells.len() == 1 {
            warnings.push(format!("边 {id} 在方块化后缩为一个方块"))
        }
        for &cell in &cells {
            for k in 0..3 {
                min[k] = min[k].min(cell[k]);
                max[k] = max[k].max(cell[k]);
            }
            // At joints and intersections the first declared material wins.
            match blocks.entry(cell) {
                std::collections::btree_map::Entry::Vacant(v) => {
                    v.insert(material);
                }
                std::collections::btree_map::Entry::Occupied(o) => {
                    overlaps += 1;
                    if *o.get() != material {
                        mixed += 1
                    }
                }
            }
        }
        edges.push(Edge {
            id,
            kind: curve.kind,
            start: curve.points[0].clone(),
            end: curve.points.last().unwrap().clone(),
            block: curve.block.clone(),
            sample_count: trace.samples.len(),
            references: 0,
            reversed_references: 0,
            start_dir: trace.start_dir,
            end_dir: trace.end_dir,
            cells,
        });
    }
    let size: [usize; 3] = std::array::from_fn(|i| (max[i] - min[i] + 1) as usize);
    if size.iter().any(|&n| n > 32767) || size.iter().product::<usize>() > MAX_VOLUME {
        return Err(format!(
            "包围盒 {size:?} 过大，单轴最多 32767 格，体积最多 {MAX_VOLUME} 格"
        ));
    }
    let mut paths = Vec::new();
    let mut path_ids = BTreeSet::new();
    for path in &spec.paths {
        check_id(&path.id)?;
        if !path_ids.insert(&path.id) || path.edges.is_empty() {
            return Err(format!("路径 {} 为空或重名", path.id));
        }
        let mut refs = Vec::new();
        for name in &path.edges {
            let id = name.strip_prefix('-').unwrap_or(name);
            let &i = names
                .get(id)
                .ok_or_else(|| format!("路径 {} 引用未知边 {name}", path.id))?;
            let reverse = name.starts_with('-');
            edges[i].references += 1;
            edges[i].reversed_references += usize::from(reverse);
            refs.push((i, reverse));
        }
        paths.push(check_path(path, &edges, &refs).map_err(|e| format!("路径 {}，{e}", path.id))?);
    }
    if mixed > 0 {
        warnings.push(format!("{mixed} 次异色方块重叠，保留先声明的材质"))
    }
    let shared_edges = edges.iter().filter(|e| e.references > 1).count();
    Ok(Model {
        schema: "svoxel.curve_audit.v1",
        version: VERSION,
        data_version: DATA_VERSION,
        tolerance: spec.tolerance,
        point_count: spec.points.len(),
        edges,
        paths,
        min,
        size,
        block_count: blocks.len(),
        shared_edges,
        overlap_visits: overlaps,
        mixed_material_visits: mixed,
        warnings,
        blocks,
    })
}
