//! 可选的只读几何查询，不改设计、流程或交付。尺寸按世界坐标计，格点另列。
mod objects;
mod projection;
mod relation;
mod walk;

use crate::{Point3D as P, Result};
use objects::{Object, Scene};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const EPS: f64 = 1e-7;
#[derive(Deserialize, Serialize)]
pub(crate) struct Snapshot {
    pub revision: String,
    pub text: String,
    pub unified: bool,
    pub solid: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub block_revisions: Vec<crate::edits::Batch>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    revision: Option<String>,
    queries: Vec<Query>,
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Query {
    List {
        #[serde(default)]
        prefix: String,
        #[serde(default)]
        offset: usize,
    },
    Describe {
        object: String,
        toward: Option<P>,
    },
    Relate {
        a: String,
        b: String,
        toward: Option<P>,
        axis: Option<String>,
        #[serde(default)]
        compare: bool,
    },
    Project {
        a: String,
        b: String,
        plane: String,
        #[serde(default)]
        regions: bool,
        #[serde(default)]
        compare: bool,
    },
    Walk(walk::Walk),
    Cell {
        at: crate::Cell,
        #[serde(default)]
        neighbors: bool,
    },
    Solid {
        space: Option<String>,
    },
    Changes {
        #[serde(default)]
        objects: Vec<String>,
    },
}

fn delta(x: &Object, y: &Object) -> Result<Value> {
    let (p, a) = x.shape.size_center();
    let (q, b) = y.shape.size_center();
    let before = x.describe(None)?;
    let after = y.describe(None)?;
    let mut d = json!({"before":before,"after":after,"centroid_delta":b-a});
    for k in ["area", "length"] {
        if d["before"].get(k).is_some() {
            d[format!("{k}_delta")] = json!(q - p)
        }
    }
    if x.openings != y.openings {
        let diff = |a: &[crate::Cell], b: &[crate::Cell]| {
            a.iter().filter(|p| b.binary_search(p).is_err()).count()
        };
        d["opening_cells_added"] = json!(diff(&y.openings, &x.openings));
        d["opening_cells_removed"] = json!(diff(&x.openings, &y.openings));
    }
    Ok(d)
}

type Baseline<'a> = (&'a Snapshot, &'a Scene);
fn changes(
    now: &Scene,
    (prev, old): Baseline<'_>,
    objects: &[String],
    solid: bool,
) -> Result<Value> {
    let left: BTreeSet<_> = old.names().collect();
    let right: BTreeSet<_> = now.names().collect();
    let named = !objects.is_empty();
    if objects.len() > 32 {
        return Err("单次明细最多选择 32 个对象".into());
    }
    let ids: BTreeSet<_> = if named {
        objects.iter().collect()
    } else {
        left.union(&right).copied().collect()
    };
    if ids.len() > 20_000 {
        return Err("自动比较对象过多，请用 objects 缩小范围".into());
    }
    let mut added = vec![];
    let mut removed = vec![];
    let mut changed = vec![];
    let mut details = json!({});
    let mut budget = 3_000_000usize;
    for id in ids {
        match (left.contains(id), right.contains(id)) {
            (false, true) => {
                added.push(id);
                if named {
                    details[id] = json!({"after":now.get(id)?.describe(None)?})
                }
            }
            (true, false) => {
                removed.push(id);
                if named {
                    details[id] = json!({"before":old.get(id)?.describe(None)?})
                }
            }
            (true, true) => {
                let a = old.get(id)?;
                let b = now.get(id)?;
                budget = budget
                    .checked_sub(a.shape.vertices().len() + b.shape.vertices().len())
                    .ok_or("比较采样过多，请用 objects 缩小范围")?;
                if a != b {
                    changed.push(id)
                }
                if named {
                    details[id] = delta(&a, &b)?
                }
            }
            (false, false) => return Err(format!("新旧稿均未找到 {id}")),
        }
    }
    let mut result = json!({"previous_revision":prev.revision,"previous_stage":stage(prev.solid),"scope":if named{"selected"}else{"all"},
        "counts":{"added":added.len(),"removed":removed.len(),"changed":changed.len()},
        "truncated":added.len().max(removed.len()).max(changed.len())>128});
    added.truncate(128);
    removed.truncate(128);
    changed.truncate(128);
    result["added"] = json!(added);
    result["removed"] = json!(removed);
    result["changed"] = json!(changed);
    if named {
        result["details"] = details;
    }
    // 线框和实体的格数不能直接相减。不同阶段只比较两稿共有的设计几何。
    if solid == prev.solid && !named {
        let a = &old.model.blocks;
        let b = &now.model.blocks;
        result["blocks"] = json!({"added":b.keys().filter(|p|!a.contains_key(*p)).count(),
            "removed":a.keys().filter(|p|!b.contains_key(*p)).count(),
            "material_changed":a.iter().filter(|(p,v)|b.get(*p).is_some_and(|t|t!=*v)).count()});
    }
    Ok(result)
}

fn stage(solid: bool) -> &'static str {
    if solid {
        "structure"
    } else {
        "frame"
    }
}
// 返回同一对对象的关系变化。区间端点按最小值、最大值各自比较，最近点可能换位。
fn difference(prev: &Snapshot, before: &Value, after: &Value) -> Value {
    let mut d = json!({"previous_revision":prev.revision});
    if let Some(k) = before.get("topology") {
        d["previous_topology"] = k.clone()
    }
    for key in [
        "min_distance",
        "max_distance",
        "vertical_gap",
        "angle_deg",
        "perpendicular_gap",
        "area_a",
        "area_b",
        "overlap_area",
        "fraction_a",
        "fraction_b",
    ] {
        if let (Some(x), Some(y)) = (before[key].as_f64(), after[key].as_f64()) {
            d[key] = json!(y - x);
        }
    }
    if let (Some(x), Some(y)) = (
        before["signed_offsets_b"].as_array(),
        after["signed_offsets_b"].as_array(),
    ) {
        d["signed_offsets_b"] = json!(std::array::from_fn::<_, 2, _>(
            |i| y[i].as_f64().unwrap() - x[i].as_f64().unwrap()
        ));
    }
    if let (Some(x), Some(y)) = (
        before["span_projection"]["overlap_length"].as_f64(),
        after["span_projection"]["overlap_length"].as_f64(),
    ) {
        d["overlap_length"] = json!(y - x);
    }
    d
}
fn query(q: Query, s: &Scene, solid: bool, previous: Option<Baseline<'_>>) -> Result<Value> {
    Ok(match q {
        Query::List { prefix, offset } => {
            let ids: Vec<_> = s.names().filter(|k| k.starts_with(&prefix)).collect();
            json!({"total":ids.len(),"offset":offset,"objects":ids.iter().skip(offset).take(64).collect::<Vec<_>>()})
        }
        Query::Describe { object, toward } => {
            let obj = s.get(&object)?;
            if toward.is_some() && obj.shape.plane(toward)?.is_none() {
                return Err("toward 需要平面".into());
            }
            let mut desc = obj.describe(toward)?;
            if solid && desc["detail"]["basis"] == "boundary_base_cells" {
                desc["detail"]["occupied_opening_cells"] = json!(obj
                    .openings
                    .iter()
                    .filter(|p| s.model.blocks.contains_key(*p))
                    .count());
            }
            desc["object"] = json!(object);
            desc
        }
        Query::Relate {
            a,
            b,
            toward,
            axis,
            compare,
        } => {
            let mut v = relation::relate(
                &s.get(&a)?.shape,
                &s.get(&b)?.shape,
                toward,
                axis.as_deref(),
            )?;
            if compare {
                let (prev, old) = previous.ok_or("没有上一份可比较的预览稿")?;
                let before = relation::relate(
                    &old.get(&a)?.shape,
                    &old.get(&b)?.shape,
                    toward,
                    axis.as_deref(),
                )?;
                v["delta"] = difference(prev, &before, &v);
            }
            v["a"] = json!(a);
            v["b"] = json!(b);
            v
        }
        Query::Project {
            a,
            b,
            plane,
            regions,
            compare,
        } => {
            let mut v = projection::project(&s.get(&a)?.shape, &s.get(&b)?.shape, &plane, regions)?;
            if compare {
                let (prev, old) = previous.ok_or("没有上一份可比较的预览稿")?;
                let before =
                    projection::project(&old.get(&a)?.shape, &old.get(&b)?.shape, &plane, false)?;
                v["delta"] = difference(prev, &before, &v);
            }
            v["a"] = json!(a);
            v["b"] = json!(b);
            v
        }
        Query::Changes { objects } => changes(
            s,
            previous.ok_or("没有上一份可比较的预览稿")?,
            &objects,
            solid,
        )?,
        Query::Walk(w) => {
            if !solid {
                return Err("通行查询需要实体预览，当前线框不能代表实际障碍".into());
            }
            w.run(&s.model)?
        }
        Query::Cell { at, neighbors } => {
            crate::edits::check_cell(at)?;
            let read = |p| json!({"at":p, "block":s.model.cell_state(p)});
            let mut result = read(at);
            if neighbors {
                let mut adjacent = Vec::with_capacity(6);
                for axis in 0..3 {
                    for step in [-1, 1] {
                        let mut p = at;
                        p[axis] += step;
                        adjacent.push(read(p));
                    }
                }
                result["neighbors"] = Value::Array(adjacent);
            }
            result
        }
        Query::Solid { space } => {
            if !solid {
                return Err("实体占格测量需要实体预览".into());
            }
            if let Some(id) = space {
                return s.volume(&id);
            }
            let blocks = &s.model.blocks;
            let mut sides = 0u64;
            let mut total = [0i64; 3];
            for &p in blocks.keys() {
                for i in 0..3 {
                    total[i] += p[i] as i64;
                    for step in [-1, 1] {
                        let mut n = p;
                        n[i] += step;
                        if !blocks.contains_key(&n) {
                            sides += 1
                        }
                    }
                }
            }
            json!({"occupied_volume":blocks.len(),"exposed_area":sides,"centroid":total.map(|x|x as f64/blocks.len() as f64),
                "min_cell":s.model.min,"size":s.model.size})
        }
    })
}

/// 仅在序列化前消除简单小数的末位浮点噪声。原始坐标和判交不舍入。
fn compact(v: &mut Value) {
    match v {
        Value::Array(list) => list.iter_mut().for_each(compact),
        Value::Object(map) => map.values_mut().for_each(compact),
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap();
            let y = (x * 1e8).round() / 1e8;
            if x.abs() < 1e7 && (x - y).abs() <= 32. * f64::EPSILON * x.abs().max(1.) {
                *v = json!(if y == 0. { 0. } else { y });
            }
        }
        _ => (),
    }
}
pub(crate) fn run(
    input: &str,
    revision: &str,
    text: &str,
    unified: bool,
    solid: bool,
    edits: &[crate::edits::Batch],
    previous: Option<&Snapshot>,
) -> Result<String> {
    let req: Request = serde_json::from_str(input.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("测量请求格式错误，{e}"))?;
    if req.revision.as_deref().is_some_and(|r| r != revision) {
        return Err("测量稿号不匹配，请查阅当前 revision".into());
    }
    if !(1..=32).contains(&req.queries.len()) {
        return Err("每次测量需要 1–32 项查询".into());
    }
    let s = Scene::new(text, unified, solid, edits)?;
    let compare = req.queries.iter().any(|q| {
        matches!(
            q,
            Query::Changes { .. }
                | Query::Project { compare: true, .. }
                | Query::Relate { compare: true, .. }
        )
    });
    let older = previous
        .filter(|_| compare)
        .map(|p| Scene::new(&p.text, p.unified, p.solid && solid, &p.block_revisions))
        .transpose()?;
    let previous = previous.zip(older.as_ref());
    let mut result = Vec::new();
    let mut bytes = 0;
    for (i, q) in req.queries.into_iter().enumerate() {
        let mut value = query(q, &s, solid, previous).map_err(|e| format!("queries[{i}]，{e}"))?;
        compact(&mut value);
        bytes += value.to_string().len();
        if bytes > 256 * 1024 {
            return Err("测量响应超过 256 KiB，请缩小对象或分批查询".into());
        }
        result.push(value);
    }
    Ok(
        json!({"schema":"svoxel.measure.v1","revision":revision,"stage":stage(solid),
        "unit":"block","curve_tolerance":s.model.tolerance,"epsilon":EPS,"results":result})
        .to_string(),
    )
}

#[cfg(test)]
mod tests;
