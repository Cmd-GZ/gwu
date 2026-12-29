//! cargo run --release --locked --example measure
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gwu_framework::{Ruleset, SubmitError};
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;
use serde_json::Value;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const POINT: Point = Point { x: 2., y: 3. };
const INPUT: &str = "x^3^2";

struct Fixtures(PathBuf);

impl Drop for Fixtures {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            eprintln!("清理 {} 失败，{e}", self.0.display());
        }
    }
}

fn fixtures() -> Result<Fixtures> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let dir = std::env::temp_dir().join(format!("gwu-measure-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir)?;
    let tmp = Fixtures(dir);
    let src = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut plan: Value = serde_json::from_slice(&fs::read(src.join("core.json"))?)?;
    let modes = plan["modes"].as_array_mut().ok_or("缺少模式列表")?;
    modes.retain(|m| m["id"] == "normal");
    assert_eq!(modes.len(), 1);
    // 两份清单都声明两个求值器，仅改变 normal 选用的那一个。
    for evaluator in ["basic", "extended"] {
        let root = tmp.0.join(evaluator);
        fs::create_dir_all(root.join("target/guests"))?;
        fs::create_dir(root.join("packs"))?;
        for file in [
            "target/guests/parser.wasm",
            "target/guests/real.wasm",
            "target/guests/extended.wasm",
            "packs/real.json",
            "packs/right.json",
        ] {
            fs::copy(src.join(file), root.join(file))?;
        }
        plan["modes"][0]["evaluator"] = evaluator.into();
        fs::write(root.join("core.json"), serde_json::to_vec(&plan)?)?;
    }
    Ok(tmp)
}

#[derive(Default)]
struct Timings(BTreeMap<&'static str, Vec<Duration>>);

impl Timings {
    fn measure<T>(&mut self, label: &'static str, run: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let result = run();
        let elapsed = start.elapsed();
        self.0.entry(label).or_default().push(elapsed);
        result
    }
}

fn main() -> Result<()> {
    let tmp = fixtures()?;
    let basic = tmp.0.join("basic");
    let extended = tmp.0.join("extended");
    let rules = Ruleset::only(&["normal"]);
    let mut limited = rules.clone();
    limited.modes[0].disabled_symbols.push("^".into());
    let mut t = Timings::default();

    for _ in 0..21 {
        let mut cache = Cache::new();
        assert!(cache.is_empty());
        let lab = t.measure("1 首次装配 load (+2)", || {
            Lab::load(&basic, None, &mut cache)
        })?;
        assert_eq!(cache.len(), 2);
        let mut room = t.measure("2 首次开房 open (+0)", || lab.open(&rules, POINT))?;
        let answer = t
            .measure("3 单次提交 submit (+0)", || {
                room.submit("normal", INPUT)
            })?
            .result;
        assert_eq!(answer.value, 512.);
        let mut other = t.measure("4 再次开房 open (+0)", || lab.open(&rules, POINT))?;
        t.measure("5 修改规则 start_round，禁用 ^ (+0)", || {
            other.start_round(&limited)
        })?;
        assert!(matches!(
            other.submit("normal", INPUT),
            Err(SubmitError::Parse(_))
        ));
        let alternative = other.submit("normal", "x**3**2")?.result;
        assert_eq!(alternative.postfix, answer.postfix);
        assert_eq!(alternative.value, answer.value);
        assert_ne!(alternative.sites, answer.sites);
        assert_eq!(room.submit("normal", INPUT)?.result, answer);
        assert_eq!(cache.len(), 2);

        let warm = t.measure("6 同配置再次装配 load (+0)", || {
            Lab::load(&basic, None, &mut cache)
        })?;
        assert_eq!(cache.len(), 2);
        assert_eq!(warm.snapshot(), lab.snapshot());
        assert_eq!(
            warm.open(&rules, POINT)?.submit("normal", INPUT)?.result,
            answer
        );
        let swapped = t.measure("7 仅更换求值器后装配 load (+1)", || {
            Lab::load(&extended, None, &mut cache)
        })?;
        assert_eq!(cache.len(), 3);
        assert_eq!(
            swapped.open(&rules, POINT)?.submit("normal", INPUT)?.result,
            answer
        );
    }

    println!("normal，x=2，{INPUT} = 512。括号内为新增编译模块数。");
    println!("同一进程，每轮新建 Cache。仅计所列 API 调用，load 含文件读取、校验及装配。");
    for (label, mut samples) in t.0 {
        samples.sort_unstable();
        let n = samples.len();
        println!("{label}，{n} 次，中位数 {:.3?}", samples[n / 2]);
    }
    Ok(())
}
