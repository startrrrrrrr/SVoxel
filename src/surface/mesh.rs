//! 只用曲线采样的浮点位置构面，原始逐格轨迹单独作为不可删除的边界。
use super::{charge, refine::refine, seams::Seams, Budget, Mesh, Rail, Shape};
use crate::{voxel, Edge, Kind, PathSpec, Point3D as P, Result, Spec};
use std::collections::BTreeMap;

pub(super) struct Paths<'a> {
    spec: &'a Spec,
    edges: BTreeMap<&'a str, (&'a Edge, &'a crate::spec::Curve)>,
    paths: BTreeMap<&'a str, Option<&'a PathSpec>>,
}

struct Line {
    ids: [String; 2],
    poly: crate::curves::Polyline,
}
impl std::ops::Deref for Line {
    type Target = crate::curves::Polyline;
    fn deref(&self) -> &Self::Target {
        &self.poly
    }
}
fn mix(a: P, b: P, t: f64) -> P {
    if t <= 0. {
        a
    } else if t >= 1. {
        b
    } else {
        a + (b - a) * t
    }
}
impl Line {
    fn new(ids: [String; 2], points: Vec<P>) -> Result<Self> {
        let poly = crate::curves::Polyline::new(points);
        if poly.len() < 1e-9 {
            return Err("路径长度为零".into());
        }
        Ok(Self { ids, poly })
    }
    fn reverse(&mut self) {
        self.ids.swap(0, 1);
        let mut points = std::mem::take(&mut self.poly.points);
        points.reverse();
        self.poly = crate::curves::Polyline::new(points);
    }
    fn register(&self, ts: &[f64], seams: &mut Seams, budget: &mut Budget) -> Result<()> {
        if self.len() == 0. {
            return Ok(());
        }
        for w in ts.windows(2) {
            let mid = (w[0] + w[1]) * 0.5 * self.len();
            let i = self
                .distances
                .partition_point(|&d| d <= mid)
                .clamp(1, self.points.len() - 1);
            seams.add(
                self.points[i - 1],
                self.points[i],
                self.at(w[0]),
                self.at(w[1]),
                budget,
            )?;
        }
        Ok(())
    }
}

// 相对边共享弧长参数，保留两边全部折点。增加的切点始终位于原始线段上。
fn cuts(a: &Line, b: Option<&Line>, budget: &mut Budget) -> Result<Vec<f64>> {
    let n = (a.len().max(b.map_or(0., |l| l.len())) / 3.).ceil().max(1.) as usize;
    charge(&mut budget.samples, n + 1)?;
    let mut ts: Vec<_> = (0..=n).map(|i| i as f64 / n as f64).collect();
    for r in std::iter::once(a).chain(b) {
        if r.len() > 0. {
            ts.extend(r.distances.iter().map(|x| x / r.len()));
        }
    }
    ts.sort_by(f64::total_cmp);
    ts.dedup();
    Ok(ts)
}

impl<'a> Paths<'a> {
    pub(super) fn new(spec: &'a Spec, edges: &'a [Edge]) -> Self {
        let mut paths: BTreeMap<&str, Option<&PathSpec>> = BTreeMap::new();
        for path in &spec.paths {
            paths
                .entry(&path.id)
                .and_modify(|old| *old = None)
                .or_insert(Some(path));
        }
        Self {
            spec,
            edges: edges
                .iter()
                .zip(spec.curves.iter().filter(|c| !c.plan_only))
                .map(|(e, c)| (e.id.as_str(), (e, c)))
                .collect(),
            paths,
        }
    }
    fn point(&self, name: &str) -> Result<P> {
        self.spec
            .points
            .get(name)
            .copied()
            .ok_or_else(|| format!("找不到点 {name}"))
    }
    fn line(&self, rail: &Rail, mesh: &mut Mesh, budget: &mut Budget) -> Result<Line> {
        let (id, range) = match rail {
            Rail::Whole(id) => (id, None),
            Rail::Section { path, from, to } => (path, Some([from, to])),
        };
        let name = id.strip_prefix('-').unwrap_or(id);
        let path = self
            .paths
            .get(name)
            .copied()
            .flatten()
            .ok_or_else(|| format!("路径 {id} 不存在或重名"))?;
        if name.is_empty() || path.edges.is_empty() {
            return Err(format!("路径 {id} 没有可引用的边"));
        }
        let mut points = vec![];
        let mut cells = vec![];
        let mut first = None;
        let mut last = None;
        let mut limits = [None, None];
        for k in 0..path.edges.len() {
            let reverse = id.starts_with('-');
            let key = &path.edges[if reverse { path.edges.len() - 1 - k } else { k }];
            let edge_name = key.strip_prefix('-').unwrap_or(key);
            let (edge, curve) = *self
                .edges
                .get(edge_name)
                .ok_or_else(|| format!("路径 {id} 需要已绘制的主体边 {key}"))?;
            let rev = reverse ^ key.starts_with('-');
            let (start, end) = if rev {
                (&edge.end, &edge.start)
            } else {
                (&edge.start, &edge.end)
            };
            if let Some(prev) = last {
                if prev != start {
                    return Err(format!("路径 {id} 在 {key} 处不连，{prev} 与 {start} 不同"));
                }
            }
            first.get_or_insert(start);
            last = Some(end);
            charge(&mut budget.samples, edge.samples.len() + edge.cells.len())?;
            let base = points.len().saturating_sub(1);
            let skip = usize::from(k != 0);
            if rev {
                points.extend(edge.samples.iter().rev().skip(skip).copied());
                cells.extend(edge.cells.iter().rev().skip(skip).copied());
            } else {
                points.extend_from_slice(&edge.samples[skip..]);
                cells.extend_from_slice(&edge.cells[skip..]);
            }
            if let Some(ends) = range {
                for (i, key) in ends.iter().enumerate() {
                    let pos = if *key == start {
                        Some(base)
                    } else if *key == end {
                        Some(points.len() - 1)
                    } else if matches!(edge.kind, Kind::CatmullRom | Kind::Arc3)
                        && curve.points.contains(key)
                    {
                        let p = self.point(key)?;
                        points[base..]
                            .iter()
                            .position(|&v| v == p)
                            .map(|n| n + base)
                    } else {
                        None
                    };
                    if let Some(n) = pos {
                        if limits[i].is_some_and(|prev| prev != n) {
                            return Err(format!("路径 {id} 的点 {key} 有多处，请改用独立分段"));
                        }
                        limits[i] = Some(n);
                    }
                }
            }
        }
        let ends = if let Some([from, to]) = range {
            let [Some(i), Some(j)] = limits else {
                return Err(format!("路径 {id} 上找不到区间 {from} 至 {to} 的过点"));
            };
            if i >= j {
                return Err(format!("路径 {id} 的区间方向错误，检查 {from} 至 {to}"));
            }
            // 每段 DDA 的步数恰为端点格的曼哈顿距离，截取时不重新走格。
            let offset = |n: usize| {
                points[..=n]
                    .windows(2)
                    .map(|p| voxel::distance(p[0].cell(), p[1].cell()))
                    .sum::<usize>()
            };
            mesh.locked.extend(&cells[offset(i)..=offset(j)]);
            points = points[i..=j].to_vec();
            [from.clone(), to.clone()]
        } else {
            mesh.locked.extend(cells);
            [first.unwrap().clone(), last.unwrap().clone()]
        };
        Line::new(ends, points)
    }
    pub(super) fn build(
        &self,
        shape: &Shape,
        seams: &mut Seams,
        budget: &mut Budget,
    ) -> Result<(&'static str, Mesh)> {
        let mut mesh = Mesh::default();
        let kind = match shape {
            Shape::Ruled { v0, v1 } | Shape::Coons { v0, v1, .. } => {
                let mut a = self.line(v0, &mut mesh, budget)?;
                let mut b = self.line(v1, &mut mesh, budget)?;
                let mut sides = if let Shape::Coons { u0, u1, .. } = shape {
                    let l = self.line(u0, &mut mesh, budget)?;
                    let r = self.line(u1, &mut mesh, budget)?;
                    for (k, side) in [&l, &r].iter().enumerate() {
                        if a.ids[k] != side.ids[0] || b.ids[k] != side.ids[1] {
                            return Err(format!(
                                "u{k} 角点不匹配，期望 {} 至 {}，实际 {} 至 {}",
                                a.ids[k], b.ids[k], side.ids[0], side.ids[1]
                            ));
                        }
                    }
                    [l, r]
                } else {
                    let side = |i: usize| -> Result<Line> {
                        let ids = [a.ids[i].clone(), b.ids[i].clone()];
                        let pts = vec![self.point(&ids[0])?, self.point(&ids[1])?];
                        Ok(Line {
                            ids,
                            poly: crate::curves::Polyline::new(pts),
                        })
                    };
                    [side(0)?, side(1)?]
                };
                // 校验配对后才统一网格起角。反向引用同一面不得改变三角形对角线。
                // 只同时翻转一对边，不更改设计者指定的对应关系或扭转。
                let corners = [a.at(0.), a.at(1.), b.at(0.), b.at(1.)];
                let first = (0..4)
                    .min_by(|&i, &j| {
                        corners[i]
                            .coords()
                            .partial_cmp(&corners[j].coords())
                            .unwrap()
                    })
                    .unwrap();
                if first % 2 == 1 {
                    a.reverse();
                    b.reverse();
                    sides.swap(0, 1);
                }
                if first >= 2 {
                    std::mem::swap(&mut a, &mut b);
                    for side in &mut sides {
                        side.reverse();
                    }
                }
                let [l, r] = sides;
                let mut us = cuts(&a, Some(&b), budget)?;
                let mut vs = cuts(&l, Some(&r), budget)?;
                let ruled = matches!(shape, Shape::Ruled { .. });
                let (p00, p10, p01, p11) = (a.at(0.), a.at(1.), b.at(0.), b.at(1.));
                let at = |u: f64, v: f64| {
                    if v == 0. {
                        return a.at(u);
                    }
                    if v == 1. {
                        return b.at(u);
                    }
                    if u == 0. {
                        return l.at(v);
                    }
                    if u == 1. {
                        return r.at(v);
                    }
                    let base = mix(a.at(u), b.at(u), v);
                    if ruled {
                        base
                    } else {
                        base + mix(l.at(v) - mix(p00, p01, v), r.at(v) - mix(p10, p11, v), u)
                    }
                };
                mesh.error_bound = refine(&mut us, &mut vs, self.spec.tolerance, 0., &at, budget)?;
                for rail in [&a, &b] {
                    rail.register(&us, seams, budget)?;
                }
                for rail in [&l, &r] {
                    rail.register(&vs, seams, budget)?;
                }
                mesh.grid(us.len(), vs.len(), budget, |i, j| at(us[i], vs[j]))?;
                if ruled {
                    "ruled"
                } else {
                    "coons"
                }
            }
            Shape::Revolve {
                profile,
                axis,
                sweep_deg,
            } => {
                let line = self.line(profile, &mut mesh, budget)?;
                let o = self.point(&axis[0])?;
                let normal = (self.point(&axis[1])? - o)
                    .unit()
                    .map_err(|_| "旋转轴长度为零")?;
                if !sweep_deg.is_finite() || sweep_deg.abs() > 360. || *sweep_deg == 0. {
                    return Err("旋转角度绝对值应大于 0 且不超过 360 度".into());
                }
                let sweep = sweep_deg.to_radians();
                let full = sweep_deg.abs() == 360.;
                let radius = line
                    .points
                    .iter()
                    .map(|&p| normal.cross(p - o).norm())
                    .fold(0., f64::max);
                if radius < 1e-9 {
                    return Err("旋转母线全部落在轴上".into());
                }
                let step = (3. / radius).min(std::f64::consts::FRAC_PI_2);
                let mut count = (sweep.abs() / step).ceil().max(1.) as usize;
                if full {
                    count = count.next_multiple_of(4)
                }
                charge(&mut budget.samples, count + 1)?;
                let mut us = cuts(&line, None, budget)?;
                // 母线的线段也可能在两过点之间穿过轴。极点单独成行，不能跨过极点连面。
                for (i, pair) in line.points.windows(2).enumerate() {
                    let a = normal.cross(pair[0] - o);
                    let d = normal.cross(pair[1] - pair[0]);
                    if d.dot(d) < 1e-24 {
                        continue;
                    }
                    let t = -a.dot(d) / d.dot(d);
                    if t > 0. && t < 1. && (a + d * t).norm() < 1e-9 {
                        charge(&mut budget.samples, 1)?;
                        us.push(
                            (line.distances[i] + (line.distances[i + 1] - line.distances[i]) * t)
                                / line.len(),
                        );
                    }
                }
                us.sort_by(f64::total_cmp);
                us.dedup();
                let mut vs: Vec<_> = (0..=count).map(|i| i as f64 / count as f64).collect();
                let at = |u: f64, v: f64| {
                    let p = line.at(u);
                    if v == 0. || (v == 1. && full) || normal.cross(p - o).norm() < 1e-9 {
                        return p;
                    }
                    p.rotate_deg(o, normal, *sweep_deg * v)
                };
                mesh.error_bound = refine(
                    &mut us,
                    &mut vs,
                    self.spec.tolerance,
                    radius * sweep * sweep,
                    &at,
                    budget,
                )?;
                line.register(&us, seams, budget)?;
                mesh.grid(us.len(), vs.len(), budget, |i, j| at(us[i], vs[j]))?;
                "revolve"
            }
            Shape::Planar { outer, holes } => {
                let rings = std::iter::once(outer)
                    .chain(holes)
                    .map(|rail| self.line(rail, &mut mesh, budget))
                    .collect::<Result<Vec<_>>>()?;
                mesh.planar(&rings, seams, budget)?;
                "planar"
            }
        };
        if mesh.tris.is_empty() {
            return Err("边界没有形成有效面积".into());
        }
        Ok((kind, mesh))
    }
}

impl Mesh {
    pub(super) fn triangle(&mut self, p: P, q: P, r: P) {
        let n = (q - p).cross(r - p);
        if n.dot(n) >= 1e-22 {
            self.tris.push([p, q, r]);
        }
    }
    // 固定对角线。极点处每个四边形恰有一个有效三角形。
    pub(super) fn grid(
        &mut self,
        nu: usize,
        nv: usize,
        budget: &mut Budget,
        at: impl Fn(usize, usize) -> P,
    ) -> Result<()> {
        charge(
            &mut budget.triangles,
            (nu - 1).saturating_mul(nv - 1).saturating_mul(2),
        )?;
        let mut prev = Vec::new();
        for i in 0..nu {
            let row: Vec<_> = (0..nv).map(|j| at(i, j)).collect();
            if !row.iter().all(|v| v.valid()) {
                return Err("曲面越出坐标范围".into());
            }
            if i > 0 {
                for j in 1..nv {
                    self.triangle(prev[j - 1], row[j - 1], row[j]);
                    self.triangle(prev[j - 1], row[j], prev[j]);
                }
            }
            prev = row;
        }
        Ok(())
    }

    // 沿主投影中的一轴切带。每带内把交点按奇偶配对，得到不跨越洞口的梯形。
    fn planar(&mut self, rings: &[Line], seams: &mut Seams, budget: &mut Budget) -> Result<()> {
        let pts = &rings[0].points;
        let p = pts[0];
        let longest = pts
            .iter()
            .map(|&q| q - p)
            .max_by(|x, y| x.norm().total_cmp(&y.norm()))
            .unwrap();
        let n = pts
            .iter()
            .map(|&q| longest.cross(q - p))
            .max_by(|x, y| x.norm().total_cmp(&y.norm()))
            .unwrap()
            .unit()
            .map_err(|_| "平面外环共线")?;
        let k = (1..3).fold(0, |m, k| {
            if n.coords()[k].abs() > n.coords()[m].abs() {
                k
            } else {
                m
            }
        });
        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
        let mut edges = Vec::new();
        let mut cuts = Vec::new();
        for (index, ring) in rings.iter().enumerate() {
            if ring.ids[0] != ring.ids[1] || ring.points.len() < 4 {
                return Err(format!(
                    "平面环未闭合或无面积，{} 至 {}",
                    ring.ids[0], ring.ids[1]
                ));
            }
            for &q in &ring.points {
                if (q - p).dot(n).abs() > 1e-6 {
                    return Err("平面轮廓不共面".into());
                }
                cuts.push(q.coords()[j]);
            }
            for pair in ring.points.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                if a.coords()[j] != b.coords()[j] {
                    edges.push((a, b, index == 0))
                } else {
                    seams.add(a, b, a, b, budget)?;
                }
            }
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup();
        charge(&mut budget.tests, cuts.len().saturating_mul(edges.len()))?;
        for w in cuts.windows(2) {
            let mid = (w[0] + w[1]) / 2.;
            let mut spans = Vec::new();
            for &(a, b, outer) in &edges {
                let (y, z) = (a.coords()[j], b.coords()[j]);
                if (y > mid) == (z > mid) {
                    continue;
                }
                let at = |t: f64| mix(a, b, ((t - y) / (z - y)).clamp(0., 1.));
                seams.add(a, b, at(w[0]), at(w[1]), budget)?;
                spans.push((at(mid).coords()[i], at(w[0]), at(w[1]), outer));
            }
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            if spans.len() % 2 != 0 {
                return Err("平面环交点未配对".into());
            }
            // 先核对外环，再对全部边做奇偶填充，避免外置内环生成孤立墙片。
            let mut inside = false;
            let mut prev = [f64::NEG_INFINITY; 2];
            for &(_, u, v, outer) in &spans {
                let curr = [u.coords()[i], v.coords()[i]];
                if curr[0] + 1e-8 < prev[0] || curr[1] + 1e-8 < prev[1] {
                    return Err("平面环相交，请在交点分段或修改洞口轮廓".into());
                }
                if outer {
                    inside = !inside;
                } else if !inside {
                    return Err("平面洞口超出外环".into());
                }
                prev = curr;
            }
            charge(&mut budget.triangles, spans.len())?;
            for pair in spans.as_chunks::<2>().0 {
                let (_, a, d, _) = pair[0];
                let (_, b, c, _) = pair[1];
                self.triangle(a, b, c);
                self.triangle(a, c, d);
            }
        }
        Ok(())
    }
}
