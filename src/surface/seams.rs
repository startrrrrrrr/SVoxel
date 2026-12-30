//! 在连续折线的每一原始线段上合并参数。反向、别名路径和子区间都使用同一对端点。
//! 只重剖边界三角形，避免一片上的细分传递到整座建筑或改变另一面的内部对角线。
use super::{charge, Budget, Mesh};
use crate::{Point3D as P, Result};
use std::collections::BTreeMap;

type Key = [[u64; 3]; 2];
fn key(a: P, b: P) -> Key {
    let mut pair = [a, b].map(|p| p.coords().map(|x| if x == 0. { 0 } else { x.to_bits() }));
    pair.sort_unstable();
    pair
}

#[derive(Default)]
pub(super) struct Seams {
    // 同一原始段上，各片实际用到的边界小段。
    groups: BTreeMap<Key, Vec<[P; 2]>>,
}
pub(super) type Splits = BTreeMap<Key, Vec<P>>;
impl Seams {
    pub fn add(&mut self, a: P, b: P, p: P, q: P, budget: &mut Budget) -> Result<()> {
        if p != q && a != b {
            charge(&mut budget.samples, 1)?;
            self.groups.entry(key(a, b)).or_default().push([p, q]);
        }
        Ok(())
    }
    pub fn merge(self, budget: &mut Budget) -> Result<Splits> {
        let mut splits = BTreeMap::new();
        for (ends, pieces) in self.groups {
            if pieces.len() < 2 {
                continue;
            }
            let [a, b] = ends.map(|p| p.map(f64::from_bits));
            let k = (0..3)
                .max_by(|&i, &j| (a[i] - b[i]).abs().total_cmp(&(a[j] - b[j]).abs()))
                .unwrap();
            let coord = |p: P| p.coords()[k];
            let mut points: Vec<_> = pieces.iter().flatten().copied().collect();
            points.sort_by(|&x, &y| coord(x).total_cmp(&coord(y)));
            points.dedup();
            for [p, q] in pieces {
                let l = coord(p).min(coord(q));
                let r = coord(p).max(coord(q));
                let i = points.partition_point(|&v| coord(v) <= l);
                let j = points.partition_point(|&v| coord(v) < r);
                if i < j {
                    if let std::collections::btree_map::Entry::Vacant(e) = splits.entry(key(p, q)) {
                        charge(&mut budget.samples, j - i)?;
                        e.insert(points[i..j].to_vec());
                    }
                }
            }
        }
        Ok(splits)
    }
}
impl Mesh {
    pub(super) fn stitch(&mut self, splits: &Splits, budget: &mut Budget) -> Result<()> {
        if splits.is_empty() {
            return Ok(());
        }
        for t in std::mem::take(&mut self.tris) {
            let extras = std::array::from_fn::<_, 3, _>(|k| splits.get(&key(t[k], t[(k + 1) % 3])));
            if extras.iter().all(Option::is_none) {
                self.tris.push(t);
                continue;
            }
            // 对受影响的边界三角形做平面内扇分。重心在原三角形内，不改变连续面。
            let center = t[0] + ((t[1] - t[0]) + (t[2] - t[0])) / 3.;
            charge(
                &mut budget.triangles,
                2 + extras.iter().flatten().map(|v| v.len()).sum::<usize>(),
            )?;
            for (k, cuts) in extras.into_iter().enumerate() {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let mut last = a;
                if let Some(v) = cuts {
                    self.shared_splits += v.len();
                    let reverse = (*v.last().unwrap() - v[0]).dot(b - a) < 0.;
                    for i in 0..v.len() {
                        let next = v[if reverse { v.len() - 1 - i } else { i }];
                        self.triangle(last, next, center);
                        last = next;
                    }
                }
                self.triangle(last, b, center);
            }
        }
        Ok(())
    }
}
