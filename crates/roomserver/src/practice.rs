//! 本地练习场。房间在世界坐标中记录地形、命中时刻与可穿过的弹坑。
//! 演示题来自作者的数学动画，直线会撞到圆盘，正弦曲线可以绕过圆盘。
use gwu_complex_fields::{Complex64, Sample, Stop, Trajectory};
use gwu_framework::{Core, Defaults, Mode, Ruleset};
use gwu_protocol::{Disc, Effect, Plot};
use std::{cell::OnceCell, collections::HashMap};

use crate::{LocalRoom, Modules};

pub const NAME: &str = "练习场";
pub const ORIGIN: Complex64 = Complex64::new(-19.0, -3.5);
const BOUNDS: [f64; 4] = [-25.0, 25.0, -15.0, 15.0];
const STEPS: usize = 512;
const MAX_SEGMENTS: usize = 8192;
const MAX_REFINEMENTS: usize = 20;
const CHORD_ERROR: f64 = 0.0005;
const PROBE: f64 = 1. - std::f64::consts::FRAC_1_SQRT_2;
const CRATER_RADIUS: f64 = 1.25;

pub fn open<O>(modules: &Modules<O>) -> Result<LocalRoom<'_, O>, String> {
    modules.open(
        &Core {
            id: "practice".into(),
            modes: vec![Mode::new("normal", "普通实函数", "range")],
        },
        &Defaults {
            parser: Some("practice".into()),
            packs: vec![],
        },
        &Ruleset::only(&["normal"]),
        ORIGIN,
    )
}

fn disc(kind: &str, x: f64, y: f64, radius: f64, label: &str) -> Disc {
    Disc {
        kind: kind.into(),
        x,
        y,
        radius,
        label: label.into(),
    }
}

/// 对象排在弹坑之前。命中目标时移除对应下标，弹坑只追加。
pub struct Arena {
    objects: Vec<Disc>,
    holes: Vec<Disc>,
}

impl Default for Arena {
    fn default() -> Self {
        Self {
            objects: vec![
                disc("obstacle", -12.0, 6.2, 3.6, ""),
                disc("obstacle", -2.0, 1.0, 3.6, ""),
                disc("obstacle", 7.5, -5.8, 3.6, ""),
                disc("obstacle", 11.0, 11.5, 2.8, ""),
                disc("target", 16.5, 8.6, 0.8, "Enemy"),
                disc("origin", ORIGIN.re, ORIGIN.im, 0.8, "You"),
            ],
            holes: Vec::new(),
        }
    }
}

impl Arena {
    pub fn plot(&self) -> Plot {
        Plot {
            notation: "f(x)".into(),
            bounds: BOUNDS,
            world: Some(BOUNDS),
            examples: vec![
                "0.2*x - 6.2*sin(0.115*(x + 19))".into(),
                "0.25*x".into(),
                "0.018*(x + 10)^2".into(),
                "(1+e^(-99(x-1.5)))^(-1)".into(),
            ],
            discs: self.objects.iter().chain(&self.holes).cloned().collect(),
            can_reset: true,
        }
    }
}

fn step_t(step: usize) -> f64 {
    step as f64 / STEPS as f64
}

fn probe_t(start: f64, end: f64) -> f64 {
    start + (end - start) * PROBE
}

fn x_at(origin: Complex64, t: f64) -> f64 {
    origin.re + (BOUNDS[1] - origin.re) * t
}

/// 批量求值器按输入顺序返回每个 x 的函数值，未定义或非有限值视为缺失。
/// 只预取初始网格上的候选点。是否接受、细分或裁边，仍由原生轨迹逻辑决定。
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
    // 仅复用二进制完全相同的横坐标，不能用相邻粗网格点代替细分位置。
    let mut coarse = HashMap::with_capacity(points.len());
    for xs in points.chunks(513) {
        coarse.extend(xs.iter().map(|x| x.to_bits()).zip(checked(xs)?));
    }

    // trace 只区分有值与无值。单点补算失败后停止回调，丢弃整条轨迹并返回原错。
    let failure = OnceCell::new();
    let path = trace(origin, |x| {
        if failure.get().is_some() {
            return None;
        }
        let value = match coarse.get(&x.to_bits()) {
            Some(&value) => value,
            None => match checked(&[x]) {
                Ok(values) => values[0],
                Err(error) => {
                    failure.get_or_init(|| error);
                    return None;
                }
            },
        };
        value.filter(|y| y.is_finite())
    });
    failure.into_inner().map_or(Ok(path), Err)
}

/// 从发射点向右前进。以 512 等分为起点，在世界坐标中检查弦与曲线的偏差。
pub fn trace(origin: Complex64, f: impl Fn(f64) -> Option<f64>) -> Trajectory {
    let mut path = Trajectory {
        samples: Vec::with_capacity(STEPS + 1),
        stop: Stop::NonFinite,
    };
    let Some(base) = f(origin.re) else {
        return path;
    };
    path.samples.push(Sample {
        t: 0.,
        position: origin,
    });
    let at = |t: f64| {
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
        match advance(&mut path.samples, &at, t, at(t), MAX_REFINEMENTS) {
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

/// 先推进左段，再推进右段。即使终点溢出，也有机会先取到出界点。
fn advance(
    samples: &mut Vec<Sample>,
    at: &impl Fn(f64) -> Option<Sample>,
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
        let edge = y1.clamp(BOUNDS[2], BOUNDS[3]);
        let in_bounds = BOUNDS[2]..=BOUNDS[3];
        let small = dy.abs() <= 0.25 && in_bounds.contains(&ym);
        // 极陡直线的远端可能超出地图许多个数量级，容许浮点舍入误差。
        let tolerance = CHORD_ERROR.max(dy.abs() * 1e-12);
        if (edge != y1 || small) && (ym - y0.midpoint(y1)).abs() <= tolerance {
            // 对称 S 形和整周期正弦在中点也会穿过弦。接受直线或裁边前，
            // 再检查一个与等分网格错开的位置。若失败，保留该点继续细分。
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

/// 直线 a + s(b-a) 落在圆盘中的参数区间。只返回与 [0,1] 相交的区间。
/// 保留真实出口，才能区分“本段终点就在洞沿”和“本段终点仍在洞内”。
fn interval(a: Complex64, b: Complex64, disc: &Disc) -> Option<(f64, f64)> {
    let v = b - a;
    let c = Complex64::new(disc.x, disc.y) - a;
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

impl Arena {
    /// 在障碍覆盖的区间里减去所有弹坑的并集。只跳过旧坑内的部分，
    /// 连续沿同一路线发射时，下一次碰撞发生在坑的另一侧。
    fn first_solid(&self, a: Complex64, b: Complex64) -> Option<f64> {
        let mut solids = self
            .objects
            .iter()
            .filter(|d| d.kind == "obstacle")
            .filter_map(|d| interval(a, b, d))
            .peekable();
        solids.peek()?;
        let mut cuts: Vec<_> = self
            .holes
            .iter()
            .filter_map(|d| interval(a, b, d))
            .collect();
        cuts.sort_unstable_by(|l, r| l.0.total_cmp(&r.0));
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

    /// 目标只产生事件。实心地形才截断本段，之后的点与事件全部舍弃。
    pub fn resolve(&mut self, path: &mut Trajectory) -> (Vec<Effect>, Option<&'static str>) {
        let mut effects = Vec::new();
        for (index, pair) in path.samples.windows(2).enumerate() {
            let (a, b) = (pair[0].position, pair[1].position);
            let wall = self.first_solid(a, b);
            while let Some((target, at)) = self
                .objects
                .iter()
                .enumerate()
                .filter(|(_, d)| d.kind == "target")
                .filter_map(|(i, d)| interval(a, b, d).map(|(near, _)| (i, near.max(0.))))
                .filter(|(_, at)| *at <= wall.unwrap_or(1.))
                .min_by(|l, r| l.1.total_cmp(&r.1))
            {
                let hit = interpolate(&pair[0], &pair[1], at);
                self.objects.remove(target);
                effects.push(Effect::TargetHit {
                    t: hit.t,
                    x: hit.position.re,
                    y: hit.position.im,
                    target,
                });
            }
            if let Some(at) = wall {
                let hit = interpolate(&pair[0], &pair[1], at);
                let (x, y) = (hit.position.re, hit.position.im);
                self.holes.push(disc("hole", x, y, CRATER_RADIUS, ""));
                effects.push(Effect::Crater {
                    t: hit.t,
                    x,
                    y,
                    radius: CRATER_RADIUS,
                });
                path.samples.truncate(index + 1);
                path.samples.push(hit);
                return (effects, Some("ObstacleHit"));
            }
        }
        (
            effects,
            (path.stop == Stop::ParameterLimit).then_some("OutOfBounds"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batched_trace_matches_native_points_and_stops() {
        let compare = |f: fn(f64) -> f64| {
            let calls = std::cell::Cell::new(0);
            let actual = trace_batched(ORIGIN, |xs| {
                assert!((1..=513).contains(&xs.len()));
                calls.set(calls.get() + 1);
                Ok(xs.iter().map(|&x| Some(f(x))).collect())
            })
            .unwrap();
            let expected = trace(ORIGIN, |x| Some(f(x)).filter(|y| y.is_finite()));
            assert_eq!(actual.stop, expected.stop);
            let bits = |s: &Sample| {
                (
                    s.t.to_bits(),
                    s.position.re.to_bits(),
                    s.position.im.to_bits(),
                )
            };
            assert!(
                actual
                    .samples
                    .iter()
                    .map(bits)
                    .eq(expected.samples.iter().map(bits))
            );
            calls.get()
        };
        assert_eq!(compare(|x| 0.2 * x - 6.2 * (0.115 * (x + 19.)).sin()), 3);
        assert!(compare(|x| 20. / (1. + (-500. * (x - 1.49609375)).exp())) > 3);
        compare(|x| if x > -18.98 { f64::NAN } else { 0. });
        compare(|_| f64::INFINITY);
    }

    #[test]
    fn batched_trace_rejects_bad_counts_and_propagates_refinement_errors() {
        assert!(trace_batched(ORIGIN, |_| Ok(vec![])).is_err());
        for failure in [Ok(vec![None, None]), Err("细分求值失败".into())] {
            let error = trace_batched(ORIGIN, |xs| {
                if xs.len() == 1 {
                    return failure.clone();
                }
                Ok(xs.iter().map(|x| Some(x * x)).collect())
            })
            .unwrap_err();
            if let Err(reason) = failure {
                assert_eq!(error, reason);
            }
        }
    }

    #[test]
    fn refinement_has_a_budget_and_never_spans_an_undefined_midpoint() {
        let oscillating = trace(ORIGIN, |x| Some((100. * x).sin()));
        assert_eq!(oscillating.stop, Stop::StepMismatch);
        assert_eq!(oscillating.samples.len(), MAX_SEGMENTS + 1);
        let gap = ORIGIN.re + (BOUNDS[1] - ORIGIN.re) / (2 * STEPS) as f64;
        let path = trace(ORIGIN, |x| (x != gap).then_some(0.));
        assert_eq!(path.stop, Stop::NonFinite);
        assert!(path.samples.last().unwrap().position.re < gap);
        let clipped = trace(ORIGIN, |x| (x < gap).then_some(1000. * x));
        assert_eq!(clipped.stop, Stop::ParameterLimit);
        assert_eq!(clipped.samples.last().unwrap().position.im, BOUNDS[3]);
    }

    #[test]
    fn symmetric_sigmoid_is_refined_before_clipping_to_the_top() {
        let center = 1.49609375; // 恰好在初始区间中点
        let path = trace(ORIGIN, |x| Some(20. / (1. + (-500. * (x - center)).exp())));
        let exit = path.samples.last().unwrap().position;
        let expected = center + (18.5_f64 / 1.5).ln() / 500.;
        assert_eq!(path.stop, Stop::ParameterLimit);
        assert_eq!(exit.im, BOUNDS[3]);
        assert!((exit.re - expected).abs() < 1e-6, "{exit:?}");
    }

    #[test]
    fn whole_sine_periods_per_step_exit_before_hitting_terrain() {
        for periods in [1., 2.] {
            let omega = periods * 256. * std::f64::consts::PI / 11.;
            let mut path = trace(ORIGIN, |x| Some(30. * (omega * (x - ORIGIN.re)).sin()));
            let expected = ORIGIN.re + (18.5_f64 / 30.).asin() / omega;
            let exit = path.samples.last().unwrap().position;
            assert_eq!(exit.im, BOUNDS[3]);
            assert!((exit.re - expected).abs() < 1e-6, "{exit:?}");
            let mut arena = Arena::default();
            assert_eq!(arena.resolve(&mut path), (vec![], Some("OutOfBounds")));
            assert!(arena.holes.is_empty());
        }
    }

    #[test]
    fn very_steep_lines_can_still_be_clipped_in_one_step() {
        for (slope, edge) in [(1e14, BOUNDS[3]), (-1e14, BOUNDS[2])] {
            let path = trace(ORIGIN, |x| Some(slope * x));
            assert_eq!(path.stop, Stop::ParameterLimit);
            assert_eq!(path.samples.len(), 2);
            let exit = &path.samples[1];
            assert_eq!(exit.position.im, edge);
            assert!((exit.t * (BOUNDS[1] - ORIGIN.re) * slope + ORIGIN.im - edge).abs() < 1e-10);
        }
    }

    #[test]
    fn crossing_tangent_and_miss() {
        let circle = disc("target", 0., 0., 1., "");
        let horizontal = |y| interval(Complex64::new(-2., y), Complex64::new(2., y), &circle);
        assert_eq!(horizontal(0.), Some((0.25, 0.75)));
        assert_eq!(horizontal(1.), Some((0.5, 0.5)));
        assert_eq!(horizontal(1.01), None);
    }

    #[test]
    fn overlapping_cuts_in_any_order_can_remove_a_whole_segment() {
        let mut arena = Arena {
            objects: vec![disc("obstacle", 0., 0., 3., "")],
            holes: vec![
                disc("hole", -1., 0., 1.5, ""),
                disc("hole", -3., 0., 1.5, ""),
            ],
        };
        let point = |x| Complex64::new(x, 0.);
        assert_eq!(arena.first_solid(point(-4.), point(4.)), Some(4.5 / 8.));
        arena.holes.reverse();
        assert_eq!(arena.first_solid(point(-4.), point(4.)), Some(4.5 / 8.));
        assert_eq!(arena.first_solid(point(-1.), point(0.)), None);
        assert_eq!(arena.first_solid(point(1.), point(2.)), Some(0.));
        arena.holes.push(disc("hole", 1.5, 0., 2., ""));
        assert_eq!(arena.first_solid(point(-4.), point(4.)), None);
    }

    #[test]
    fn hits_in_one_segment_are_ordered_and_occluded_by_the_wall() {
        let mut arena = Arena {
            objects: vec![
                disc("target", 4., 0., 0.5, "hidden"),
                disc("target", 0., 0., 0.5, "second"),
                disc("obstacle", 2., 0., 0.5, ""),
                disc("target", -2., 0., 0.5, "first"),
            ],
            holes: vec![],
        };
        let mut path = Trajectory {
            samples: vec![
                Sample {
                    t: 0.,
                    position: Complex64::new(-4., 0.),
                },
                Sample {
                    t: 1.,
                    position: Complex64::new(6., 0.),
                },
            ],
            stop: Stop::ParameterLimit,
        };
        let (effects, stop) = arena.resolve(&mut path);
        assert_eq!(stop, Some("ObstacleHit"));
        let [
            Effect::TargetHit {
                target: 3,
                x: first,
                ..
            },
            Effect::TargetHit {
                target: 1,
                x: second,
                ..
            },
            Effect::Crater { x: last, .. },
        ] = effects.as_slice()
        else {
            panic!("错误的命中顺序 {effects:?}")
        };
        assert!((first + 2.5).abs() < 1e-12 && (second + 0.5).abs() < 1e-12);
        assert!((last - 1.5).abs() < 1e-12);
        assert_eq!(path.samples.last().unwrap().position.re, *last);
        assert_eq!(arena.objects[0].label, "hidden");
        assert_eq!(arena.holes.len(), 1);
    }
}
