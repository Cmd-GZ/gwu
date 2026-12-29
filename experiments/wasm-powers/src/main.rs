//! 独立加载两个 Wasm 文件。Framework 只看见这对模块约定的 Prefix 类型。
mod runtime;
#[cfg(test)]
mod tests;

use std::{
    env,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Instant,
};

use gwu_framework::{Core, Defaults, Grammar, Mode, Registry, Ruleset, Symbol};
use runtime::{Cache, MAX_MODULE};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Modules = Registry<(), Answer, ()>;
const PARSE: &str = "gwu_parse_pow_prefix_v1";
const EVALUATE: &str = "gwu_eval_pow_prefix_v1";

struct Prefix(String);

#[derive(Debug)]
struct Answer {
    prefix: String,
    value: u32,
}

fn register(cache: &mut Cache, parser: &[u8], evaluator: &[u8]) -> Result<Modules> {
    let parser = cache
        .bind(parser, PARSE)
        .map_err(|e| format!("乘方模式（left、right）绑定 parser.wasm 失败，{e}"))?;
    let evaluator = cache
        .bind(evaluator, EVALUATE)
        .map_err(|e| format!("乘方模式（left、right）绑定 evaluator.wasm 失败，{e}"))?;
    let mut modules = Modules::default();
    for (name, order) in [("left", 0), ("right", 1)] {
        let guest = parser.clone();
        let grammar = Grammar {
            symbols: vec![Symbol::new("^", "a^b", "非负整数乘方")],
            valid_function_name: |_| false,
        };
        modules.register_parser(name, grammar, move |text, _| {
            if text.len() > 256 {
                return Err("表达式超过 256 字节".into());
            }
            guest
                .call(text, order)
                .map(Prefix)
                .map_err(|e| e.to_string())
        })?;
    }
    modules.register_evaluator("u32", move |_, Prefix(prefix)| {
        let reply = evaluator.call(&prefix, 0).map_err(|e| e.to_string())?;
        let value = reply.parse().map_err(|_| "求值器返回的结果不是 u32")?;
        Ok(Answer { prefix, value })
    })?;
    Ok(modules)
}

fn core() -> Core {
    let mut left = Mode::new("left", "左结合", "u32");
    left.parser = Some("left".into());
    Core {
        id: "powers".into(),
        modes: vec![left, Mode::new("right", "右结合", "u32")],
    }
}

fn defaults() -> Defaults {
    Defaults {
        parser: Some("right".into()),
        ..Defaults::default()
    }
}

fn read_guest(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|e| format!("{}，请先运行 build-guests.sh。{e}", path.display()))?
        .take((MAX_MODULE + 1) as u64)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn default_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("target/guests")
}

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let input = args
        .next()
        .unwrap_or_else(|| "2^3^2".into())
        .into_string()
        .map_err(|_| "表达式需要 UTF-8 文本")?;
    let dir = args.next().map(PathBuf::from).unwrap_or_else(default_dir);
    if args.next().is_some() {
        return Err("用法为 gwu-wasm-powers [表达式 [模块目录]]".into());
    }
    let parser = read_guest(&dir.join("parser.wasm"))?;
    let evaluator = read_guest(&dir.join("evaluator.wasm"))?;
    let mut cache = Cache::new();
    for label in ["首次装配", "再次装配"] {
        let before = cache.len();
        let start = Instant::now();
        let modules = register(&mut cache, &parser, &evaluator)?;
        let mut room =
            modules.open(&core(), &defaults(), &Ruleset::only(&["left", "right"]), ())?;
        println!(
            "{label} {:?}，新增编译 {} 个模块",
            start.elapsed(),
            cache.len() - before
        );
        for mode in ["left", "right"] {
            let submit = Instant::now();
            let receipt = room.submit(mode, &input)?;
            let Answer { prefix, value } = receipt.result;
            println!(
                "  #{} {mode}  {input} → {prefix} = {value}  ({:?})",
                receipt.id,
                submit.elapsed()
            );
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
