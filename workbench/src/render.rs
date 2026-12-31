//! 软件深度缓冲。颜色、拾取编号用同一次可见性测试更新，不需要独立显卡。
use super::scene::Scene;

type V = [f32; 3];
pub const NONE: u32 = u32::MAX;

#[derive(Default)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub pixels: Vec<u32>,
    pub ids: Vec<u32>,
    z: Vec<f32>,
    pub axes: [[f32; 2]; 3],
}
impl Image {
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return None;
        }
        let i = self.ids[y as usize * self.w + x as usize];
        (i != NONE).then_some(i as usize)
    }
    fn new(w: usize, h: usize) -> Self {
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..h {
            let rgb = mix(0xF0F5FA, 0xDEE8F1, y as f32 / h as f32);
            pixels.resize(pixels.len() + w, rgb);
        }
        Self {
            w,
            h,
            pixels,
            ids: vec![NONE; w * h],
            z: vec![f32::NEG_INFINITY; w * h],
            axes: Default::default(),
        }
    }
    // 以像素中心为采样点。透视使用逆深度，不能在线性插值中直接比较相机距离。
    fn triangle(&mut self, [a, b, c]: [V; 3], color: u32, id: u32) {
        let (u, v) = (b[0] - a[0], b[1] - a[1]);
        let (s, t) = (c[0] - a[0], c[1] - a[1]);
        let det = u * t - v * s;
        if det.abs() < 0.0001 {
            return;
        }
        let min = |i: usize| a[i].min(b[i]).min(c[i]).floor().max(0.) as usize;
        let max = |i: usize| a[i].max(b[i]).max(c[i]).ceil() as usize;
        let x0 = min(0);
        let x1 = max(0).min(self.w);
        let y1 = max(1).min(self.h);
        let (u, v, s, t) = (u / det, v / det, s / det, t / det);
        for y in min(1)..y1 {
            let dy = y as f32 + 0.5 - a[1];
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - a[0];
                let j = dx * t - dy * s;
                let k = dy * u - dx * v;
                if j < -0.00001 || k < -0.00001 || j + k > 1.00001 {
                    continue;
                }
                let i = y * self.w + x;
                let z = a[2] + j * (b[2] - a[2]) + k * (c[2] - a[2]);
                if z > self.z[i] {
                    self.z[i] = z;
                    self.pixels[i] = color;
                    self.ids[i] = id;
                }
            }
        }
    }
    fn line(&mut self, p: V, q: V, rgb: u32) {
        let n = ((p[0] - q[0]).abs().max((p[1] - q[1]).abs()).ceil() as usize)
            .min((self.w + self.h) * 3)
            .max(1);
        for i in 0..=n {
            let a = i as f32 / n as f32;
            let x = (p[0] + a * (q[0] - p[0])).round() as i32;
            let y = (p[1] + a * (q[1] - p[1])).round() as i32;
            if x >= 0 && y >= 0 && x < self.w as i32 && y < self.h as i32 {
                self.pixels[y as usize * self.w + x as usize] = rgb;
            }
        }
    }
}

pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let channel = |k: u32| {
        ((((a >> k) & 255) as f32 * (1. - t) + ((b >> k) & 255) as f32 * t)
            .round()
            .clamp(0., 255.) as u32)
            << k
    };
    channel(0) | channel(8) | channel(16)
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn rgb([r, g, b]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

struct Camera {
    right: V,
    down: V,
    eye: V,
    shift: [f32; 2],
    scale: f32,
    distance: f32,
    perspective: bool,
}
impl Camera {
    fn project(&self, p: V) -> V {
        let depth = dot(p, self.eye);
        let (scale, z) = if self.perspective {
            let inv = self.distance / (self.distance - depth).max(0.001);
            (self.scale * inv, inv)
        } else {
            (self.scale, depth)
        };
        [
            self.shift[0] + scale * dot(p, self.right),
            self.shift[1] + scale * dot(p, self.down),
            z,
        ]
    }
}

pub fn render(scene: &Scene, w: usize, h: usize) -> Image {
    let mut img = Image::new(w, h);
    let info = &scene.pair.info;
    let v = scene.view;
    let dims = info.size.map(|s| s as f32);
    let (sy, cy) = v.yaw.sin_cos();
    let (sp, cp) = v.pitch.sin_cos();
    let diameter = dot(dims, dims).sqrt();
    let scale = (w as f32 / (0.80 * dims[0] + 0.60 * dims[2]))
        .min(h as f32 / (0.91 * dims[1] + 0.26 * dims[0] + 0.35 * dims[2]))
        * 0.79
        * v.zoom;
    let cam = Camera {
        right: [cy, 0., -sy],
        down: [sy * sp, -cp, cy * sp],
        eye: [sy * cp, sp, cy * cp],
        shift: [w as f32 * 0.5 + v.pan[0], h as f32 * 0.51 + v.pan[1]],
        scale,
        distance: diameter * 1.7,
        perspective: v.perspective,
    };
    img.axes = std::array::from_fn(|a| [cam.right[a], cam.down[a]]);
    let mut center = dims.map(|s| s * 0.5);
    if v.single {
        center[v.axis] = (v.limit - info.schematic_offset[v.axis]) as f32 + 0.5;
    }
    // 细网格只作为空间参照，没有拾取编号。
    if !v.single && sp > 0.08 {
        let step = (diameter / 23.).ceil().max(1.);
        let r = step * 17.;
        let py = -center[1] - 0.06;
        for k in -17..=17 {
            let g = k as f32 * step;
            let color = if k % 5 == 0 { 0xCDDCE7 } else { 0xDAE5EC };
            for (p, q) in [([g, py, -r], [g, py, r]), ([-r, py, g], [r, py, g])] {
                img.line(cam.project(p), cam.project(q), color);
            }
        }
        for y in 0..h {
            let bg = mix(0xF0F5FA, 0xDEE8F1, y as f32 / h as f32);
            for x in 0..w {
                let dx = (x as f32 - cam.shift[0]) / (scale * diameter * 0.52);
                let dy = (y as f32 - cam.shift[1] - scale * center[1] * cp)
                    / (scale * diameter * 0.34 * sp.max(0.4));
                let f = (1. - dx * dx - dy * dy).max(0.);
                let px = &mut img.pixels[y * w + x];
                let fade = ((dx * dx + dy * dy) * 0.37).clamp(0., 1.);
                *px = mix(mix(*px, bg, fade), 0x38566B, 0.26 * f * f);
            }
        }
    }
    let selection = scene.edit.area.as_ref();
    let zone_y = info
        .levels
        .get(scene.floor)
        .filter(|_| scene.show_zones)
        .map(|l| l.y);
    let [nx, _, nz] = info.size;

    let palette: Vec<_> = scene.pair.palette.iter().map(|p| rgb(p.rgb)).collect();
    for (i, faces) in scene.mesh.cells() {
        let cell = scene.pair.cell(i);
        if !v.visible(cell) {
            continue;
        }
        let local: [usize; 3] =
            std::array::from_fn(|k| (cell[k] - info.schematic_offset[k]) as usize);
        let pos: V = std::array::from_fn(|k| local[k] as f32 - center[k]);
        let mut base = palette[scene.pair.data[i] as usize];
        if zone_y == Some(cell[1]) {
            let z = scene.colors[i % (nx * nz)];
            if z != 0 {
                base = mix(base, z, 0.88);
            }
        }
        if selection.is_some_and(|a| a.contains(cell)) {
            base = mix(base, 0x14DCBB, 0.6);
        }
        if scene
            .edit
            .locks
            .iter()
            .any(|l| !l.only && l.area.contains(cell))
        {
            base = mix(base, 0xD85C62, 0.52);
        }
        if let Some(&t) = scene.edit.markers.get(&cell) {
            base = mix(base, t, 0.78);
        }
        if scene.picked == Some(i) || scene.anchor == Some(i) {
            base = 0xFFAA23;
        }
        for axis in 0..3 {
            let toward = if v.perspective {
                cam.eye[axis] * cam.distance - pos[axis]
            } else {
                cam.eye[axis]
            };
            if (v.perspective && (0.0..=1.).contains(&toward))
                || (!v.perspective && toward.abs() < 1e-6)
            {
                continue;
            }
            let positive = toward > 0.;
            let cap = axis == v.axis && (v.single || (positive && cell[axis] == v.limit));
            if !cap && faces & (1 << (2 * axis + positive as usize)) == 0 {
                continue;
            }
            let mut p = pos;
            p[axis] += positive as u8 as f32;
            let a = (axis + 1) % 3;
            let b = (axis + 2) % 3;
            let p0 = cam.project(p);
            p[a] += 1.;
            let p1 = cam.project(p);
            p[b] += 1.;
            let p2 = cam.project(p);
            p[a] -= 1.;
            let p3 = cam.project(p);
            let light = match (axis, positive) {
                (1, true) => 1.,
                (1, false) => 0.57,
                (0, true) => 0.71,
                (0, false) => 0.9,
                (2, true) => 0.91,
                _ => 0.78,
            };
            let color = mix(0x172734, base, light);
            img.triangle([p0, p1, p2], color, i as u32);
            img.triangle([p0, p2, p3], color, i as u32);
        }
    }
    // 使用可见像素编号描出格边，避免隔墙后的棱线穿透。
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let n = img.ids[i];
            if n == NONE {
                continue;
            }
            let border = x == 0 || y == 0 || img.ids[i - 1] != n || img.ids[i - w] != n;
            if border {
                let edge = x == 0 || y == 0 || img.ids[i - 1] == NONE || img.ids[i - w] == NONE;
                let amt = if edge {
                    0.24
                } else {
                    ((scale - 3.) * 0.005).clamp(0., 0.13)
                };
                img.pixels[i] = mix(img.pixels[i], 0x122830, amt);
            }
        }
    }
    // 三维线框不占用拾取缓冲。空格也能圈出，裁切时只画保留的一段。
    let mut outline = |area: &crate::editor::Area, color| {
        let mut b = area.bounds;
        if b.min[v.axis] > v.limit || (v.single && b.max[v.axis] < v.limit) {
            return;
        }
        b.max[v.axis] = b.max[v.axis].min(v.limit);
        if v.single {
            b.min[v.axis] = v.limit;
        }
        let corner = |p: [i32; 3]| {
            cam.project(std::array::from_fn(|k| {
                (p[k] - info.schematic_offset[k]) as f32 - center[k]
            }))
        };
        if let Some(tiles) = &area.tiles {
            // 画实际轮廓，空洞和凹角不能变成外接矩形。
            for &[x, z] in tiles.iter() {
                if x < b.min[0] || z < b.min[2] || x > b.max[0] || z > b.max[2] {
                    continue;
                }
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (u, t) = (x + dx, z + dz);
                    if u >= b.min[0]
                        && t >= b.min[2]
                        && u <= b.max[0]
                        && t <= b.max[2]
                        && tiles.contains(&[u, t])
                    {
                        continue;
                    }
                    let (ax, az) = (x + i32::from(dx > 0), z + i32::from(dz > 0));
                    for y in [b.min[1], b.max[1] + 1] {
                        img.line(
                            corner([ax, y, az]),
                            corner([ax + dz.abs(), y, az + dx.abs()]),
                            color,
                        );
                    }
                }
            }
        } else {
            let pts: [V; 8] = std::array::from_fn(|i| {
                corner(std::array::from_fn(|k| {
                    if i & (1 << k) == 0 {
                        b.min[k]
                    } else {
                        b.max[k] + 1
                    }
                }))
            });
            for (i, &p) in pts.iter().enumerate() {
                for k in [1, 2, 4] {
                    if i & k == 0 {
                        img.line(p, pts[i | k], color);
                    }
                }
            }
        }
    };
    if let Some(area) = selection {
        outline(area, 0x038675);
    }
    for lock in &scene.edit.locks {
        outline(&lock.area, if lock.only { 0x1665DA } else { 0xDA4D4B });
    }
    img
}
