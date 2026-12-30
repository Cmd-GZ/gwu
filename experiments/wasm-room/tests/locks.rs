//! 从命令行更新锁。每项测试使用独立目录，不改动示例文件。
use std::{fs, process::Command};

use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use serde_json::{Value, json};

#[path = "../support/demo.rs"]
mod demo;
use demo::Directory;

const LOCK: &str = "target/room.lock.json";
const LIMIT: usize = 1024 * 1024;

fn cli(dir: &Directory, args: &[&str], success: bool) -> Vec<u8> {
    let output = Command::new(env!("CARGO_BIN_EXE_gwu-wasm-room"))
        .current_dir(&dir.0)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(if success { 0 } else { 1 }),
        "{args:?} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    if success {
        output.stdout
    } else {
        assert!(output.stdout.is_empty());
        output.stderr
    }
}

#[test]
fn a_failed_refresh_preserves_the_previous_lock_and_a_successful_one_replaces_it() {
    let dir = Directory::copy();
    let path = dir.0.join(LOCK);
    let update = ["lock", ".", "--output", LOCK];
    let check = ["--locked", LOCK, "check", "."];
    let original = cli(&dir, &["lock", "."], true);
    assert!(original.ends_with(b"\n"));
    assert!(cli(&dir, &update, true).is_empty());
    assert_eq!(fs::read(&path).unwrap(), original);

    let mut catalog = dir.read("catalog.json");
    demo::select_default(&mut catalog, "motion", "absent");
    dir.write("catalog.json", &catalog);
    for output in [LOCK, "target/new.json"] {
        let error = cli(&dir, &["lock", ".", "--output", output], false);
        assert!(String::from_utf8_lossy(&error).contains("absent"));
    }
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(!dir.0.join("target/new.json").exists());
    cli(&dir, &check, true);

    demo::select_default(&mut catalog, "motion", "back");
    dir.write("catalog.json", &catalog);
    // 更新前已撤下旧二进制。识别旧锁不要求重装旧版房间。
    fs::remove_file(dir.0.join("target/guests/rotate.wasm")).unwrap();
    cli(&dir, &check, false);
    cli(&dir, &update, true);
    assert_eq!(
        dir.read(LOCK)["core"]["tasks"][0]["source"]["module"],
        "back"
    );
    cli(&dir, &check, true);
    assert_eq!(fs::read_dir(dir.0.join("target")).unwrap().count(), 2);
}

#[test]
fn writing_a_lock_never_replaces_inputs_or_other_files() {
    let dir = Directory::copy();
    cli(&dir, &["lock", ".", "--output", LOCK], true);
    dir.write("other.json", &json!({"version":1,"core":{},"modules":[]}));
    for name in [
        "core.json",
        "catalog.json",
        "target/guests/set.wasm",
        "other.json",
    ] {
        let file = dir.0.join(name);
        let before = fs::read(&file).unwrap();
        let error = cli(&dir, &["lock", ".", "--output", name], false);
        assert!(String::from_utf8_lossy(&error).contains(name));
        assert_eq!(fs::read(&file).unwrap(), before);
    }
    for name in ["target", "missing/lock.json"] {
        cli(&dir, &["lock", ".", "--output", name], false);
    }
    cli(
        &dir,
        &[
            "--locked",
            LOCK,
            "lock",
            ".",
            "--output",
            "./target/room.lock.json",
        ],
        false,
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let link = dir.0.join("linked.json");
        std::os::unix::fs::symlink(LOCK, &link).unwrap();
        cli(&dir, &["lock", ".", "--output", "linked.json"], false);
        assert!(link.is_symlink());

        let path = dir.0.join(LOCK);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
        cli(&dir, &["lock", ".", "--output", LOCK], false);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        cli(&dir, &["lock", ".", "--output", LOCK], true);
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o640);
    }
    cli(&dir, &["--locked", LOCK, "check", "."], true);
}

#[test]
fn failed_revalidation_cleans_the_staged_file_and_keeps_the_old_lock() -> Result<(), String> {
    let dir = Directory::copy();
    let path = dir.0.join(LOCK);
    let mut cache = Cache::new();
    let bundle = Bundle::load(&dir.0, None, &mut cache)?;
    bundle.save_lock(&dir.0, &path, &mut cache)?;
    let original = fs::read(&path).unwrap();
    let mut catalog = dir.read("catalog.json");
    demo::select_default(&mut catalog, "motion", "back");
    dir.write("catalog.json", &catalog);
    let update = Bundle::load(&dir.0, None, &mut cache)?;
    fs::write(dir.0.join("target/guests/reverse.wasm"), b"changed").unwrap();
    for destination in [path.clone(), dir.0.join("target/new.json")] {
        let error = update
            .save_lock(&dir.0, &destination, &mut cache)
            .unwrap_err();
        assert!(error.contains("SHA-256"), "{error}");
    }
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read_dir(dir.0.join("target")).unwrap().count(), 2);
    Bundle::load(&dir.0, Some(&path), &mut cache)?;
    Ok(())
}

#[test]
fn compact_locks_round_trip_up_to_the_exact_byte_limit() {
    let dir = Directory::copy();
    // 同一个默认项被多个位置引用。展开后，只有缩进会让锁超限。
    let key = "x".repeat(3900);
    let mut catalog = dir.read("catalog.json");
    let store = catalog["modules"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry["id"] == "store")
        .unwrap();
    store["id"] = json!(key);
    demo::select_default(&mut catalog, "motion", &key);
    dir.write("catalog.json", &catalog);
    let mut core = dir.read("core.json");
    let mut action = core["actions"][0].clone();
    action["steps"] = json!([{"default":"motion"}]);
    core["tasks"] = json!([]);
    core["actions"] = Value::Array(
        (0..256)
            .map(|i| {
                action["id"] = json!(format!("a{i}"));
                action.clone()
            })
            .collect(),
    );
    dir.write("core.json", &core);
    let compact = cli(&dir, &["lock", "."], true);
    let parsed: Value = serde_json::from_slice(&compact).unwrap();
    assert!(serde_json::to_vec_pretty(&parsed).unwrap().len() > LIMIT);
    let size = serde_json::to_vec(&parsed).unwrap().len();
    assert!(size < LIMIT);
    assert!(compact.len() <= LIMIT);

    // 任一输出方式都应能写到恰好 1 MiB，且普通锁加载器仍能读回。
    let id = "a".repeat(core["id"].as_str().unwrap().len() + LIMIT - size);
    core["id"] = json!(id);
    dir.write("core.json", &core);
    let full = cli(&dir, &["lock", "."], true);
    assert_eq!(full.len(), LIMIT);
    cli(&dir, &["lock", ".", "--output", LOCK], true);
    assert_eq!(fs::read(dir.0.join(LOCK)).unwrap(), full);
    assert_eq!(cli(&dir, &["--locked", LOCK, "lock", "."], true), full);

    core["id"] = json!(id + "a");
    dir.write("core.json", &core);
    let error = cli(&dir, &["lock", ".", "--output", LOCK], false);
    assert!(String::from_utf8_lossy(&error).contains("1 MiB"));
    assert_eq!(fs::read(dir.0.join(LOCK)).unwrap(), full);
    let mut too_large = full;
    too_large.push(b'\n');
    fs::write(dir.0.join(LOCK), too_large).unwrap();
    cli(&dir, &["--locked", LOCK, "check", "."], false);
}
