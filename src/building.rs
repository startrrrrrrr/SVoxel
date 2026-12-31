//! 统一设计只保存一套点和曲线。只有主体子集参与第一阶段的取格方向与绘制。
use crate::{build_on, geometry::Geometry, layout, surface, Model, Point3D as P, Result, Spec};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const SCHEMA: &str = "svoxel.building.v1";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Frame,
    Structure,
}

#[derive(Deserialize)]
struct Design {
    target: Target,
    #[serde(flatten)]
    geometry: Geometry,
    #[serde(default)]
    floors: Vec<serde_json::Value>,
    #[serde(default)]
    faces: Vec<serde_json::Value>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub stage: Target,
    pub target: Target,
    pub resolved_points: BTreeMap<String, P>,
    // 不从取整后的线框反推控制点。保留可供下一次设计参考的原始定义。
    pub source: serde_json::Value,
    pub levels: Vec<layout::Level>,
    pub fills: Vec<layout::Fill>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<surface::Summary>,
}

pub(super) struct Resolved {
    pub target: Target,
    pub frame: Spec,
    pub(super) drawing: Spec,
    pub(super) floors: Vec<layout::Floor>,
    pub(super) faces: Vec<surface::Face>,
}

pub(super) fn resolve(text: &str) -> Result<Resolved> {
    let design = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("统一设计格式有误，{e}"))?;
    resolve_design(design)
}

fn resolve_design(design: Design) -> Result<Resolved> {
    let Design {
        target,
        geometry,
        floors,
        faces,
    } = design;
    // 只展开约定的数值字段。路径名、材质名、设计意图中的 $ 均保持原义。
    let floors = floors
        .into_iter()
        .map(|mut f| {
            let label = format!("楼层 {}", f["id"].as_str().unwrap_or("?"));
            geometry.dimension(&mut f, "height", true, &label)?;
            if let Some(boundaries) = f.get_mut("boundaries").and_then(|b| b.as_array_mut()) {
                for b in boundaries {
                    if let Some(openings) = b.get_mut("openings").and_then(|b| b.as_array_mut()) {
                        for o in openings {
                            for key in ["width", "height", "sill"] {
                                geometry.dimension(o, key, true, &label)?;
                            }
                        }
                    }
                }
            }
            serde_json::from_value(f).map_err(|e| format!("{label}，{e}"))
        })
        .collect::<Result<Vec<layout::Floor>>>()?;
    let faces = faces
        .into_iter()
        .map(|mut f| {
            let label = format!("曲面 {}", f["id"].as_str().unwrap_or("?"));
            geometry.dimension(&mut f, "sweep_deg", false, &label)?;
            serde_json::from_value(f).map_err(|e| format!("{label}，{e}"))
        })
        .collect::<Result<Vec<surface::Face>>>()?;
    let drawing = geometry.resolve(true)?;
    let mut frame = drawing.clone();
    frame.curves.retain(|c| !c.plan_only);
    let used: BTreeSet<_> = frame
        .curves
        .iter()
        .flat_map(crate::geometry::inputs)
        .collect();
    frame.points.retain(|k, _| used.contains(k));
    let visible: BTreeSet<_> = frame
        .curves
        .iter()
        .filter_map(|c| c.id.as_deref())
        .collect();
    for p in &mut frame.paths {
        p.edges
            .retain(|id| visible.contains(id.strip_prefix('-').unwrap_or(id)));
    }
    frame.paths.retain(|p| !p.edges.is_empty());
    if target == Target::Structure && floors.is_empty() && faces.is_empty() {
        return Err("实体化任务需要在初稿中提供 floors 或 faces".into());
    }
    Ok(Resolved {
        target,
        frame,
        drawing,
        floors,
        faces,
    })
}

pub(super) fn render(text: &str, stage: Target, draw_sheet: bool) -> Result<(Model, String)> {
    let design = resolve(text)?;
    if stage == Target::Structure && design.target != stage {
        return Err("线框任务不能追加实体阶段".into());
    }
    let (mut model, levels, fills, faces, svg) =
        construct(&design, stage == Target::Structure, draw_sheet)?;
    let source =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    model.building = Some(Report {
        stage,
        target: design.target,
        source,
        resolved_points: design.drawing.points,
        levels,
        fills,
        faces,
    });
    Ok((model, svg))
}

type Parts = (
    Model,
    Vec<layout::Level>,
    Vec<layout::Fill>,
    Vec<surface::Summary>,
    String,
);

// 测量与预览共用这一构造过程，禁止按分区用途猜测墙体或用包围盒替代实物。
pub(super) fn construct(design: &Resolved, solid: bool, draw_sheet: bool) -> Result<Parts> {
    let grid = crate::voxel::Grid::for_spec(&design.frame);
    let mut model = build_on(&design.frame, grid)?;
    let (mut levels, mut fills, svg) = layout::construct(
        &design.drawing,
        grid,
        &design.floors,
        &mut model,
        solid,
        draw_sheet,
    )?;
    // 第一稿只取线框，复核后才把面与楼层并入同一张方块表。
    let faces = if solid {
        surface::apply(
            &design.drawing,
            &design.faces,
            &mut model,
            &levels,
            &mut fills,
        )?
    } else {
        vec![]
    };
    layout::finish(&mut levels, &mut model)?;
    Ok((model, levels, fills, faces, svg))
}

/// 工作台的局部构件沿用同一求点、拼缝和体素算法，不生成工程或覆写楼层。
/// 返回模型绝对坐标和完整方块状态。由调用者对照当前稿决定可写范围。
pub fn rasterize_local(
    text: &str,
) -> Result<impl ExactSizeIterator<Item = (crate::Cell, std::sync::Arc<str>)>> {
    if text.len() > 4 << 20 {
        return Err("局部几何超过 4 MiB".into());
    }
    #[derive(Deserialize)]
    struct Local {
        #[serde(flatten)]
        geometry: Geometry,
        #[serde(default)]
        faces: Vec<serde_json::Value>,
    }
    crate::workflow::check_local(text)?;
    let Local { geometry, faces } =
        serde_json::from_str(text).map_err(|e| format!("局部几何定义有误，{e}"))?;
    let solid = !faces.is_empty();
    let design = resolve_design(Design {
        target: if solid {
            Target::Structure
        } else {
            Target::Frame
        },
        geometry,
        faces,
        floors: Vec::new(),
    })?;
    let ids: BTreeSet<_> = design
        .drawing
        .curves
        .iter()
        .filter_map(|c| c.id.as_deref())
        .collect();
    let mut paths = BTreeSet::new();
    for path in &design.drawing.paths {
        if path.id.is_empty() || !paths.insert(&path.id) || path.edges.is_empty() {
            return Err(format!("局部路径需要唯一编号及边，检查 {}", path.id));
        }
        for edge in &path.edges {
            if !ids.contains(edge.strip_prefix('-').unwrap_or(edge)) {
                return Err(format!("路径 {} 找不到边 {edge}", path.id));
            }
        }
    }
    let (model, ..) = construct(&design, solid, false)?;
    if model.blocks.is_empty() {
        return Err("局部几何未生成实体，未执行清除".into());
    }
    // 转交体素，不再为同一构件复制整张方块表。
    Ok(model.blocks.into_iter().map(|(p, (state, _))| (p, state)))
}
