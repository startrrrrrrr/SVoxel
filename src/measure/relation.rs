//! 在有限点、折线段和三角形上取极值。最近点可落在片内，绝不以包围盒代替。
use super::{
    objects::{Plane, Shape},
    projection, EPS, P,
};
use crate::Result;
use serde_json::{json, Value};

type Tri = [P; 3];
struct Pair {
    min: f64,
    max: f64,
    near: [P; 2],
    far: [P; 2],
    cross: bool,
    parallel_contact: bool,
}
impl Pair {
    fn new() -> Self {
        Self {
            min: f64::INFINITY,
            max: -1.,
            near: [P(0., 0., 0.); 2],
            far: [P(0., 0., 0.); 2],
            cross: false,
            parallel_contact: false,
        }
    }
    fn test(&mut self, a: P, b: P) {
        let d = (a - b).dot(a - b);
        if d < self.min {
            self.min = d;
            self.near = [a, b]
        }
    }
    fn oriented(&mut self, p: P, q: P, flip: bool) {
        if flip {
            self.test(q, p)
        } else {
            self.test(p, q)
        }
    }
    fn segments(&mut self, a: P, b: P, c: P, d: P, prev: [Option<P>; 2]) {
        let u = b - a;
        let v = d - c;
        let n = u.cross(v);
        let n2 = n.dot(n);
        if n2 > 1e-26 * u.dot(u) * v.dot(v) {
            let t = (c - a).cross(v).dot(n) / n2;
            let s = (c - a).cross(u).dot(n) / n2;
            // 以世界坐标的长度容差处理浮点舍入。钳制后再核对空间距离。
            let in_range = |k: f64, dir: P| (k - k.clamp(0., 1.)).abs() * dir.norm() <= EPS;
            if in_range(t, u) && in_range(s, v) {
                let p = a + u * t.clamp(0., 1.);
                let q = c + v * s.clamp(0., 1.);
                self.test(p, q);
                // 接缝只由后一段计入。折返与真正的端点不算穿交。
                let interior = |k: f64, origin: P, dir: P, prior: Option<P>| {
                    let len = dir.norm();
                    (1. - k) * len > EPS
                        && (k * len > EPS
                            || prior.is_some_and(|point| {
                                let back = origin - point;
                                back.dot(dir) > 0.
                                    && back.cross(dir).norm() <= EPS * (back + dir).norm()
                            }))
                };
                if (p - q).norm() < EPS && interior(t, a, u, prev[0]) && interior(s, c, v, prev[1])
                {
                    self.cross = true
                }
            }
        } else if u.norm() > EPS && v.norm() > EPS && (c - a).cross(u).norm() <= EPS * u.norm() {
            self.parallel_contact = true;
        }
    }
    fn point_piece(&mut self, p: P, b: &[P], flip: bool) {
        if b.len() == 1 {
            self.oriented(p, b[0], flip);
            return;
        }
        if let Ok(t) = <&Tri>::try_from(b) {
            let n = normal(*t);
            let q = p - n * (p - t[0]).dot(n);
            if inside(*t, q, n) {
                self.oriented(p, q, flip);
                return;
            }
        }
        for (x, y) in edges(b) {
            let d = y - x;
            let q = if d.dot(d) > 0. {
                x + d * ((p - x).dot(d) / d.dot(d)).clamp(0., 1.)
            } else {
                x
            };
            self.oriented(p, q, flip)
        }
    }
    fn pierce(&mut self, a: P, b: P, t: Tri, prev: Option<P>) {
        let n = normal(t);
        let x = (a - t[0]).dot(n);
        let y = (b - t[0]).dot(n);
        if x * y >= 0. {
            // 采样点正好在墙上时，检查相邻两段是否穿过同一块有限面，排除洞口。
            if x.abs() <= EPS && prev.is_some_and(|p| (p - t[0]).dot(n) * y < 0.) && inside(t, a, n)
            {
                self.cross = true;
            }
            return;
        }
        let p = a + (b - a) * (x / (x - y));
        if inside(t, p, n) {
            self.test(p, p);
            self.cross = true
        }
    }
    fn pieces(&mut self, a: &[P], b: &[P], prev: [Option<P>; 2]) {
        for &p in a {
            for &q in b {
                let d = (p - q).dot(p - q);
                if d > self.max {
                    self.max = d;
                    self.far = [p, q]
                }
            }
        }
        if self.min == 0. && self.cross {
            return;
        }
        for &p in a {
            self.point_piece(p, b, false)
        }
        for &p in b {
            self.point_piece(p, a, true)
        }
        for (p, q) in edges(a) {
            if let Ok(t) = <&Tri>::try_from(b) {
                self.pierce(p, q, *t, prev[0])
            }
            for (x, y) in edges(b) {
                let adjacent = if a.len() == 2 && b.len() == 2 {
                    prev
                } else {
                    [None; 2]
                };
                self.segments(p, q, x, y, adjacent)
            }
        }
        if let Ok(t) = <&Tri>::try_from(a) {
            for (p, q) in edges(b) {
                self.pierce(p, q, *t, prev[1])
            }
        }
    }
}
fn edges(p: &[P]) -> impl Iterator<Item = (P, P)> + '_ {
    let n = if p.len() == 3 { 3 } else { p.len() - 1 };
    (0..n).map(|i| (p[i], p[(i + 1) % p.len()]))
}
fn normal([a, b, c]: Tri) -> P {
    let n = (b - a).cross(c - a);
    n / n.norm()
}
fn inside(t: Tri, p: P, n: P) -> bool {
    edges(&t).all(|(x, y)| (y - x).cross(p - x).dot(n) >= -EPS * (y - x).norm())
}
fn pieces(s: &Shape) -> impl Iterator<Item = &[P]> {
    let points = s.vertices();
    let (width, stride) = match s {
        Shape::Point(_) => (1, 1),
        Shape::Line(..) => (2, 1),
        Shape::Surface(_) => (3, 3),
    };
    points.windows(width).step_by(stride)
}
fn between(a: &Shape, b: &Shape) -> Result<Pair> {
    let mut ans = Pair::new();
    if pieces(a).count().saturating_mul(pieces(b).count()) > 2_000_000 {
        return Err("对象配对过多，请缩小到单条边或局部面".into());
    }
    let prior = |shape: &Shape, i: usize| match shape {
        Shape::Line(points, _) if i > 0 => Some(points[i - 1]),
        _ => None,
    };
    for (i, p) in pieces(a).enumerate() {
        let before = prior(a, i);
        for (j, q) in pieces(b).enumerate() {
            ans.pieces(p, q, [before, prior(b, j)])
        }
    }
    Ok(ans)
}

// 对每条源线段求落在目标折线或三角面上的完整参数区间，沿段合并。
// 只测端点会把横跨窗口、跨凹口的线误报为被包含。
fn line_support(pts: &[P], target: &Shape) -> (bool, bool) {
    let mut all = true;
    let mut any = false;
    let mut intervals = Vec::new();
    for seg in pts.windows(2) {
        let a = seg[0];
        let b = seg[1];
        let d = b - a;
        let len = d.norm();
        if len < EPS {
            continue;
        }
        intervals.clear();
        for tri in pieces(target) {
            let mut lo = 0f64;
            let mut hi = 1f64;
            if let Ok(t) = <&Tri>::try_from(tri) {
                let n = normal(*t);
                if (a - t[0]).dot(n).abs() > EPS || (b - t[0]).dot(n).abs() > EPS {
                    continue;
                }
                for (x, y) in edges(t) {
                    let u = n.cross(y - x);
                    let l = (a - x).dot(u);
                    let h = (b - x).dot(u);
                    if l < -EPS * u.norm() && h < -EPS * u.norm() {
                        hi = -1.;
                        break;
                    }
                    if l < 0. && h >= 0. {
                        lo = lo.max(l / (l - h))
                    }
                    if h < 0. && l >= 0. {
                        hi = hi.min(l / (l - h))
                    }
                }
            } else if tri.len() == 2 {
                if tri.iter().any(|&p| d.cross(p - a).norm() > EPS * len) {
                    continue;
                }
                let l = (tri[0] - a).dot(d) / d.dot(d);
                let h = (tri[1] - a).dot(d) / d.dot(d);
                lo = lo.max(l.min(h));
                hi = hi.min(l.max(h));
            } else {
                continue;
            }
            if (hi - lo) * len > EPS {
                intervals.push((lo, hi));
                any = true
            }
        }
        intervals.sort_by(|l, r| l.0.total_cmp(&r.0));
        let mut end = 0f64;
        for &(l, h) in &intervals {
            if (l - end) * len > EPS {
                break;
            }
            end = end.max(h)
        }
        all &= (1. - end) * len <= EPS;
    }
    (all, any)
}
fn range(s: &Shape, base: Plane) -> [f64; 2] {
    s.vertices()
        .iter()
        .map(|&q| base.signed(q))
        .fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], t| {
            [a.min(t), b.max(t)]
        })
}
fn extents([lo, hi]: [f64; 2]) -> bool {
    lo < -EPS && hi > EPS
}
fn endpoint(s: &Shape, p: P) -> Option<P> {
    let Shape::Line(v, [a, b]) = s else {
        return None;
    };
    if (v[0] - p).norm() <= EPS {
        Some(*a)
    } else if (*v.last()? - p).norm() <= EPS {
        Some(*b)
    } else {
        None
    }
}

// 两个平面各自跨过对方的无限延伸面，不代表有限面穿交。
// 沿交线扫描三角片的截段。两张面在同一段的两侧都必须有覆盖，
// 所以三角剖分内缝不会误算成外边界，空洞、共边和单点接触也不会产生穿交。
fn crossed_faces(a: &Shape, b: &Shape, pa: Plane, pb: Plane, origin: P) -> bool {
    let axis = pa.normal.cross(pb.normal);
    let length = axis.norm();
    if length <= f64::EPSILON {
        return false;
    }
    let axis = axis / length;
    let mut events = Vec::new();
    for (shape, plane, base) in [(a, pb, 0), (b, pa, 2)] {
        for tri in pieces(shape) {
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            let (mut pos, mut neg) = (false, false);
            for (p, q) in edges(tri) {
                let (u, v) = (plane.signed(p), plane.signed(q));
                pos |= u > EPS;
                neg |= u < -EPS;
                let hit = if u.abs() <= EPS {
                    p
                } else if v.abs() > EPS && u.signum() != v.signum() {
                    p + (q - p) * (u / (u - v))
                } else {
                    continue;
                };
                let t = (hit - origin).dot(axis);
                lo = lo.min(t);
                hi = hi.max(t);
            }
            if hi - lo <= EPS {
                continue;
            }
            for (i, present) in [(base, pos), (base + 1, neg)] {
                if present {
                    events.push((lo, i, 1));
                    events.push((hi, i, -1));
                }
            }
        }
    }
    events.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| b.2.cmp(&a.2)));
    let mut active = [0i32; 4];
    let mut start = None;
    for (t, i, delta) in events {
        if start.is_some_and(|x| t - x > EPS) {
            return true;
        }
        active[i] += delta;
        if active.iter().all(|&x| x > 0) {
            start.get_or_insert(t);
        } else {
            start = None;
        }
    }
    false
}

fn topology(
    a: &Shape,
    b: &Shape,
    pa: Option<Plane>,
    pb: Option<Plane>,
    d: &Pair,
) -> Result<&'static str> {
    if d.min > EPS * EPS {
        return Ok("disjoint");
    }
    let (mut sub_a, mut sub_b) = (matches!(a, Shape::Point(_)), matches!(b, Shape::Point(_)));
    let (mut overlap, mut coplanar) = (false, false);
    if let Shape::Line(pts, _) = a {
        let (full, part) = line_support(pts, b);
        sub_a = full;
        overlap |= part;
    }
    if let Shape::Line(pts, _) = b {
        let (full, part) = line_support(pts, a);
        sub_b = full;
        overlap |= part;
    }
    if let (Some(u), Some(v)) = (pa, pb) {
        if u.normal.cross(v.normal).norm() < EPS && range(b, u).iter().all(|x| x.abs() <= EPS) {
            coplanar = true;
            let n = u.normal.coords();
            let i = (0..3)
                .max_by(|&p, &q| n[p].abs().total_cmp(&n[q].abs()))
                .unwrap();
            let [x, y, z] = projection::sweep(a, b, [(i + 1) % 3, (i + 2) % 3], false)?.area;
            sub_a = x > 0. && (z - x).abs() <= x * 1e-9;
            sub_b = y > 0. && (z - y).abs() <= y * 1e-9;
            overlap = z > 0.;
        }
    } else if let (Shape::Surface(x), Shape::Surface(y)) = (a, b) {
        if x == y {
            return Ok("coincident");
        }
    }
    if sub_a && sub_b {
        return Ok("coincident");
    }
    if sub_a {
        return Ok("within");
    }
    if sub_b {
        return Ok("contains");
    }
    if overlap {
        return Ok("overlap");
    }
    let ta = endpoint(a, d.near[0]).or_else(|| a.straight());
    let tb = endpoint(b, d.near[1]).or_else(|| b.straight());
    if ta.zip(tb).is_some_and(|(x, y)| x.cross(y).norm() < EPS)
        || ta.zip(pb).is_some_and(|(x, y)| x.dot(y.normal).abs() < EPS)
        || tb.zip(pa).is_some_and(|(x, y)| x.dot(y.normal).abs() < EPS)
    {
        return Ok("tangent");
    }
    if coplanar
        || pa.is_some_and(|p| !extents(range(b, p)))
        || pb.is_some_and(|p| !extents(range(a, p)))
    {
        return Ok("touching");
    }
    if let (Some(u), Some(v)) = (pa, pb) {
        return Ok(if crossed_faces(a, b, u, v, d.near[0]) {
            "intersecting"
        } else {
            "touching"
        });
    }
    if d.cross {
        return Ok("intersecting");
    }
    // 无法从折线唯一恢复解析切点。内部接触不擅自解释成相切或穿越。
    if !d.parallel_contact && ta.is_none() && tb.is_none() {
        return Ok("contact");
    }
    Ok("touching")
}
fn angle(
    a: &Shape,
    b: &Shape,
    pa: Option<Plane>,
    pb: Option<Plane>,
) -> Option<(&'static str, f64)> {
    let (u, v) = (a.straight(), b.straight());
    let dot = |a: P, b: P| a.dot(b).abs().min(1.);
    if let (Some(x), Some(y)) = (pa, pb) {
        Some(("plane_plane", dot(x.normal, y.normal).acos().to_degrees()))
    } else if let Some((x, y)) = u.zip(pb).or(v.zip(pa)) {
        Some(("line_plane", dot(x, y.normal).asin().to_degrees()))
    } else if let (Some(x), Some(y)) = (u, v) {
        Some(("line_line", dot(x, y).acos().to_degrees()))
    } else {
        None
    }
}
pub(super) fn relate(a: &Shape, b: &Shape, toward: Option<P>, axis: Option<&str>) -> Result<Value> {
    let d = between(a, b)?;
    let (pa, pb) = (a.plane(toward)?, b.plane(None)?);
    if toward.is_some() && pa.is_none() {
        return Err("toward 需要 a 为平面".into());
    }
    let (al, ah) = a.bounds();
    let (bl, bh) = b.bounds();
    let shift = b.size_center().1 - a.size_center().1;
    let dir = shift.coords().map(|v| {
        if v.abs() <= EPS {
            0
        } else if v > 0. {
            1
        } else {
            -1
        }
    });
    let mut o = json!({
        "topology":topology(a,b,pa,pb,&d)?,
        "centroid_delta":shift,"direction_sign":dir,"vertical_gap":(al[1]-bh[1]).max(bl[1]-ah[1]).max(0.),
        "min_distance":d.min.sqrt(),"nearest":d.near,"max_distance":d.max.sqrt(),"farthest":d.far
    });
    if let Some((kind, deg)) = angle(a, b, pa, pb) {
        o["angle_kind"] = json!(kind);
        o["angle_deg"] = json!(deg);
    }
    if let Some(p) = pa {
        let [lo, hi] = range(b, p);
        o["plane_a"] = json!({"normal":p.normal,"d":p.origin.dot(p.normal),"orientation":if toward.is_some(){"toward"}else{"canonical"}});
        o["signed_offsets_b"] = json!([lo, hi]);
        o["perpendicular_gap"] = json!(lo.max(-hi).max(0.));
    }
    if let Some(name) = axis {
        o["span_projection"] = projection::axis(a, b, name)?
    }
    Ok(o)
}
