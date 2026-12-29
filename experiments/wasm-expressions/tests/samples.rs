use gwu_complex_fields::{Complex64, Stop};
use gwu_framework::{Core, Defaults, Mode, Ruleset, SubmitError};
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;
use std::path::Path;

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn opening_a_room_checks_the_entire_point_list() -> Result {
    let lab = Lab::load_samples(root(), None, &mut Cache::new())?;
    let rules = Ruleset::only(&["normal"]);
    let p = Point { x: 1., y: 2. };
    for points in [
        vec![],
        vec![p; 514],
        vec![p, Point { x: f64::NAN, ..p }],
        vec![
            p,
            Point {
                y: f64::INFINITY,
                ..p
            },
            p,
        ],
    ] {
        assert!(lab.open(&rules, points).is_err());
    }
    let room = lab.open(&rules, vec![p])?;
    assert_eq!(room.evaluate("normal", "x")?.value, [Some(1.)]);
    Ok(())
}

#[test]
fn batch_preserves_scalar_postfix_values_and_point_order() -> Result {
    let mut cache = Cache::new();
    let scalar = Lab::load(root(), None, &mut cache)?;
    let batch = Lab::load_samples(root(), None, &mut cache)?;
    let rules = Ruleset::only(&["normal", "lab"]);
    let points = [
        Point { x: -19., y: 4. },
        Point { x: 1.5, y: -2. },
        Point { x: 1.51, y: 0. },
        Point { x: 25., y: 7. },
        Point { x: 1.5, y: 3. },
    ];
    let room = batch.open(&rules, points.to_vec())?;
    for (mode, source) in [
        ("normal", "x^2/1"),
        ("normal", "1-.5(x-1)"),
        ("normal", "(1+(2.718281828)^(-99(x-1.5)))^(-1)"),
        ("lab", "blend(x,y,.25)"),
    ] {
        let answer = room.evaluate(mode, source)?;
        assert_eq!(answer.value.len(), points.len());
        for (point, value) in points.into_iter().zip(answer.value) {
            let single = scalar.open(&rules, point)?.evaluate(mode, source)?;
            assert_eq!(answer.sites, single.sites);
            assert_eq!(answer.postfix, single.postfix, "{source}");
            assert_eq!(value, Some(single.value), "{source} {point:?}");
        }
    }
    Ok(())
}

#[test]
fn a_pole_only_invalidates_one_sample_and_round_rules_are_local() -> Result {
    let lab = Lab::load_samples(root(), None, &mut Cache::new())?;
    let rules = Ruleset::only(&["lab"]);
    let points = [-1., 0., 2.].map(|x| Point { x, y: 4. });
    let mut a = lab.open(&rules, points.to_vec())?;
    let b = lab.open(&rules, points.to_vec())?;
    assert_eq!(
        a.evaluate("lab", "1/x")?.value,
        [Some(-1.), None, Some(0.5)]
    );
    let first = a.submit("lab", "1+y/x")?;
    assert_eq!(first.id, 1);
    assert_eq!(first.result.value, [Some(-3.), None, Some(3.)]);
    let mut limited = rules.clone();
    limited.modes[0].disabled_functions.push("lab.blend".into());
    a.start_round(&limited)?;
    let source = "blend(x,y,.5)";
    assert!(matches!(
        a.submit("lab", source),
        Err(SubmitError::Parse(_))
    ));
    let other = b.evaluate("lab", source)?;
    assert_eq!(other.value, [Some(1.5), Some(2.), Some(3.)]);
    a.start_round(&rules)?;
    let second = a.submit("lab", source)?;
    assert_eq!(second.id, 2);
    assert_eq!(second.result.value, other.value);
    Ok(())
}

#[test]
fn long_programs_preserve_point_order_and_poles_across_batch_boundaries() -> Result {
    let lab = Lab::load_samples(root(), None, &mut Cache::new())?;
    let points: Vec<_> = (0..513)
        .map(|i| Point {
            x: f64::from(i) / 512. - 0.5,
            y: 0.,
        })
        .collect();
    let room = lab.open(&Ruleset::only(&["normal"]), points.clone())?;
    let product = room.evaluate("normal", &"x".repeat(256))?;
    let reciprocal = room.evaluate("normal", &format!("1/x{}", "^1".repeat(126)))?;
    for (i, point) in points.iter().enumerate() {
        assert!((product.value[i].unwrap() - point.x.powi(256)).abs() < 1e-85);
        let expected = if point.x == 0. {
            None
        } else {
            Some(1. / point.x)
        };
        assert_eq!(reciprocal.value[i], expected, "第 {i} 点");
    }
    Ok(())
}

#[test]
fn full_batch_matches_all_513_samples_from_the_native_practice_room() -> Result {
    let modules = gwu_roomserver::modules()?;
    let rules = Ruleset::only(&["normal"]);
    let origin = Complex64::new(-19., -3.5);
    let native = modules.open(
        &Core {
            id: "practice".into(),
            modes: vec![Mode::new("normal", "普通实函数", "range")],
        },
        &Defaults {
            parser: Some("practice".into()),
            packs: vec![],
        },
        &rules,
        origin,
    )?;
    let source = "0.2*x - 6.2*sin(0.115*(x + 19))";
    let path = native.evaluate("normal", source)?;
    // 这条曲线无需额外细分。确认到达右边界，排除由裁边插值得出的末点。
    assert_eq!(path.stop, Stop::ParameterLimit);
    assert_eq!(path.samples.len(), 513);
    assert_eq!(path.samples.last().unwrap().position.re, 25.);
    let points = path
        .samples
        .iter()
        .map(|s| Point {
            x: s.position.re,
            y: 0.,
        })
        .collect();
    let lab = Lab::load_samples(root(), None, &mut Cache::new())?;
    let values = lab.open(&rules, points)?.evaluate("normal", source)?.value;
    assert_eq!(values.len(), path.samples.len());
    let base = values[0].unwrap();
    for (sample, value) in path.samples.iter().zip(values) {
        let y = origin.im + (value.unwrap() - base);
        assert!(
            (sample.position.im - y).abs() < 1e-12,
            "Rust={sample:?}, Wasm y={y}"
        );
    }
    Ok(())
}
