use std::rc::Rc;

use gwu_complex_fields::{Complex64, STEPS, Stop, Trajectory};
use gwu_framework::{Function, Receipt, Ruleset, SubmitError, Symbol};
use gwu_roomserver::{LocalRoom, both_fields, complex_core, complex_defaults, modules};

fn check_line(shot: Receipt<Trajectory>, id: u64, start: Complex64, slope: Complex64) {
    assert_eq!(shot.id, id);
    assert_eq!(shot.result.stop, Stop::ParameterLimit);
    assert_eq!(shot.result.samples.len(), STEPS + 1);
    for (n, sample) in shot.result.samples.iter().enumerate() {
        let t = n as f64 / STEPS as f64;
        assert_eq!(sample.t, t);
        assert_eq!(sample.position, start + t * slope);
    }
}

fn modes<'a>(room: &'a LocalRoom<'_>) -> Vec<&'a str> {
    room.modes().map(|mode| mode.id).collect()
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
    check_line(first.submit("velocity", "i").unwrap(), 1, a, Complex64::I);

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
    check_line(first.submit("map", "i").unwrap(), 2, a, Complex64::ZERO);
    check_line(
        second.submit("velocity", "i").unwrap(),
        1,
        Complex64::ZERO,
        Complex64::I,
    );
    first.start_round(&both).unwrap();
    check_line(first.submit("velocity", "1").unwrap(), 3, a, Complex64::ONE);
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
    check_line(
        room.submit("velocity", "i").unwrap(),
        1,
        Complex64::ZERO,
        Complex64::I,
    );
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
    check_line(
        first.submit("map", "conj(i*z)").unwrap(),
        1,
        Complex64::ZERO,
        -Complex64::I,
    );
    first.start_round(&both_fields()).unwrap();
    check_line(
        first.submit("velocity", "bar(i)").unwrap(),
        2,
        Complex64::ZERO,
        -Complex64::I,
    );
}
