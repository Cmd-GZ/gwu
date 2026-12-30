//! 为组合测试和冷启动测量准备同一份临时装配。
use crate::demo::{Directory, ROOT};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub fn sample() -> Directory {
    let dir = Directory::copy();
    for id in ["advance", "retreat", "shift", "point"] {
        let p = format!("target/guests/{id}.wasm");
        fs::copy(Path::new(ROOT).join(&p), dir.0.join(p)).expect("请先运行 build-guests.sh");
    }
    let action: Value = serde_json::from_str(include_str!("../tests/shift.json")).unwrap();
    let mut core = dir.read("core.json");
    core["actions"] = json!([action]);
    core["tasks"] = json!([]);
    dir.write("core.json", &core);
    dir
}
