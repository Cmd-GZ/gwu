use gwu_expressions::{
    Defaults, EvalError, Function, Grammar, Mode, Plan, Registry, Ruleset, Symbol,
};

// 回显解析器身份、收到的原文和可调用记法，避免引入具体数学语法。
type Parsed = (&'static str, String, Vec<String>);

fn grammar() -> Grammar {
    Grammar {
        symbols: vec![],
        valid_function_name: |_| true,
    }
}

fn function(id: &str, name: &str) -> Function<()> {
    Function {
        id: id.into(),
        arity: 1,
        symbols: vec![Symbol::new(name, &format!("{name}(z)"), id)],
        apply: (),
    }
}

fn fixture() -> (Registry<(), Parsed, ()>, Plan, Defaults, Ruleset) {
    let mut modules = Registry::default();
    for parser in ["plain", "legacy"] {
        modules
            .register_parser(parser, grammar(), move |text, functions| {
                let names = functions.keys().cloned().collect::<Vec<_>>();
                Ok((parser, text.to_owned(), names))
            })
            .unwrap();
    }
    modules
        .register_evaluator("echo", |_, parsed: Parsed| Ok(parsed))
        .unwrap();
    modules
        .register_pack("basic", vec![function("sine", "sin")])
        .unwrap();
    modules
        .register_pack("extra", vec![function("cosine", "cos")])
        .unwrap();
    let plan = Plan {
        id: "demo".into(),
        modes: vec![Mode::new("curve", "曲线", "echo")],
    };
    let defaults = Defaults {
        parser: Some("plain".into()),
        packs: vec!["basic".into()],
    };
    (modules, plan, defaults, Ruleset::only(&["curve"]))
}

fn rejects<T>(result: Result<T, String>, expected: &[&str]) {
    let error = result.err().expect("应在启动前拒绝绑定");
    assert!(expected.iter().all(|part| error.contains(part)), "{error}");
}

#[test]
fn explicit_bindings_replace_defaults_and_preserve_source() {
    let (modules, mut plan, defaults, rules) = fixture();
    let text = "  (z + )^　Z\t";
    for (parser, pack, expected, name) in [
        (None, None, "plain", "sin"),
        (Some("legacy"), None, "legacy", "sin"),
        (None, Some("extra"), "plain", "cos"),
        (Some("legacy"), Some("extra"), "legacy", "cos"),
    ] {
        plan.modes[0].parser = parser.map(String::from);
        plan.modes[0].packs = pack.map(|id| vec![id.into()]);
        let pipelines = modules.bind(&plan, &defaults, &rules, ()).unwrap();
        assert_eq!(
            pipelines.evaluate("curve", text).unwrap(),
            (expected, text.into(), vec![name.into()])
        );
    }
}

#[test]
fn missing_modules_never_fall_back() {
    let (modules, mut plan, defaults, rules) = fixture();
    rejects(
        modules.bind(&plan, &Defaults::default(), &rules, ()),
        &["curve", "解析器"],
    );
    let check = |plan: &Plan, missing: &str| {
        rejects(
            modules.bind(plan, &defaults, &rules, ()),
            &["curve", missing],
        );
    };
    plan.modes[0].parser = Some("parser-x".into());
    check(&plan, "parser-x");
    plan.modes[0].parser = None;
    plan.modes[0].packs = Some(vec!["pack-x".into()]);
    check(&plan, "pack-x");
    plan.modes[0] = Mode::new("curve", "曲线", "evaluator-x");
    check(&plan, "evaluator-x");
}

#[test]
fn ambiguous_declarations_and_incompatible_interfaces_fail_before_use() {
    let (mut modules, mut plan, defaults, rules) = fixture();
    plan.modes.push(plan.modes[0].clone());
    rejects(
        modules.bind(&plan, &defaults, &rules, ()),
        &["curve", "重复"],
    );

    // 绑定时也要校验未启用的模式。
    plan.modes[1].id = "alternate".into();
    modules
        .register_pack("custom", vec![function("other", "sin")])
        .unwrap();
    plan.modes[1].packs = Some(vec!["basic".into(), "custom".into()]);
    rejects(
        modules.bind(&plan, &defaults, &rules, ()),
        &["alternate", "basic", "custom", "sin"],
    );

    modules
        .register_evaluator("foreign", |_, _: String| unreachable!())
        .unwrap();
    plan.modes[1] = Mode::new("alternate", "另一种曲线", "foreign");
    rejects(
        modules.bind(&plan, &defaults, &rules, ()),
        &["alternate", "plain", "foreign"],
    );
}

#[test]
fn duplicate_registrations_leave_originals_intact() {
    let (mut modules, plan, defaults, rules) = fixture();
    assert!(
        modules
            .register_parser("plain", grammar(), |_, _| Ok(()))
            .is_err()
    );
    assert!(
        modules
            .register_evaluator("echo", |_, _: Parsed| panic!("被覆盖"))
            .is_err()
    );
    assert!(modules.register_pack("basic", vec![]).is_err());
    let pipelines = modules.bind(&plan, &defaults, &rules, ()).unwrap();
    assert_eq!(
        pipelines.evaluate("curve", "z").unwrap(),
        ("plain", "z".into(), vec!["sin".into()])
    );
}

#[test]
fn empty_packs_disable_defaults_and_conflict_with_required_functions() {
    let (modules, mut plan, defaults, rules) = fixture();
    plan.modes[0].packs = Some(vec![]);
    let pipelines = modules.bind(&plan, &defaults, &rules, ()).unwrap();
    assert!(pipelines.modes().next().unwrap().symbols.is_empty());
    assert!(pipelines.evaluate("curve", "z").unwrap().2.is_empty());
    plan.modes[0].required_functions.push("sine".into());
    rejects(
        modules.bind(&plan, &defaults, &rules, ()),
        &["curve", "sine"],
    );
}

#[test]
fn parse_diagnostic_survives_and_evaluation_is_skipped() {
    const ERROR: &str = "第 4 个字符处缺少操作数，遇到「)」";
    let (mut modules, mut plan, defaults, rules) = fixture();
    modules
        .register_parser("strict", grammar(), |_, _| Err::<Parsed, _>(ERROR.into()))
        .unwrap();
    modules
        .register_evaluator("trap", |_, _: Parsed| panic!("解析失败后仍求值"))
        .unwrap();
    plan.modes[0].parser = Some("strict".into());
    plan.modes[0].evaluator = "trap".into();
    let pipelines = modules.bind(&plan, &defaults, &rules, ()).unwrap();
    assert_eq!(
        pipelines.evaluate("curve", "z+　)").unwrap_err(),
        EvalError::Parse(ERROR.into())
    );
}

#[test]
fn disabled_modes_and_evaluator_failures_are_distinct() {
    let (mut modules, mut plan, defaults, rules) = fixture();
    modules
        .register_evaluator("reject", |_, parsed: Parsed| Err(parsed.1))
        .unwrap();
    plan.modes.push(Mode::new("limited", "受限", "reject"));
    let mut pipelines = modules.bind(&plan, &defaults, &rules, ()).unwrap();
    assert_eq!(
        pipelines.evaluate("limited", "z"),
        Err(EvalError::Unavailable("limited".into()))
    );
    pipelines.configure(&Ruleset::only(&["limited"])).unwrap();
    assert_eq!(
        pipelines.evaluate("limited", "z"),
        Err(EvalError::Evaluation("z".into()))
    );
    assert_eq!(
        pipelines.evaluate("curve", "z"),
        Err(EvalError::Unavailable("curve".into()))
    );
    pipelines.configure(&rules).unwrap();
    assert_eq!(
        pipelines.evaluate("curve", "z").unwrap(),
        ("plain", "z".into(), vec!["sin".into()])
    );
}

#[test]
fn invalid_mode_selection_preserves_filtered_bindings() {
    let (modules, plan, defaults, mut rules) = fixture();
    rules.modes[0].disabled_functions.push("sine".into());
    let mut pipelines = modules.bind(&plan, &defaults, &rules, ()).unwrap();
    for invalid in [
        Ruleset::only(&[]),
        Ruleset::only(&["curve", "unknown"]),
        Ruleset::only(&["curve", "curve"]),
    ] {
        assert!(pipelines.configure(&invalid).is_err());
        assert!(pipelines.modes().next().unwrap().symbols.is_empty());
        assert!(pipelines.evaluate("curve", "z").unwrap().2.is_empty());
    }
}
