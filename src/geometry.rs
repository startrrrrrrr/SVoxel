//! 在曲线采样前展开实例、求值依赖。无联立求解，也不推测未声明的几何约束。
use crate::{curves, spec::Curve, Kind, PathSpec, Point3D as P, Result, Spec};
use serde::{
    de::{self, MapAccess, Visitor},
    Deserialize, Deserializer,
};
use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

mod instances;
use instances::Instance;

// 普通 Map 反序列化会悄悄用最后一个值覆盖同名控制点。
fn unique<'de, D: Deserializer<'de>, V: Deserialize<'de>>(
    d: D,
) -> std::result::Result<BTreeMap<String, V>, D::Error> {
    struct Names<V>(PhantomData<V>);
    impl<'de, V: Deserialize<'de>> Visitor<'de> for Names<V> {
        type Value = BTreeMap<String, V>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("唯一名字对应的定义")
        }
        fn visit_map<M: MapAccess<'de>>(
            self,
            mut m: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut out = BTreeMap::new();
            while let Some(id) = m.next_key::<String>()? {
                if id.is_empty() || out.contains_key(&id) {
                    return Err(de::Error::custom(format!("重复或空定义 {id}")));
                }
                let value = m
                    .next_value()
                    .map_err(|e| de::Error::custom(format!("{id} 定义无效或冲突，{e}")))?;
                out.insert(id, value);
            }
            Ok(out)
        }
    }
    d.deserialize_map(Names(PhantomData))
}

#[derive(Deserialize)]
pub(crate) struct Geometry {
    schema: Option<String>,
    tolerance: Option<f64>,
    #[serde(default, deserialize_with = "unique")]
    parameters: BTreeMap<String, f64>,
    #[serde(default, deserialize_with = "unique")]
    frames: BTreeMap<String, Frame>,
    #[serde(deserialize_with = "unique")]
    points: BTreeMap<String, Point>,
    curves: Vec<Curve>,
    #[serde(default)]
    paths: Vec<PathSpec>,
    #[serde(default)]
    instances: Vec<Instance>,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Number {
    Literal(f64),
    Parameter(String),
}
type Vector = [Number; 3];
type Pair = [String; 2];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    origin: String,
    x: Vector,
    y: Vector,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Transform {
    Translate(Vector),
    Center(String),
    Mirror { origin: String, normal: Vector },
    Rotate { axis: Pair, angle_deg: Number },
}
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Point {
    Fixed(Vector),
    Relative {
        from: String,
        offset: Vector,
    },
    Local {
        frame: String,
        local: Vector,
    },
    Along {
        from: String,
        direction: Vector,
        distance: Number,
    },
    Lateral {
        from: String,
        parallel: Pair,
        normal: Vector,
        distance: Number,
    },
    Ratio {
        curve: String,
        t: Number,
    },
    Distance {
        curve: String,
        distance: Number,
    },
    Tangent {
        tangent: Pair,
        ratio: Number,
    },
    Transformed {
        source: String,
        transform: Transform,
        #[serde(skip)]
        step: usize,
    },
}

struct Resolver<'a> {
    raw: &'a BTreeMap<String, Point>,
    params: &'a BTreeMap<String, f64>,
    frames: &'a BTreeMap<String, Frame>,
    drawing: Spec,
    ids: BTreeMap<String, usize>,
    samples: BTreeMap<usize, curves::Polyline>,
    visiting: BTreeSet<String>,
    budget: usize,
}
fn scalar(params: &BTreeMap<String, f64>, value: &Number) -> Result<f64> {
    match value {
        Number::Literal(v) => Ok(*v),
        Number::Parameter(s) => s
            .strip_prefix('$')
            .and_then(|k| params.get(k))
            .copied()
            .ok_or_else(|| format!("找不到参数 {s}，请使用 $参数名")),
    }
}
pub(crate) fn inputs(c: &Curve) -> impl Iterator<Item = &String> {
    c.points
        .iter()
        .chain(c.axes.iter().flatten())
        .chain(c.axis.iter().flatten())
}

impl Resolver<'_> {
    fn num(&self, n: &Number) -> Result<f64> {
        scalar(self.params, n)
    }
    fn vec(&self, v: &Vector) -> Result<P> {
        Ok(P(self.num(&v[0])?, self.num(&v[1])?, self.num(&v[2])?))
    }
    fn point(&mut self, id: &str) -> Result<P> {
        if let Some(&p) = self.drawing.points.get(id) {
            return Ok(p);
        }
        if self.visiting.len() >= 96 || !self.visiting.insert(id.to_owned()) {
            return Err(format!("点 {id} 循环依赖或引用过深"));
        }
        let def = self.raw.get(id).ok_or_else(|| format!("找不到点 {id}"))?;
        let p = self.eval(def).map_err(|e| format!("点 {id}，{e}"))?;
        if !p.valid() {
            return Err(format!("点 {id} 超出计算范围"));
        }
        self.visiting.remove(id);
        self.drawing.points.insert(id.to_owned(), p);
        Ok(p)
    }
    fn eval(&mut self, def: &Point) -> Result<P> {
        use Point::*;
        Ok(match def {
            Fixed(v) => self.vec(v)?,
            Relative { from, offset } => self.point(from)? + self.vec(offset)?,
            Along {
                from,
                direction,
                distance,
            } => self.point(from)? + self.vec(direction)?.unit()? * self.num(distance)?,
            Lateral {
                from,
                parallel: [a, b],
                normal,
                distance,
            } => {
                let d = (self.point(b)? - self.point(a)?).unit()?;
                let n = self.vec(normal)?.unit()?;
                if n.dot(d).abs() > 1e-8 {
                    return Err(format!("偏移方向 {a} 至 {b} 不在指定平面内"));
                }
                self.point(from)? + n.cross(d).unit()? * self.num(distance)?
            }
            Local { frame, local } => {
                let basis = self
                    .frames
                    .get(frame)
                    .ok_or_else(|| format!("找不到坐标系 {frame}"))?;
                let x = self
                    .vec(&basis.x)?
                    .unit()
                    .map_err(|e| format!("坐标系 {frame} 的 X 轴，{e}"))?;
                let y = self
                    .vec(&basis.y)?
                    .unit()
                    .map_err(|e| format!("坐标系 {frame} 的 Y 轴，{e}"))?;
                if x.dot(y).abs() > 1e-8 {
                    return Err(format!("坐标系 {frame} 的 X、Y 必须正交"));
                }
                let P(u, v, w) = self.vec(local)?;
                self.point(&basis.origin)? + x * u + y * v + x.cross(y) * w
            }
            Ratio { curve, t } => self.on_curve(curve, self.num(t)?, true)?,
            Distance { curve, distance } => self.on_curve(curve, self.num(distance)?, false)?,
            Tangent {
                tangent: [joint, handle],
                ratio,
            } => {
                let j = self.point(joint)?;
                let d = j - self.point(handle)?;
                let k = self.num(ratio)?;
                if k <= 0. || d.norm() < 1e-9 {
                    return Err(format!(
                        "相切要求正比例，且接点 {joint} 不得与控制柄 {handle} 重合"
                    ));
                }
                j + d * k
            }
            Transformed {
                source,
                transform,
                step,
            } => {
                let p = self.point(source)?;
                let n = (*step).max(1) as f64;
                match transform {
                    Transform::Translate(v) => p + self.vec(v)? * n,
                    Transform::Center(center) => self.point(center)? * 2. - p,
                    Transform::Mirror { origin, normal } => {
                        let axis = self.vec(normal)?.unit()?;
                        p - axis * (2. * axis.dot(p - self.point(origin)?))
                    }
                    Transform::Rotate {
                        axis: [a, b],
                        angle_deg,
                    } => {
                        let o = self.point(a)?;
                        let axis = (self.point(b)? - o)
                            .unit()
                            .map_err(|_| format!("旋转轴 {a}、{b} 重合"))?;
                        // 先剔除每步的整圈，再按实例序号累加，避免大角度先乘后溢出。
                        p.rotate_deg(o, axis, (self.num(angle_deg)? % 360.) * n)
                    }
                }
            }
        })
    }
    fn on_curve(&mut self, id: &str, x: f64, ratio: bool) -> Result<P> {
        let key = id.strip_prefix('-').unwrap_or(id);
        let index = *self
            .ids
            .get(key)
            .ok_or_else(|| format!("找不到依附曲线 {id}"))?;
        if !self.samples.contains_key(&index) {
            let deps = inputs(&self.drawing.curves[index])
                .cloned()
                .collect::<Vec<_>>();
            for name in deps {
                self.point(&name)
                    .map_err(|s| format!("依附曲线 {id}，{s}"))?;
            }
            let pts = curves::trace(&self.drawing, &self.drawing.curves[index], &mut self.budget)
                .map_err(|s| format!("依附曲线 {id}，{s}"))?
                .samples;
            self.samples.insert(index, curves::Polyline::new(pts));
        }
        let line = &self.samples[&index];
        let len = line.len();
        if len < 1e-9 || x < 0. || x > if ratio { 1. } else { len + 1e-9 } {
            return Err(format!("依附位置超出曲线 {id}"));
        }
        let t = if ratio { x } else { x / len };
        Ok(line.at(if key == id { t } else { 1. - t }))
    }
}

impl Geometry {
    pub(crate) fn dimension(
        &self,
        obj: &mut serde_json::Value,
        key: &str,
        integer: bool,
        label: &str,
    ) -> Result<()> {
        let Some(name) = obj.get(key).and_then(|v| v.as_str()) else {
            return Ok(());
        };
        let n = scalar(&self.parameters, &Number::Parameter(name.into()))
            .map_err(|e| format!("{label} 的 {key}，{e}"))?;
        obj[key] = if integer {
            if n.fract() != 0. || !(0.0..=32767.).contains(&n) {
                return Err(format!(
                    "{label} 的 {key} 要求 0 至 32767 的整数，收到 {name}"
                ));
            }
            (n as i32).into()
        } else {
            n.into()
        };
        Ok(())
    }

    pub(crate) fn resolve(mut self, unified: bool) -> Result<Spec> {
        let tolerance = self.tolerance.unwrap_or(1. / 16.);
        if !tolerance.is_finite() || tolerance <= 0. {
            return Err("采样精度必须大于零".into());
        }
        let mut ids = BTreeMap::new();
        let strict = unified
            || !self.instances.is_empty()
            || self.points.values().any(|p| !matches!(p, Point::Fixed(_)));
        for (i, c) in self.curves.iter().enumerate() {
            if unified && c.id.is_none() {
                return Err("统一设计的每条曲线都要有 id".into());
            }
            let key = c.id.clone().unwrap_or_else(|| format!("e{}", i + 1));
            if strict && (key.is_empty() || key.starts_with('-') || ids.contains_key(&key)) {
                return Err(format!("曲线 id 无法唯一引用，{key}"));
            }
            ids.insert(key, i);
        }
        self.expand(&mut ids)?;
        let mut solver = Resolver {
            raw: &self.points,
            params: &self.parameters,
            frames: &self.frames,
            drawing: Spec {
                schema: self.schema,
                tolerance,
                points: BTreeMap::new(),
                curves: self.curves,
                paths: self.paths,
            },
            ids,
            samples: BTreeMap::new(),
            visiting: BTreeSet::new(),
            budget: 200_000,
        };
        for id in self.points.keys() {
            solver.point(id)?;
        }
        if unified {
            constraints(&solver.drawing, &solver.ids)?;
        }
        Ok(solver.drawing)
    }
}

// 只有统一设计的显式声明才是约束。保留旧线框中的路径附注语义。
fn constraints(spec: &Spec, ids: &BTreeMap<String, usize>) -> Result<()> {
    let mut budget = 200_000;
    let mut dirs = BTreeMap::new();
    // 先解析所有引用，再由线框过滤合法辅助边。无闭合约束的路径也可能指定材料。
    let mut names = BTreeSet::new();
    for path in &spec.paths {
        if path.id.trim().is_empty() || !names.insert(&path.id) || path.edges.is_empty() {
            return Err(format!("路径需要唯一编号及边，检查 {}", path.id));
        }
        let constrained = !path.smooth_at.is_empty() || path.closed == Some(true);
        let err = |s: &str| format!("路径 {}，{s}", path.id);
        let mut chain = vec![];
        for key in &path.edges {
            let reverse = key.starts_with('-');
            let i = *ids
                .get(key.strip_prefix('-').unwrap_or(key))
                .ok_or_else(|| err(&format!("缺少边 {key}")))?;
            if !constrained {
                continue;
            }
            let edge = &spec.curves[i];
            if edge.points.len() < 2 {
                return Err(err(&format!("边 {key} 缺少端点")));
            }
            let (a, b) = (&edge.points[0], edge.points.last().unwrap());
            let (a, b) = if reverse { (b, a) } else { (a, b) };
            chain.push((a, b, i, reverse));
        }
        if !constrained {
            continue;
        }
        let required: BTreeSet<_> = path.smooth_at.iter().collect();
        let mut pending = required.clone();
        for j in 0..chain.len() {
            let (_, b, i, rev) = chain[j];
            let (a, _, k, flip) = chain[(j + 1) % chain.len()];
            if a != b {
                if path.closed == Some(true) {
                    return Err(err(&format!("声明闭合但 {b} 与 {a} 不相接")));
                }
                continue;
            }
            if !required.contains(b) {
                continue;
            }
            for index in [i, k] {
                if let std::collections::btree_map::Entry::Vacant(slot) = dirs.entry(index) {
                    let e = &spec.curves[index];
                    let t = curves::trace(spec, e, &mut budget)
                        .map_err(|s| err(&format!("边 {}，{s}", e.id.as_deref().unwrap_or(""))))?;
                    slot.insert((t.start_dir, t.end_dir));
                }
            }
            let (s, t) = dirs[&i];
            let before = if rev { s * -1. } else { t };
            let (s, t) = dirs[&k];
            let after = if flip { t * -1. } else { s };
            if (before - after).norm() > 1e-6 {
                return Err(err(&format!("接点 {b} 未满足 smooth_at 同向相切约束")));
            }
            pending.remove(b);
        }
        if let Some(id) = pending.first() {
            return Err(err(&format!("找不到 smooth_at 接点 {id}")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
