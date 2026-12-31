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

// 只排除数值上能确定的空图元。保留百分比等不同坐标单位，不猜测视口换算。
fn length(s: &str) -> Option<(f64, &str)> {
    let v = s.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
    let n = v.parse::<f64>().ok().filter(|n| n.is_finite())?;
    let unit = &s[v.len()..];
    Some((n, if n == 0. || unit == "px" { "" } else { unit }))
}

#[derive(Clone, Copy, Default)]
struct Paint {
    transform: Transform,
    stroke_width: Option<f64>,
    nested: bool,
    no_fill: bool,
    no_stroke: bool,
    hidden: bool,
    fill_transparent: bool,
    stroke_transparent: bool,
}

// 只读取图元所需的数值。允许负号分隔、科学计数法和省略重复的路径命令。
fn number(input: &mut &str) -> Option<f64> {
    let s = input.trim_start_matches(|c: char| c == ',' || c.is_ascii_whitespace());
    let b = s.as_bytes();
    let mut i = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    if b.get(i) == Some(&b'.') {
        i += 1;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        i += usize::from(matches!(b.get(i), Some(b'+' | b'-')));
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    let v = s[..i].parse::<f64>().ok().filter(|v| v.is_finite())?;
    *input = &s[i..];
    Some(v)
}

type Point = (f64, f64);
type Bounds = [f64; 4];

#[derive(Clone, Copy)]
struct Transform([f64; 6]);
impl Default for Transform {
    fn default() -> Self {
        Self([1., 0., 0., 1., 0., 0.])
    }
}
impl Transform {
    fn then(self, [a, b, c, d, e, f]: [f64; 6]) -> Self {
        let [m, n, u, v, x, y] = self.0;
        Self([
            m * a + u * b,
            n * a + v * b,
            m * c + u * d,
            n * c + v * d,
            m * e + u * f + x,
            n * e + v * f + y,
        ])
    }

    // 只用变换后的保守包围盒排除整幅出界，不把包围盒相交解释成渲染成功。
    fn overlaps(self, [x, y, u, v]: Bounds, [l, t, r, b]: Bounds, pad: f64) -> bool {
        let [a, b0, c, d, tx, ty] = self.0;
        let hits = |m: f64, n: f64, off: f64, lo: f64, hi: f64| {
            let center = m * (x + u) * 0.5 + n * (y + v) * 0.5 + off;
            let radius = m.abs() * ((u - x) * 0.5 + pad) + n.abs() * ((v - y) * 0.5 + pad);
            center + radius > lo && center - radius < hi
        };
        hits(a, c, tx, l, r) && hits(b0, d, ty, t, b)
    }

    fn compose(mut self, mut s: &str) -> Option<Self> {
        while !s.is_empty() && s != "none" {
            let (kind, rest) = s.split_once('(')?;
            let (mut params, rest) = rest.split_once(')')?;
            let mut v = [0.; 6];
            let mut count = 0;
            while !params.trim().is_empty() {
                *v.get_mut(count)? = number(&mut params)?;
                count += 1;
            }
            let [x, y, z, ..] = v;
            let m = match (kind.trim(), count) {
                ("matrix", 6) => v,
                ("translate", 1 | 2) => [1., 0., 0., 1., x, y],
                ("scale", 1 | 2) => [x, 0., 0., if count == 1 { x } else { y }, 0., 0.],
                ("rotate", 1 | 3) => {
                    let (s, c) = x.to_radians().sin_cos();
                    [c, s, -s, c, y - c * y + s * z, z - s * y - c * z]
                }
                ("skewX", 1) => [1., 0., x.to_radians().tan(), 1., 0., 0.],
                ("skewY", 1) => [1., x.to_radians().tan(), 0., 1., 0., 0.],
                _ => return None,
            };
            if m[0] * m[3] == m[1] * m[2] {
                return None;
            }
            self = self.then(m);
            s = rest.trim_start_matches(|c: char| c == ',' || c.is_ascii_whitespace());
        }
        self.0.iter().all(|v| v.is_finite()).then_some(self)
    }
}

fn scalar(s: &str, default: f64) -> Option<f64> {
    if s.is_empty() {
        return Some(default);
    }
    let (n, unit) = length(s)?;
    unit.is_empty().then_some(n)
}

fn viewport(width: &str, height: &str, view: &str) -> Result<Option<Bounds>> {
    if view.is_empty() {
        return Ok(scalar(width, f64::INFINITY)
            .zip(scalar(height, f64::INFINITY))
            .filter(|(w, h)| w.is_finite() && h.is_finite())
            .map(|(w, h)| [0., 0., w, h]));
    }
    let mut s = view;
    let mut bounds = [0.; 4];
    for x in &mut bounds {
        *x = number(&mut s).ok_or("viewBox 需要四个数值")?;
    }
    let [x, y, w, h] = bounds;
    if !s.trim().is_empty() || w <= 0. || h <= 0. {
        return Err("viewBox 的宽高必须为正".into());
    }
    Ok(Some([x, y, x + w, y + h]))
}

// 只实现静态图纸需要的简单选择器。先收集样式，保证写在图元后的规则同样生效。
type Declarations = std::collections::BTreeMap<String, String>;
fn styles(input: &str) -> Result<Vec<(String, Declarations)>> {
    if !input.contains("<style") && !input.contains(":style") {
        return Ok(Vec::new());
    }
    let mut css = String::new();
    let mut collecting = false;
    for e in EventReader::from_str(input) {
        match e.map_err(|e| format!("XML 解析失败，{e}"))? {
            XmlEvent::StartElement { name, .. }
                if name.local_name == "style" && name.namespace.as_deref() == Some(SVG) =>
            {
                collecting = true
            }
            XmlEvent::EndElement { name } if name.local_name == "style" => {
                collecting = false;
                css.push(' ');
            }
            XmlEvent::Characters(text) | XmlEvent::CData(text) if collecting => css.push_str(&text),
            _ => {}
        }
    }
    let mut plain = String::new();
    let mut tail = css.as_str();
    while let Some((a, b)) = tail.split_once("/*") {
        plain.push_str(a);
        tail = b.split_once("*/").ok_or("样式注释没有结束")?.1;
    }
    plain.push_str(tail);
    let mut rules = Vec::new();
    let mut bytes = 0;
    for part in plain.split('}').filter(|s| !s.trim().is_empty()) {
        let (names, decl) = part
            .split_once('{')
            .ok_or("请把样式写到图元或简单选择器中")?;
        for selector in names.split(',').map(str::trim) {
            bytes += decl.len();
            if selector.is_empty()
                || rules.len() >= 256
                || bytes > 262144
                || (selector != "*"
                    && !selector
                        .trim_start_matches(['.', '#'])
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-')))
            {
                return Err("请简化样式，使用元素名、单个类、ID 或图元内联样式".into());
            }
            let declarations = properties(decl)
                .map(|(k, v)| (k.to_ascii_lowercase(), v.to_owned()))
                .collect();
            rules.push((selector.to_owned(), declarations));
        }
    }
    Ok(rules)
}

fn properties(s: &str) -> impl DoubleEndedIterator<Item = (&str, &str)> {
    s.split(';')
        .filter_map(|s| s.split_once(':'))
        .map(|(k, v)| (k.trim(), v.trim()))
}

// 各子路径单独判断填充面积。控制点与端点共线时，二次、三次曲线也可能只有描边。
fn visible_path(mut s: &str, stroke: bool, visible: impl Fn(Bounds) -> bool) -> Option<bool> {
    s = s.trim();
    if !s.starts_with(['M', 'm']) {
        return None;
    }
    let (mut x, mut y) = (0., 0.);
    let mut origin = (x, y);
    let mut axis: Option<Point> = None;
    let mut cmd = ' ';
    let mut reflected = None;
    let mut bounds = [0.; 4];
    let mut ink = false;
    let mut found = false;
    let mut arc = false;
    while !s.is_empty() {
        let first = s.chars().next()?;
        if first.is_ascii_alphabetic() {
            cmd = first;
            s = &s[1..];
        }
        let op = cmd.to_ascii_uppercase();
        let (dx, dy) = if cmd.is_ascii_lowercase() {
            (x, y)
        } else {
            (0., 0.)
        };
        let mut pair = || Some((number(&mut s)? + dx, number(&mut s)? + dy));
        let mut controls = [None; 2];
        let smooth = reflected.take();
        let end = match op {
            'M' => {
                found |= ink && (arc || visible(bounds));
                origin = pair()?;
                bounds = [origin.0, origin.1, origin.0, origin.1];
                axis = None;
                ink = false;
                arc = false;
                cmd = if cmd == 'm' { 'l' } else { 'L' };
                origin
            }
            'L' => pair()?,
            'H' => (number(&mut s)? + dx, y),
            'V' => (x, number(&mut s)? + dy),
            'Z' => {
                cmd = ' ';
                origin
            }
            'C' | 'Q' | 'S' | 'T' => {
                let first = if matches!(op, 'S' | 'T') {
                    smooth
                        .filter(|(kind, _)| *kind == op)
                        .map_or((x, y), |(_, p)| p)
                } else {
                    pair()?
                };
                let cubic = matches!(op, 'C' | 'S');
                let last = if cubic { pair()? } else { first };
                controls = [Some(first), cubic.then_some(last)];
                let end = pair()?;
                reflected = Some((
                    if cubic { 'S' } else { 'T' },
                    (2. * end.0 - last.0, 2. * end.1 - last.1),
                ));
                end
            }
            'A' => {
                let rx = number(&mut s)?;
                let ry = number(&mut s)?;
                number(&mut s)?;
                for _ in 0..2 {
                    s = s.trim_start_matches(|c: char| c == ',' || c.is_ascii_whitespace());
                    if !s.starts_with(['0', '1']) {
                        return None;
                    }
                    s = &s[1..];
                }
                let end = (number(&mut s)? + dx, number(&mut s)? + dy);
                // 圆弧可能伸出端点包围盒，不用端点范围拒绝该子路径。
                if rx > 0. && ry > 0. && end != (x, y) {
                    arc = true;
                    ink = true;
                }
                end
            }
            _ => return None,
        };
        for (i, j) in controls.into_iter().flatten().chain([end]) {
            bounds = [
                bounds[0].min(i),
                bounds[1].min(j),
                bounds[2].max(i),
                bounds[3].max(j),
            ];
            if op == 'M' || (i, j) == origin {
                continue;
            }
            let (u, v) = (i - origin.0, j - origin.1);
            let (a, b) = *axis.get_or_insert((u, v));
            ink |= stroke || a * v != b * u;
        }
        (x, y) = end;
        s = s.trim_start_matches(|c: char| c == ',' || c.is_ascii_whitespace());
    }
    Some(found || (ink && (arc || visible(bounds))))
}

fn validate(input: &str) -> Result<()> {
    let input = input.trim_start_matches('\u{feff}');
    if input.contains("<!DOCTYPE") || input.contains("<!ENTITY") {
        return Err("请用不带 DTD 的独立静态 SVG".into());
    }
    // 检查完整 XML，命中一个图元后也必须继续读完，避免接收截断文件。
    let rules = styles(input)?;
    let mut view = None;
    let mut paints = vec![Paint {
        no_stroke: true,
        stroke_width: Some(1.),
        ..Default::default()
    }];

    let mut root = false;
    let mut drawn = false;
    for event in EventReader::from_str(input) {
        match event.map_err(|e| format!("XML 解析失败，{e}"))? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                let tag = name.local_name.as_str();
                let svg = name.namespace.as_deref() == Some(SVG);
                if paints.len() == 1 {
                    if root || !svg || tag != "svg" {
                        return Err(format!("需要唯一的 <svg xmlns=\"{SVG}\"> 根节点"));
                    }
                    root = true;
                }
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
                // 已确认存在图形后只需继续核对 XML、脚本与外链，不再匹配样式和重复计算范围。
                if drawn || paints.last().unwrap().hidden {
                    paints.push(Paint {
                        hidden: true,
                        ..Default::default()
                    });
                    continue;
                }
                if paints.len() == 1 {
                    view = viewport(attr("width"), attr("height"), attr("viewBox"))?;
                }
                let mut matched = Vec::new();
                for (selector, decl) in &rules {
                    let priority = if selector == "*" {
                        0
                    } else if selector == tag {
                        1
                    } else if selector.strip_prefix('.').is_some_and(|class| {
                        attr("class").split_ascii_whitespace().any(|c| c == class)
                    }) {
                        2
                    } else if selector.strip_prefix('#') == Some(attr("id")) {
                        3
                    } else {
                        continue;
                    };
                    matched.push((priority, decl));
                }
                matched.sort_by_key(|(priority, _)| *priority);
                let style = |key: &str| {
                    properties(attr("style"))
                        .rev()
                        .find(|(k, _)| k.eq_ignore_ascii_case(key))
                        .map(|(_, v)| v)
                        .or_else(|| {
                            matched
                                .iter()
                                .rev()
                                .find_map(|(_, rule)| rule.get(key).map(String::as_str))
                        })
                        .unwrap_or_else(|| attr(key))
                };
                let zero = |k| length(style(k)).is_some_and(|(n, _)| n <= 0.);
                let blocked = |k, inherited| match style(k) {
                    "" | "inherit" => inherited,
                    "none" | "transparent" => true,
                    _ => false,
                };
                let no_ink = |key, inherited| match style(key) {
                    "" | "inherit" => inherited,
                    _ => zero(key),
                };
                let parent = *paints.last().unwrap();
                let transform = parent.transform.compose(style("transform"));
                let paint = Paint {
                    transform: transform.unwrap_or_default(),
                    stroke_width: match style("stroke-width") {
                        "" | "inherit" => parent.stroke_width,
                        _ if zero("stroke-width") => Some(0.),
                        width => scalar(width, 1.),
                    },
                    nested: parent.nested || (tag == "svg" && paints.len() > 1),
                    no_fill: blocked("fill", parent.no_fill),
                    fill_transparent: no_ink("fill-opacity", parent.fill_transparent),
                    stroke_transparent: no_ink("stroke-opacity", parent.stroke_transparent),
                    no_stroke: blocked("stroke", parent.no_stroke),
                    hidden: transform.is_none()
                        || !svg
                        || matches!(
                            tag,
                            "defs" | "symbol" | "clipPath" | "marker" | "pattern" | "mask"
                        )
                        || style("display") == "none"
                        || matches!(style("visibility"), "hidden" | "collapse")
                        || zero("opacity")
                        || (tag == "svg" && (zero("width") || zero("height"))),
                };
                paints.push(paint);
                let stroke = !(paint.no_stroke
                    || paint.stroke_transparent
                    || paint.stroke_width.is_some_and(|w| w <= 0.));
                let fill = !(paint.no_fill || paint.fill_transparent || tag == "line");
                if paint.hidden || !(fill || stroke) {
                    continue;
                }
                let visible = |bounds| {
                    let padding = if stroke {
                        paint.stroke_width.map(|w| w * 0.5)
                    } else {
                        Some(0.)
                    };
                    paint.nested
                        || view
                            .zip(padding)
                            .is_none_or(|(v, w)| paint.transform.overlaps(bounds, v, w))
                };
                let coord = |k| scalar(attr(k), 0.);
                let positive = |key| length(attr(key)).is_some_and(|(n, _)| n > 0.);
                drawn |= match tag {
                    "circle" | "ellipse" | "rect" => {
                        let (a, b, r, t) = match tag {
                            "circle" => ("cx", "cy", "r", "r"),
                            "ellipse" => ("cx", "cy", "rx", "ry"),
                            _ => ("x", "y", "width", "height"),
                        };
                        positive(r)
                            && positive(t)
                            && match (coord(a), coord(b), coord(r), coord(t)) {
                                (Some(x), Some(y), Some(w), Some(h)) => visible(if tag == "rect" {
                                    [x, y, x + w, y + h]
                                } else {
                                    [x - w, y - h, x + w, y + h]
                                }),
                                _ => true,
                            }
                    }
                    "line" => {
                        let pos = |key| length(if attr(key).is_empty() { "0" } else { attr(key) });
                        match (pos("x1"), pos("x2"), pos("y1"), pos("y2")) {
                            (Some(x), Some(u), Some(y), Some(v)) => {
                                (x != u || y != v)
                                    && ([x, u, y, v].iter().any(|p| !p.1.is_empty())
                                        || visible([
                                            x.0.min(u.0),
                                            y.0.min(v.0),
                                            x.0.max(u.0),
                                            y.0.max(v.0),
                                        ]))
                            }
                            _ => false,
                        }
                    }
                    "path" => visible_path(attr("d"), stroke, visible) == Some(true),
                    "polyline" | "polygon" => {
                        visible_path(&format!("M{}", attr("points")), stroke, visible) == Some(true)
                    }
                    _ => false,
                };
            }
            XmlEvent::EndElement { .. } => {
                paints.pop();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stroke_fill_styles_and_bounds_are_distinct() {
        let visible = |s: &str| {
            validate(&format!(
                r#"<svg width="16" height="16" xmlns="{SVG}">{s}</svg>"#
            ))
            .is_ok()
        };
        for empty in [
            r#"<path d="M2 2 Q4 4 8 8"/>"#,
            r#"<path d="M2 2 C3 3 5 5 8 8"/>"#,
            r#"<style>.hidden { display:none }</style><rect class="hidden" width="4" height="5"/>"#,
            r#"<g transform="scale(0)"><rect width="3" height="5"/></g>"#,
            r#"<rect transform="matrix(1 1 2 2 1 1)" width="3" height="5"/>"#,
            r#"<rect x="50" y="50" width="4" height="5"/>"#,
            r#"<path d="M99 99 h1 v2 z"/>"#,
            r#"<g transform="translate(-30,0)"><line x2="10" stroke="red"/></g>"#,
        ] {
            assert!(!visible(empty), "{empty}");
        }
        for ink in [
            r#"<path d="M2 2 Q4 4 8 8" stroke="red"/>"#,
            r#"<path d="M2 2 Q4 1 8 8"/>"#,
            r#"<line class="wall" x2="9" y1="4" y2="4"/><style>.wall{stroke:black;stroke-width:2}</style>"#,
            r#"<style>line{stroke:none}.a{stroke:black}#b{stroke:red}</style><line class="a" id="b" x2="10"/>"#,
            r#"<g transform="translate(-50 -50)"><rect x="50" y="50" width="4" height="5"/></g>"#,
            r#"<path d="M30 30H40V40Z M0 0H4V8Z"/>"#,
        ] {
            assert!(visible(ink), "{ink}");
        }
        assert!(validate(&format!(
            r#"<svg xmlns="{SVG}" viewBox="40 40 20 20"><circle cx="50" cy="50" r="4"/></svg>"#
        ))
        .is_ok());
    }

    #[test]
    fn drawing_must_have_a_visible_nonzero_primitive() {
        let check = |s: &str| validate(&format!(r#"<svg xmlns="{SVG}">{s}</svg>"#)).is_ok();
        for bad in [
            r#"<line x1="5" x2="5.0" stroke="black"/>"#,
            r#"<rect width="8" height="5" stroke="none" fill="none"/>"#,
            r#"<g fill="none" stroke="none"><circle r="4"/></g>"#,
            r#"<g style="opacity: 0.0"><rect width="10" height="4"/></g>"#,
            r#"<rect style="fill: none; stroke:none" width="6" height="8"/>"#,
            r#"<line y2="6" style="stroke-width:0px"/>"#,
            r#"<polyline points="1,2 1.0,2.0 1,2" stroke="blue"/>"#,
            r#"<svg height="0"><circle r="4"/></svg>"#,
            r#"<path d="M5 5 L5 5 H5 V5 Z" stroke="red"/>"#,
            r#"<path d="m1,2 0,0 M3,3 z" stroke="red"/>"#,
            r#"<path d="M2 2 H9"/>"#,
            r#"<line x2="3"/>"#,
            r#"<g stroke="red" style="stroke-opacity:0"><path d="M0 3H8"/></g>"#,
            r#"<g fill-opacity="0"><rect x="1" width="3" height="2" fill="green"/></g>"#,
            r#"<g stroke="red" stroke-width="0"><line x2="6"/></g>"#,
            r#"<path d="M5 5 L5 5 M1 1 M3 4" stroke="blue"/>"#,
        ] {
            assert!(!check(bad), "{bad}");
        }
        assert!(check(
            r#"<g fill="none" stroke="none"><rect fill="navy" width="8" height="4"/></g>"#
        ));
        for good in [
            r#"<g fill-opacity="0"><rect width="3" height="4" style="fill-opacity:1"/></g>"#,
            r#"<g stroke="red" stroke-opacity="0"><line stroke-opacity="1" x2="4"/></g>"#,
            r#"<path d="M2 8 Q10 20 18 8"/>"#,
            r#"<path d="M1,1h9v5z"/>"#,
            r#"<path d="m1e-2-3 0,0 h.2" stroke="red"/>"#,
        ] {
            assert!(check(good), "{good}");
        }
        assert!(check(r#"<line x1="5" x2="5.01" stroke="black"/>"#));
        assert!(check(r#"<polyline points="1,1 1,1 3,4" stroke="black"/>"#));
    }
}
