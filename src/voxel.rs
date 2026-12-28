use crate::{Cell, Point3D};

/// Traverse crossed grid planes in parametric order. A corner contact gets
/// one face-connected bridge per tied axis, never a diagonal jump. Canonical
/// endpoint order makes the tie break independent of traversal direction.
fn segment(
    a: Point3D,
    b: Point3D,
    out: &mut Vec<Cell>,
    remaining: &mut usize,
) -> Result<(), String> {
    let reverse = a.cell() > b.cell();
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
        for k in 0..3 {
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

pub fn rasterize(samples: &[Point3D], remaining: &mut usize) -> Result<Vec<Cell>, String> {
    let mut cells = vec![samples[0].cell()];
    for span in samples.windows(2) {
        segment(span[0], span[1], &mut cells, remaining)?
    }
    if cells.windows(2).any(|w| distance(w[0], w[1]) != 1) {
        return Err("曲线方块未按六面相邻连接".into());
    }
    Ok(cells)
}
