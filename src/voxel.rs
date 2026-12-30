use crate::{Cell, Point3D, Spec};
use std::collections::BTreeSet;

/// 每座建筑只建立一次局部取格顺序。格面相遇的时刻相同时，先高程，
/// 再水平长轴。短轴方向随整座建筑旋转、镜像。
#[derive(Clone, Copy)]
pub(crate) struct Grid {
    pub long: usize,
    sign: i32,
}

impl Grid {
    pub fn for_spec(spec: &Spec) -> Self {
        // 用已引用的点建立稳定参照，未使用的点、路径反向、边顺序不参与。
        let names: BTreeSet<_> = spec.curves.iter().flat_map(|e| &e.points).collect();
        let points: Vec<_> = names
            .iter()
            .filter_map(|&name| {
                spec.points
                    .get(name)
                    .filter(|p| p.valid())
                    .map(|p| p.cell())
            })
            .collect();
        let Some(first) = points.first() else {
            return Self { long: 0, sign: 1 };
        };
        let limits = |k: usize| {
            points.iter().fold((i32::MAX, i32::MIN), |(lo, hi), p| {
                (lo.min(p[k]), hi.max(p[k]))
            })
        };
        let (x0, x1) = limits(0);
        let (z0, z1) = limits(2);
        let mut span = (x1 - x0) - (z1 - z0);
        if span == 0 {
            // 正方形平面找一条可区分 X/Z 的基线。完全对称的孤线沿用 X 优先。
            span = points
                .iter()
                .map(|p| (p[0] - first[0]).abs() - (p[2] - first[2]).abs())
                .find(|d| *d != 0)
                .unwrap_or(0);
        }
        let long = if span < 0 { 2 } else { 0 };
        let mid = if long == 0 { z0 + z1 } else { x0 + x1 };
        let sign = points
            .iter()
            .map(|p| (mid - 2 * p[2 - long]).signum())
            .find(|s| *s != 0)
            .unwrap_or(1);
        Self { long, sign }
    }
}

/// Traverse crossed grid planes in parametric order. A corner contact gets
/// one face-connected bridge per tied axis, never a diagonal jump.
fn segment(
    grid: Grid,
    a: Point3D,
    b: Point3D,
    out: &mut Vec<Cell>,
    remaining: &mut usize,
) -> Result<(), String> {
    let order = |p: Cell| (p[1], grid.sign * p[2 - grid.long], p[grid.long]);
    let reverse = order(a.cell()) > order(b.cell());
    let (a, b) = if reverse { (b, a) } else { (a, b) };
    let mut current = a.cell();
    let end = b.cell();
    if current == end {
        return Ok(());
    }
    let count = distance(current, end);
    if count > *remaining {
        return Err("总方块步数超限，请缩短曲线或缩小范围".into());
    }
    *remaining -= count;
    let from = a.coords();
    let delta = (b - a).coords();
    let step: [i32; 3] = std::array::from_fn(|k| (end[k] - current[k]).signum());
    let begin = out.len() - 1;
    out[begin] = current;
    for _ in 0..count {
        let mut axis = 0;
        let mut first = f64::INFINITY;
        // 同时越过多道格面时先升高，再走水平步，X 和 Z 方向的山墙一致。
        for k in [1, grid.long, 2 - grid.long] {
            if current[k] == end[k] {
                continue;
            }
            let boundary = current[k] as f64 + 0.5 * step[k] as f64;
            let time = (boundary - from[k]) / delta[k];
            if time < first - 1e-12 {
                first = time;
                axis = k
            }
        }
        current[axis] += step[axis];
        out.push(current);
    }
    if reverse {
        out[begin..].reverse()
    }
    Ok(())
}

pub fn distance(a: Cell, b: Cell) -> usize {
    (0..3).map(|k| a[k].abs_diff(b[k]) as usize).sum()
}

pub fn rasterize(
    grid: Grid,
    samples: &[Point3D],
    remaining: &mut usize,
) -> Result<Vec<Cell>, String> {
    let mut cells = vec![samples[0].cell()];
    for span in samples.windows(2) {
        segment(grid, span[0], span[1], &mut cells, remaining)?
    }
    Ok(cells)
}
