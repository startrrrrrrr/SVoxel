//! 实例在求点之前展开。每个实例对同一源点只建立一个新名字，路径沿用原始方向。
use super::*;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Instance {
    id: String,
    #[serde(default)]
    points: Vec<String>,
    #[serde(default)]
    curves: Vec<String>,
    #[serde(default)]
    paths: Vec<String>,
    transform: Transform,
    count: Option<Number>,
}

impl Geometry {
    pub(super) fn expand(&mut self, edges: &mut BTreeMap<String, usize>) -> Result<()> {
        if self.instances.is_empty() {
            return Ok(());
        }
        let mut paths = BTreeMap::new();
        for (i, p) in self.paths.iter().enumerate() {
            if !p.id.is_empty() && paths.insert(p.id.clone(), i).is_some() {
                return Err(format!("实例无法区分同名路径 {}", p.id));
            }
        }
        let mut names = BTreeSet::new();
        let mut budget = 200_000usize;
        let mut bytes = 8 * 1024 * 1024usize;
        for item in std::mem::take(&mut self.instances) {
            let id = &item.id;
            if id.is_empty() || id.starts_with('-') || !names.insert(id.clone()) {
                return Err(format!("无效或重复的实例名 {id}"));
            }
            let count = item
                .count
                .as_ref()
                .map(|n| scalar(&self.parameters, n))
                .transpose()
                .map_err(|e| format!("实例 {id}，{e}"))?
                .unwrap_or(1.);
            let reflect = matches!(
                item.transform,
                Transform::Center(_) | Transform::Mirror { .. }
            );
            if !(1.0..=4096.).contains(&count) || count.fract() != 0. || (reflect && count > 1.) {
                return Err(format!(
                    "实例 {id} 数量须为 1 至 4096 的整数，镜像只生成一份"
                ));
            }
            let mut pts: BTreeSet<_> = item.points.into_iter().collect();
            let mut ids: BTreeSet<_> = item.curves.into_iter().collect();
            let mut tracks = Vec::new();
            let mut charge = |n: usize| -> Result<()> {
                budget = budget
                    .checked_sub(n.saturating_mul(count as usize))
                    .ok_or_else(|| format!("实例 {id} 展开超限"))?;
                Ok(())
            };
            charge(pts.len() + ids.len() + item.paths.len())?;
            for name in &item.paths {
                let i = *paths
                    .get(name)
                    .ok_or_else(|| format!("实例 {id} 找不到路径 {name}"))?;
                let path = &self.paths[i];
                charge(path.edges.len() + path.smooth_at.len())?;
                ids.extend(
                    path.edges
                        .iter()
                        .map(|s| s.strip_prefix('-').unwrap_or(s).to_owned()),
                );
                tracks.push(i);
            }
            let mut curves = Vec::new();
            for key in ids {
                let i = *edges
                    .get(&key)
                    .ok_or_else(|| format!("实例 {id} 找不到曲线 {key}"))?;
                let c = &self.curves[i];
                charge(c.points.len() + 6)?;
                pts.extend(inputs(c).cloned());
                curves.push((i, key));
            }
            if pts.is_empty() {
                return Err(format!("实例 {id} 未指定点、边或路径"));
            }
            // 按原始声明顺序复制，公共接点的颜色优先级保持不变。
            curves.sort_unstable();
            tracks.sort_unstable();
            let transform_bytes = match &item.transform {
                Transform::Center(s) => s.len(),
                Transform::Mirror { origin, normal } => origin.len() + vec_bytes(normal),
                Transform::Translate(v) => vec_bytes(v),
                Transform::Rotate { axis, angle_deg } => {
                    axis[0].len() + axis[1].len() + num_bytes(angle_deg)
                }
            };
            for step in 1..=count as usize {
                let prefix = format!("{id}.{step}.");
                let mut named = |name: &str, extra: usize| -> Result<String> {
                    bytes = bytes
                        .checked_sub(prefix.len() + name.len() + extra)
                        .ok_or_else(|| format!("实例 {id} 展开字节超限"))?;
                    Ok(format!("{prefix}{name}"))
                };
                for source in &pts {
                    if !self.points.contains_key(source) {
                        return Err(format!("实例 {id} 找不到点 {source}"));
                    }
                    let out = named(source, transform_bytes + source.len())?;
                    if self.points.contains_key(&out) {
                        return Err(format!("点 {out} 重复"));
                    }
                    self.points.insert(
                        out,
                        Point::Transformed {
                            source: source.clone(),
                            transform: item.transform.clone(),
                            step,
                        },
                    );
                }
                for (index, key) in &curves {
                    let mut c = self.curves[*index].clone();
                    let out = named(key, 0)?;
                    if edges.insert(out.clone(), self.curves.len()).is_some() {
                        return Err(format!("曲线 {out} 重复"));
                    }
                    c.id = Some(out);
                    for p in c
                        .points
                        .iter_mut()
                        .chain(c.axis.iter_mut().flatten())
                        .chain(c.axes.iter_mut().flatten())
                    {
                        *p = named(p, 0)?;
                    }
                    // 镜像会反转螺旋手性。椭圆的两根半轴已经随实例变换。
                    if reflect && c.kind == Kind::Helix {
                        c.turns = c.turns.map(|n| -n);
                    }
                    self.curves.push(c);
                }
                for &index in &tracks {
                    let mut p = self.paths[index].clone();
                    p.id = named(&p.id, p.role.len())?;
                    if paths.insert(p.id.clone(), self.paths.len()).is_some() {
                        return Err(format!("路径 {} 重复", p.id));
                    }
                    for edge in &mut p.edges {
                        *edge = match edge.strip_prefix('-') {
                            Some(s) => format!("-{}", named(s, 0)?),
                            None => named(edge, 0)?,
                        };
                    }
                    for k in &mut p.smooth_at {
                        *k = named(k, 0)?
                    }
                    self.paths.push(p);
                }
            }
        }
        Ok(())
    }
}
fn num_bytes(v: &Number) -> usize {
    if let Number::Parameter(s) = v {
        s.len()
    } else {
        0
    }
}
fn vec_bytes(v: &Vector) -> usize {
    v.iter().map(num_bytes).sum()
}
