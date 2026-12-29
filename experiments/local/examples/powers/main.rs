//! 用两种中间表示验证乘方分组以及表达式管线的绑定检查。

mod ast;
mod parser;
mod prefix;
#[cfg(test)]
mod tests;

use std::{env, process::ExitCode};

use ast::Ast;
use gwu_expressions::{Defaults, Grammar, Mode, Pipelines, Plan, Registry, Ruleset};
use parser::{Associativity, parse};
use prefix::Prefix;

type ResultPair = (String, u32);
type Modules = Registry<(), ResultPair, ()>;
const ORDERS: [(&str, Associativity); 2] = [
    ("右结合", Associativity::Right),
    ("左结合", Associativity::Left),
];

fn checked_pow(base: u32, exponent: u32) -> Result<u32, String> {
    base.checked_pow(exponent)
        .ok_or_else(|| format!("{base}^{exponent} 超出 u32 范围"))
}

fn modules() -> Result<Modules, String> {
    let mut modules = Modules::default();
    let grammar = Grammar {
        symbols: vec![],
        valid_function_name: |_| false,
    };
    for (name, order) in ORDERS {
        modules.register_parser(&format!("ast-{name}"), grammar.clone(), move |text, _| {
            parse::<Ast>(text, order)
        })?;
        modules.register_parser(
            &format!("prefix-{name}"),
            grammar.clone(),
            move |text, _| parse::<Prefix>(text, order),
        )?;
    }
    modules.register_evaluator("ast", |_, tree: Ast| {
        Ok((tree.to_string(), tree.evaluate()?))
    })?;
    modules.register_evaluator("prefix", |_, tokens: Prefix| {
        Ok((tokens.to_string(), tokens.evaluate()?))
    })?;
    Ok(modules)
}

fn bind<'a>(
    modules: &'a Modules,
    parser: &str,
    evaluator: &str,
) -> Result<Pipelines<'a, (), ResultPair, ()>, String> {
    let modes = ORDERS.map(|(name, _)| {
        let mut mode = Mode::new(name, name, evaluator);
        mode.parser = Some(format!("{parser}-{name}"));
        mode
    });
    let plan = Plan {
        id: "乘方".into(),
        modes: modes.into(),
    };
    let rules = Ruleset::only(&ORDERS.map(|(name, _)| name));
    modules.bind(&plan, &Defaults::default(), &rules, ())
}

fn run(args: &[String]) -> Result<(), String> {
    let (text, evaluator) = match args {
        [] => ("2^3^2", "prefix"),
        [arg] if arg == "--mismatch" => ("2^3^2", "ast"),
        [arg] => (arg.as_str(), "prefix"),
        _ => return Err("请传入一个用引号括起的表达式，或使用 --mismatch".into()),
    };
    let modules = modules()?;
    let ast = bind(&modules, "ast", "ast")?;
    let prefix = bind(&modules, "prefix", evaluator)?;

    for (name, _) in ORDERS {
        let (group, ast_value) = ast.evaluate(name, text).map_err(|e| e.to_string())?;
        let (tokens, prefix_value) = prefix.evaluate(name, text).map_err(|e| e.to_string())?;
        if ast_value != prefix_value {
            return Err(format!(
                "{name}结果不一致，AST 得到 {ast_value}，前缀得到 {prefix_value}"
            ));
        }
        println!("{name}   {group} = {ast_value}   {tokens} = {prefix_value}");
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
