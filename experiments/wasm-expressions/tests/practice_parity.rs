//! 比较原生练习场和 Wasm 求值器接入同一取样、裁边和碰撞逻辑后的结果。
use gwu_complex_fields::{Complex64, Sample, Stop, Trajectory};
use gwu_framework::Ruleset;
use gwu_protocol::Effect;
use gwu_roomserver::practice::{self, Arena, ORIGIN, trace_batched};
use gwu_wasm_expressions::{Lab, Point, Sampler};
use gwu_wasm_host::Cache;
use std::path::Path;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn trace(origin: Point, f: &Sampler<'_>) -> Result<Trajectory, String> {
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

fn effect_point(effect: &Effect) -> Sample {
    match *effect {
        Effect::TargetHit { t, x, y, .. } | Effect::Crater { t, x, y, .. } => Sample {
            t,
            position: Complex64::new(x, y),
        },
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
            (Effect::TargetHit { target: i, .. }, Effect::TargetHit { target: j, .. }) => {
                assert_eq!(i, j, "{source:?}");
            }
            (Effect::Crater { radius: r, .. }, Effect::Crater { radius: s, .. }) => {
                assert_eq!(r, s, "{source:?}");
            }
            _ => panic!("{source:?} Rust={a:?}, Wasm={b:?}"),
        }
        check_point(source, &effect_point(a), &effect_point(b));
    }
}

struct Shot {
    preview_len: usize,
    path: Trajectory,
    effects: Vec<Effect>,
    end: Option<&'static str>,
}

fn paired_shots(sources: &[&str]) -> TestResult<Vec<Shot>> {
    let modules = gwu_roomserver::modules()?;
    let rules = Ruleset::only(&["normal"]);
    let origin = Point {
        x: ORIGIN.re,
        y: ORIGIN.im,
    };
    let mut native = practice::open(&modules)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lab = Lab::load_with_sampler(root, None, &mut Cache::new(), trace)?;
    let mut wasm = lab.open(&rules, origin)?;
    // 两份地图各自记录已炸出的弹坑和已移除的目标。
    let mut native_arena = Arena::default();
    let mut wasm_arena = Arena::default();
    let mut shots = Vec::new();
    for &source in sources {
        let mut expected = native
            .submit("normal", source)
            .map_err(|e| format!("Rust {source:?} 求值失败，{e}"))?
            .result;
        let mut path = wasm
            .submit("normal", source)
            .map_err(|e| format!("Wasm {source:?} 求值失败，{e}"))?
            .result
            .value;
        check_path(source, &expected, &path);
        let preview_len = path.samples.len();
        let (expected_effects, expected_end) = native_arena.resolve(&mut expected);
        let (effects, end) = wasm_arena.resolve(&mut path);
        assert_eq!(expected_end, end, "{source:?}");
        check_effects(source, &expected_effects, &effects);
        check_path(source, &expected, &path);
        shots.push(Shot {
            preview_len,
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
    let mut previous = 0.;
    for shot in &shots[..6] {
        let [Effect::Crater { t, .. }] = shot.effects.as_slice() else {
            panic!("预期弹坑，得到 {:?}", shot.effects);
        };
        assert_eq!(shot.end, Some("ObstacleHit"));
        assert!(*t > previous);
        previous = *t;
    }
    for shot in &shots[6..] {
        assert_eq!(shot.end, Some("OutOfBounds"));
        assert_eq!(shot.path.samples.last().unwrap().position.re, 25.);
    }
    assert!(shots[6].effects.is_empty());
    assert!(matches!(
        shots[7].effects.as_slice(),
        [Effect::TargetHit { .. }]
    ));
    assert!(shots[8].effects.is_empty());
    Ok(())
}

#[test]
fn steep_sigmoid_keeps_refined_samples_before_impact() -> TestResult {
    let shots = paired_shots(&["(1+(2.718281828)^(-99(x-1.5)))^(-1)"])?;
    let shot = &shots[0];
    assert!(shot.preview_len > 513);
    assert!(shot.path.samples.len() < shot.preview_len);
    assert_eq!(shot.end, Some("ObstacleHit"));
    assert!(matches!(shot.effects.as_slice(), [Effect::Crater { .. }]));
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
        assert_eq!(shot.end, Some("OutOfBounds"));
    }
    assert_eq!(top.path.samples.last().unwrap().position.im, 15.);
    assert_eq!(bottom.path.samples.last().unwrap().position.im, -15.);
    assert_eq!(right.path.samples.last().unwrap().position.re, 25.);
    Ok(())
}
