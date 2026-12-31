//! 原生图标资源。两个 EXE 共用一个等距投影体素，编译不依赖图片工具。
use std::{fs, io, path::Path};

fn sample(x: f32, y: f32) -> Option<[u8; 3]> {
    let a = (x - 0.5).abs() / 0.434;
    let b = (y - 0.5) / 0.237;
    if a > 1. || b.abs() > 2. - a {
        return None;
    }
    let top = b <= -a;
    let edge = (2. - a - b.abs()).min(1. - a);
    let (u, v, c) = if top {
        ((a + 2. + b) / 2., (-a + 2. + b) / 2., [109., 241., 210.])
    } else if x < 0.5 {
        (1. - a, (a + b) * 0.5, [30., 193., 159.])
    } else {
        (a, (a + b) * 0.5, [7., 132., 124.])
    };
    let tile = ((u * 6.).floor() as u32 + 3 * (v * 6.).floor() as u32) % 7;
    let factor = if edge < 0.049 {
        0.50
    } else if (b + a).abs() < 0.055 || (!top && a < 0.025) {
        1.17
    } else {
        1.04 - 0.13 * v
            + match tile {
                0 => 0.062,
                2 => -0.06,
                _ => 0.,
            }
    };
    Some(c.map(|ch| (ch * factor) as u8))
}

pub fn write(out: &Path) -> io::Result<()> {
    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut offset = 6 + 16 * sizes.len() as u32;
    let mut images = vec![];
    for n in sizes {
        let mut bmp = Vec::new();
        let row = n.div_ceil(32) * 4;
        let mut mask = vec![0u8; (row * n) as usize];
        for val in [40, n, n * 2, 0x00200001, 0, n * n * 4, 0, 0, 0, 0] {
            bmp.extend(val.to_le_bytes());
        }
        for y in (0..n).rev() {
            for x in 0..n {
                let mut rgb = [0u32; 3];
                let mut hits = 0;
                for dy in 0..4 {
                    for dx in 0..4 {
                        let t = |v: u32| (v as f32 + 0.5) / (n * 4) as f32;
                        if let Some(c) = sample(t(4 * x + dx), t(4 * y + dy)) {
                            for i in 0..3 {
                                rgb[i] += c[i] as u32;
                            }
                            hits += 1;
                        }
                    }
                }
                if hits == 0 {
                    mask[((n - 1 - y) * row + x / 8) as usize] |= 128 >> (x % 8);
                }
                bmp.extend(rgb.iter().rev().map(|v| (v / hits.max(1)) as u8));
                bmp.push(((hits * 255 + 8) / 16) as u8);
            }
        }
        bmp.extend(mask);
        ico.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((bmp.len() as u32).to_le_bytes());
        ico.extend(offset.to_le_bytes());
        offset += bmp.len() as u32;
        images.extend(bmp);
    }
    ico.extend(images);
    fs::write(out.join("voxel.ico"), ico)
}
