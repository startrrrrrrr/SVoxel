//! 对文件对的体素查询。坐标为模型整数格，净空在实际方块表上检查。
use super::*;
use std::collections::{BTreeMap, HashMap, VecDeque};
use svoxel::Cell;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Walk {
    start: Cell,
    goals: Vec<Cell>,
    areas: Vec<Bounds>,
    anchor: Option<String>,
    clearance: Option<i32>,
    step: Option<i32>,
    #[serde(default)]
    goals_only: bool,
}
impl Walk {
    fn distances(mut self, p: &Pair) -> Result<Value> {
        let offset = match self.anchor.as_deref() {
            Some("feet") => 1,
            Some("support") | None => 0,
            _ => return Err(err("INVALID", "anchor 需要 support 或 feet")),
        };
        let height = self.clearance.unwrap_or(2);
        let step = self.step.unwrap_or(1);
        if !(1..=16).contains(&height)
            || !(0..=1).contains(&step)
            || !(1..=128).contains(&self.goals.len())
            || !(1..=32).contains(&self.areas.len())
        {
            return Err(err("LIMIT", "请限定通行区域、目标、净高和最大高差"));
        }
        for a in &self.areas {
            a.validate()?;
        }
        for c in self
            .goals
            .iter_mut()
            .chain(std::iter::once(&mut self.start))
        {
            if c.iter().any(|n| n.unsigned_abs() > 30_000_000) {
                return Err(err("LIMIT", "通路坐标越界"));
            }
            c[1] -= offset;
        }
        let solid = |q: Cell| p.at(q).is_some_and(|v| v != AIR);
        let clear = |[x, y, z]: Cell| (1..=height).all(|i| !solid([x, y + i, z]));
        let can = |q: Cell| self.areas.iter().any(|a| a.contains(q)) && solid(q) && clear(q);
        let mut map = HashMap::new();
        let mut queue = VecDeque::new();
        if can(self.start) {
            map.insert(self.start, 0usize);
            queue.push_back(self.start);
        }
        let mut remaining: std::collections::HashSet<_> = self.goals.iter().copied().collect();
        if self.goals_only && map.contains_key(&self.start) {
            remaining.remove(&self.start);
        }
        // 广度优先首次发现目标时已知最短距离。完整遍历仍为默认行为。
        'search: while let Some(q @ [x, y, z]) = queue.pop_front() {
            if self.goals_only && remaining.is_empty() {
                break;
            }
            let next = map[&q] + 1;
            for (u, w) in [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)] {
                for dy in -step..=step {
                    let r = [u, y + dy, w];
                    let top = y.max(y + dy);
                    if !map.contains_key(&r) && can(r) && clear([x, top, z]) && clear([u, top, w]) {
                        if map.len() >= 1_000_000 {
                            return Err(err("LIMIT", "请缩小通行范围"));
                        }
                        map.insert(r, next);
                        if self.goals_only && remaining.remove(&r) && remaining.is_empty() {
                            break 'search;
                        }
                        queue.push_back(r)
                    }
                }
            }
        }
        Ok(
            json!({"steps":self.goals.iter().map(|g|map.get(g)).collect::<Vec<_>>(),"visited":map.len(),"goals_only":self.goals_only,
            "anchor":if offset==0{"support"}else{"feet"},"clearance":height,"step":step}),
        )
    }
}
pub fn run(
    w: &Workspace,
    bounds: Option<Bounds>,
    boxes: Option<&[Bounds]>,
    id: Option<&str>,
    walk: Option<Walk>,
    cells: bool,
) -> Result<Value> {
    if boxes.is_some_and(|v| v.is_empty() || v.len() > 128) || bounds.is_some() && boxes.is_some() {
        return Err(err(
            "INVALID",
            "box 和 boxes 只能选一个，boxes 需要 1 至 128 个范围",
        ));
    }
    // 先限制总量，再恢复一次同一版本。重叠范围也分别计入输出预算。
    let ranges = boxes.unwrap_or(bounds.as_slice());
    let mut total = 0usize;
    for b in ranges {
        total += b.validate()?.count();
        if total > 1_048_576 || cells && total > 65536 {
            return Err(err("LIMIT", "请缩小读取区域总量"));
        }
    }
    let mut reply = w.info();
    let p = if id.is_some() {
        w.data_scene(id)?.pair
    } else {
        w.pair()?
    };
    reply["view"] = json!(if id.is_some() {
        "candidate"
    } else {
        "committed"
    });
    reply["non_air"] = json!(p.non_air);
    reply["offset"] = json!(p.info.schematic_offset);
    reply["size"] = json!(p.info.size);
    reply["status"] = json!(p.info.status);
    if let Some(note) = p.opening_warning.as_deref() {
        reply["opening_warning"] = json!(note);
    }
    reply["snapshot_pair_id"] = json!(p.info.pair_id);
    reply["locks"] = json!(w.book.locks);
    reply["grant"] = json!(w.book.grant);
    // 双文件没有原工程曲线。新建局部构件独立于这个能力。
    reply["curves_available"] = json!(false);
    reply["local_geometry_available"] = json!(true);
    let read = |b: &Bounds| {
        let mut tab = BTreeMap::new();
        let mut list = Vec::new();
        for x in b.min[0]..=b.max[0] {
            for y in b.min[1]..=b.max[1] {
                for z in b.min[2]..=b.max[2] {
                    let at = [x, y, z];
                    let state = p.at(at).unwrap_or(AIR);
                    *tab.entry(state).or_insert(0usize) += 1;
                    if cells {
                        list.push(json!({"at":at,"state":state}))
                    }
                }
            }
        }
        let mut values = json!({"states":tab});
        if cells {
            values["cells"] = Value::Array(list);
        }
        values
    };
    if boxes.is_some() {
        reply["results"] = Value::Array(ranges.iter().map(read).collect());
    } else if let Some(b) = bounds {
        if let Value::Object(values) = read(&b) {
            reply.as_object_mut().unwrap().extend(values);
        }
    }
    if let Some(q) = walk {
        reply["walk"] = q.distances(&p)?
    }
    Ok(reply)
}
