//! 整数格心、半边长 0.5 的闭盒。包围盒负责三条坐标轴，其余十轴逐格做 SAT。
//! 仅按三角形取格，既不补洞也不抽薄。已批准的线框由上层方块表保留。
use super::{charge, Budget, Mesh, Tri};
use crate::{Cell, Point3D as P, Result, MAX_VOLUME};

// 只扩展浮点舍入容差。半格平面同时接触相邻两层。
const HALF: f64 = 0.5 + 1e-9;

fn bounds([a, b, c]: Tri) -> (Cell, Cell) {
    let (a, b, c) = (a.coords(), b.coords(), c.coords());
    (
        std::array::from_fn(|i| (a[i].min(b[i]).min(c[i]) - HALF).ceil() as i32),
        std::array::from_fn(|i| (a[i].max(b[i]).max(c[i]) + HALF).floor() as i32),
    )
}

pub(super) fn voxelize(mesh: &Mesh, budget: &mut Budget) -> Result<Vec<Cell>> {
    let mut lo = [i32::MAX; 3];
    let mut hi = [i32::MIN; 3];
    if mesh.tris.is_empty() {
        return Ok(vec![]);
    }
    for &tri in &mesh.tris {
        let (a, b) = bounds(tri);
        for i in 0..3 {
            lo[i] = lo[i].min(a[i]);
            hi[i] = hi[i].max(b[i]);
        }
    }
    let dims: [usize; 3] = std::array::from_fn(|i| (hi[i] - lo[i] + 1) as usize);
    let volume = dims.iter().fold(1usize, |v, &n| v.saturating_mul(n));
    if volume > MAX_VOLUME || dims.iter().any(|&d| d > 32767) {
        return Err(format!("曲面局部网格 {dims:?} 超出体积预算"));
    }
    charge(&mut budget.tests, volume)?;
    let mut marked = vec![false; volume];
    let [_, ny, nz] = dims;
    for &[a, b, c] in &mesh.tris {
        let (e, f) = (b - a, c - a);
        let normal = e.cross(f);
        if normal.dot(normal) < 1e-22 {
            continue;
        }
        let (min, max) = bounds([a, b, c]);
        let n = (0..3).fold(1usize, |acc, k| {
            acc.saturating_mul((max[k] - min[k] + 1) as usize)
        });
        charge(&mut budget.tests, n)?;
        // 投影都以三角形首顶点为原点，避免大世界坐标下两个大数相减损失精度。
        let mut slabs = [(P(0., 0., 0.), 0., 0.); 10];
        let mut count = 0;
        let mut add = |w: P| {
            if w.dot(w) < 1e-24 {
                return;
            }
            let r = HALF * (w.0.abs() + w.1.abs() + w.2.abs());
            let (p, q) = (w.dot(e), w.dot(f));
            slabs[count] = (w, 0f64.min(p).min(q) - r, 0f64.max(p).max(q) + r);
            count += 1;
        };
        add(normal);
        for edge in [e, f, c - b] {
            for unit in [P(1., 0., 0.), P(0., 1., 0.), P(0., 0., 1.)] {
                add(edge.cross(unit));
            }
        }
        for x in min[0]..=max[0] {
            for y in min[1]..=max[1] {
                let base = ((x - lo[0]) as usize * ny + (y - lo[1]) as usize) * nz;
                for z in min[2]..=max[2] {
                    let slot = &mut marked[base + (z - lo[2]) as usize];
                    if *slot {
                        continue;
                    }
                    let p = P(x as f64, y as f64, z as f64) - a;
                    if slabs[..count].iter().all(|&(w, l, h)| {
                        let d = w.dot(p);
                        l <= d && d <= h
                    }) {
                        charge(&mut budget.cells, 1)?;
                        *slot = true;
                    }
                }
            }
        }
    }
    // 固定 XYZ 顺序与面及三角形遍历顺序无关。
    Ok(marked
        .into_iter()
        .enumerate()
        .filter_map(|(i, hit)| {
            hit.then_some([
                lo[0] + (i / (ny * nz)) as i32,
                lo[1] + (i / nz % ny) as i32,
                lo[2] + (i % nz) as i32,
            ])
        })
        .collect())
}
