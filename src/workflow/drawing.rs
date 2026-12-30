//! 只核对静态工作图的格式和版本。构图与方案取舍交给设计者。
use super::{new_id, output, read, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use xml::reader::{EventReader, XmlEvent};

pub(super) const NAME: &str = "规划图.svg";
const SVG: &str = "http://www.w3.org/2000/svg";

#[derive(Serialize, Deserialize)]
pub(super) struct Drawing {
    pub id: String,
    pub text: String,
}

impl Drawing {
    pub fn submit(root: &Path) -> Result<Self> {
        let path = root.join(NAME);
        if !output::plain_path(&path, false).map_err(|e| e.to_string())? {
            return Err("请先在任务目录绘制并核对 规划图.svg，再执行 --drawing".into());
        }
        let text = read(&path, 4 << 20)?;
        validate(&text).map_err(|e| format!("规划图.svg 未接收，{e}"))?;
        Ok(Self {
            id: new_id()?,
            text,
        })
    }

    pub fn check(&self, root: &Path) -> Result<()> {
        if !output::matches(&root.join(NAME), self.text.as_bytes()) {
            return Err("规划图.svg 缺失或已变化。请恢复原图，或在交付前重新 --drawing 取得新图号并重新 --plan".into());
        }
        Ok(())
    }
}

fn validate(input: &str) -> Result<()> {
    let input = input.trim_start_matches('\u{feff}');
    if input.contains("<!DOCTYPE") || input.contains("<!ENTITY") {
        return Err("请用不带 DTD 的独立静态 SVG".into());
    }
    // 检查完整 XML，命中一个图元后也必须继续读完，避免接收截断文件。
    let mut skip = 0usize;
    let mut depth = 0usize;
    let mut root = false;
    let mut drawn = false;
    for event in EventReader::from_str(input) {
        match event.map_err(|e| format!("XML 解析失败，{e}"))? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                let tag = name.local_name.as_str();
                let svg = name.namespace.as_deref() == Some(SVG);
                if depth == 0 {
                    if root || !svg || tag != "svg" {
                        return Err(format!("需要唯一的 <svg xmlns=\"{SVG}\"> 根节点"));
                    }
                    root = true;
                }
                depth += 1;
                let attr = |key: &str| {
                    attributes
                        .iter()
                        .find(|a| a.name.local_name == key)
                        .map(|a| a.value.trim())
                        .unwrap_or("")
                };
                if matches!(
                    tag,
                    "script"
                        | "foreignObject"
                        | "animate"
                        | "animateMotion"
                        | "animateTransform"
                        | "set"
                ) || attributes
                    .iter()
                    .any(|a| a.name.local_name.starts_with("on"))
                    || !attr("href").is_empty() && !attr("href").starts_with('#')
                {
                    return Err("请移除脚本、动画及外链，使用自包含的静态图形".into());
                }
                if skip > 0
                    || !svg
                    || matches!(
                        tag,
                        "defs" | "symbol" | "clipPath" | "marker" | "pattern" | "mask"
                    )
                    || attr("display") == "none"
                    || attr("visibility") == "hidden"
                    || attr("opacity") == "0"
                {
                    skip += 1;
                    continue;
                }
                let positive = |key| {
                    let s =
                        attr(key).trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
                    s.parse::<f64>().is_ok_and(|n| n.is_finite() && n > 0.)
                };
                drawn |= match tag {
                    "rect" => positive("width") && positive("height"),
                    "circle" => positive("r"),
                    "ellipse" => positive("rx") && positive("ry"),
                    "line" => {
                        let pos = |key| if attr(key).is_empty() { "0" } else { attr(key) };
                        pos("x1") != pos("x2") || pos("y1") != pos("y2")
                    }
                    "path" => {
                        let d = attr("d");
                        d.starts_with(['M', 'm'])
                            && (d.contains(['H', 'h', 'V', 'v'])
                                || d.split(|c: char| !c.is_ascii_digit() && c != '.')
                                    .filter(|s| !s.is_empty())
                                    .take(4)
                                    .count()
                                    == 4)
                    }
                    "polyline" | "polygon" => {
                        attr("points")
                            .split([',', ' ', '\t', '\r', '\n'])
                            .filter(|s| !s.is_empty())
                            .count()
                            >= 4
                    }
                    _ => false,
                };
            }
            XmlEvent::EndElement { .. } => {
                depth -= 1;
                skip = skip.saturating_sub(1);
            }
            XmlEvent::ProcessingInstruction { .. } => return Err("请移除外部处理指令".into()),
            _ => {}
        }
    }
    if !drawn {
        return Err("图纸没有可用图形。请先画平面、剖面或立面，不能只交文字或空画布".into());
    }
    Ok(())
}
