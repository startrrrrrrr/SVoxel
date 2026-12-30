//! 颜色索引只用于绘图。没有标注的线、未知用途和共边都可以绘制。
use crate::spec::Spec;
use std::collections::BTreeMap;

pub(crate) type Swatch = (&'static str, [u8; 3]);

pub(crate) fn swatch(role: &str) -> Swatch {
    match role {
        "foundation" => ("minecraft:gray_concrete", [82, 88, 93]),
        "floor" => ("minecraft:light_gray_concrete", [167, 169, 161]),
        "column" => ("minecraft:brown_concrete", [96, 60, 32]),
        "beam" | "exterior" => ("minecraft:white_concrete", [223, 229, 230]),
        "brace" => ("minecraft:yellow_concrete", [249, 199, 51]),
        "roof" => ("minecraft:red_concrete", [166, 42, 36]),
        "opening" => ("minecraft:cyan_concrete", [21, 130, 142]),
        "stair" => ("minecraft:blue_concrete", [52, 55, 152]),
        "partition" => ("minecraft:green_concrete", [75, 97, 30]),
        _ => ("minecraft:light_gray_concrete", [167, 169, 161]),
    }
}

// 路径只说明哪些边使用哪种颜色。交叉或共用时采用最先给出的颜色。
pub(crate) fn styles(spec: &Spec) -> BTreeMap<&str, (Swatch, usize, usize)> {
    let mut map = BTreeMap::new();
    for path in &spec.paths {
        let color = swatch(&path.role);
        for name in &path.edges {
            let id = name.strip_prefix('-').unwrap_or(name);
            let (_, n, rev) = map.entry(id).or_insert((color, 0, 0));
            *n += 1;
            *rev += usize::from(name.starts_with('-'));
        }
    }
    map
}

pub(crate) fn unmarked() -> (Swatch, usize, usize) {
    (swatch(""), 0, 0)
}
