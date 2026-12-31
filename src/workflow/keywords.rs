//! 针对原先会静默采用默认值的位置给出字段路径。仍由原解析器处理类型、必填项和枚举。
use crate::Result;
use serde_json::Value;

pub(super) const LEGACY: &str = "svoxel.frame.v1";
const PLAN: &[&str] = &[
    "schema",
    "session",
    "drawing_id",
    "request",
    "concept",
    "plan",
];
const GEOMETRY: &[&str] = &[
    "points",
    "curves",
    "paths",
    "parameters",
    "frames",
    "instances",
    "tolerance",
];
const BUILDING: &[&str] = &["target", "floors", "faces"];
const FLOOR: &[&str] = &[
    "id",
    "height",
    "outline",
    "voids",
    "boundaries",
    "spaces",
    "block",
];
const WALL: &[&str] = &["id", "construction", "edges", "openings", "block"];
const OPENING: &[&str] = &["at", "width", "height", "sill"];
const SPACE: &[&str] = &["id", "function", "seed", "room"];
const CURVE: &[&str] = &[
    "id",
    "type",
    "points",
    "axes",
    "clockwise",
    "axis",
    "turns",
    "plan_only",
];
const PATH: &[&str] = &["id", "role", "block", "edges", "closed", "smooth_at"];

fn hint<'a>(name: &str, keys: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    // 容许 camelCase、下划线、大小写和相邻字母对调的诊断，但绝不替换原始键。
    if name.len() > 40 {
        return None;
    }
    let folded = name.to_ascii_lowercase().replace(['_', '-'], "");
    keys.filter_map(|key| {
        let word = key.replace('_', "");
        let distance = if matches!(
            (key, folded.as_str()),
            (
                "openings",
                "doors" | "door" | "windows" | "window" | "apertures"
            ) | ("voids", "holes" | "stairwell")
                | ("boundaries", "walls")
                | ("spaces", "rooms")
                | ("floors", "levels" | "storeys")
                | ("faces", "surfaces")
        ) {
            0
        } else if word.len().abs_diff(folded.len()) > 2 {
            return None;
        } else {
            strsim::osa_distance(&folded, &word)
        };
        let limit = match word.len() {
            0..=3 => 0,
            4..=6 => 1,
            _ => 2,
        };
        (distance <= limit).then_some((distance, key))
    })
    .min()
    .map(|(_, key)| key)
}

#[derive(Default)]
struct Check {
    warnings: usize,
    local: bool,
}

impl Check {
    fn fields(&mut self, v: &Value, path: &str, allowed: &[&[&str]]) -> Result<()> {
        let Some(obj) = v.as_object() else {
            return Ok(());
        };
        for name in obj.keys() {
            if matches!(name.as_str(), "block_edits" | "block_revisions") {
                return Err(
                    "单格修改只能在复核时随 revise 提交 block_edits，不能写入设计或线框。".into(),
                );
            }
            if allowed.iter().any(|keys| keys.contains(&name.as_str())) {
                continue;
            }
            let full = if path.is_empty() {
                name.clone()
            } else {
                format!("{path}.{name}")
            };
            if self.local && matches!(name.as_str(), "material" | "block" | "blocks") {
                return Err(format!(
                    "局部几何字段 {full} 无效，曲线材料请写在 paths[i].block 并用 edges 引用曲线，曲面材料写在 faces[i].block。"
                ));
            }
            if let Some(correct) = hint(name, allowed.iter().flat_map(|k| k.iter().copied())) {
                return Err(format!(
                    "关键字段 {full} 未识别，是否要写 {correct}？请核对原意后重交，不会自动改写。"
                ));
            }
            if self.local {
                return Err(format!(
                    "局部几何不支持字段 {full}，请删除或按构件协议更正。"
                ));
            }
            if matches!(
                name.as_str(),
                "floors"
                    | "faces"
                    | "boundaries"
                    | "openings"
                    | "voids"
                    | "spaces"
                    | "plan_only"
                    | "block"
                    | "sill"
            ) {
                return Err(format!(
                    "关键字段 {full} 放错层级，请按 --help 的对象结构重交。"
                ));
            }
            self.warnings += 1;
            if self.warnings <= 10 {
                eprintln!("提示　未识别字段 {full}，不参与构造。");
            }
        }
        Ok(())
    }

    fn geometry(&mut self, value: &Value) -> Result<()> {
        for (kind, fields) in [("curves", CURVE), ("paths", PATH)] {
            for (i, entry) in items(&value[kind]) {
                let path = format!("{kind}[{i}]");
                if self.local && !entry.is_object() {
                    return Err(format!("局部几何 {path} 应为对象"));
                }
                self.fields(entry, &path, &[fields])?;
            }
        }
        for (i, floor) in items(&value["floors"]) {
            let p = format!("floors[{i}]");
            self.fields(floor, &p, &[FLOOR])?;
            for (j, b) in items(&floor["boundaries"]) {
                let bp = format!("{p}.boundaries[{j}]");
                self.fields(b, &bp, &[WALL])?;
                for (n, o) in items(&b["openings"]) {
                    self.fields(o, &format!("{bp}.openings[{n}]"), &[OPENING])?;
                }
            }
            for (j, s) in items(&floor["spaces"]) {
                self.fields(s, &format!("{p}.spaces[{j}]"), &[SPACE])?;
            }
        }
        Ok(())
    }
}

fn items(v: &Value) -> impl Iterator<Item = (usize, &Value)> {
    v.as_array().into_iter().flatten().enumerate()
}

// 工作台没有生产端的终端提示通道。只对局部构件严格拒绝会被忽略的字段，
// 不做审美判断，也不改写输入。之后仍由几何内核读取原文，保留重名检查。
pub(crate) fn check_local(input: &str) -> Result<()> {
    let value: Value = serde_json::from_str(input).map_err(|e| format!("局部几何格式有误，{e}"))?;
    if !value.is_object() {
        return Err("局部几何应为对象".into());
    }
    let mut check = Check {
        local: true,
        warnings: 0,
    };
    check.fields(&value, "geometry", &[GEOMETRY, &["faces"]])?;
    check.geometry(&value)
}

// 仅检查本次提交，不把 Value 重新序列化给几何解析器，保留原有重名点诊断。
pub(super) fn check(input: &str, legacy_preview: bool) -> Result<()> {
    let v: Value = super::decode(input)?;
    let mut check = Check::default();
    match v["schema"].as_str() {
        Some(crate::building::SCHEMA) if !legacy_preview => {
            check.fields(&v, "", &[PLAN, GEOMETRY, BUILDING])?;
        }
        Some(LEGACY) => {
            if let Some(key) = BUILDING.iter().find(|&&k| v.get(k).is_some()) {
                return Err(format!(
                    "旧线框不能带 {key}。请使用 svoxel.building.v1 提交完整设计。"
                ));
            }
            if legacy_preview {
                check.fields(&v, "", &[&["schema"], GEOMETRY])?;
            } else {
                if GEOMETRY.iter().any(|&k| v.get(k).is_some()) {
                    return Err("旧线框方案不能混入几何，请单独提交线框。".into());
                }
                check.fields(&v, "", &[PLAN])?;
            }
        }
        _ if legacy_preview => {
            return Err("旧线框输入须明确声明 schema 为 svoxel.frame.v1。".into());
        }
        _ => {
            return Err(
                "缺少或不支持的 schema。新设计用 svoxel.building.v1，旧线框用 svoxel.frame.v1。"
                    .into(),
            );
        }
    }
    check.geometry(&v)?;
    if check.warnings > 10 {
        eprintln!(
            "提示　共有 {} 个未识别字段，仅列出前 10 个。",
            check.warnings
        );
    }
    Ok(())
}
