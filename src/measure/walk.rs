//! 实体方块上的离散通行测量。查询者给出脚部锚点、范围和通行条件。
//! 脚印从锚点向 +X、+Z 扩展。只接受完整支承，格外没有默认地面。
use crate::{Cell, Model, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Walk {
    min: Cell,
    max: Cell,
    from: Cell,
    to: Cell,
    height: i32,
    width: u32,
    step: i32,
}
struct Grid {
    min: Cell,
    size: [usize; 3],
    stand: Vec<u32>,
    tall: Vec<u32>,
    step: i32,
}
impl Grid {
    fn index(&self, p: Cell) -> Option<usize> {
        let [x, y, z] = std::array::from_fn(|i| (p[i] - self.min[i]) as usize);
        let [w, h, d] = self.size;
        (x < w && y < h && z < d).then(|| (y * d + z) * w + x)
    }
    fn point(&self, n: usize) -> Cell {
        let [w, _, d] = self.size;
        let p = [n % w, n / w / d, n / w % d];
        std::array::from_fn(|i| self.min[i] + p[i] as i32)
    }
    fn new(m: &Model, w: &Walk) -> Result<Self> {
        if w.width == 0 || !(1..=32767).contains(&w.height) || !(0..=1).contains(&w.step) {
            return Err("width 需为正格数，height 取 1–32767，step 明确取 0 或 1".into());
        }
        if [w.from, w.to, w.min, w.max]
            .iter()
            .flatten()
            .any(|x| x.unsigned_abs() > 31_000_000)
        {
            return Err("通行坐标越界".into());
        }
        let size: [usize; 3] = std::array::from_fn(|i| (w.max[i] - w.min[i] + 1).max(0) as usize);
        let n = size.into_iter().fold(1usize, usize::saturating_mul);
        if n == 0 || n > 500_000 {
            return Err("通行范围需要 1 到 500000 个脚部候选格".into());
        }
        let mut g = Self {
            min: w.min,
            size,
            stand: vec![0; n],
            tall: vec![0; n],
            step: w.step,
        };
        // 依次算出相同标高下每个锚点能容纳的最大正方形边长。
        // tall 多检查一层，跨台阶时较低的一侧也必须能容纳抬高后的头部。
        for i in (0..n).rev() {
            let [x, y, z] = g.point(i);
            if !m.blocks.contains_key(&[x, y - 1, z]) {
                continue;
            }
            if (0..w.height).any(|k| m.blocks.contains_key(&[x, y + k, z])) {
                continue;
            }
            let neighbors = [[x + 1, y, z], [x, y, z + 1], [x + 1, y, z + 1]].map(|p| g.index(p));
            let side = |a: &[u32]| {
                1 + neighbors
                    .map(|idx| idx.map_or(0, |k| a[k]))
                    .into_iter()
                    .min()
                    .unwrap()
            };
            g.stand[i] = side(&g.stand);
            if !m.blocks.contains_key(&[x, y + w.height, z]) {
                g.tall[i] = side(&g.tall)
            }
        }
        Ok(g)
    }
    fn visit(&self, start: usize, to: Option<usize>, width: u32, prev: &mut [usize]) -> bool {
        if self.stand[start] < width {
            return false;
        }
        let mut q = VecDeque::from([start]);
        prev[start] = start;
        while let Some(i) = q.pop_front() {
            if Some(i) == to {
                return true;
            }
            let [x, y, z] = self.point(i);
            for (dx, dz) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
                for dy in -self.step..=self.step {
                    let Some(j) = self.index([x + dx, y + dy, z + dz]) else {
                        continue;
                    };
                    if prev[j] != usize::MAX || self.stand[j] < width {
                        continue;
                    }
                    if (dy > 0 && self.tall[i] < width) || (dy < 0 && self.tall[j] < width) {
                        continue;
                    }
                    prev[j] = i;
                    q.push_back(j);
                }
            }
        }
        false
    }
}
impl Walk {
    pub fn run(&self, m: &Model) -> Result<Value> {
        let g = Grid::new(m, self)?;
        let [Some(s), Some(t)] = [self.from, self.to].map(|p| g.index(p)) else {
            return Err("from 和 to 的脚部坐标需在 min、max 内".into());
        };
        let n = g.stand.len();
        let mut prev = vec![usize::MAX; n];
        let mut count = 0;
        for i in 0..n {
            if g.stand[i] >= self.width && prev[i] == usize::MAX {
                count += 1;
                g.visit(i, None, self.width, &mut prev);
            }
        }
        // 固定两个西北锚点，越宽的脚印可通行，越窄的也可沿相同路径通过。
        let (mut lo, mut hi) = (0, g.stand[s].min(g.stand[t]) + 1);
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            prev.fill(usize::MAX);
            if g.visit(s, Some(t), mid, &mut prev) {
                lo = mid
            } else {
                hi = mid
            }
        }
        let mut out = json!({"components":count,"width":self.width,"step":self.step,"height":self.height,
            "reachable":lo>=self.width,"widest_width":lo,"start_width":g.stand[s],"end_width":g.stand[t]});
        if lo < self.width {
            return Ok(out);
        }
        prev.fill(usize::MAX);
        g.visit(s, Some(t), self.width, &mut prev);
        let mut i = t;
        let mut turns = vec![self.to];
        let mut steps = 0;
        let mut heading = None;
        let mut narrow = g.stand[i];
        let mut where_at = self.to;
        while i != s {
            let j = prev[i];
            let a = g.point(j);
            let b = g.point(i);
            let dir: Cell = std::array::from_fn(|k| b[k] - a[k]);
            if heading.is_some_and(|d| d != dir) {
                turns.push(b)
            }
            heading = Some(dir);
            let cap = if dir[1] == 0 {
                g.stand[j]
            } else {
                g.tall[if dir[1] > 0 { j } else { i }].min(g.stand[j])
            };
            if cap < narrow {
                narrow = cap;
                where_at = if dir[1] < 0 && cap < g.stand[j] { b } else { a }
            }
            i = j;
            steps += 1;
        }
        if s != t {
            turns.push(self.from)
        }
        turns.reverse();
        let turn_count = turns.len();
        turns.truncate(128);
        out["shortest"] = json!({"steps":steps,"turns":turns,"truncated":turn_count>128,"bottleneck_width":narrow,"bottleneck_at":where_at});
        Ok(out)
    }
}
