//! 按模型坐标分块。相机转动时复用六面遮挡信息，切片时额外显示剖切面。
use std::collections::{BTreeMap, BTreeSet};
use svoxel::{pair::Pair, Cell};

const SIDE: i32 = 16;
type Key = [i32; 3];
fn key(p: Cell) -> Key {
    p.map(|v| v.div_euclid(SIDE))
}

#[derive(Default)]
pub struct Mesh {
    chunks: BTreeMap<Key, Vec<(u32, u8)>>,
    pub enabled: bool,
    #[cfg(test)]
    pub rebuilt: usize,
}

fn faces(pair: &Pair, i: usize) -> u8 {
    let [w, h, d] = pair.info.size;
    let pos = [i % w, i / w / d, (i / w) % d];
    let mut open = 0;
    for (k, stride) in [1, w * d, w].into_iter().enumerate() {
        if pos[k] == 0 || pair.data[i - stride] == 0 {
            open |= 1 << (k * 2);
        }
        if pos[k] + 1 == [w, h, d][k] || pair.data[i + stride] == 0 {
            open |= 2 << (k * 2);
        }
    }
    open
}
impl Mesh {
    pub fn new(pair: &Pair) -> Self {
        let mut result = Self {
            enabled: true,
            ..Self::default()
        };
        for (i, _) in pair.occupied_cells() {
            result
                .chunks
                .entry(key(pair.cell(i)))
                .or_default()
                .push((i as u32, faces(pair, i)));
        }
        result
    }
    pub fn cells(&self) -> impl Iterator<Item = (usize, u8)> + '_ {
        self.chunks
            .values()
            .flatten()
            .map(|&(i, bits)| (i as usize, bits))
    }
    pub fn update(&mut self, pair: &Pair, changed: impl Iterator<Item = Cell>) {
        let mut dirty = BTreeSet::new();
        for p in changed {
            dirty.insert(key(p));
            for axis in 0..3 {
                let mut q = p;
                match p[axis].rem_euclid(SIDE) {
                    0 => q[axis] -= 1,
                    15 => q[axis] += 1,
                    _ => continue,
                }
                if pair.index(q).is_some() {
                    dirty.insert(key(q));
                }
            }
        }
        #[cfg(test)]
        {
            self.rebuilt = dirty.len();
        }
        for k in dirty {
            let mut cells = Vec::new();
            let [x, y, z] = k.map(|v| v * SIDE);
            for b in y..y + SIDE {
                for c in z..z + SIDE {
                    for a in x..x + SIDE {
                        if let Some(i) = pair.index([a, b, c]) {
                            if pair.data[i] != 0 {
                                cells.push((i as u32, faces(pair, i)));
                            }
                        }
                    }
                }
            }
            if cells.is_empty() {
                self.chunks.remove(&k);
            } else {
                self.chunks.insert(k, cells);
            }
        }
    }
}
