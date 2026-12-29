use std::{cell::RefCell, rc::Rc};

use gwu_expressions::{
    Associativity, Defaults, Fixity, Function, Grammar, Mode, Plan, Position, Registry, Ruleset,
    Spelling, Symbol,
};

// 回显各层能看到的当前词表。解析器没有实现，求值器看不到被禁用的 ID。
type Report = (Vec<Spelling>, Vec<(String, u8, usize)>);
type Modules = Registry<(), Report, usize>;

fn fixture() -> (Modules, Plan, Defaults, Ruleset) {
    observe_reserved(|_| {})
}

fn observe_reserved(
    observe: impl Fn(&[(String, Fixity)]) + 'static,
) -> (Modules, Plan, Defaults, Ruleset) {
    let mut modules = Modules::default();
    modules
        .register_declared_parser(
            "data",
            Grammar {
                symbols: vec![],
                valid_function_name: |_| true,
            },
            move |table| {
                observe(table.reserved);
                if table.active.is_empty() {
                    return Err("这个解析器需要非空词表".into());
                }
                let table = table.active.to_vec();
                Ok(move |_: &str| Ok(table.clone()))
            },
        )
        .unwrap();
    modules
        .register_function_evaluator("echo", |_, parsed, functions| {
            let implementations = functions
                .iter()
                .map(|(id, f)| (id.clone(), f.arity, f.apply))
                .collect();
            Ok((parsed, implementations))
        })
        .unwrap();
    let plan = Plan {
        id: "math".into(),
        modes: vec![Mode::new("one", "实数", "echo")],
    };
    let defaults = Defaults {
        parser: Some("data".into()),
        packs: vec!["pack".into()],
    };
    (modules, plan, defaults, Ruleset::only(&["one"]))
}

fn pack() -> Vec<Function<usize>> {
    vec![
        Function {
            id: "negative".into(),
            arity: 1,
            apply: 10,
            symbols: vec![Symbol::new("-", "-x", "取负").with_fixity(Fixity::Prefix(60))],
        },
        Function {
            id: "subtract".into(),
            arity: 2,
            apply: 20,
            symbols: vec![
                Symbol::new("-", "x-y", "减法").with_fixity(Fixity::Infix(30, Associativity::Left)),
                Symbol::new("sub", "sub(x,y)", "减法").with_fixity(Fixity::Call),
            ],
        },
    ]
}

#[test]
fn shared_spelling_keeps_both_roles_and_filters_every_occurrence() {
    let (mut modules, plan, defaults, mut rules) = fixture();
    modules.register_pack("pack", pack()).unwrap();
    let mut pipelines = modules.bind(&plan, &defaults, &rules, ()).unwrap();
    let other = modules.bind(&plan, &defaults, &rules, ()).unwrap();
    let full = pipelines.evaluate("one", "").unwrap();
    assert_eq!(full.0.len(), 3);
    assert_eq!(full.0[0].fixity, Fixity::Prefix(60));
    assert_eq!(full.0[1].fixity, Fixity::Infix(30, Associativity::Left));
    assert_eq!(
        full.1,
        [("negative".into(), 1, 10), ("subtract".into(), 2, 20)]
    );
    rules.modes[0].disabled_symbols = vec!["-".into()];
    pipelines.configure(&rules).unwrap();
    let one_alias = pipelines.evaluate("one", "").unwrap();
    assert_eq!(one_alias.0, full.0[2..]);
    assert_eq!(one_alias.1, full.1[1..]);
    assert_eq!(pipelines.modes().next().unwrap().symbols[0].text, "sub");
    rules.modes[0].disabled_functions = vec!["subtract".into()];
    assert!(
        pipelines
            .configure(&rules)
            .unwrap_err()
            .contains("非空词表")
    );
    assert_eq!(pipelines.evaluate("one", "").unwrap(), one_alias);
    rules.modes[0].disabled_symbols.clear();
    pipelines.configure(&rules).unwrap();
    let prefix_only = pipelines.evaluate("one", "").unwrap();
    assert_eq!(prefix_only.0, full.0[..1]);
    assert_eq!(prefix_only.1, full.1[..1]);
    assert_eq!(other.evaluate("one", "").unwrap(), full);
}

#[test]
fn disabling_one_minus_position_keeps_the_other_and_the_call_alias() {
    let (mut modules, plan, defaults, mut rules) = fixture();
    modules.register_pack("pack", pack()).unwrap();
    let mut pipelines = modules.bind(&plan, &defaults, &rules, ()).unwrap();
    let (spellings, implementations) = pipelines.evaluate("one", "").unwrap();

    rules.modes[0].disabled_forms = vec![("-".into(), Position::Prefix)];
    pipelines.configure(&rules).unwrap();
    let (active, calls) = pipelines.evaluate("one", "").unwrap();
    assert_eq!(active, spellings[1..]);
    assert_eq!(calls, implementations[1..]);
    assert_eq!(pipelines.modes().next().unwrap().symbols, pack()[1].symbols);

    rules.modes[0].disabled_forms = vec![("-".into(), Position::Infix)];
    pipelines.configure(&rules).unwrap();
    let (active, calls) = pipelines.evaluate("one", "").unwrap();
    assert_eq!(active, [spellings[0].clone(), spellings[2].clone()]);
    assert_eq!(calls, implementations);
}

#[test]
fn reserved_forms_are_lexical_only_and_prepared_once_per_configuration() {
    let preparations = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&preparations);
    let (mut modules, plan, defaults, mut rules) =
        observe_reserved(move |reserved| log.borrow_mut().push(reserved.to_vec()));
    modules.register_pack("pack", pack()).unwrap();
    let mut pipelines = modules.bind(&plan, &defaults, &rules, ()).unwrap();
    rules.modes[0].disabled_forms = vec![("-".into(), Position::Prefix)];
    rules.modes[0].disabled_symbols = vec!["sub".into()];
    pipelines.configure(&rules).unwrap();
    for _ in 0..2 {
        let (active, calls) = pipelines.evaluate("one", "").unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].fixity, Fixity::Infix(30, Associativity::Left));
        assert_eq!(calls, [("subtract".into(), 2, 20)]);
    }
    assert_eq!(
        preparations.borrow().as_slice(),
        [
            vec![],
            vec![
                ("-".into(), Fixity::Prefix(60)),
                ("sub".into(), Fixity::Call)
            ]
        ]
    );
}

#[test]
fn invalid_position_in_a_later_mode_keeps_the_previous_configuration() {
    let (mut modules, mut plan, defaults, rules) = fixture();
    modules.register_pack("pack", pack()).unwrap();
    plan.modes.push(Mode::new("two", "备选", "echo"));
    let mut pipelines = modules.bind(&plan, &defaults, &rules, ()).unwrap();
    let original = pipelines.evaluate("one", "").unwrap();
    let mut next = Ruleset::only(&["one", "two"]);
    next.modes[0].disabled_forms = vec![("-".into(), Position::Prefix)];
    next.modes[1].disabled_forms = vec![("-".into(), Position::Postfix)];
    let error = pipelines.configure(&next).unwrap_err();
    for part in ["two", "-", "Postfix"] {
        assert!(error.contains(part), "{error}");
    }
    assert_eq!(pipelines.modes().map(|m| m.id).collect::<Vec<_>>(), ["one"]);
    assert_eq!(pipelines.evaluate("one", "").unwrap(), original);
}

#[test]
fn impossible_arity_and_missing_fixity_fail_even_in_an_inactive_mode() {
    for form in [
        None,
        Some(Fixity::Infix(20, Associativity::Right)),
        Some(Fixity::Atom),
    ] {
        let (mut modules, mut plan, defaults, rules) = fixture();
        modules.register_pack("pack", pack()).unwrap();
        let mut invalid = pack();
        invalid[0].symbols[0].fixity = form;
        modules.register_pack("bad", invalid).unwrap();
        let mut inactive = Mode::new("two", "未启用", "echo");
        inactive.packs = Some(vec!["bad".into()]);
        plan.modes.push(inactive);
        let message = modules.bind(&plan, &defaults, &rules, ()).err().unwrap();
        for context in ["two", "bad", "negative", "-"] {
            assert!(message.contains(context), "{message}");
        }
    }
}
