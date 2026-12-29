use std::env;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use gwu_expressions::{ModeRules, Position, Ruleset};
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;

const HELP: &str = "gwu-wasm-expressions [--root 目录] [--lock 新文件 | --locked 快照]
    [--mode 模式] [--point x y] [--disable 函数ID] [--hide 记法] [--hide-form 位置 记法]
    [--list] [--sites] [--] [表达式]
默认在 normal 模式的 (2,3) 处计算 2^3^2。位置可选 atom、call、prefix、infix、postfix、circumfix。";

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut save = None;
    let mut lock = None;
    let mut list = false;
    let mut sites = false;
    let mut rule = ModeRules::new("normal");
    let mut point = Point { x: 2., y: 3. };
    let mut expression = None;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} 缺少参数"));
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(());
            }
            "--root" => root = PathBuf::from(value()?),
            "--mode" => rule.id = value()?,
            "--disable" => rule.disabled_functions.push(value()?),
            "--hide" => rule.disabled_symbols.push(value()?),
            "--hide-form" => {
                let position = match value()?.as_str() {
                    "atom" => Position::Atom,
                    "call" => Position::Call,
                    "prefix" => Position::Prefix,
                    "infix" => Position::Infix,
                    "postfix" => Position::Postfix,
                    "circumfix" => Position::Circumfix,
                    name => return Err(format!("未知记法位置「{name}」\n{HELP}").into()),
                };
                rule.disabled_forms.push((value()?, position));
            }
            "--list" => list = true,
            "--sites" => sites = true,
            "--point" => {
                point = Point {
                    x: value()?.parse()?,
                    y: value()?.parse()?,
                }
            }
            "--lock" if save.is_none() => save = Some(PathBuf::from(value()?)),
            "--locked" if lock.is_none() => lock = Some(PathBuf::from(value()?)),
            "--" if expression.is_none() => {
                expression = Some(value()?);
                if args.next().is_some() {
                    return Err(HELP.into());
                }
            }
            _ if arg.starts_with("--") || expression.is_some() => return Err(HELP.into()),
            _ => expression = Some(arg),
        }
    }
    if save.is_some() && lock.is_some() {
        return Err("--lock 和 --locked 不能同时使用".into());
    }
    if !point.x.is_finite() || !point.y.is_finite() {
        return Err("求值点必须有限".into());
    }

    let mut cache = Cache::new();
    let started = Instant::now();
    let lab = Lab::load(&root, lock.as_deref(), &mut cache)?;
    let mode = rule.id.clone();
    let pipelines = lab.bind(&Ruleset { modes: vec![rule] }, point)?;
    eprintln!(
        "装配并绑定 {:?}，编译 {} 个不同模块",
        started.elapsed(),
        cache.len()
    );
    if let Some(path) = save {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| format!("不能新建锁文件 {}，{e}", path.display()))?;
        writeln!(file, "{}", lab.snapshot())?;
        eprintln!("已写入 {}", path.display());
    }
    if list {
        for offer in pipelines.modes() {
            println!("{}　{}", offer.id, offer.title);
            for s in offer.symbols {
                println!("  {}　{}", s.usage, s.description);
            }
        }
        if expression.is_none() {
            return Ok(());
        }
    }
    let source = expression.as_deref().unwrap_or("2^3^2");
    let start = Instant::now();
    let result = pipelines.evaluate(&mode, source)?;
    let elapsed = start.elapsed();
    println!("{source} → {} = {}", result.postfix, result.value);
    if sites {
        let records = result
            .sites
            .ok_or("当前清单未启用原文位置，请检查解析器的 source_map")?;
        let chars = source.chars().collect::<Vec<_>>();
        for site in records {
            let name = if site.token.is_empty() {
                "隐式".to_owned()
            } else {
                chars[site.token.clone()].iter().collect()
            };
            println!(
                "  {} {:?} {name}  [{}, {})  右端 {}",
                site.function, site.position, site.token.start, site.token.end, site.scope_end
            );
        }
    }
    eprintln!("单次求值 {elapsed:?}");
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
