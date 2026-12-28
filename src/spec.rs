use crate::Point3D;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

pub const SCHEMA: &str = "svoxel.curves.v1";
fn schema() -> String {
    SCHEMA.to_owned()
}
fn tolerance() -> f64 {
    1. / 16.
}
fn white() -> String {
    "minecraft:white_concrete".to_owned()
}

// serde's normal map conversion would silently keep the last duplicate point.
fn points<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Point3D>, D::Error> {
    struct Points;
    impl<'de> serde::de::Visitor<'de> for Points {
        type Value = BTreeMap<String, Point3D>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("三维点字典")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut result = BTreeMap::new();
            while let Some((id, p)) = map.next_entry::<String, Point3D>()? {
                if result.insert(id.clone(), p).is_some() {
                    return Err(serde::de::Error::custom(format!("重复点 ID {id}")));
                }
            }
            Ok(result)
        }
    }
    d.deserialize_map(Points)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    #[serde(default = "schema")]
    pub schema: String,
    #[serde(default = "tolerance")]
    pub tolerance: f64,
    #[serde(deserialize_with = "points")]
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub points: Vec<String>,
    #[serde(default = "white")]
    pub block: String,
    pub axes: Option<[String; 3]>,
    pub clockwise: Option<bool>,
    pub axis: Option<[String; 2]>,
    pub turns: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathSpec {
    pub id: String,
    pub edges: Vec<String>,
    pub closed: Option<bool>,
    #[serde(default)]
    pub smooth_at: Vec<String>,
}

pub fn parse(input: &str) -> Result<Spec, String> {
    if input.len() > 4 * 1024 * 1024 {
        return Err("输入超过 4 MiB".into());
    }
    serde_json::from_str(input.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("JSON 规格错误，{e}"))
}
