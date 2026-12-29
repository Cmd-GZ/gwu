mod common;

use common::Fixture;
use gwu_expressions::Ruleset;
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;
use serde_json::json;

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

fn adjacent_atoms(alias_prefix: Option<&str>, id_len: usize) -> Result {
    let fixture = Fixture::new();
    let mut core = fixture.read("core.json");
    core["modes"].as_array_mut().unwrap().truncate(1);
    core["defaults"]["packs"] = json!(["real"]);
    fixture.write("core.json", &core);

    // x、* 和 94 个别名恰好占满词表。所有别名均以数字结尾，不会匹配连续的 x。
    let mut atoms = vec![json!({"text":"x", "usage":"x", "form":"atom"})];
    if let Some(prefix) = alias_prefix {
        for n in 0..94 {
            let name = format!("{prefix}{n:02}");
            atoms.push(json!({"text":name, "usage":name, "form":"atom"}));
        }
    }
    fixture.write(
        "packs/real.json",
        &json!([
            {"id":"x".repeat(id_len), "arity":0, "implementation":"coord_x",
             "description":"横坐标", "symbols":atoms},
            {"id":"m".repeat(id_len), "arity":2, "implementation":"product",
             "description":"乘法", "symbols":[{"text":"*", "usage":"a*b",
                 "form":{"infix":{"precedence":255, "associativity":"left"}}}]}
        ]),
    );

    let lab = Lab::load(&fixture.root, None, &mut Cache::new())?;
    let pipelines = lab.bind(&Ruleset::only(&["normal"]), Point { x: 2., y: 0. })?;
    let answer = pipelines.evaluate("normal", &"x".repeat(256))?;
    assert_eq!(answer.postfix.split_ascii_whitespace().count(), 511);
    assert_eq!(answer.value, 2f64.powi(256));
    Ok(())
}

#[test]
fn full_table_with_short_aliases() -> Result {
    adjacent_atoms(Some("q"), 8)
}

#[test]
fn longest_function_ids_with_two_spellings() -> Result {
    adjacent_atoms(None, 48)
}

#[test]
fn full_table_with_shared_prefix_and_longest_ids() -> Result {
    adjacent_atoms(Some(&"x".repeat(30)), 48)
}
