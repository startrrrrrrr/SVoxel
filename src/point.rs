use serde::{Deserialize, Serialize};
use std::ops::{Add, Div, Mul, Sub};

/// World coordinates in blocks. Integer positions denote block centres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point3D(pub f64, pub f64, pub f64);
pub type Cell = [i32; 3];

impl Point3D {
    pub fn dot(self, b: Self) -> f64 {
        self.0 * b.0 + self.1 * b.1 + self.2 * b.2
    }
    pub fn cross(self, b: Self) -> Self {
        Self(
            self.1 * b.2 - self.2 * b.1,
            self.2 * b.0 - self.0 * b.2,
            self.0 * b.1 - self.1 * b.0,
        )
    }
    pub fn norm(self) -> f64 {
        self.dot(self).sqrt()
    }
    pub fn unit(self) -> Result<Self, String> {
        let n = self.norm();
        if n < 1e-9 || !n.is_finite() {
            return Err("重合点或零方向向量".into());
        }
        Ok(self / n)
    }
    pub fn coords(self) -> [f64; 3] {
        [self.0, self.1, self.2]
    }
    /// 罗德里格斯公式，axis 必须是单位向量。只给精确的整圈和直角使用精确值，
    /// 避免三角函数残差乘上大半径后把半格端点推到相邻格。
    pub(crate) fn rotate_deg(self, origin: Self, axis: Self, degrees: f64) -> Self {
        let (s, c) = match degrees % 360. {
            0. => return self,
            90. | -270. => (1., 0.),
            -90. | 270. => (-1., 0.),
            180. | -180. => (0., -1.),
            angle => angle.to_radians().sin_cos(),
        };
        let d = self - origin;
        let r = d - axis * axis.dot(d);
        self + r * (c - 1.) + axis.cross(r) * s
    }
    pub fn valid(self) -> bool {
        self.coords().iter().all(|x| x.abs() <= 30_000_000.)
    }
    pub fn cell(self) -> Cell {
        // Keep analytic and sampled half-grid ties on the same side.
        self.coords().map(|v| (v + 0.5 + 1e-9).floor() as i32)
    }
    pub fn distance_to_segment(self, a: Self, b: Self) -> f64 {
        let v = b - a;
        let t = if v.dot(v) == 0. {
            0.
        } else {
            ((self - a).dot(v) / v.dot(v)).clamp(0., 1.)
        };
        (self - a - v * t).norm()
    }
}
impl Add for Point3D {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self(self.0 + b.0, self.1 + b.1, self.2 + b.2)
    }
}
impl Sub for Point3D {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        Self(self.0 - b.0, self.1 - b.1, self.2 - b.2)
    }
}
impl Mul<f64> for Point3D {
    type Output = Self;
    fn mul(self, k: f64) -> Self {
        Self(self.0 * k, self.1 * k, self.2 * k)
    }
}
impl Div<f64> for Point3D {
    type Output = Self;
    fn div(self, k: f64) -> Self {
        Self(self.0 / k, self.1 / k, self.2 / k)
    }
}
