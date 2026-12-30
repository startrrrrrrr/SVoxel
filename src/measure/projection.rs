//! 将三角片正投影后做平面扫描。先分别求并集，再求交集，
//! 同一曲面折回去的重叠部分只算一次，保留原网格中的空洞。
use super::{objects::Shape, EPS};
use crate::Result;
use serde_json::{json, Value};

#[derive(Clone, Copy)]
struct Side {
    a: [f64; 2],
    b: [f64; 2],
    group: usize,
    delta: i32,
}
impl Side {
    fn y(self, x: f64) -> f64 {
        self.a[1] + (self.b[1] - self.a[1]) * ((x - self.a[0]) / (self.b[0] - self.a[0]))
    }
}

#[derive(Default)]
pub(super) struct Areas {
    pub area: [f64; 3],
    pieces: Vec<[[f64; 2]; 4]>,
    count: usize,
}

pub(super) fn sweep(a: &Shape, b: &Shape, [u, v]: [usize; 2], regions: bool) -> Result<Areas> {
    let mut sides = Vec::new();
    let mut cuts = Vec::new();
    for (group, s) in [a, b].iter().enumerate() {
        if let Shape::Surface(tris) = s {
            for tri in tris {
                let q = tri.map(|p| [p.coords()[u], p.coords()[v]]);
                let det = (q[1][0] - q[0][0]) * (q[2][1] - q[0][1])
                    - (q[2][0] - q[0][0]) * (q[1][1] - q[0][1]);
                if det.abs() < 1e-14 {
                    continue;
                }
                for i in 0..3 {
                    let (mut a, mut b) = (q[i], q[(i + 1) % 3]);
                    cuts.push(a[0]);
                    if a[0] == b[0] {
                        continue;
                    }
                    let mut delta = if det > 0. { 1 } else { -1 };
                    if a[0] > b[0] {
                        std::mem::swap(&mut a, &mut b);
                        delta = -delta
                    }
                    sides.push(Side { a, b, delta, group });
                }
            }
        }
    }
    sides.sort_by(|a, b| a.a[0].total_cmp(&b.a[0]));
    // 除顶点外，边交叉处也是排序事件。事件之间上下边均为一次函数。
    let mut budget = 15_000_000usize;
    let mut charge = |k| -> Result<()> {
        budget = budget.checked_sub(k).ok_or("投影交点过多，请分片查询")?;
        Ok(())
    };
    for (i, &l) in sides.iter().enumerate() {
        for &r in &sides[i + 1..] {
            if r.a[0] >= l.b[0] {
                break;
            }
            charge(1)?;
            let (x, y) = (r.a[0], r.b[0].min(l.b[0]));
            let (d, e) = (l.y(x) - r.y(x), l.y(y) - r.y(y));
            if d * e < 0. {
                cuts.push(x + (y - x) * d / (d - e));
                if cuts.len() > 2_000_000 {
                    return Err("投影交点过多".into());
                }
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-10);
    let mut res = Areas::default();
    let mut active: Vec<Side> = vec![];
    let mut pos = 0;
    let mut events = vec![];
    for strip in cuts.windows(2) {
        let (x, y) = (strip[0], strip[1]);
        let mid = (x + y) * 0.5;
        active.retain(|s| s.b[0] > mid);
        while pos < sides.len() && sides[pos].a[0] <= mid {
            if sides[pos].b[0] > mid {
                active.push(sides[pos])
            }
            pos += 1;
        }
        charge(active.len())?;
        events.clear();
        events.extend(active.iter().map(|&s| (s.y(mid), s)));
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut depth = [0; 2];
        let mut start: Option<Side> = None;
        let mut last = 0.;
        let mut k = 0;
        while k < events.len() {
            let (h, edge) = events[k];
            let both = depth[0] > 0 && depth[1] > 0;
            for (i, inside) in [depth[0] > 0, depth[1] > 0, both].into_iter().enumerate() {
                if inside {
                    res.area[i] += (y - x) * (h - last)
                }
            }
            last = h;
            // 共边处的退出与进入同时发生，不能凭三角剖分多切出一条缝。
            while k < events.len() && (events[k].0 - h).abs() < 1e-10 {
                let side = events[k].1;
                depth[side.group] += side.delta;
                k += 1;
            }
            if regions {
                let now = depth[0] > 0 && depth[1] > 0;
                if !both && now {
                    start = Some(edge)
                }
                if both && !now {
                    let lo = start.take().ok_or("投影带未配对")?;
                    res.count += 1;
                    if res.pieces.len() < 64 {
                        res.pieces.push([
                            [x, lo.y(x)],
                            [y, lo.y(y)],
                            [y, edge.y(y)],
                            [x, edge.y(x)],
                        ]);
                    }
                }
            }
        }
        if depth != [0, 0] {
            return Err("投影轮廓未配对".into());
        }
    }
    Ok(res)
}
pub(super) fn fraction(n: f64, d: f64) -> Option<f64> {
    (d > 1e-12).then(|| (n / d).clamp(0., 1.))
}
pub(super) fn project(a: &Shape, b: &Shape, plane: &str, regions: bool) -> Result<Value> {
    let ij = match plane {
        "xz" => [0, 2],
        "xy" => [0, 1],
        "yz" => [1, 2],
        _ => return Err("plane 应为 xz、xy 或 yz".into()),
    };
    let bounds = |s: &Shape| {
        let (l, h) = s.bounds();
        [ij.map(|k| l[k]), ij.map(|k| h[k])]
    };
    let r = sweep(a, b, ij, regions)?;
    let [x, y, z] = r.area;
    let mut out = json!({"plane":plane,"bounds_a":bounds(a),"bounds_b":bounds(b),
        "area_a":x,"area_b":y,"overlap_area":z,"fraction_a":fraction(z,x),"fraction_b":fraction(z,y)});
    if regions {
        out["overlap_strips"] = json!(r.pieces);
        out["strip_count"] = json!(r.count);
        out["truncated"] = json!(r.count > r.pieces.len())
    }
    Ok(out)
}
pub(super) fn axis(a: &Shape, b: &Shape, name: &str) -> Result<Value> {
    let i = match name {
        "x" => 0,
        "y" => 1,
        "z" => 2,
        _ => return Err("axis 应为 x、y 或 z".into()),
    };
    let (l, h) = a.bounds();
    let (p, q) = b.bounds();
    let lo = l[i].max(p[i]);
    let hi = h[i].min(q[i]);
    let overlap = (hi - lo).max(0.);
    Ok(
        json!({"axis":name,"range_a":[l[i],h[i]],"range_b":[p[i],q[i]],"overlap":(hi+EPS>=lo).then_some([lo,hi.max(lo)]),
    "overlap_length":overlap,"fraction_a":fraction(overlap,h[i]-l[i]),"fraction_b":fraction(overlap,q[i]-p[i])}),
    )
}
