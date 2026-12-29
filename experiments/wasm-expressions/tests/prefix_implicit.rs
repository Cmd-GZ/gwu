mod common;

use common::Fixture;
use gwu_expressions::{EvalError, Pipelines, Position, Ruleset};
use gwu_wasm_expressions::{Answer, Lab, Point};
use gwu_wasm_host::Cache;
use serde_json::json;
use std::path::Path;

const POINT: Point = Point { x: -3., y: 2. };
type Result = std::result::Result<(), Box<dyn std::error::Error>>;

fn reject(pipelines: &Pipelines<'_, Point, Answer, String>, sources: &[&str]) {
    for source in sources {
        let result = pipelines.evaluate("lab", source);
        assert!(
            matches!(result, Err(EvalError::Parse(_))),
            "{source}: {result:?}"
        );
    }
}

#[test]
fn hiding_a_call_preserves_prefix_factors_and_their_sites() -> Result {
    let lab = Lab::load(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        None,
        &mut Cache::new(),
    )?;
    let full = Ruleset::only(&["lab"]);
    let mut pipelines = lab.bind(&full, POINT)?;
    let number = pipelines.evaluate("lab", "2abs x")?;
    let atom = pipelines.evaluate("lab", "xabs x")?;
    assert_eq!(number.value, 6.);
    assert_eq!(atom.value, -9.);
    for answer in [&number, &atom] {
        let [.., prefix, product] = answer.sites.as_deref().unwrap() else {
            panic!("缺少前缀或隐式乘法的位置记录");
        };
        assert_eq!(prefix.position, Position::Prefix);
        assert_eq!(prefix.token, 1..4);
        assert_eq!(product.position, Position::Infix);
        assert_eq!(product.token, 1..1);
    }

    let mut rules = full.clone();
    rules.modes[0].disabled_forms = vec![("abs".into(), Position::Call)];
    pipelines.configure(&rules)?;
    assert_eq!(pipelines.evaluate("lab", "2abs x")?, number);
    assert_eq!(pipelines.evaluate("lab", "xabs x")?, atom);
    reject(&pipelines, &["abs(x)", "2abs (x)", "xabs(x)"]);

    rules.modes[0]
        .disabled_forms
        .push(("-".into(), Position::Infix));
    pipelines.configure(&rules)?;
    assert_eq!(pipelines.evaluate("lab", "2abs -x")?.value, 6.);
    reject(&pipelines, &["x-y", "2 -x", "x-(y)"]);

    rules.modes[0].disabled_forms = vec![("abs".into(), Position::Prefix)];
    pipelines.configure(&rules)?;
    assert_eq!(pipelines.evaluate("lab", "2abs(x)")?.value, 6.);
    assert_eq!(pipelines.evaluate("lab", "xabs(x)")?.value, -9.);
    reject(&pipelines, &["2abs x", "xabs x"]);
    pipelines.configure(&full)?;
    assert_eq!(pipelines.evaluate("lab", "xabs x")?, atom);
    assert_eq!(pipelines.evaluate("lab", "xabs(x)")?.value, -9.);
    Ok(())
}

#[test]
fn alias_factors_require_both_implicit_multiplication_and_an_active_form() -> Result {
    let fixture = Fixture::new();
    let mut pack = fixture.read("packs/extra.json");
    let abs = pack
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|f| f["id"] == "lab.abs")
        .unwrap();
    abs["symbols"].as_array_mut().unwrap().extend([
        json!({"text": "mag", "usage": "mag a", "form": {"prefix": 90}}),
        json!({"text": "mag", "usage": "mag(a)", "form": "call"}),
    ]);
    fixture.write("packs/extra.json", &pack);
    let lab = Lab::load(&fixture.root, None, &mut Cache::new())?;
    let mut rules = Ruleset::only(&["lab"]);
    rules.modes[0].disabled_forms = vec![("mag".into(), Position::Call)];
    let mut pipelines = lab.bind(&rules, POINT)?;
    assert_eq!(pipelines.evaluate("lab", "xmag x")?.value, -9.);
    for hidden in ["*", "mag"] {
        rules.modes[0].disabled_symbols = vec![hidden.into()];
        pipelines.configure(&rules)?;
        assert_eq!(pipelines.evaluate("lab", "abs(x)")?.value, 3.);
        assert_eq!(pipelines.evaluate("lab", "mag x").is_ok(), hidden == "*");
        reject(&pipelines, &["2mag x", "xmag x", "2mag(x)", "xmag(x)"]);
    }
    Ok(())
}
