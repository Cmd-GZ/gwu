//! 比较原生实数解析器和 Wasm 求值器在同一测试场景中的轨迹与碰撞。
#[path = "common/arena.rs"]
mod arena;

use arena::{Arena, Effect, End, ORIGIN, trace, trace_batched};
use gwu_complex_fields::{Complex64, Sample, Stop, Trajectory};
use gwu_framework::Ruleset;
use gwu_roomserver::parse_real;
use gwu_wasm_expressions::{Lab, Point, Sampler};
use gwu_wasm_host::Cache;
use std::path::Path;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn wasm_trace(origin: Point, f: &Sampler<'_>) -> Result<Trajectory, String> {
    trace_batched(Complex64::new(origin.x, origin.y), |xs| {
        let points: Vec<_> = xs.iter().map(|&x| Point { x, y: origin.y }).collect();
        f.sample(&points)
    })
}

fn check_point(source: &str, expected: &Sample, actual: &Sample) {
    assert!(
        (expected.t - actual.t).abs() < 1e-12
            && (expected.position - actual.position).norm() < 1e-11,
        "{source:?} Rust={expected:?}, Wasm={actual:?}"
    );
}

fn check_path(source: &str, expected: &Trajectory, actual: &Trajectory) {
    assert_eq!(expected.stop, actual.stop, "{source:?}");
    assert_eq!(expected.samples.len(), actual.samples.len(), "{source:?}");
    for (a, b) in expected.samples.iter().zip(&actual.samples) {
        check_point(source, a, b);
    }
}

fn check_effects(source: &str, expected: &[Effect], actual: &[Effect]) {
    assert_eq!(
        expected.len(),
        actual.len(),
        "{source:?} {expected:?} {actual:?}"
    );
    for (a, b) in expected.iter().zip(actual) {
        match (a, b) {
            (Effect::TargetHit(p), Effect::TargetHit(q))
            | (Effect::Crater(p), Effect::Crater(q)) => {
                check_point(source, p, q);
            }
            _ => panic!("{source:?} Rust={a:?}, Wasm={b:?}"),
        }
    }
}

struct Shot {
    full_len: usize,
    path: Trajectory,
    effects: Vec<Effect>,
    end: Option<End>,
}

fn paired_shots(sources: &[&str]) -> TestResult<Vec<Shot>> {
    let rules = Ruleset::only(&["normal"]);
    let origin = Point {
        x: ORIGIN.re,
        y: ORIGIN.im,
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lab = Lab::load_with_sampler(root, None, &mut Cache::new(), wasm_trace)?;
    let mut wasm = lab.open(&rules, origin)?;
    // 两份地图各自记录已炸出的弹坑和已移除的目标。
    let mut native_arena = Arena::default();
    let mut wasm_arena = Arena::default();
    let mut shots = Vec::new();
    for &source in sources {
        let mut expected = trace(ORIGIN, parse_real(source)?);
        let mut path = wasm
            .submit("normal", source)
            .map_err(|e| format!("Wasm {source:?} 求值失败，{e}"))?
            .result
            .value;
        check_path(source, &expected, &path);
        let full_len = path.samples.len();
        let (expected_effects, expected_end) = native_arena.resolve(&mut expected);
        let (effects, end) = wasm_arena.resolve(&mut path);
        assert_eq!(expected_end, end, "{source:?}");
        check_effects(source, &expected_effects, &effects);
        check_path(source, &expected, &path);
        shots.push(Shot {
            full_len,
            path,
            effects,
            end,
        });
    }
    Ok(shots)
}

#[test]
fn successive_craters_open_a_tunnel_and_the_sine_hits_only_once() -> TestResult {
    let sine = "0.2*x - 6.2*sin(0.115*(x + 19))";
    let mut sources = vec!["0.25x"; 7];
    sources.extend([sine, sine]);
    let shots = paired_shots(&sources)?;
    let mut previous: Option<&Sample> = None;
    for shot in &shots[..6] {
        let [Effect::Crater(hit)] = shot.effects.as_slice() else {
            panic!("预期弹坑，得到 {:?}", shot.effects);
        };
        assert_eq!(shot.end, Some(End::Obstacle));
        check_point("0.25x", hit, shot.path.samples.last().unwrap());
        if let Some(last) = previous {
            assert!(hit.t > last.t);
            assert!(((hit.position - last.position).norm() - 1.25).abs() < 1e-11);
        }
        previous = Some(hit);
    }
    for shot in &shots[6..] {
        assert_eq!(shot.end, Some(End::Boundary));
        assert_eq!(shot.path.samples.last().unwrap().position.re, 25.);
    }
    assert!(shots[6].effects.is_empty());
    let [Effect::TargetHit(hit)] = shots[7].effects.as_slice() else {
        panic!("预期命中目标，得到 {:?}", shots[7].effects);
    };
    assert!(((hit.position - Complex64::new(16.5, 8.6)).norm() - 0.8).abs() < 1e-11);
    assert!(shots[8].effects.is_empty());
    Ok(())
}

#[test]
fn steep_sigmoid_keeps_refined_samples_before_impact() -> TestResult {
    let shots = paired_shots(&["(1+(2.718281828)^(-99(x-1.5)))^(-1)"])?;
    let shot = &shots[0];
    assert!(shot.full_len > 513);
    assert!(shot.path.samples.len() < shot.full_len);
    assert_eq!(shot.end, Some(End::Obstacle));
    assert!(matches!(shot.effects.as_slice(), [Effect::Crater(_)]));
    let exit = shot.path.samples.last().unwrap().position;
    assert_eq!(exit.im, -2.5);
    let entry_x = 7.5 - (3.6_f64.powi(2) - (exit.im + 5.8).powi(2)).sqrt();
    assert!((exit.re - entry_x).abs() < 1e-11);
    Ok(())
}

#[test]
fn domain_errors_and_refinement_limits_are_distinct_from_boundary_clipping() -> TestResult {
    let shots = paired_shots(&[
        "1/(x+19)",
        // 初始网格的第 32 步恰好遇到 0/0，此前始终等于 1。
        "(x+16.25)/(x+16.25)",
        // 起点有定义，但首段细分到上限时高度差仍接近 1。
        "(x+19)^.001",
        "1000*x",
        "x^2/1",
        "2^(x/8)",
    ])?;
    let [launch, gap, steep, top, bottom, right] = shots.as_slice() else {
        unreachable!()
    };
    for shot in [launch, gap] {
        assert_eq!(shot.path.stop, Stop::NonFinite);
        assert_eq!(shot.end, None);
    }
    assert!(launch.path.samples.is_empty());
    assert!(gap.path.samples.last().unwrap().position.re < -16.25);
    assert_eq!(steep.path.stop, Stop::StepMismatch);
    assert_eq!(steep.end, None);
    assert_eq!(steep.path.samples.len(), 1);
    for shot in [top, bottom, right] {
        assert_eq!(shot.path.stop, Stop::ParameterLimit);
        assert_eq!(shot.end, Some(End::Boundary));
    }
    assert_eq!(top.path.samples.last().unwrap().position.im, 15.);
    assert_eq!(bottom.path.samples.last().unwrap().position.im, -15.);
    assert_eq!(right.path.samples.last().unwrap().position.re, 25.);
    Ok(())
}

#[test]
fn off_center_probe_detects_a_full_period_inside_one_grid_cell() -> TestResult {
    // 相邻网格点和中点的函数值都接近零，首个波峰却已超出上边界。
    let omega = std::f64::consts::TAU * 512. / 44.;
    let path = trace_batched(ORIGIN, |xs| {
        Ok(xs
            .iter()
            .map(|x| Some(30. * (omega * (x - ORIGIN.re)).sin()))
            .collect())
    })?;
    let exit = path.samples.last().unwrap().position;
    let crossing = ORIGIN.re + (18.5_f64 / 30.).asin() / omega;
    assert_eq!(path.stop, Stop::ParameterLimit);
    assert_eq!(exit.im, 15.);
    assert!((exit.re - crossing).abs() < 1e-6);
    Ok(())
}

#[test]
fn refinement_respects_the_segment_budget_and_propagates_sampling_errors() {
    let path = trace(ORIGIN, |x| Some((100. * x).sin()));
    assert_eq!(path.stop, Stop::StepMismatch);
    assert_eq!(path.samples.len(), 8193);
    let error = trace_batched(ORIGIN, |xs| {
        assert!((1..=513).contains(&xs.len()));
        if xs.len() == 1 {
            return Err("细分求值失败".into());
        }
        Ok(xs.iter().map(|x| Some(x * x)).collect())
    })
    .unwrap_err();
    assert_eq!(error, "细分求值失败");
}
