//! 预览取代表色。颜色只用于 PNG，方块 ID 和朝向不依赖颜色。
use crate::frame;
use std::io::Cursor;

pub(super) fn vanilla(id: &str) -> ([u8; 3], &'static str) {
    let name = id.trim_start_matches("minecraft:");
    let fallback = "approximate";
    for role in [
        "foundation",
        "floor",
        "column",
        "beam",
        "brace",
        "roof",
        "opening",
        "stair",
        "partition",
    ] {
        let (block, rgb) = frame::default_color(role);
        if id == block {
            return (rgb, "palette");
        }
    }
    let woods = [
        ("dark_oak", [67, 43, 20], [60, 46, 26]),
        ("oak", [162, 130, 79], [109, 86, 51]),
        ("spruce", [114, 84, 48], [60, 46, 27]),
        ("birch", [192, 175, 121], [216, 215, 210]),
        ("jungle", [160, 115, 81], [86, 68, 29]),
        ("acacia", [168, 90, 50], [103, 96, 86]),
        ("mangrove", [117, 54, 48], [83, 69, 42]),
        ("cherry", [226, 178, 172], [54, 33, 44]),
        ("crimson", [101, 48, 70], [87, 25, 36]),
        ("warped", [43, 104, 99], [58, 57, 78]),
        ("bamboo", [191, 170, 79], [131, 148, 52]),
    ];
    for (species, planks, bark) in woods {
        if name
            .trim_start_matches("stripped_")
            .strip_prefix(species)
            .is_some_and(|s| s.starts_with('_'))
        {
            return (
                if !name.starts_with("stripped_")
                    && ["_log", "_wood", "_stem", "_hyphae"]
                        .iter()
                        .any(|s| name.ends_with(s))
                {
                    bark
                } else {
                    planks
                },
                fallback,
            );
        }
    }
    let dyes = [
        ("light_blue", [36, 137, 199]),
        ("light_gray", [167, 169, 161]),
        ("orange", [224, 97, 1]),
        ("magenta", [169, 48, 159]),
        ("lime", [94, 168, 24]),
        ("pink", [214, 101, 143]),
        ("purple", [100, 31, 156]),
        ("black", [14, 15, 19]),
        ("white", [223, 229, 230]),
        ("gray", [82, 88, 93]),
        ("brown", [96, 60, 32]),
        ("yellow", [249, 199, 51]),
        ("red", [166, 42, 36]),
        ("cyan", [21, 130, 142]),
        ("blue", [52, 55, 152]),
        ("green", [75, 97, 30]),
    ];
    for (color, rgb) in dyes {
        if name.strip_prefix(color).is_some_and(|s| s.starts_with('_')) {
            return (rgb, "palette");
        }
    }
    for (part, c) in [
        ("deepslate", [65, 65, 68]),
        ("blackstone", [46, 41, 50]),
        ("sand", [216, 203, 155]),
        ("quartz", [235, 229, 222]),
        ("glass", [174, 217, 221]),
        ("stone", [125, 125, 125]),
        ("brick", [151, 98, 83]),
        ("copper", [187, 104, 74]),
        ("prismarine", [98, 157, 144]),
        ("terracotta", [152, 94, 67]),
        ("leaves", [86, 131, 59]),
        ("snow", [240, 248, 250]),
        ("dirt", [130, 90, 65]),
    ] {
        if name.contains(part) {
            return (c, fallback);
        }
    }
    ([155, 155, 155], "fallback")
}

// 仅读取贴图的第一帧。乘以透明度，排除全透明像素。
pub(super) fn average(bytes: &[u8]) -> Option<[u8; 3]> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_limits(png::Limits {
        bytes: 16 * 1024 * 1024,
    });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let len = reader.output_buffer_size()?;
    if len > 16 * 1024 * 1024 {
        return None;
    }
    let mut buf = vec![0; len];
    let info = reader.next_frame(&mut buf).ok()?;
    let samples = info.color_type.samples();
    let rows = info.height.min(info.width) as usize;
    let mut sums = [0u64; 3];
    let mut weight = 0u64;
    for px in buf[..info.buffer_size()]
        .chunks_exact(samples)
        .take(rows * info.width as usize)
    {
        let a = if samples == 2 || samples == 4 {
            px[samples - 1] as u64
        } else {
            255
        };
        weight += a;
        for (i, sum) in sums.iter_mut().enumerate() {
            *sum += a * px[if samples >= 3 { i } else { 0 }] as u64;
        }
    }
    (weight != 0).then(|| sums.map(|s| (s / weight) as u8))
}
