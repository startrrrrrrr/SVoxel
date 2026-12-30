use crate::Point3D;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn tolerance() -> f64 {
    1. / 16.
}

// 只反序列化绘图需要的字段。路径用于分组和选材，不参与建筑裁定。
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Spec {
    // 接受旧版位置数组的首字段，绘图不依赖版本标签。
    pub schema: Option<String>,
    #[serde(default = "tolerance")]
    pub tolerance: f64,
    pub points: BTreeMap<String, Point3D>,
    pub curves: Vec<Curve>,
    #[serde(default)]
    pub paths: Vec<PathSpec>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Line,
    Arc3,
    Bezier3,
    CatmullRom,
    Ellipse,
    Helix,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Curve {
    pub id: Option<String>,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub points: Vec<String>,
    pub axes: Option<[String; 3]>,
    pub clockwise: Option<bool>,
    pub axis: Option<[String; 2]>,
    pub turns: Option<f64>,
    #[serde(default)]
    pub plan_only: bool,
}

#[derive(Debug, Deserialize, Serialize, Default, Clone)]
#[serde(default)]
pub struct PathSpec {
    pub id: String,
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block: Option<crate::Block>,
    pub edges: Vec<String>,
    pub closed: Option<bool>,
    pub smooth_at: Vec<String>,
}

pub(crate) fn reject_building(input: &str) -> Result<(), String> {
    #[derive(Deserialize)]
    struct Fields {
        faces: Option<serde::de::IgnoredAny>,
        floors: Option<serde::de::IgnoredAny>,
        target: Option<String>,
    }
    let fields: Fields = serde_json::from_str(input.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("无法读取绘图字段，{e}"))?;
    if fields.faces.is_some()
        || fields.floors.is_some()
        || fields.target.as_deref().is_some_and(|t| t != "frame")
    {
        return Err(
            "floors、faces 或实体目标需要使用 svoxel.building.v1 统一设计，执行 --plan design.json 和 --preview"
                .into(),
        );
    }
    Ok(())
}

pub fn parse(input: &str) -> Result<Spec, String> {
    if input.len() > 4 * 1024 * 1024 {
        return Err("输入超过 4 MiB".into());
    }
    let raw: crate::geometry::Geometry = serde_json::from_str(input.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("无法读取线框数据，{e}"))?;
    let spec = raw.resolve(false)?;
    if spec
        .schema
        .as_deref()
        .is_some_and(|s| s != "svoxel.frame.v1")
        || spec.curves.iter().any(|c| c.plan_only)
    {
        return Err("统一设计请用 --plan design.json 提交，再用 --preview 查看".into());
    }
    reject_building(input)?;
    Ok(spec)
}
