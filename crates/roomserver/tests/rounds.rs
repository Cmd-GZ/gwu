use std::rc::Rc;

use gwu_complex_fields::{Complex64, STEPS, Stop};
use gwu_framework::{Core, Defaults, Function, Mode, Receipt, Ruleset, SubmitError, Symbol};
use gwu_roomserver::{LocalRoom, Output, local_modules, modules};

fn complex_core() -> Core {
    Core {
        id: "fields".into(),
        modes: vec![
            Mode::new("map", "复数位移场", "anchor"),
            Mode::new("velocity", "复数速度场", "rk4"),
        ],
    }
}

fn complex_defaults() -> Defaults {
    Defaults {
        parser: Some("complex".into()),
        packs: vec![],
    }
}

fn both_fields() -> Ruleset {
    Ruleset::only(&["map", "velocity"])
}

fn check_path(shot: Receipt<Output>, id: u64, expected: impl Fn(f64) -> Complex64) {
    assert_eq!(shot.id, id);
    let path = shot.result.path;
    assert_eq!(path.stop, Stop::ParameterLimit);
    assert_eq!(path.samples.len(), STEPS + 1);
    for (n, sample) in path.samples.iter().enumerate() {
        let t = n as f64 / STEPS as f64;
        assert_eq!(sample.t, t);
        assert_eq!(sample.position, expected(t));
    }
}

fn modes<'a>(room: &'a LocalRoom<'_>) -> Vec<&'a str> {
    room.modes().map(|mode| mode.id).collect()
}

// 原双房间实验只在这里显式装配两个实例，保留四条解析解作为基准。
#[test]
fn two_instances_isolate_modes_origins_and_function_packs() {
    let modules = local_modules(include_str!("../../../examples/double.json")).unwrap();
    let mut a = modules
        .open(
            &Core {
                id: "classic".into(),
                modes: vec![Mode::new("normal", "普通实函数", "graph")],
            },
            &Defaults {
                parser: Some("real".into()),
                packs: vec![],
            },
            &Ruleset::only(&["normal"]),
            Complex64::new(1.0, 2.0),
        )
        .unwrap();
    let mut b = modules
        .open(
            &complex_core(),
            &Defaults {
                packs: vec!["local".into()],
                ..complex_defaults()
            },
            &both_fields(),
            Complex64::ZERO,
        )
        .unwrap();
    assert_eq!(modes(&a), ["normal"]);
    assert_eq!(modes(&b), ["map", "velocity"]);
    check_path(a.submit("normal", "x^2").unwrap(), 1, |t| {
        Complex64::new(1.0 + t, 2.0 + 2.0 * t + t * t)
    });
    check_path(b.submit("map", "i").unwrap(), 1, |_| Complex64::ZERO);
    check_path(b.submit("velocity", "i").unwrap(), 2, |t| Complex64::I * t);
    check_path(b.submit("velocity", "twice(i)").unwrap(), 3, |t| {
        Complex64::I * (2.0 * t)
    });
    assert!(matches!(
        a.submit("normal", "twice(x)"),
        Err(SubmitError::Parse(_))
    ));
    check_path(a.submit("normal", "x").unwrap(), 2, |t| {
        Complex64::new(1.0 + t, 2.0 + t)
    });
}

#[test]
fn same_core_independent_rules_origins_and_operation_ids() {
    let modules = modules().unwrap();
    let core = complex_core();
    let defaults = complex_defaults();
    let both = both_fields();
    let a = Complex64::new(1.0, -2.0);
    let mut first = modules.open(&core, &defaults, &both, a).unwrap();
    let mut second = modules
        .open(&core, &defaults, &both, Complex64::ZERO)
        .unwrap();
    assert_eq!(modes(&first), ["map", "velocity"]);
    check_path(first.submit("velocity", "i").unwrap(), 1, |t| {
        a + Complex64::I * t
    });

    first.start_round(&Ruleset::only(&["map"])).unwrap();
    assert_eq!(modes(&first), ["map"]);
    assert_eq!(modes(&second), ["map", "velocity"]);
    // 旧模式、实际求值器 ID、拼写错误都须在解析前拒绝，不能靠表达式绕过规则。
    for id in ["velocity", "rk4", "anchor", "other"] {
        for text in ["i", "i+"] {
            assert_eq!(
                first.submit(id, text).unwrap_err(),
                SubmitError::Unavailable(id.into())
            );
        }
    }
    check_path(first.submit("map", "i").unwrap(), 2, |_| a);
    check_path(second.submit("velocity", "i").unwrap(), 1, |t| {
        Complex64::I * t
    });
    first.start_round(&both).unwrap();
    check_path(first.submit("velocity", "1").unwrap(), 3, |t| a + t);
}

#[test]
fn failed_round_change_cannot_partially_replace_the_current_rules() {
    let modules = modules().unwrap();
    let mut room = modules
        .open(
            &complex_core(),
            &complex_defaults(),
            &Ruleset::only(&["velocity"]),
            Complex64::ZERO,
        )
        .unwrap();
    let mut bad_filter = both_fields();
    bad_filter.modes[1]
        .disabled_functions
        .push("missing".into());
    for invalid in [
        Ruleset::only(&[]),
        Ruleset::only(&["map", "map"]),
        Ruleset::only(&["map", "missing"]),
        bad_filter,
    ] {
        assert!(room.start_round(&invalid).is_err());
        assert_eq!(modes(&room), ["velocity"]);
    }
    assert!(matches!(
        room.submit("map", "i"),
        Err(SubmitError::Unavailable(_))
    ));
    check_path(room.submit("velocity", "i").unwrap(), 1, |t| {
        Complex64::I * t
    });
}

#[test]
fn function_and_spelling_filters_apply_to_both_hints_and_execution() {
    let mut modules = modules().unwrap();
    let conjugate = Function {
        id: "complex.conjugate".into(),
        arity: 1,
        symbols: vec![
            Symbol::new("conj", "conj(z)", "复共轭"),
            Symbol::new("bar", "bar(z)", "复共轭"),
        ],
        apply: Rc::new(|z: Complex64| z.conj()) as gwu_complex_fields::Unary,
    };
    modules.register_pack("extra", vec![conjugate]).unwrap();
    let mut defaults = complex_defaults();
    defaults.packs.push("extra".into());
    let core = complex_core();
    let mut rules = both_fields();
    let mut first = modules
        .open(&core, &defaults, &rules, Complex64::ZERO)
        .unwrap();
    let mut second = modules
        .open(&core, &defaults, &rules, Complex64::ZERO)
        .unwrap();
    let offers = |room: &LocalRoom<'_>, mode: &str, text: &str| {
        room.modes()
            .find(|m| m.id == mode)
            .unwrap()
            .symbols
            .iter()
            .any(|s| s.text == text)
    };

    // 同一局中，位移场仅禁用别名，速度场禁用整项函数。
    rules.modes[0].disabled_symbols.push("bar".into());
    rules.modes[1]
        .disabled_functions
        .push("complex.conjugate".into());
    first.start_round(&rules).unwrap();
    for (mode, name) in [("map", "bar"), ("velocity", "bar"), ("velocity", "conj")] {
        assert!(!offers(&first, mode, name));
        let text = format!("{name}(i)");
        assert!(matches!(
            first.submit(mode, &text),
            Err(SubmitError::Parse(_))
        ));
        assert!(offers(&second, mode, name));
        assert!(second.submit(mode, &text).is_ok());
    }
    assert!(offers(&first, "map", "conj"));
    check_path(first.submit("map", "conj(i*z)").unwrap(), 1, |t| {
        -Complex64::I * t
    });
    first.start_round(&both_fields()).unwrap();
    check_path(first.submit("velocity", "bar(i)").unwrap(), 2, |t| {
        -Complex64::I * t
    });
}
