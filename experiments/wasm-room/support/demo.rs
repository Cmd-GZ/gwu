//! 测试与测量只修改各自的临时副本。
use std::fs;
use std::path::{Path, PathBuf};

#[path = "scratch.rs"]
mod scratch;

use serde_json::Value;

pub const ROOT: &str = env!("CARGO_MANIFEST_DIR");

pub fn select_default(catalog: &mut Value, slot: &str, id: &str) {
    let entry = catalog["defaults"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|s| s["slot"] == slot)
        .unwrap_or_else(|| panic!("示例清单缺少默认项 {slot}"));
    entry["module"] = Value::from(id);
}

pub struct Directory(pub PathBuf);

impl Directory {
    pub fn empty() -> Self {
        Self(scratch::create())
    }

    pub fn copy() -> Self {
        let dir = Self::empty();
        fs::create_dir_all(dir.0.join("target/guests")).unwrap();
        for file in [
            "core.json",
            "catalog.json",
            "target/guests/set.wasm",
            "target/guests/swap.wasm",
            "target/guests/rotate.wasm",
            "target/guests/reverse.wasm",
        ] {
            fs::copy(Path::new(ROOT).join(file), dir.0.join(file)).unwrap_or_else(|e| {
                panic!("请先运行 experiments/wasm-room/build-guests.sh，{file}，{e}")
            });
        }
        dir
    }

    pub fn read(&self, file: &str) -> Value {
        serde_json::from_slice(&fs::read(self.0.join(file)).unwrap()).unwrap()
    }

    pub fn write(&self, file: &str, value: &Value) {
        fs::write(self.0.join(file), serde_json::to_vec(value).unwrap()).unwrap();
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
