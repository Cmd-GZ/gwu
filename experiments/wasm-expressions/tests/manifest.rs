mod common;

use common::Fixture;
use gwu_expressions::Ruleset;
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

const POINT: Point = Point { x: 2., y: 3. };
type Result = std::result::Result<(), Box<dyn std::error::Error>>;

fn named<'a>(items: &'a mut Value, id: &str) -> &'a mut Value {
    items
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("找不到 {id}"))
}

// 只开放 normal，其他模式的模块和完整词表也必须在绑定前通过校验。
fn reject(fixture: &Fixture, cache: &mut Cache, lock: Option<&Path>, expected: &[&str]) {
    let error = Lab::load(&fixture.root, lock, cache)
        .and_then(|lab| lab.bind(&Ruleset::only(&["normal"]), POINT).map(drop))
        .expect_err("无效声明仍能绑定");
    for part in expected {
        assert!(error.contains(part), "缺少 {part:?}，实际错误为 {error}");
    }
}

#[test]
fn upgraded_defaults_leave_the_live_binding_and_saved_snapshot_unchanged() -> Result {
    let fixture = Fixture::new();
    let mut cache = Cache::new();
    let original = Lab::load(&fixture.root, None, &mut cache)?;
    let rules = Ruleset::only(&["normal"]);
    let live = original.bind(&rules, POINT)?;
    assert_eq!(live.evaluate("normal", "2^3^2")?.value, 512.);
    assert_eq!(cache.len(), 3);
    let lock = fixture.root.join("frozen.json");
    fs::write(&lock, original.snapshot())?;
    let mut snapshot = fixture.read("frozen.json");
    assert!(snapshot.get("defaults").is_none());
    let normal = named(&mut snapshot["modes"], "normal");
    assert_eq!(normal["parser"], "math");
    assert_eq!(normal["packs"], json!(["real", "right"]));

    let mut core = fixture.read("core.json");
    core["defaults"]["packs"] = json!(["real", "left"]);
    fixture.write("core.json", &core);
    let upgraded = Lab::load(&fixture.root, None, &mut cache)?;
    let pipelines = upgraded.bind(&upgraded.all_modes(), POINT)?;
    assert_eq!(pipelines.evaluate("normal", "2^3^2")?.value, 64.);
    assert_eq!(pipelines.evaluate("lab", "2^3^2")?.value, 512.);

    let restored = Lab::load(&fixture.root, Some(&lock), &mut cache)?;
    let replay = restored.bind(&rules, POINT)?;
    assert_eq!(replay.evaluate("normal", "2^3^2")?.value, 512.);
    assert_eq!(live.evaluate("normal", "2^3^2")?.value, 512.);
    assert_eq!(cache.len(), 3);
    Ok(())
}

#[test]
fn a_near_limit_manifest_can_reopen_its_larger_snapshot() -> Result {
    const LIMIT: usize = 256 * 1024;
    let fixture = Fixture::new();
    let mut cache = Cache::new();
    let mut core = fixture.read("core.json");
    // 用标题填充紧凑清单，保存时展开的默认项和摘要会让快照超过原限制。
    named(&mut core["modes"], "normal")["title"] = json!("");
    let title_len = LIMIT - 1 - serde_json::to_vec(&core)?.len();
    named(&mut core["modes"], "normal")["title"] = json!("a".repeat(title_len));
    fixture.write("core.json", &core);
    assert_eq!(fs::read(fixture.root.join("core.json"))?.len(), LIMIT - 1);
    let lab = Lab::load(&fixture.root, None, &mut cache)?;
    assert!(lab.snapshot().len() > LIMIT);
    let lock = fixture.root.join("frozen.json");
    fs::write(&lock, lab.snapshot())?;

    let replay = Lab::load(&fixture.root, Some(&lock), &mut cache)?;
    let pipelines = replay.bind(&Ruleset::only(&["normal"]), POINT)?;
    assert_eq!(pipelines.modes().next().unwrap().title.len(), title_len);
    assert_eq!(pipelines.evaluate("normal", "2^3^2")?.value, 512.);
    Ok(())
}

#[test]
fn replacing_one_module_at_the_same_path_rebinds_only_that_module() -> Result {
    let fixture = Fixture::new();
    let mut cache = Cache::new();
    let mut core = fixture.read("core.json");
    core["modes"]
        .as_array_mut()
        .unwrap()
        .retain(|m| m["id"] == "normal");
    fixture.write("core.json", &core);
    let original = Lab::load(&fixture.root, None, &mut cache)?;
    assert_eq!(cache.len(), 2);
    let lock = fixture.root.join("frozen.json");
    fs::write(&lock, original.snapshot())?;

    let guests = fixture.root.join("target/guests");
    fs::copy(guests.join("extended.wasm"), guests.join("real.wasm"))?;
    reject(
        &fixture,
        &mut cache,
        Some(&lock),
        &["normal", "basic", "SHA-256"],
    );
    assert_eq!(cache.len(), 2);

    core["defaults"]["packs"] = json!(["real", "right", "extra"]);
    fixture.write("core.json", &core);
    let upgraded = Lab::load(&fixture.root, None, &mut cache)?;
    let pipelines = upgraded.bind(&upgraded.all_modes(), POINT)?;
    assert_eq!(pipelines.evaluate("normal", "blend(2,6,.25)")?.value, 3.);
    assert_eq!(cache.len(), 3);
    Ok(())
}

#[test]
fn explicit_selections_never_fall_back_to_defaults() -> Result {
    let fixture = Fixture::new();
    let mut cache = Cache::new();
    let mut core = fixture.read("core.json");
    for (field, selection, missing) in [
        ("parser", json!("absent_parser"), "absent_parser"),
        ("packs", json!(["absent_pack"]), "absent_pack"),
    ] {
        named(&mut core["modes"], "normal")[field] = selection;
        fixture.write("core.json", &core);
        reject(&fixture, &mut cache, None, &["normal", missing]);
        named(&mut core["modes"], "normal")
            .as_object_mut()
            .unwrap()
            .remove(field);
    }
    named(&mut core["modes"], "normal")["packs"] = json!([]);
    fixture.write("core.json", &core);
    let lab = Lab::load(&fixture.root, None, &mut cache)?;
    let pipelines = lab.bind(&Ruleset::only(&["normal"]), POINT)?;
    assert!(pipelines.modes().next().unwrap().symbols.is_empty());
    assert!(pipelines.evaluate("normal", "2^3").is_err());
    Ok(())
}

#[test]
fn an_empty_pack_or_no_packs_still_requires_the_evaluator_handshake() -> Result {
    let fixture = Fixture::new();
    let mut cache = Cache::new();
    let mut core = fixture.read("core.json");
    core["modes"]
        .as_array_mut()
        .unwrap()
        .retain(|m| m["id"] == "normal");
    fixture.write("packs/real.json", &json!([]));
    // 导出签名合法，但握手只回一个 x。
    let incompatible = wat::parse_str(
        r#"(module
            (memory (export "memory") 2)
            (func (export "malloc") (param i32) (result i32) i32.const 4096)
            (func (export "_initialize"))
            (func (export "gwu_eval_postfix_v1") (param i32 i32 i32 i32) (result i32)
                local.get 0 i32.const 120 i32.store8
                i32.const 1))"#,
    )?;
    fs::write(fixture.root.join("target/guests/real.wasm"), incompatible)?;
    for packs in [json!(["real"]), json!([])] {
        named(&mut core["modes"], "normal")["packs"] = packs;
        fixture.write("core.json", &core);
        reject(&fixture, &mut cache, None, &["normal", "basic", "real/v1"]);
    }
    Ok(())
}

#[test]
fn a_lock_requires_explicit_parser_and_pack_selections_for_every_mode() -> Result {
    let fixture = Fixture::new();
    let mut cache = Cache::new();
    let lab = Lab::load(&fixture.root, None, &mut cache)?;
    let lock = fixture.root.join("frozen.json");
    for field in ["parser", "packs"] {
        let mut plan: Value = serde_json::from_str(lab.snapshot())?;
        named(&mut plan["modes"], "lab")
            .as_object_mut()
            .unwrap()
            .remove(field)
            .unwrap();
        fixture.write("frozen.json", &plan);
        reject(&fixture, &mut cache, Some(&lock), &["lab", "锁定"]);
    }
    Ok(())
}

#[test]
fn locked_modules_and_packs_require_matching_hashes_even_with_a_warm_cache() -> Result {
    let fixture = Fixture::new();
    let mut cache = Cache::new();
    let lab = Lab::load(&fixture.root, None, &mut cache)?;
    let lock = fixture.root.join("frozen.json");
    for (kind, id) in [("modules", "extended"), ("packs", "extra")] {
        let mut plan: Value = serde_json::from_str(lab.snapshot())?;
        let source = &mut named(&mut plan[kind], id)["source"];
        let bytes = fs::read(fixture.root.join(source["file"].as_str().unwrap()))?;
        let digest = source.as_object_mut().unwrap().remove("sha256").unwrap();
        assert_eq!(digest, format!("{:x}", Sha256::digest(bytes)));
        fixture.write("frozen.json", &plan);
        reject(&fixture, &mut cache, Some(&lock), &["lab", id, "SHA-256"]);

        named(&mut plan[kind], id)["source"]["sha256"] = json!("0".repeat(64));
        fixture.write("frozen.json", &plan);
        reject(&fixture, &mut cache, Some(&lock), &["lab", id, "SHA-256"]);
        fixture.write("core.json", &plan);
        reject(&fixture, &mut cache, None, &["lab", id, "SHA-256"]);
    }
    Ok(())
}

#[test]
fn unavailable_files_and_incompatible_modules_identify_the_unopened_mode() -> Result {
    let fixture = Fixture::new();
    let mut cache = Cache::new();
    Lab::load(&fixture.root, None, &mut cache)?;
    let original = fixture.read("core.json");
    for (kind, id) in [("modules", "extended"), ("packs", "extra")] {
        let mut core = original.clone();
        named(&mut core[kind], id)["source"]["file"] = json!("absent.file");
        fixture.write("core.json", &core);
        reject(&fixture, &mut cache, None, &["lab", id, "absent.file"]);
    }
    for (field, value, detail) in [
        ("entry", "gwu_parse_postfix_v1", "gwu_parse_postfix_v1"),
        (
            "entry",
            "gwu_eval_absent_postfix_v1",
            "gwu_eval_absent_postfix_v1",
        ),
        ("role", "parser", "角色"),
        ("abi", "buffer/v2", "buffer/v2"),
        ("format", "prefix/v1", "prefix/v1"),
    ] {
        let mut core = original.clone();
        named(&mut core["modules"], "extended")[field] = json!(value);
        fixture.write("core.json", &core);
        reject(&fixture, &mut cache, None, &["lab", "extended", detail]);
    }
    Ok(())
}

#[test]
fn unopened_mode_checks_both_function_implementations_and_grammar() {
    let fixture = Fixture::new();
    let mut cache = Cache::new();
    let original = fixture.read("packs/extra.json");
    for (field, value, detail) in [
        ("implementation", json!("absent_mix"), "absent_mix"),
        ("arity", json!(2), "mix"),
    ] {
        let mut pack = original.clone();
        named(&mut pack, "lab.blend")[field] = value;
        fixture.write("packs/extra.json", &pack);
        reject(
            &fixture,
            &mut cache,
            None,
            &["lab", "extra", "extended", detail],
        );
    }

    let mut pack = original;
    named(&mut pack, "lab.y")["symbols"][0]["text"] = json!("x");
    fixture.write("packs/extra.json", &pack);
    reject(
        &fixture,
        &mut cache,
        None,
        &["模式「lab」", "math", "lab.y", "real.x"],
    );
}
