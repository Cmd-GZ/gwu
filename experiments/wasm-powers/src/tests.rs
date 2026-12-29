//! 真正读取两种语言构建的 Wasm。未构建客体时直接报错，不跳过测试。
use super::*;
use gwu_expressions::{EvalError, Pipelines};
use gwu_framework::{self as framework, Change, Core, Interface, Module, Route};

fn guests() -> Result<(Vec<u8>, Vec<u8>)> {
    let dir = default_dir();
    Ok((
        read_guest(&dir.join("parser.wasm"))?,
        read_guest(&dir.join("evaluator.wasm"))?,
    ))
}

// 房间只保存上次成功求值的数字。表达式模式与 Wasm 调用都在测试适配器内。
struct WasmPower<'a>(Pipelines<'a, (), Answer, ()>);

impl Module<u32, String> for WasmPower<'_> {
    fn apply(&self, _: &u32, text: String) -> std::result::Result<Change<u32, String>, String> {
        let answer = self.0.evaluate("right", &text).map_err(|e| e.to_string())?;
        Ok(Change::replace(answer.value, answer.value.to_string()))
    }
}

#[test]
fn wasm_previews_and_failures_preserve_each_rooms_state_and_ids() -> Result<()> {
    let (parser, evaluator) = guests()?;
    let modules = register(&mut Cache::new(), &parser, &evaluator)?;
    let interface = Interface::new("pow-text/v1", "u32-decimal/v1").with_preview();
    let mut registry = framework::Registry::default();
    registry.register("wasm-power", interface.clone(), || {
        modules
            .bind(&plan(), &defaults(), &Ruleset::only(&["right"]), ())
            .map(WasmPower)
    })?;
    let core = Core::new(
        "powers",
        vec![Route::new("compute", "wasm-power", interface)],
    );
    let rules = framework::Ruleset::only(&["compute"]);
    let mut a = registry.open(&core, &rules, 0)?;
    let mut b = registry.open(&core, &rules, 0)?;

    assert_eq!(a.preview("compute", "2^3^2".into())?, "512");
    assert_eq!(*a.state(), 0);
    assert_eq!(a.submit("compute", "2^3".into())?.id, 1);
    for (text, reason) in [("2^", "column 3"), ("2^32", "power exceeds u32")] {
        let error = a.submit("compute", text.into()).unwrap_err();
        assert!(error.contains(reason), "{text}: {error}");
        assert_eq!(*a.state(), 8);
    }
    assert_eq!(*b.state(), 0);
    assert_eq!(b.submit("compute", "3^2".into())?.id, 1);
    let next = a.submit("compute", "2^3^2".into())?;
    assert_eq!(next.id, 2);
    assert_eq!(next.result, "512");
    assert_eq!((*a.state(), *b.state()), (512, 9));
    Ok(())
}

#[test]
fn both_orders_survive_the_module_boundary() -> Result<()> {
    let (parser, evaluator) = guests()?;
    let mut cache = Cache::new();
    let modules = register(&mut cache, &parser, &evaluator)?;
    let rules = Ruleset::only(&["left", "right"]);
    let mut a = modules.bind(&plan(), &defaults(), &rules, ())?;
    let warm = register(&mut cache, &parser, &evaluator)?;
    let b = warm.bind(&plan(), &defaults(), &rules, ())?;
    assert_eq!(cache.len(), 2);

    let first = a.evaluate("left", "2^3^2")?;
    let other = b.evaluate("right", "2^3^2")?;
    assert_eq!(first.prefix, "pow pow 2 3 2");
    assert_eq!(first.value, 64);
    assert_eq!(other.prefix, "pow 2 pow 3 2");
    assert_eq!(other.value, 512);

    a.configure(&Ruleset::only(&["right"]))?;
    assert!(matches!(
        a.evaluate("left", "2"),
        Err(EvalError::Unavailable(_))
    ));
    assert_eq!(b.evaluate("left", "2^2^3")?.value, 64);
    assert_eq!(a.evaluate("right", "2^2^3")?.value, 256);
    for (expression, expected) in [
        (" (2 ^ 3) ^ 2 ", 64),
        ("2 ^ (3 ^ 2)", 512),
        ("12^(1^2)", 12),
        ("0^0", 1),
        ("4294967295", u32::MAX),
        ("1^4294967295", 1),
    ] {
        for mode in ["left", "right"] {
            assert_eq!(b.evaluate(mode, expression)?.value, expected);
        }
    }
    assert_eq!(
        b.evaluate("right", &format!("{}1", "1^".repeat(127)))?
            .value,
        1
    );
    Ok(())
}

#[test]
fn parse_and_evaluation_failures_keep_their_stage() -> Result<()> {
    let (parser, evaluator) = guests()?;
    let modules = register(&mut Cache::new(), &parser, &evaluator)?;
    let pipelines = modules.bind(&plan(), &defaults(), &Ruleset::only(&["right"]), ())?;
    for (text, column) in [
        ("", 1),
        ("2^", 3),
        ("(2^3", 5),
        ("2 3", 3),
        ("2^　π", 4),
        ("2^\tπ", 4),
        ("4294967296", 1),
        ("2^32)", 5),
    ] {
        let err = pipelines.evaluate("right", text).unwrap_err();
        assert!(
            matches!(&err, EvalError::Parse(msg) if msg.contains(&format!("column {column})"))),
            "{text:?} {err}"
        );
    }
    assert!(matches!(
        pipelines.evaluate("right", &"1".repeat(257)),
        Err(EvalError::Parse(_))
    ));
    assert!(
        matches!(pipelines.evaluate("right", "2^32"), Err(EvalError::Evaluation(msg)) if msg == "power exceeds u32")
    );
    assert_eq!(pipelines.evaluate("right", "2^31")?.value, 1 << 31);
    Ok(())
}

#[test]
fn evaluator_validates_prefix_instead_of_trusting_the_parser() -> Result<()> {
    let (_, evaluator) = guests()?;
    let mut cache = Cache::new();
    let guest = cache.bind(&evaluator, EVALUATE)?;
    for invalid in [
        "pow 2",
        "2 3",
        "pow  2 3",
        "pow 2 3 ",
        " -1",
        "4294967296",
        "x",
        "2\0",
    ] {
        assert!(guest.call(invalid, 0).is_err(), "{invalid:?}");
    }
    assert_eq!(guest.call("pow 3 2", 0)?, "9");
    assert!(cache.bind(&evaluator, PARSE).is_err());
    let message = register(&mut cache, &evaluator, &evaluator)
        .err()
        .unwrap()
        .to_string();
    for part in ["left", "right", "parser.wasm", PARSE] {
        assert!(message.contains(part), "{message}");
    }
    Ok(())
}
