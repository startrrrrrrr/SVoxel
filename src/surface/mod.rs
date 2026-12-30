//! 仅显式声明的面参与三角化及闭盒取格。已批准的线框优先。
mod mesh;
mod raster;
mod refine;
mod seams;

use crate::{frame, layout, Cell, Model, Point3D as P, Result, Spec};
use serde::{Deserialize, Serialize};
use std::collections::{btree_map::Entry, BTreeSet};

#[derive(Deserialize)]
pub(crate) struct Face {
    pub(crate) id: String,
    block: String,
    #[serde(flatten)]
    shape: Shape,
}

// 子区间沿原轨迹截取。不得把 Catmull-Rom 拆开重新拟合，接点切线会变。
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Rail {
    Whole(String),
    Section {
        path: String,
        from: String,
        to: String,
    },
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Shape {
    Ruled {
        v0: Rail,
        v1: Rail,
    },
    Coons {
        v0: Rail,
        v1: Rail,
        u0: Rail,
        u1: Rail,
    },
    Revolve {
        profile: Rail,
        axis: [String; 2],
        sweep_deg: f64,
    },
    Planar {
        outer: Rail,
        #[serde(default)]
        holes: Vec<Rail>,
    },
}

#[derive(Debug, Serialize)]
pub struct Summary {
    id: String,
    #[serde(rename = "type")]
    kind: &'static str,
    block: &'static str,
    algorithm: &'static str,
    triangles: usize,
    shared_splits: usize,
    mesh_error_bound: f64,
    locked_cells: usize,
    added: usize,
    overlap: usize,
    skipped_openings: usize,
}

type Tri = [P; 3];
#[derive(Default)]
struct Mesh {
    tris: Vec<Tri>,
    shared_splits: usize,
    error_bound: f64,
    locked: BTreeSet<Cell>,
}

// 累计预算限制跨面重复引用、三角化、扫描和取格，避免小输入产生巨量计算。
struct Budget {
    samples: usize,
    triangles: usize,
    tests: usize,
    cells: usize,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            samples: 2_000_000,
            triangles: 600_000,
            tests: 100_000_000,
            cells: 1_000_000,
        }
    }
}
fn charge(left: &mut usize, n: usize) -> Result<()> {
    *left = left
        .checked_sub(n)
        .ok_or("曲面计算量过大，请缩小范围或降低细分精度")?;
    Ok(())
}

fn color(block: &str) -> Result<frame::Swatch> {
    // 沿用白模识别色，预览和投影共享方块名。无法映射的名称明确报错。
    const EXTRA: [frame::Swatch; 7] = [
        ("minecraft:orange_concrete", [224, 97, 1]),
        ("minecraft:magenta_concrete", [169, 48, 159]),
        ("minecraft:light_blue_concrete", [36, 137, 199]),
        ("minecraft:lime_concrete", [94, 168, 24]),
        ("minecraft:pink_concrete", [214, 101, 143]),
        ("minecraft:purple_concrete", [100, 31, 156]),
        ("minecraft:black_concrete", [14, 15, 19]),
    ];
    [
        "foundation",
        "floor",
        "column",
        "beam",
        "brace",
        "roof",
        "opening",
        "stair",
        "partition",
    ]
    .into_iter()
    .map(frame::swatch)
    .chain(EXTRA)
    .find(|x| x.0 == block)
    .ok_or_else(|| format!("曲面材质 {block} 未支持，请填写原版 16 色混凝土的完整方块名"))
}

/// 只测点名的面。正式构造的 stitch 仅在原三角形内分割，不改变面域。
/// 共享同一套曲线截取、空洞奇偶填充和细分逻辑，不进行面取格。
pub(crate) fn measure(spec: &Spec, model: &Model, face: &Face) -> Result<(Vec<Tri>, f64)> {
    let (_, mesh) = mesh::Paths::new(spec, &model.edges).build(
        &face.shape,
        &mut seams::Seams::default(),
        &mut Budget::default(),
    )?;
    Ok((mesh.tris, mesh.error_bound))
}

pub(super) fn apply(
    spec: &Spec,
    faces: &[Face],
    model: &mut Model,
    levels: &[layout::Level],
    fills: &mut Vec<layout::Fill>,
) -> Result<Vec<Summary>> {
    if faces.is_empty() {
        return Ok(vec![]);
    }
    let mut budget = Budget::default();
    let mut ids = BTreeSet::new();
    let mut reports = Vec::new();
    let openings: BTreeSet<_> = layout::openings(levels)
        .chain(
            levels
                .iter()
                .flat_map(|level| level.void_cells.iter().map(|&[x, z]| [x, level.y, z])),
        )
        .collect();
    let paths = mesh::Paths::new(spec, &model.edges);
    let mut seams = seams::Seams::default();
    let mut patches = vec![];
    for f in faces {
        if f.id.is_empty() || !ids.insert(&f.id) {
            return Err(format!("曲面 id 为空或重复，{}", f.id));
        }
        let error = |s: String| format!("曲面 {}，{s}", f.id);
        let swatch = color(&f.block).map_err(error)?;
        let (kind, mesh) = paths
            .build(&f.shape, &mut seams, &mut budget)
            .map_err(error)?;
        patches.push((f, swatch, kind, mesh));
    }
    let splits = seams.merge(&mut budget)?;
    for (f, swatch, kind, mut mesh) in patches {
        let error = |s: String| format!("曲面 {}，{s}", f.id);
        mesh.stitch(&splits, &mut budget).map_err(error)?;
        let occupied = raster::voxelize(&mesh, &mut budget).map_err(error)?;
        let mut cells = Vec::new();
        let (mut overlap, mut skipped_openings) = (0, 0);
        for p in occupied {
            if openings.contains(&p) {
                skipped_openings += 1;
                continue;
            }
            match model.blocks.entry(p) {
                Entry::Vacant(e) => {
                    e.insert(swatch);
                    cells.push(p);
                }
                Entry::Occupied(_) => overlap += 1,
            }
        }
        reports.push(Summary {
            id: f.id.clone(),
            kind,
            block: swatch.0,
            algorithm: "triangle_aabb_sat",
            triangles: mesh.tris.len(),
            shared_splits: mesh.shared_splits,
            mesh_error_bound: mesh.error_bound,
            locked_cells: mesh.locked.len(),
            added: cells.len(),
            overlap,
            skipped_openings,
        });
        if !cells.is_empty() {
            fills.push(layout::Fill {
                level: String::new(),
                part: f.id.clone(),
                block: swatch.0,
                cells,
            });
        }
    }
    Ok(reports)
}

#[cfg(test)]
mod tests;
