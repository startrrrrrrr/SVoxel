//! 线框和填充共用方块状态，缺省时保留结构角色的颜色。
use crate::spec::Spec;
use std::collections::BTreeMap;

pub(crate) type Swatch = (std::sync::Arc<str>, [u8; 3]);

pub(crate) fn swatch(role: &str) -> Swatch {
    let (name, rgb) = default_color(role);
    (name.into(), rgb)
}
pub(crate) fn material(block: Option<&crate::Block>, role: &str) -> Swatch {
    block.map_or_else(|| swatch(role), |v| v.0.clone())
}

pub(crate) fn default_color(role: &str) -> (&'static str, [u8; 3]) {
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

// 交叉或共用时保留首先分配的方块。
pub(crate) fn styles(spec: &Spec) -> BTreeMap<&str, (Swatch, usize, usize)> {
    let mut map = BTreeMap::new();
    for path in &spec.paths {
        let color = material(path.block.as_ref(), &path.role);
        for name in &path.edges {
            let id = name.strip_prefix('-').unwrap_or(name);
            let (_, n, rev) = map.entry(id).or_insert_with(|| (color.clone(), 0, 0));
            *n += 1;
            *rev += usize::from(name.starts_with('-'));
        }
    }
    map
}

pub(crate) fn unmarked() -> (Swatch, usize, usize) {
    (swatch(""), 0, 0)
}
