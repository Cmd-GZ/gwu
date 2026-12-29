use gwu_framework::{
    Core, Defaults, Function, Grammar, Mode, Registry, Ruleset, SubmitError, Symbol,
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

fn fixture() -> (Registry<(), Parsed, ()>, Core, Defaults, Ruleset) {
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
    let core = Core {
        id: "demo".into(),
        modes: vec![Mode::new("curve", "曲线", "echo")],
    };
    let defaults = Defaults {
        parser: Some("plain".into()),
        packs: vec!["basic".into()],
    };
    (modules, core, defaults, Ruleset::only(&["curve"]))
}

fn rejects<T>(result: Result<T, String>, expected: &[&str]) {
    let error = result.err().expect("应在启动前拒绝绑定");
    assert!(expected.iter().all(|part| error.contains(part)), "{error}");
}

#[test]
fn explicit_bindings_replace_defaults_and_preserve_source() {
    let (modules, mut core, defaults, rules) = fixture();
    let text = "  (z + )^　Z\t";
    for (parser, pack, expected, name) in [
        (None, None, "plain", "sin"),
        (Some("legacy"), None, "legacy", "sin"),
        (None, Some("extra"), "plain", "cos"),
        (Some("legacy"), Some("extra"), "legacy", "cos"),
    ] {
        core.modes[0].parser = parser.map(String::from);
        core.modes[0].packs = pack.map(|id| vec![id.into()]);
        let mut room = modules.open(&core, &defaults, &rules, ()).unwrap();
        assert_eq!(
            room.submit("curve", text).unwrap().result,
            (expected, text.into(), vec![name.into()])
        );
    }
}

#[test]
fn missing_modules_never_fall_back() {
    let (modules, mut core, defaults, rules) = fixture();
    rejects(
        modules.open(&core, &Defaults::default(), &rules, ()),
        &["curve", "解析器"],
    );
    let check = |core: &Core, missing: &str| {
        rejects(
            modules.open(core, &defaults, &rules, ()),
            &["curve", missing],
        );
    };
    core.modes[0].parser = Some("parser-x".into());
    check(&core, "parser-x");
    core.modes[0].parser = None;
    core.modes[0].packs = Some(vec!["pack-x".into()]);
    check(&core, "pack-x");
    core.modes[0] = Mode::new("curve", "曲线", "evaluator-x");
    check(&core, "evaluator-x");
}

#[test]
fn ambiguous_declarations_and_incompatible_interfaces_fail_before_use() {
    let (mut modules, mut core, defaults, rules) = fixture();
    core.modes.push(core.modes[0].clone());
    rejects(
        modules.open(&core, &defaults, &rules, ()),
        &["curve", "重复"],
    );

    // 本局没开放的模式也属于 Core，启动前同样要校验。
    core.modes[1].id = "alternate".into();
    modules
        .register_pack("custom", vec![function("other", "sin")])
        .unwrap();
    core.modes[1].packs = Some(vec!["basic".into(), "custom".into()]);
    rejects(
        modules.open(&core, &defaults, &rules, ()),
        &["alternate", "basic", "custom", "sin"],
    );

    modules
        .register_evaluator("foreign", |_, _: String| unreachable!())
        .unwrap();
    core.modes[1] = Mode::new("alternate", "另一种曲线", "foreign");
    rejects(
        modules.open(&core, &defaults, &rules, ()),
        &["alternate", "plain", "foreign"],
    );
}

#[test]
fn duplicate_registrations_leave_originals_intact() {
    let (mut modules, core, defaults, rules) = fixture();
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
    let mut room = modules.open(&core, &defaults, &rules, ()).unwrap();
    assert_eq!(
        room.submit("curve", "z").unwrap().result,
        ("plain", "z".into(), vec!["sin".into()])
    );
}

#[test]
fn empty_packs_disable_defaults_and_conflict_with_required_functions() {
    let (modules, mut core, defaults, rules) = fixture();
    core.modes[0].packs = Some(vec![]);
    let mut room = modules.open(&core, &defaults, &rules, ()).unwrap();
    assert!(room.modes().next().unwrap().symbols.is_empty());
    assert!(room.submit("curve", "z").unwrap().result.2.is_empty());
    core.modes[0].required_functions.push("sine".into());
    rejects(
        modules.open(&core, &defaults, &rules, ()),
        &["curve", "sine"],
    );
}

#[test]
fn parse_diagnostic_survives_and_evaluation_is_skipped() {
    const ERROR: &str = "第 4 个字符处缺少操作数，遇到「)」";
    let (mut modules, mut core, defaults, rules) = fixture();
    modules
        .register_parser("strict", grammar(), |_, _| Err::<Parsed, _>(ERROR.into()))
        .unwrap();
    modules
        .register_evaluator("trap", |_, _: Parsed| panic!("解析失败后仍求值"))
        .unwrap();
    core.modes[0].parser = Some("strict".into());
    core.modes[0].evaluator = "trap".into();
    let mut room = modules.open(&core, &defaults, &rules, ()).unwrap();
    assert_eq!(
        room.submit("curve", "z+　)").unwrap_err(),
        SubmitError::Parse(ERROR.into())
    );
}
