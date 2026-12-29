mod common;

use common::Fixture;
use gwu_expressions::Position::{Atom, Call, Circumfix, Infix, Postfix, Prefix};
use gwu_expressions::{Position, Ruleset};
use gwu_wasm_expressions::{Answer, Lab, Point};
use gwu_wasm_host::Cache;
use serde_json::json;
use std::ops::Range;
use std::path::Path;

type Result = std::result::Result<(), Box<dyn std::error::Error>>;
const POINT: Point = Point { x: 2., y: 3. };

fn load() -> Lab {
    Lab::load(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        None,
        &mut Cache::new(),
    )
    .unwrap()
}

fn sites(answer: &Answer) -> Vec<(&str, Position, Range<usize>, usize)> {
    answer
        .sites
        .as_ref()
        .expect("默认解析器应返回 sites/v1")
        .iter()
        .map(|s| {
            (
                s.function.as_str(),
                s.position,
                s.token.clone(),
                s.scope_end,
            )
        })
        .collect()
}

#[test]
fn mixed_sites_follow_postfix_order_and_original_character_offsets() -> Result {
    let lab = load();
    let pipelines = lab.bind(&Ruleset::only(&["lab"]), POINT)?;
    // 开头和 y 前各有一个全角空格。外层分组和尾部空白都在调用范围之外。
    let answer = pipelines.evaluate("lab", "　(blend(|-x|, ⌊2　y² - 1⌋, .5) ) \t")?;
    assert_eq!(answer.value, 9.5);
    assert_eq!(
        sites(&answer),
        [
            ("real.x", Atom, 10..11, 11),
            ("real.neg", Prefix, 9..10, 11),
            ("lab.abs", Circumfix, 8..9, 12),
            ("lab.y", Atom, 17..18, 18),
            ("lab.square", Postfix, 18..19, 19),
            ("real.mul", Infix, 17..17, 19),
            ("real.sub", Infix, 20..21, 23),
            ("lab.floor", Circumfix, 14..15, 24),
            ("lab.blend", Call, 2..7, 29),
        ]
    );
    Ok(())
}

#[test]
fn identical_postfix_programs_retain_their_distinct_notation() -> Result {
    let lab = load();
    let pipelines = lab.bind(&Ruleset::only(&["lab"]), POINT)?;
    assert!(sites(&pipelines.evaluate("lab", "(2)")?).is_empty());
    for (source, position, token, end) in [
        ("abs(2)", Call, 0..3, 6),
        ("abs 2", Prefix, 0..3, 5),
        ("|2|", Circumfix, 0..1, 3),
    ] {
        let answer = pipelines.evaluate("lab", source)?;
        assert_eq!(answer.postfix, "#2 @lab.abs/1");
        assert_eq!(
            sites(&answer),
            [("lab.abs", position, token, end)],
            "{source}"
        );
    }
    Ok(())
}

#[test]
fn a_json_defined_operator_can_span_multiple_unicode_characters() -> Result {
    let fixture = Fixture::new();
    let mut pack = fixture.read("packs/extra.json");
    pack.as_array_mut().unwrap().push(json!({
        "id": "ink.delta", "arity": 2, "implementation": "difference", "description": "差值",
        "symbols": [{
            "text": "🜂→", "usage": "a🜂→b",
            "form": {"infix": {"precedence": 35, "associativity": "right"}}
        }]
    }));
    fixture.write("packs/extra.json", &pack);
    let lab = Lab::load(&fixture.root, None, &mut Cache::new())?;
    let pipelines = lab.bind(&Ruleset::only(&["lab"]), POINT)?;
    let answer = pipelines.evaluate("lab", "　12🜂→5🜂→(2 )  ")?;
    assert_eq!(answer.value, 9.);
    assert_eq!(
        sites(&answer),
        [
            ("ink.delta", Infix, 6..8, 12),
            ("ink.delta", Infix, 3..5, 12),
        ]
    );
    Ok(())
}
