//! Orthographic block preview. Only the exported block map is rendered.
use crate::{export::MATERIALS, Model, Result};
type Vec2 = [f64; 2];
fn plus(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] + b[0], a[1] + b[1]]
}
fn mul(a: Vec2, b: f64) -> Vec2 {
    [a[0] * b, a[1] * b]
}

struct Canvas {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}
impl Canvas {
    fn face(&mut self, p: Vec2, a: Vec2, b: Vec2, c: [u8; 3]) {
        let low = |k: usize| (p[k] + a[k].min(0.) + b[k].min(0.)).floor() as usize;
        let high = |k: usize| (p[k] + a[k].max(0.) + b[k].max(0.)).ceil() as usize;
        let det = a[0] * b[1] - a[1] * b[0];
        for y in low(1)..high(1).min(self.height) {
            for x in low(0)..high(0).min(self.width) {
                let u = x as f64 + 0.5 - p[0];
                let v = y as f64 + 0.5 - p[1];
                let s = (u * b[1] - v * b[0]) / det;
                let t = (v * a[0] - u * a[1]) / det;
                if (-1e-7..=1.0000001).contains(&s) && (-1e-7..=1.0000001).contains(&t) {
                    let k = (y * self.width + x) * 3;
                    let edge = s.min(t).min(1. - s).min(1. - t);
                    let shade = if edge < 0.018 { 0.86 } else { 1. };
                    self.rgb[k..k + 3].copy_from_slice(&c.map(|n| (n as f64 * shade) as u8));
                }
            }
        }
    }

    fn png(&self) -> Result<Vec<u8>> {
        let w = self.width / 2;
        let h = self.height / 2;
        let mut pixels = Vec::with_capacity(3 * w * h);
        for y in 0..h {
            for x in 0..w {
                for channel in 0..3 {
                    let i = (2 * y * self.width + 2 * x) * 3 + channel;
                    let j = i + 3 * self.width;
                    let sum = [i, i + 3, j, j + 3]
                        .into_iter()
                        .map(|k| self.rgb[k] as u16)
                        .sum::<u16>();
                    pixels.push(((sum + 2) / 4) as u8);
                }
            }
        }
        let mut data = vec![];
        {
            let mut encoder = png::Encoder::new(&mut data, w as u32, h as u32);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
            writer
                .write_image_data(&pixels)
                .map_err(|e| e.to_string())?;
            writer.finish().map_err(|e| e.to_string())?;
        }
        Ok(data)
    }
}
impl Model {
    pub fn preview(&self) -> Result<Vec<u8>> {
        let [w, h, d] = self.size.map(|n| n as f64);
        let span = 0.92 * w + 0.39 * d;
        let rise = 0.23 * w + 0.81 * h + 0.55 * d;
        let scale = (2850. / span).min(1880. / rise).min(92.);
        let width = 2 * ((span * scale / 2.).ceil() as usize + 42);
        let height = 2 * ((rise * scale / 2.).ceil() as usize + 42);
        let origin = [42. + 0.39 * d * scale, 42. + 0.81 * h * scale];
        let axes = [[0.92, 0.23], [0., -0.81], [-0.39, 0.55]].map(|a| mul(a, scale));
        let mut canvas = Canvas {
            width,
            height,
            rgb: [239, 244, 247].repeat(width * height),
        };
        let mut order: Vec<_> = self.blocks.iter().collect();
        order.sort_by_key(|(c, _)| c[0] + c[1] + c[2]);
        for (&cell, &material) in order {
            let mut o = origin;
            for k in 0..3 {
                o = plus(o, mul(axes[k], (cell[k] - self.min[k]) as f64))
            }
            for k in 0..3 {
                let mut adjacent = cell;
                adjacent[k] += 1;
                if self.blocks.contains_key(&adjacent) {
                    continue;
                }
                let color = MATERIALS[material]
                    .1
                    .map(|v| (v as f64 * [0.65, 1.10, 0.88][k]) as u8);
                canvas.face(
                    plus(o, axes[k]),
                    axes[(k + 1) % 3],
                    axes[(k + 2) % 3],
                    color,
                );
            }
        }
        canvas.png()
    }
}
