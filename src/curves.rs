//! Convert each analytic edge once. Tangents describe the analytic geometry,
//! never the direction of the first or last voxel step.
use crate::{
    spec::{Curve, Kind, Spec},
    Point3D as P,
};
use std::f64::consts::{FRAC_PI_2, TAU};

pub struct Trace {
    pub samples: Vec<P>,
    pub start_dir: P,
    pub end_dir: P,
}

struct Sampler<'a> {
    tol: f64,
    samples: Vec<P>,
    remaining: &'a mut usize,
}
impl Sampler<'_> {
    fn push(&mut self, p: P) -> Result<(), String> {
        if !p.valid() {
            return Err("曲线超出坐标范围".into());
        }
        if *self.remaining == 0 {
            return Err("曲线采样总量超限".into());
        }
        *self.remaining -= 1;
        self.samples.push(p);
        Ok(())
    }
    // The convex hull of the control polygon bounds the whole cubic.
    // A midpoint-only check would miss a symmetric S bend.
    fn cubic(&mut self, [a, b, c, d]: [P; 4], depth: u8) -> Result<(), String> {
        if b.distance_to_segment(a, d).max(c.distance_to_segment(a, d)) <= self.tol {
            return self.push(d);
        }
        if depth == 0 {
            return Err("无法达到要求的曲线精度".into());
        }
        let ab = (a + b) * 0.5;
        let bc = (b + c) * 0.5;
        let cd = (c + d) * 0.5;
        let l = (ab + bc) * 0.5;
        let r = (bc + cd) * 0.5;
        let m = (l + r) * 0.5;
        self.cubic([a, ab, l, m], depth - 1)?;
        self.cubic([m, r, cd, d], depth - 1)
    }

    // For angular parameter t, max chord error <= max|p''(t)| * dt^2 / 8.
    // This also works for an ellipse or a helix with linear axial rise.
    fn angular(
        &mut self,
        sweep: f64,
        bound: f64,
        end: P,
        at: impl Fn(f64) -> P,
    ) -> Result<(), String> {
        let step = (8. * self.tol / bound).sqrt().min(FRAC_PI_2);
        let count = (sweep.abs() / step).ceil().max(1.) as usize;
        if count > *self.remaining {
            return Err("弧段过长，采样总量超限".into());
        }
        for i in 1..count {
            self.push(at(i as f64 / count as f64))?
        }
        self.push(end)
    }

    fn arc(&mut self, a: P, via: P, b: P) -> Result<(P, P), String> {
        let u = via - a;
        let v = b - a;
        let w = u.cross(v);
        if u.norm().min(v.norm()).min((via - b).norm()) < 1e-8
            || w.norm() <= u.norm() * v.norm() * 1e-9
        {
            return Err("三点圆弧需要三个不重合且不共线的点".into());
        }
        let n = w.unit()?;
        let offset = (v.cross(w) * u.dot(u) + w.cross(u) * v.dot(v)) / (2. * w.dot(w));
        let centre = a + offset;
        let radius = offset.norm();
        // Split at the mandatory intermediate point, including the major-arc case.
        for (s, e) in [(a, via), (via, b)] {
            let x = s - centre;
            let y = n.cross(x);
            let r = e - centre;
            let sweep = r.dot(y).atan2(r.dot(x)).rem_euclid(TAU);
            if sweep == 0. {
                return Err("圆弧精度不足，请调整三点间距".into());
            }
            self.angular(sweep, radius, e, |f| {
                let t = sweep * f;
                s + x * (-2. * (t / 2.).sin().powi(2)) + y * t.sin()
            })?;
        }
        Ok((n.cross(a - centre), n.cross(b - centre)))
    }

    fn catmull(&mut self, p: &[P], closed: bool) -> Result<(P, P), String> {
        let last = p.len() - 1;
        if closed && last < 3 {
            return Err("闭合样条至少需要三个不同位置".into());
        }
        if p.windows(2).any(|s| (s[0] - s[1]).norm() < 1e-8) {
            return Err("过点样条不允许相邻点重合".into());
        }
        let head = if closed {
            p[last - 1]
        } else {
            p[0] * 2. - p[1]
        };
        let tail = if closed {
            p[1]
        } else {
            p[last] * 2. - p[last - 1]
        };
        // Centripetal parameterisation. Tangents are derivatives with respect to
        // the shared knot parameter, rescaled separately on every cubic span.
        let tangent = |i: usize| {
            let a = if i == 0 { head } else { p[i - 1] };
            let b = p[i];
            let c = if i == last { tail } else { p[i + 1] };
            let h = (b - a).norm().sqrt();
            let k = (c - b).norm().sqrt();
            (b - a) / h - (c - a) / (h + k) + (c - b) / k
        };
        for i in 0..last {
            let a = p[i];
            let b = p[i + 1];
            let scale = (b - a).norm().sqrt() / 3.;
            self.cubic(
                [a, a + tangent(i) * scale, b - tangent(i + 1) * scale, b],
                24,
            )?;
        }
        Ok((tangent(0), tangent(last)))
    }

    fn ellipse(
        &mut self,
        a: P,
        b: P,
        [o, u, v]: [P; 3],
        reverse: bool,
        full: bool,
    ) -> Result<(P, P), String> {
        let u = u - o;
        let v = v - o;
        if u.unit()?.dot(v.unit()?).abs() > 1e-7 {
            return Err("椭圆两条半轴应垂直".into());
        }
        let at = |t: f64| o + u * t.cos() + v * t.sin();
        let angle = |p: P| -> Result<f64, String> {
            let t = ((p - o).dot(v) / v.dot(v)).atan2((p - o).dot(u) / u.dot(u));
            if (at(t) - p).norm() > 1e-6 {
                return Err("椭圆端点不在两条半轴确定的椭圆上".into());
            }
            Ok(t)
        };
        let begin = angle(a)?;
        let finish = angle(b)?;
        let sign = if reverse { -1. } else { 1. };
        let sweep = if full {
            sign * TAU
        } else {
            sign * ((finish - begin) * sign).rem_euclid(TAU)
        };
        self.angular(sweep, u.norm().max(v.norm()), b, |f| at(begin + sweep * f))?;
        let dir = |t: f64| (v * t.cos() - u * t.sin()) * sign;
        Ok((dir(begin), dir(finish)))
    }

    fn helix(&mut self, a: P, b: P, [o, h]: [P; 2], turns: f64) -> Result<(P, P), String> {
        let rise = h - o;
        let n = rise.unit()?;
        let u = a - o;
        if u.unit()?.dot(n).abs() > 1e-7 {
            return Err("起点半径应垂直于螺旋轴".into());
        }
        let v = n.cross(u);
        let sweep = turns * TAU;
        let at = |f: f64| o + rise * f + u * (sweep * f).cos() + v * (sweep * f).sin();
        if (at(1.) - b).norm() > 1e-6 {
            return Err(format!(
                "螺旋终点不符合轴和圈数，应为 {:?}",
                at(1.).coords()
            ));
        }
        self.angular(sweep, u.norm(), b, at)?;
        let dir = |t: f64| rise + (v * t.cos() - u * t.sin()) * sweep;
        Ok((dir(0.), dir(sweep)))
    }
}

pub fn trace(spec: &Spec, edge: &Curve, remaining: &mut usize) -> Result<Trace, String> {
    use Kind::*;
    let lookup = |id: &String| {
        spec.points
            .get(id)
            .copied()
            .ok_or_else(|| format!("未定义点 {id}"))
    };
    let p: Vec<P> = edge.points.iter().map(lookup).collect::<Result<_, _>>()?;
    let count = match edge.kind {
        Line | Ellipse | Helix => 2,
        Arc3 | CatmullRom => 3,
        Bezier3 => 4,
    };
    if p.len() < count || (edge.kind != CatmullRom && p.len() != count) {
        return Err(format!(
            "点数不符，要求 {}{count} 个点",
            if edge.kind == CatmullRom {
                "至少"
            } else {
                ""
            }
        ));
    }
    if p.iter().any(|q| !q.valid()) {
        return Err("曲线坐标超出计算范围".into());
    }
    let a = p[0];
    let b = p[p.len() - 1];
    let closed = (a - b).norm() < 1e-9;
    let mut s = Sampler {
        tol: spec.tolerance,
        samples: Vec::new(),
        remaining,
    };
    s.push(a)?;
    let (start, end) = match edge.kind {
        Line => {
            s.push(b)?;
            (b - a, b - a)
        }
        Arc3 => s.arc(a, p[1], b)?,
        Bezier3 => {
            s.cubic([a, p[1], p[2], b], 24)?;
            let dir = |d: [P; 3]| {
                d.into_iter()
                    .find(|v| v.norm() > 1e-9)
                    .ok_or("贝塞尔曲线退化为点")
            };
            (
                dir([p[1] - a, p[2] - a, b - a])?,
                dir([b - p[2], b - p[1], b - a])?,
            )
        }
        CatmullRom => s.catmull(&p, closed)?,
        Ellipse => {
            let [o, u, v] = edge
                .axes
                .as_ref()
                .ok_or("ellipse 需要 axes [中心, 半轴一端点, 半轴二端点]")?;
            s.ellipse(
                a,
                b,
                [lookup(o)?, lookup(u)?, lookup(v)?],
                edge.clockwise.unwrap_or(false),
                closed,
            )?
        }
        Helix => {
            let [o, h] = edge
                .axis
                .as_ref()
                .ok_or("helix 需要 axis [轴起点, 轴终点]")?;
            s.helix(
                a,
                b,
                [lookup(o)?, lookup(h)?],
                edge.turns.ok_or("helix 需要 turns")?,
            )?
        }
    };
    Ok(Trace {
        samples: s.samples,
        start_dir: start.unit()?,
        end_dir: end.unit()?,
    })
}

// 依附点和曲面共用连续采样折线的弧长参数，绝不从 DDA 格点反推。
pub(crate) struct Polyline {
    pub points: Vec<P>,
    pub distances: Vec<f64>,
}
impl Polyline {
    pub fn new(points: Vec<P>) -> Self {
        let mut distances = Vec::with_capacity(points.len());
        let mut d = 0.;
        distances.push(d);
        for pair in points.windows(2) {
            d += (pair[1] - pair[0]).norm();
            distances.push(d);
        }
        Self { points, distances }
    }
    pub fn len(&self) -> f64 {
        *self.distances.last().unwrap()
    }
    pub fn at(&self, t: f64) -> P {
        if t <= 0. {
            return self.points[0];
        }
        let d = t * self.len();
        if d >= self.len() {
            return *self.points.last().unwrap();
        }
        let i = self.distances.partition_point(|&x| x <= d);
        // 弧长归一化再乘回时，折点直接返回原始顶点以免接缝偏移一个 ULP。
        let eps = f64::EPSILON * self.len() * 4.;
        if d - self.distances[i - 1] <= eps {
            return self.points[i - 1];
        }
        if self.distances[i] - d <= eps {
            return self.points[i];
        }
        let k = (d - self.distances[i - 1]) / (self.distances[i] - self.distances[i - 1]);
        self.points[i - 1] + (self.points[i] - self.points[i - 1]) * k
    }
}
