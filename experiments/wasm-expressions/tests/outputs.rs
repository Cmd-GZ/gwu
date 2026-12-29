mod common;

use common::Fixture;
use gwu_framework::{Ruleset, SubmitError};
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;
use serde_json::json;
use std::fs;

// 模拟接口正确、输出却不符合约定的第三方模块。忽略输入文本，故意返回固定回复。
fn guest(entry: &str, handshake: &str, reply: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module
            (memory (export "memory") 1)
            (func (export "_initialize"))
            (func (export "malloc") (param i32) (result i32) (i32.const 16384))
            (data (i32.const 0) "{handshake}")
            (data (i32.const 32) "{reply}")
            (func (export "{entry}") (param i32 i32 i32 i32) (result i32)
              (if (result i32) (local.get 3)
                (then (memory.copy (local.get 0) (i32.const 32) (i32.const {n})) (i32.const {n}))
                (else (memory.copy (local.get 0) (i32.const 0) (i32.const {h})) (i32.const {h})))))"#,
        h = handshake.len(), n = reply.len()
    )).unwrap()
}

#[test]
fn parser_cannot_name_implementations_escape_the_rules_or_send_invalid_programs() {
    let fixture = Fixture::new();
    let mut core = fixture.read("core.json");
    core["modes"] = json!([core["modes"][0]]);
    fixture.write("core.json", &core);
    let mut cache = Cache::new();
    let mut rules = Ruleset::only(&["normal"]);
    rules.modes[0].disabled_functions.push("real.pow".into());
    let long = vec!["#0"; 513].join(" ");
    for (reply, reason) in [
        ("#2 #3 @power/2", "未开放函数"),
        ("#2 #3 @real.pow/2", "未开放函数"),
        ("#2 @real.add/1", "参数个数"),
        ("#2 #3 @real.add/02", "参数个数"),
        ("#2 @real.add/2", "缺少操作数"),
        ("#2 #3", "未归约为一个值"),
        ("#NaN", "非法数字"),
        ("#-2", "非法数字"),
        ("#2e3", "非法数字"),
        ("#2.3.4", "非法数字"),
        ("#3  @real.neg/1", "非法后缀指令"),
        (&long, "指令过多"),
    ] {
        let module = guest("gwu_parse_postfix_v1", "grammar/v1", reply);
        fs::write(fixture.root.join("target/guests/parser.wasm"), module).unwrap();
        let lab = Lab::load(&fixture.root, None, &mut cache).unwrap();
        let mut room = lab.open(&rules, Point { x: 1., y: 2. }).unwrap();
        let error = room.submit("normal", "x").unwrap_err();
        assert!(
            matches!(&error, SubmitError::Evaluation(msg) if msg.contains(reason)),
            "{reply}: {error}"
        );
        if reply.ends_with("@real.pow/2") {
            room.start_round(&Ruleset::only(&["normal"])).unwrap();
            let receipt = room.submit("normal", "x").unwrap();
            assert_eq!(receipt.id, 1);
            assert_eq!(receipt.result.value, 8.);
        }
    }
}

#[test]
fn numeric_replies_must_be_single_finite_values() {
    let fixture = Fixture::new();
    let mut cache = Cache::new();
    for reply in ["inf", "-inf", "NaN", "2 3", "1e999"] {
        let module = guest("gwu_eval_postfix_v1", "real/v1", reply);
        fs::write(fixture.root.join("target/guests/real.wasm"), module).unwrap();
        let lab = Lab::load(&fixture.root, None, &mut cache).unwrap();
        let room = lab
            .open(&Ruleset::only(&["normal"]), Point { x: 1., y: 2. })
            .unwrap();
        assert!(matches!(
            room.evaluate("normal", "x"),
            Err(SubmitError::Evaluation(msg)) if msg.contains("有限实数")
        ));
    }
}
