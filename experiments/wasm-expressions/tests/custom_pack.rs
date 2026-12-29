//! 仅在临时副本中增加 JSON 声明，复用原来的解析模块与求值模块。
mod common;

use common::Fixture;
use gwu_expressions::{EvalError, Ruleset};
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;
use serde_json::{Value, json};

type Result = std::result::Result<(), Box<dyn std::error::Error>>;
const POINT: Point = Point { x: 2., y: 0. };
const PACK: &str = "packs/custom.json";

fn add_mode(fixture: &Fixture) {
    let mut core = fixture.read("core.json");
    core["packs"].as_array_mut().unwrap().push(json!({
        "id": "ink", "source": {"file": PACK}
    }));
    core["modes"].as_array_mut().unwrap().push(json!({
        "id": "studio", "title": "调色", "evaluator": "extended", "packs": ["real", "ink"]
    }));
    fixture.write("core.json", &core);
}

fn declarations(operator: &str, associativity: &str) -> Value {
    json!([
        {
            "id": "ink.tint", "arity": 3, "implementation": "mix", "description": "调色",
            "symbols": [{"text": "shade", "usage": "shade(a,b,t)", "form": "call"}]
        },
        {
            "id": "ink.delta", "arity": 2, "implementation": "difference", "description": "色差",
            "symbols": [
                {
                    "text": operator, "usage": format!("a{operator}b"),
                    "form": {"infix": {"precedence": 35, "associativity": associativity}}
                },
                {"text": "delta", "usage": "delta(a,b)", "form": "call"}
            ]
        },
        {
            "id": "ink.square", "arity": 1, "implementation": "square", "description": "平方",
            "symbols": [{"text": "⟦", "usage": "⟦a⟧", "form": {"circumfix": "⟧"}}]
        }
    ])
}

#[test]
fn json_changes_the_grammar_without_recompiling_or_leaking_between_bindings() -> Result {
    let fixture = Fixture::new();
    let mut cache = Cache::new();
    let original = Lab::load(&fixture.root, None, &mut cache)?;
    let stock = original.bind(&Ruleset::only(&["lab"]), POINT)?;
    assert_eq!(cache.len(), 3);

    add_mode(&fixture);
    // 新记法与实数包的减号共享前缀，需要匹配完整的多字符运算符。
    fixture.write(PACK, &declarations("-⋄", "right"));
    let right = Lab::load(&fixture.root, None, &mut cache)?;
    let rules = Ruleset::only(&["studio"]);
    let first = right.bind(&rules, POINT)?;
    assert_eq!(cache.len(), 3);
    let source = "shade(⟦x⟧,12-⋄5-⋄2,.5)";
    let answer = first.evaluate("studio", source)?;
    assert_eq!(
        answer.postfix,
        "@real.x/0 @ink.square/1 #12 #5 #2 @ink.delta/2 @ink.delta/2 #.5 @ink.tint/3"
    );
    assert_eq!(answer.value, 6.5);
    for input in ["shade(1,2)", "shade(1,2,3,4)"] {
        assert!(
            matches!(
                first.evaluate("studio", input),
                Err(EvalError::Parse(msg)) if msg.contains("ink.tint") && msg.contains("3 个参数")
            ),
            "{input}"
        );
    }

    fixture.write(PACK, &declarations("-⋄", "left"));
    let left = Lab::load(&fixture.root, None, &mut cache)?;
    let second = left.bind(&rules, POINT)?;
    assert_eq!(cache.len(), 3);
    let changed = second.evaluate("studio", source)?;
    assert_eq!(
        changed.postfix,
        "@real.x/0 @ink.square/1 #12 #5 @ink.delta/2 #2 @ink.delta/2 #.5 @ink.tint/3"
    );
    assert_eq!(changed.value, 4.5);
    assert_eq!(first.evaluate("studio", source)?, answer);

    for input in ["shade(1,3,.5)", "12-⋄5", "⟦x⟧"] {
        assert!(
            matches!(stock.evaluate("lab", input), Err(EvalError::Parse(_))),
            "{input}"
        );
    }
    assert_eq!(stock.evaluate("lab", "blend(1,3,.5)")?.value, 2.);
    assert!(matches!(
        second.evaluate("studio", "blend(1,3,.5)"),
        Err(EvalError::Parse(_))
    ));
    Ok(())
}

fn check_disabled_double_minus(limited: &Ruleset) -> Result {
    let fixture = Fixture::new();
    add_mode(&fixture);
    fixture.write(PACK, &declarations("--", "left"));
    let lab = Lab::load(&fixture.root, None, &mut Cache::new())?;
    let full = Ruleset::only(&["studio"]);
    let mut pipelines = lab.bind(&full, POINT)?;
    let original = pipelines.evaluate("studio", "2--4")?;
    assert_eq!(original.postfix, "#2 #4 @ink.delta/2");
    assert_eq!(original.value, -2.);

    // 禁用长记法后，不能把原文悄悄改解为减去一个负数。
    pipelines.configure(limited)?;
    let spaced = pipelines.evaluate("studio", "2- -4")?;
    assert_eq!(spaced.postfix, "#2 #4 @real.neg/1 @real.sub/2");
    assert_eq!(spaced.value, 6.);
    let compact = pipelines.evaluate("studio", "2--4");
    assert!(
        matches!(&compact, Err(EvalError::Parse(msg)) if msg.starts_with("第 2 个字符处")),
        "{compact:?}"
    );
    let alias = pipelines.evaluate("studio", "delta(2,4)");
    if limited.modes[0].disabled_functions.is_empty() {
        let alias = alias?;
        assert_eq!(alias.postfix, original.postfix);
        assert_eq!(alias.value, original.value);
        assert_ne!(alias.sites, original.sites);
    } else {
        assert!(matches!(alias, Err(EvalError::Parse(_))));
    }
    let stock = lab.bind(&Ruleset::only(&["normal"]), POINT)?;
    let unspaced = stock.evaluate("normal", "2--4")?;
    assert_eq!(unspaced.postfix, spaced.postfix);
    assert_eq!(unspaced.value, spaced.value);
    assert_ne!(unspaced.sites, spaced.sites);
    pipelines.configure(&full)?;
    assert_eq!(pipelines.evaluate("studio", "2--4")?, original);
    Ok(())
}

#[test]
fn disabling_a_symbol_preserves_its_token_boundary() -> Result {
    let mut rules = Ruleset::only(&["studio"]);
    rules.modes[0].disabled_symbols.push("--".into());
    check_disabled_double_minus(&rules)
}

#[test]
fn disabling_a_function_preserves_its_token_boundary() -> Result {
    let mut rules = Ruleset::only(&["studio"]);
    rules.modes[0].disabled_functions.push("ink.delta".into());
    check_disabled_double_minus(&rules)
}

#[test]
fn disabled_long_names_are_not_reinterpreted_as_adjacent_atoms() -> Result {
    let fixture = Fixture::new();
    add_mode(&fixture);
    fixture.write(
        PACK,
        &json!([{
            "id": "ink.pi_x", "arity": 0, "implementation": "euler", "description": "独立常量",
            "symbols": [{"text": "pix", "usage": "pix", "form": "atom"}]
        }]),
    );
    let lab = Lab::load(&fixture.root, None, &mut Cache::new())?;
    let mut rules = Ruleset::only(&["studio", "normal"]);
    let mut pipelines = lab.bind(&rules, POINT)?;
    assert_eq!(
        pipelines.evaluate("studio", "pix")?.value,
        std::f64::consts::E
    );
    rules.modes[0].disabled_functions.push("ink.pi_x".into());
    pipelines.configure(&rules)?;
    assert!(matches!(
        pipelines.evaluate("studio", "pix"),
        Err(EvalError::Parse(_))
    ));
    assert!(matches!(
        pipelines.evaluate("studio", "2xpix"),
        Err(EvalError::Parse(_))
    ));
    let product = pipelines.evaluate("studio", "pi x")?;
    assert_eq!(product.value, std::f64::consts::TAU);
    let adjacent = pipelines.evaluate("normal", "pix")?;
    assert_eq!(adjacent.postfix, product.postfix);
    assert_eq!(adjacent.value, product.value);
    assert_ne!(adjacent.sites, product.sites);
    Ok(())
}

fn reject(pack: Value, details: &[&str]) {
    let fixture = Fixture::new();
    add_mode(&fixture);
    fixture.write(PACK, &pack);
    let error = Lab::load(&fixture.root, None, &mut Cache::new())
        .and_then(|lab| lab.bind(&lab.all_modes(), POINT).map(drop))
        .expect_err("无效记法仍能绑定");
    assert!(error.contains("studio"), "{error}");
    for detail in details {
        assert!(
            error.contains(detail),
            "缺少 {detail:?}，实际错误为 {error}"
        );
    }
}

#[test]
fn a_custom_infix_cannot_override_an_existing_infix() {
    reject(
        declarations("-", "right"),
        &["冲突", "-", "real.sub", "ink.delta"],
    );
}

#[test]
fn an_infix_cannot_shadow_a_call_after_implicit_multiplication() {
    // 解析器开启了隐式乘法，2sin(x) 中的 sin 已能作为下一个因子起始。
    let mut pack = declarations("-⋄", "right");
    pack[1]["symbols"].as_array_mut().unwrap().push(json!({
        "text": "sin", "usage": "a sin b",
        "form": {"infix": {"precedence": 35, "associativity": "right"}}
    }));
    reject(pack, &["冲突", "sin"]);
}

#[test]
fn a_zero_width_space_cannot_be_an_infix() {
    let mut pack = declarations("-⋄", "right");
    pack[1]["symbols"][0]["text"] = json!("\u{200b}");
    reject(pack, &["记法"]);
}

#[test]
fn a_zero_width_space_cannot_close_a_delimiter() {
    let mut pack = declarations("-⋄", "right");
    pack[2]["symbols"][0]["form"]["circumfix"] = json!("\u{200b}");
    reject(pack, &["记法"]);
}
