//! 每个折点都是初始网格线。两条线性段之间的直纹面和 Coons 面在小格内为双线性。
//! 其与固定对角线三角网的最大偏差是混合差向量模长的四分之一。
//! 旋转面另加圆弧的二阶导数弦误差上界。该界只针对连续采样折线构成的曲面。
use super::{charge, Budget};
use crate::{Point3D as P, Result};

pub(super) fn refine(
    us: &mut Vec<f64>,
    vs: &mut Vec<f64>,
    tol: f64,
    angular: f64,
    at: &impl Fn(f64, f64) -> P,
    budget: &mut Budget,
) -> Result<f64> {
    for _ in 0..=24 {
        let n = (us.len() - 1).saturating_mul(vs.len() - 1);
        if n > budget.triangles / 2 {
            return Err("曲面细分超过三角形预算".into());
        }
        charge(&mut budget.tests, n)?;
        let mut x = vec![false; us.len() - 1];
        let mut y = vec![false; vs.len() - 1];
        let mut peak = 0f64;
        let mut prev = Vec::new();
        for (i, &u) in us.iter().enumerate() {
            let row: Vec<_> = vs.iter().map(|&v| at(u, v)).collect();
            if !row.iter().all(|p| p.valid()) {
                return Err("曲面越出坐标范围".into());
            }
            if i > 0 {
                for j in 1..row.len() {
                    let twist = ((row[j] - row[j - 1]) - (prev[j] - prev[j - 1])).norm() * 0.25;
                    let sag = angular * (vs[j] - vs[j - 1]).powi(2) / 8.;
                    let error = twist + sag;
                    peak = peak.max(error);
                    if error > tol {
                        // 旋转方向细分同时缩小弦误差与扭转误差。纯扭转则对两轴等分。
                        if angular == 0. {
                            x[i - 1] = true;
                        }
                        y[j - 1] = true;
                    }
                }
            }
            prev = row;
        }
        if peak <= tol {
            return Ok(peak);
        }
        for (cuts, marked) in [(&mut *us, x), (&mut *vs, y)] {
            let extra = marked.iter().filter(|m| **m).count();
            if extra == 0 {
                continue;
            }
            charge(&mut budget.samples, extra)?;
            let mut out = Vec::with_capacity(cuts.len() + extra);
            for (p, split) in cuts.windows(2).zip(marked) {
                out.push(p[0]);
                if split {
                    let mid = (p[0] + p[1]) * 0.5;
                    if mid <= p[0] || mid >= p[1] {
                        return Err("曲面细分超出浮点精度".into());
                    }
                    out.push(mid);
                }
            }
            out.push(1.);
            *cuts = out;
        }
    }
    Err("无法在细分上限内满足曲面精度".into())
}
