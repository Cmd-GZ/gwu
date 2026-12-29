use std::rc::Rc;

use gwu_complex_fields::{Complex64, STEPS, Stop};
use gwu_expressions::{Defaults, EvalError, Function, Mode, Plan, Ruleset, Symbol};
use gwu_local::{LocalPipelines, Output, local_modules, modules};

fn complex_plan() -> Plan {
    Plan {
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

fn check_path(output: Output, expected: impl Fn(f64) -> Complex64) {
    let path = output.path;
    assert_eq!(path.stop, Stop::ParameterLimit);
    assert_eq!(path.samples.len(), STEPS + 1);
    for (n, sample) in path.samples.iter().enumerate() {
        let t = n as f64 / STEPS as f64;
        assert_eq!(sample.t, t);
        assert_eq!(sample.position, expected(t));
    }
}

fn modes<'a>(pipelines: &'a LocalPipelines<'_>) -> Vec<&'a str> {
    pipelines.modes().map(|mode| mode.id).collect()
}

// 原双房间实验的四条解析解只需要独立绑定两组表达式管线。
#[test]
fn two_instances_isolate_modes_origins_and_function_packs() {
    let modules = local_modules(Some(include_str!("../../inputs/double.json"))).unwrap();
    let a = modules
        .bind(
            &Plan {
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
    let b = modules
        .bind(
            &complex_plan(),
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
    check_path(a.evaluate("normal", "x^2").unwrap(), |t| {
        Complex64::new(1.0 + t, 2.0 + 2.0 * t + t * t)
    });
    check_path(b.evaluate("map", "i").unwrap(), |_| Complex64::ZERO);
    check_path(b.evaluate("velocity", "i").unwrap(), |t| Complex64::I * t);
    check_path(b.evaluate("velocity", "twice(i)").unwrap(), |t| {
        Complex64::I * (2.0 * t)
    });
    assert!(matches!(
        a.evaluate("normal", "twice(x)"),
        Err(EvalError::Parse(_))
    ));
    check_path(a.evaluate("normal", "x").unwrap(), |t| {
        Complex64::new(1.0 + t, 2.0 + t)
    });
}

#[test]
fn same_plan_independent_rules_and_origins() {
    let modules = modules().unwrap();
    let plan = complex_plan();
    let defaults = complex_defaults();
    let both = both_fields();
    let a = Complex64::new(1.0, -2.0);
    let mut first = modules.bind(&plan, &defaults, &both, a).unwrap();
    let second = modules
        .bind(&plan, &defaults, &both, Complex64::ZERO)
        .unwrap();
    assert_eq!(modes(&first), ["map", "velocity"]);
    check_path(first.evaluate("velocity", "i").unwrap(), |t| {
        a + Complex64::I * t
    });

    first.configure(&Ruleset::only(&["map"])).unwrap();
    assert_eq!(modes(&first), ["map"]);
    assert_eq!(modes(&second), ["map", "velocity"]);
    // 旧模式、实际求值器 ID、拼写错误都须在解析前拒绝，不能靠表达式绕过规则。
    for id in ["velocity", "rk4", "anchor", "other"] {
        for text in ["i", "i+"] {
            assert_eq!(
                first.evaluate(id, text).unwrap_err(),
                EvalError::Unavailable(id.into())
            );
        }
    }
    check_path(first.evaluate("map", "i").unwrap(), |_| a);
    check_path(second.evaluate("velocity", "i").unwrap(), |t| {
        Complex64::I * t
    });
    first.configure(&both).unwrap();
    check_path(first.evaluate("velocity", "1").unwrap(), |t| a + t);
}

#[test]
fn failed_configuration_keeps_the_previous_modes_and_vocabulary() {
    let modules = modules().unwrap();
    let mut pipelines = modules
        .bind(
            &complex_plan(),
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
        assert!(pipelines.configure(&invalid).is_err());
        assert_eq!(modes(&pipelines), ["velocity"]);
    }
    assert!(matches!(
        pipelines.evaluate("map", "i"),
        Err(EvalError::Unavailable(_))
    ));
    check_path(pipelines.evaluate("velocity", "i").unwrap(), |t| {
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
    let plan = complex_plan();
    let mut rules = both_fields();
    let mut first = modules
        .bind(&plan, &defaults, &rules, Complex64::ZERO)
        .unwrap();
    let second = modules
        .bind(&plan, &defaults, &rules, Complex64::ZERO)
        .unwrap();
    let offers = |pipelines: &LocalPipelines<'_>, mode: &str, text: &str| {
        pipelines
            .modes()
            .find(|m| m.id == mode)
            .unwrap()
            .symbols
            .iter()
            .any(|s| s.text == text)
    };

    // 位移场仅禁用别名，速度场禁用整项函数。
    rules.modes[0].disabled_symbols.push("bar".into());
    rules.modes[1]
        .disabled_functions
        .push("complex.conjugate".into());
    first.configure(&rules).unwrap();
    for (mode, name) in [("map", "bar"), ("velocity", "bar"), ("velocity", "conj")] {
        assert!(!offers(&first, mode, name));
        let text = format!("{name}(i)");
        assert!(matches!(
            first.evaluate(mode, &text),
            Err(EvalError::Parse(_))
        ));
        assert!(offers(&second, mode, name));
        assert!(second.evaluate(mode, &text).is_ok());
    }
    assert!(offers(&first, "map", "conj"));
    check_path(first.evaluate("map", "conj(i*z)").unwrap(), |t| {
        -Complex64::I * t
    });
    first.configure(&both_fields()).unwrap();
    check_path(first.evaluate("velocity", "bar(i)").unwrap(), |t| {
        -Complex64::I * t
    });
}
