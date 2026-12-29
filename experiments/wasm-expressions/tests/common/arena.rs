//! 轨迹差分测试专用的固定场景。
use gwu_complex_fields::{Complex64, Sample, Stop, Trajectory};
use std::collections::HashMap;

pub const ORIGIN: Complex64 = Complex64::new(-19., -3.5);
const RIGHT: f64 = 25.;
const HEIGHT: f64 = 15.;
const STEPS: usize = 512;
const MAX_SEGMENTS: usize = 8192;
const MAX_REFINEMENTS: usize = 20;
const CHORD_ERROR: f64 = 0.0005;
const PROBE: f64 = 1. - std::f64::consts::FRAC_1_SQRT_2;

fn step_t(step: usize) -> f64 {
    step as f64 / STEPS as f64
}

fn probe_t(start: f64, end: f64) -> f64 {
    start + (end - start) * PROBE
}

fn x_at(origin: Complex64, t: f64) -> f64 {
    origin.re + (RIGHT - origin.re) * t
}

// 预取网格端点和探针，额外的细分点仍按精确的 x 单独求值。
pub fn trace_batched(
    origin: Complex64,
    evaluate: impl Fn(&[f64]) -> Result<Vec<Option<f64>>, String>,
) -> Result<Trajectory, String> {
    let checked = |xs: &[f64]| {
        let values = evaluate(xs)?;
        if values.len() != xs.len() {
            return Err(format!(
                "批量求值需要 {} 个结果，收到 {} 个",
                xs.len(),
                values.len()
            ));
        }
        Ok(values)
    };

    let mut points = Vec::with_capacity(3 * STEPS + 1);
    points.push(origin.re);
    for step in 1..=STEPS {
        let (a, b) = (step_t(step - 1), step_t(step));
        points.extend([probe_t(a, b), a.midpoint(b), b].map(|t| x_at(origin, t)));
    }
    let mut coarse = HashMap::with_capacity(points.len());
    for xs in points.chunks(STEPS + 1) {
        coarse.extend(xs.iter().map(|x| x.to_bits()).zip(checked(xs)?));
    }

    // 单点补算的模块错误不能当成定义域缺口。
    let mut failure = None;
    let path = trace(origin, |x| {
        if failure.is_some() {
            return None;
        }
        if let Some(&value) = coarse.get(&x.to_bits()) {
            return value;
        }
        match checked(&[x]) {
            Ok(values) => values[0],
            Err(error) => {
                failure = Some(error);
                None
            }
        }
    });
    failure.map_or(Ok(path), Err)
}

pub fn trace(origin: Complex64, mut f: impl FnMut(f64) -> Option<f64>) -> Trajectory {
    let mut path = Trajectory {
        samples: Vec::with_capacity(STEPS + 1),
        stop: Stop::NonFinite,
    };
    let Some(base) = f(origin.re).filter(|v| v.is_finite()) else {
        return path;
    };
    path.samples.push(Sample {
        t: 0.,
        position: origin,
    });
    let mut at = |t: f64| {
        let x = x_at(origin, t);
        let y = origin.im + (f(x)? - base);
        y.is_finite().then_some(Sample {
            t,
            position: Complex64::new(x, y),
        })
    };
    path.stop = Stop::ParameterLimit;
    for step in 1..=STEPS {
        let t = step_t(step);
        let end = at(t);
        match advance(&mut path.samples, &mut at, t, end, MAX_REFINEMENTS) {
            Ok(true) => break, // 已裁到边界
            Ok(false) => (),
            Err(stop) => {
                path.stop = stop;
                break;
            }
        }
    }
    path
}

// 即使远端无定义，也要先检查左半段有没有出界。
fn advance(
    samples: &mut Vec<Sample>,
    at: &mut impl FnMut(f64) -> Option<Sample>,
    end_t: f64,
    end: Option<Sample>,
    remaining: usize,
) -> Result<bool, Stop> {
    if samples.len() > MAX_SEGMENTS {
        return Err(Stop::StepMismatch);
    }
    let last = samples.last().unwrap();
    let mut split_t = last.t.midpoint(end_t);
    let mut split = at(split_t);
    if let (Some(mid), Some(end)) = (&split, &end) {
        let (y0, y1, ym) = (last.position.im, end.position.im, mid.position.im);
        let dy = y1 - y0;
        let edge = y1.clamp(-HEIGHT, HEIGHT);
        let in_bounds = -HEIGHT..=HEIGHT;
        let small = dy.abs() <= 0.25 && in_bounds.contains(&ym);
        let tolerance = CHORD_ERROR.max(dy.abs() * 1e-12);
        if (edge != y1 || small) && (ym - y0.midpoint(y1)).abs() <= tolerance {
            // 对称 S 形和整周期正弦在中点也会穿过弦，再试一个错开的位置。
            split_t = probe_t(last.t, end_t);
            split = at(split_t);
            if split.as_ref().is_some_and(|p| {
                let y = p.position.im;
                (edge != y1 || in_bounds.contains(&y)) && (y - (y0 + dy * PROBE)).abs() <= tolerance
            }) {
                if edge == y1 {
                    samples.push(Sample {
                        t: end_t,
                        position: end.position,
                    });
                    return Ok(false);
                }
                let fraction = (edge - y0) / dy;
                if fraction > 0. {
                    let mut exit = interpolate(last, end, fraction);
                    exit.position.im = edge;
                    samples.push(exit);
                }
                return Ok(true);
            }
        }
    }
    if remaining == 0 {
        return Err(if split.is_none() || end.is_none() {
            Stop::NonFinite
        } else {
            Stop::StepMismatch
        });
    }
    if advance(samples, at, split_t, split, remaining - 1)? {
        return Ok(true);
    }
    advance(samples, at, end_t, end, remaining - 1)
}

fn interpolate(start: &Sample, end: &Sample, at: f64) -> Sample {
    Sample {
        t: start.t + (end.t - start.t) * at,
        position: start.position + (end.position - start.position) * at,
    }
}

struct Disc {
    center: Complex64,
    radius: f64,
}

const fn disc(x: f64, y: f64, radius: f64) -> Disc {
    Disc {
        center: Complex64::new(x, y),
        radius,
    }
}

const OBSTACLES: [Disc; 4] = [
    disc(-12., 6.2, 3.6),
    disc(-2., 1., 3.6),
    disc(7.5, -5.8, 3.6),
    disc(11., 11.5, 2.8),
];
const TARGET: Disc = disc(16.5, 8.6, 0.8);

// 保留直线与圆盘的真实交点，以区分终点在洞内和恰好到达洞沿。
fn interval(a: Complex64, b: Complex64, disc: &Disc) -> Option<(f64, f64)> {
    let v = b - a;
    let c = disc.center - a;
    let r2 = disc.radius * disc.radius;
    let length2 = v.norm_sqr();
    if length2 == 0. {
        return (c.norm_sqr() <= r2).then_some((f64::NEG_INFINITY, f64::INFINITY));
    }
    let center = (c * v.conj()).re / length2;
    let h2 = r2 - (c - v * center).norm_sqr();
    if h2 < 0. {
        return None;
    }
    let half = (h2 / length2).sqrt();
    let (start, end) = (center - half, center + half);
    (start <= 1. && end >= 0.).then_some((start, end))
}

#[derive(Default)]
pub struct Arena {
    holes: Vec<Disc>,
    target_hit: bool,
}

#[derive(Debug)]
pub enum Effect {
    TargetHit(Sample),
    Crater(Sample),
}

#[derive(Debug, Eq, PartialEq)]
pub enum End {
    Obstacle,
    Boundary,
}

impl Arena {
    fn first_solid(&self, a: Complex64, b: Complex64) -> Option<f64> {
        let mut solids = OBSTACLES
            .iter()
            .filter_map(|d| interval(a, b, d))
            .peekable();
        solids.peek()?;
        let mut cuts: Vec<_> = self
            .holes
            .iter()
            .filter_map(|d| interval(a, b, d))
            .collect();
        cuts.sort_unstable_by(|l, r| l.0.total_cmp(&r.0));
        // 只跳过弹坑并集覆盖的部分，重复命中才能逐步打穿障碍。
        solids
            .filter_map(|(start, end)| {
                let mut at = start.max(0.);
                for &(enter, exit) in &cuts {
                    if enter > at {
                        break;
                    }
                    at = at.max(exit);
                }
                (at <= end.min(1.)).then_some(at)
            })
            .min_by(f64::total_cmp)
    }

    pub fn resolve(&mut self, path: &mut Trajectory) -> (Vec<Effect>, Option<End>) {
        let mut effects = Vec::new();
        for (index, pair) in path.samples.windows(2).enumerate() {
            let (a, b) = (pair[0].position, pair[1].position);
            let wall = self.first_solid(a, b);
            if !self.target_hit
                && let Some((enter, _)) = interval(a, b, &TARGET)
                && enter <= wall.unwrap_or(1.)
            {
                self.target_hit = true;
                effects.push(Effect::TargetHit(interpolate(
                    &pair[0],
                    &pair[1],
                    enter.max(0.),
                )));
            }
            if let Some(at) = wall {
                let hit = interpolate(&pair[0], &pair[1], at);
                self.holes.push(Disc {
                    center: hit.position,
                    radius: 1.25,
                });
                path.samples.truncate(index + 1);
                path.samples.push(Sample {
                    t: hit.t,
                    position: hit.position,
                });
                effects.push(Effect::Crater(hit));
                return (effects, Some(End::Obstacle));
            }
        }
        (
            effects,
            (path.stop == Stop::ParameterLimit).then_some(End::Boundary),
        )
    }
}
