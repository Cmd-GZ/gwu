//! 固定参数网格，便于两种求值器在相同的 t 上与解析解比较。

use num_complex::Complex64;

/// 将参数区间 [0, 1] 等分为 128 步，包含起点时共 129 个样本。
pub const STEPS: usize = 128;
const DT: f64 = 1.0 / STEPS as f64;
const STEP_TOLERANCE: f64 = 1e-8;

#[derive(Debug)]
pub struct Sample {
    pub t: f64,
    pub position: Complex64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    /// 已包含所选参数区间的终点。固定网格中为 t = 1，练习场还会按边界裁剪。
    ParameterLimit,
    /// 初值、映射或积分中间结果出现 NaN 或无穷大。
    NonFinite,
    /// 整步与半步的偏差超过容差，或在采样预算内无法完成细分。
    StepMismatch,
}

#[derive(Debug)]
pub struct Trajectory {
    /// 按 t 递增保留已接受的点。起点校正失败时为空。
    pub samples: Vec<Sample>,
    pub stop: Stop,
}

/// 将水平射线 a + t 送入映射，再把起点平移回 a。
pub fn displacement(a: Complex64, field: impl Fn(Complex64) -> Complex64) -> Trajectory {
    let anchor = match finite(a).and_then(|z| finite(field(z))) {
        Ok(anchor) => anchor,
        Err(stop) => {
            return Trajectory {
                samples: Vec::new(),
                stop,
            };
        }
    };
    // 先做差，常量映射即使取值很大也能保留发射点。
    sample(a, |_, t| finite(a + (field(a + t) - anchor)))
}

/// 求解 Z' = V(Z)。从同一起点分别试走一个整步和两个半步。
pub fn velocity(a: Complex64, field: impl Fn(Complex64) -> Complex64) -> Trajectory {
    sample(a, |z, _| {
        let full = rk4(&field, z, DT)?;
        let mid = rk4(&field, z, DT / 2.0)?;
        let refined = rk4(&field, mid, DT / 2.0)?;
        // 先缩放再求模，避免两个有限分量的模溢出，使局部误差检查失效。
        let tolerance = (refined * STEP_TOLERANCE).norm().max(STEP_TOLERANCE);
        if (full - refined).norm() > tolerance {
            return Err(Stop::StepMismatch);
        }
        Ok(refined)
    })
}

fn rk4(field: &impl Fn(Complex64) -> Complex64, z: Complex64, h: f64) -> Result<Complex64, Stop> {
    let k1 = field(z) * h;
    let k2 = field(finite(z + k1 * 0.5)?) * h;
    let k3 = field(finite(z + k2 * 0.5)?) * h;
    let k4 = field(finite(z + k3)?) * h;
    finite(z + (k1 + 2.0 * k2 + 2.0 * k3 + k4) / 6.0)
}

fn finite(z: Complex64) -> Result<Complex64, Stop> {
    z.is_finite().then_some(z).ok_or(Stop::NonFinite)
}

fn sample(
    origin: Complex64,
    advance: impl Fn(Complex64, f64) -> Result<Complex64, Stop>,
) -> Trajectory {
    let mut samples = Vec::with_capacity(STEPS + 1);
    let mut position = origin;
    // 按参数推进。相邻坐标重合时也会结束，折返或自交时保留原顺序。
    for step in 0..=STEPS {
        let t = step as f64 * DT;
        let next = if step == 0 {
            finite(origin)
        } else {
            advance(position, t)
        };
        position = match next {
            Ok(z) => z,
            Err(stop) => return Trajectory { samples, stop },
        };
        samples.push(Sample { t, position });
    }
    Trajectory {
        samples,
        stop: Stop::ParameterLimit,
    }
}
