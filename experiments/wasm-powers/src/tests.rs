//! 真正读取两种语言构建的 Wasm。未构建客体时直接报错，不跳过测试。
use super::*;
use gwu_framework::SubmitError;

fn guests() -> Result<(Vec<u8>, Vec<u8>)> {
    let dir = default_dir();
    Ok((
        read_guest(&dir.join("parser.wasm"))?,
        read_guest(&dir.join("evaluator.wasm"))?,
    ))
}

#[test]
fn both_orders_survive_the_module_boundary() -> Result<()> {
    let (parser, evaluator) = guests()?;
    let mut cache = Cache::new();
    let modules = register(&mut cache, &parser, &evaluator)?;
    let rules = Ruleset::only(&["left", "right"]);
    let mut a = modules.open(&core(), &defaults(), &rules, ())?;
    let warm = register(&mut cache, &parser, &evaluator)?;
    let mut b = warm.open(&core(), &defaults(), &rules, ())?;
    assert_eq!(cache.len(), 2);

    let first = a.submit("left", "2^3^2")?;
    let other = b.submit("right", "2^3^2")?;
    assert_eq!((first.id, other.id), (1, 1));
    assert_eq!(first.result.prefix, "pow pow 2 3 2");
    assert_eq!(first.result.value, 64);
    assert_eq!(other.result.prefix, "pow 2 pow 3 2");
    assert_eq!(other.result.value, 512);

    a.start_round(&Ruleset::only(&["right"]))?;
    assert!(matches!(
        a.submit("left", "2"),
        Err(SubmitError::Unavailable(_))
    ));
    assert_eq!(b.submit("left", "2^2^3")?.result.value, 64);
    let next = a.submit("right", "2^2^3")?;
    assert_eq!((next.id, next.result.value), (2, 256));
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
fn parse_and_evaluation_failures_keep_their_stage_and_do_not_consume_an_id() -> Result<()> {
    let (parser, evaluator) = guests()?;
    let modules = register(&mut Cache::new(), &parser, &evaluator)?;
    let mut room = modules.open(&core(), &defaults(), &Ruleset::only(&["right"]), ())?;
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
        let err = room.submit("right", text).unwrap_err();
        assert!(
            matches!(&err, SubmitError::Parse(msg) if msg.contains(&format!("column {column})"))),
            "{text:?} {err}"
        );
    }
    assert!(matches!(
        room.submit("right", &"1".repeat(257)),
        Err(SubmitError::Parse(_))
    ));
    assert!(
        matches!(room.submit("right", "2^32"), Err(SubmitError::Evaluation(msg)) if msg == "power exceeds u32")
    );
    assert_eq!(room.submit("right", "2^31")?.id, 1);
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
