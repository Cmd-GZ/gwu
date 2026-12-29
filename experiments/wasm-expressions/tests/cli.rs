mod common;

use common::Fixture;
use serde_json::json;
use std::{fs, process::Command};

fn run(fixture: &Fixture, args: &[&str]) -> Result<String, String> {
    let output = Command::new(env!("CARGO_BIN_EXE_gwu-wasm-expressions"))
        .current_dir(&fixture.root)
        .args(["--root", "."])
        .args(args)
        .output()
        .unwrap();
    if output.status.success() {
        Ok(String::from_utf8(output.stdout).unwrap())
    } else {
        Err(String::from_utf8(output.stderr).unwrap())
    }
}

#[test]
fn hiding_infix_minus_keeps_prefix_minus_in_hints_and_expressions() {
    let fixture = Fixture::new();
    // 双负号以 -- 开头，需要命令行分隔符才能作为表达式传入。
    let output = run(
        &fixture,
        &["--hide-form", "infix", "-", "--list", "--", "--x"],
    )
    .unwrap();
    let listed = |usage| {
        output
            .lines()
            .any(|line| line.split_whitespace().next() == Some(usage))
    };
    assert!(listed("-a") && !listed("a-b"), "{output}");
    assert!(
        output.trim_end().ends_with("@real.neg/1 @real.neg/1 = 2"),
        "{output}"
    );
    let error = run(&fixture, &["--hide-form", "infix", "-", "x-1"]).unwrap_err();
    assert!(error.contains("解析失败"), "{error}");
}

#[test]
fn lock_never_overwrites_and_locked_replays_the_original_defaults() {
    let fixture = Fixture::new();
    let lock = fixture.root.join("room.json");
    let save = ["--lock", "room.json", "2^3^2"];
    let original = run(&fixture, &save).unwrap();
    assert!(original.trim_end().ends_with(" = 512"), "{original}");
    let bytes = fs::read(&lock).unwrap();

    let mut core = fixture.read("core.json");
    core["defaults"]["packs"] = json!(["real", "left"]);
    fixture.write("core.json", &core);
    let updated = run(&fixture, &["2^3^2"]).unwrap();
    assert!(updated.trim_end().ends_with(" = 64"), "{updated}");
    let error = run(&fixture, &save).unwrap_err();
    assert!(error.contains("room.json"), "{error}");
    assert_eq!(fs::read(&lock).unwrap(), bytes);
    assert_eq!(
        run(&fixture, &["--locked", "room.json", "2^3^2"]).unwrap(),
        original
    );
}
