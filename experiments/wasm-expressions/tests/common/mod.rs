use serde_json::Value;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Fixture {
    pub root: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        // 只回收本次成功新建的目录。进程号复用时跳过已有目录。
        let fixture = loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let root =
                std::env::temp_dir().join(format!("gwu-expressions-{}-{n}", std::process::id()));
            match builder.create(&root) {
                Ok(()) => break Self { root },
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("无法新建 {}，{e}", root.display()),
            }
        };
        let source = Path::new(env!("CARGO_MANIFEST_DIR"));
        fs::create_dir_all(fixture.root.join("target/guests")).unwrap();
        fs::create_dir(fixture.root.join("packs")).unwrap();
        for file in [
            "core.json",
            "target/guests/parser.wasm",
            "target/guests/real.wasm",
            "target/guests/extended.wasm",
            "packs/real.json",
            "packs/right.json",
            "packs/left.json",
            "packs/extra.json",
        ] {
            fs::copy(source.join(file), fixture.root.join(file))
                .unwrap_or_else(|e| panic!("无法复制 {file}，{e}"));
        }
        fixture
    }

    pub fn read(&self, file: &str) -> Value {
        serde_json::from_slice(&fs::read(self.root.join(file)).unwrap()).unwrap()
    }

    pub fn write(&self, file: &str, json: &Value) {
        fs::write(self.root.join(file), serde_json::to_vec(json).unwrap()).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.root) {
            eprintln!("无法清理 {}，{e}", self.root.display());
        }
    }
}
