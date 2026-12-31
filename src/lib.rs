//! One immutable trace per edge. Paths, audits, preview and schematic all
//! refer to the same lattice positions, even when a path is reversed.
pub mod blocks;
pub use blocks::Block;
mod building;
pub use building::rasterize_local;
mod curves;
mod edits;
mod export;
mod frame;
mod geometry;
mod layout;
mod measure;
mod output;
pub mod pair;
mod point;
mod preview;
mod spec;
mod surface;
mod voxel;
pub mod workflow;
pub use point::{Cell, Point3D};
use serde::Serialize;
pub use spec::{parse, Kind, PathSpec, Spec};
use std::collections::BTreeMap;

/// 文件对、归档和工作区共用的小写十六进制内容摘要。
pub fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

/// 生产端和工作台共享的短时文件替换重试。持续占用或权限不足时保留系统错误。
#[doc(hidden)]
pub fn replace_file(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    output::retry(|| std::fs::rename(from, to))
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DATA_VERSION: i32 = 3955;
pub const MINECRAFT_VERSION: &str = "1.21.1";
pub const SCHEMATIC_VERSION: i32 = 3;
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
    // 实体阶段沿同一条连续折线构面，不从方块中心反推曲线。
    #[serde(skip)]
    samples: Vec<Point3D>,
}
#[derive(Debug, Serialize)]
pub struct Model {
    pub schema: &'static str,
    pub version: &'static str,
    pub data_version: i32,
    pub tolerance: f64,
    pub point_count: usize,
    pub edges: Vec<Edge>,
    pub paths: Vec<PathSpec>,
    pub min: Cell,
    pub size: [usize; 3],
    pub block_count: usize,
    pub shared_edges: usize,
    pub overlap_visits: usize,
    pub mixed_material_visits: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub building: Option<building::Report>,
    #[serde(skip)]
    blocks: BTreeMap<Cell, frame::Swatch>,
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
}

pub fn build(spec: &Spec) -> Result<Model> {
    build_on(spec, voxel::Grid::for_spec(spec))
}
fn build_on(spec: &Spec, grid: voxel::Grid) -> Result<Model> {
    // 以下上限仅保护采样、格点计算和投影所需的内存。
    if !spec.tolerance.is_finite() || spec.tolerance <= 0. {
        return Err("无法用非正数或非有限值计算采样精度".into());
    }
    if spec.curves.is_empty() {
        return Err("没有可生成的曲线".into());
    }
    let styles = frame::styles(spec);
    let mut edges = Vec::with_capacity(spec.curves.len());
    let mut blocks = BTreeMap::new();
    let mut min = [i32::MAX; 3];
    let mut max = [i32::MIN; 3];
    let mut remaining_samples = 200_000;
    let mut remaining_steps = 400_000;
    let mut overlaps = 0;
    let mut mixed = 0;
    for (i, curve) in spec.curves.iter().enumerate() {
        let id = curve.id.clone().unwrap_or_else(|| format!("e{}", i + 1));
        let (color, references, reversed_references) = styles
            .get(id.as_str())
            .cloned()
            .unwrap_or_else(frame::unmarked);
        let trace = curves::trace(spec, curve, &mut remaining_samples)
            .map_err(|e| format!("边 {id}，{e}"))?;
        let cells = voxel::rasterize(grid, &trace.samples, &mut remaining_steps)
            .map_err(|e| format!("边 {id}，{e}"))?;
        let sample_count = trace.samples.len();
        for &cell in &cells {
            for k in 0..3 {
                min[k] = min[k].min(cell[k]);
                max[k] = max[k].max(cell[k]);
            }
            // At joints and intersections the first declared material wins.
            match blocks.entry(cell) {
                std::collections::btree_map::Entry::Vacant(v) => {
                    v.insert(color.clone());
                }
                std::collections::btree_map::Entry::Occupied(o) => {
                    overlaps += 1;
                    if *o.get() != color {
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
            block: color.0.to_string(),
            sample_count,
            references,
            reversed_references,
            start_dir: trace.start_dir,
            end_dir: trace.end_dir,
            cells,
            samples: trace.samples,
        });
    }
    let size: [usize; 3] = std::array::from_fn(|i| (max[i] - min[i] + 1) as usize);
    if size.iter().any(|&n| n > 32767) || size.iter().product::<usize>() > MAX_VOLUME {
        return Err(format!(
            "包围盒 {size:?} 过大，单轴最多 32767 格，体积最多 {MAX_VOLUME} 格"
        ));
    }
    let shared_edges = edges.iter().filter(|e| e.references > 1).count();
    Ok(Model {
        schema: "svoxel.geometry.v1",
        version: VERSION,
        data_version: DATA_VERSION,
        tolerance: spec.tolerance,
        point_count: spec.points.len(),
        edges,
        paths: spec.paths.clone(),
        min,
        size,
        block_count: blocks.len(),
        shared_edges,
        overlap_visits: overlaps,
        mixed_material_visits: mixed,
        building: None,
        blocks,
    })
}
