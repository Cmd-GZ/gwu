//! 路线图第一步。用两种中间表示验证乘方分组与启动前的接口检查。

mod ast;
mod parser;
mod prefix;
#[cfg(test)]
mod tests;

use std::{env, process::ExitCode};

use ast::Ast;
use parser::{Associativity, parse};
use prefix::Prefix;

#[derive(Debug)]
enum Parser {
    Ast,
    Prefix,
}

#[derive(Debug)]
enum Evaluator {
    Ast,
    Prefix,
}

fn checked_pow(base: u32, exponent: u32) -> Result<u32, String> {
    base.checked_pow(exponent)
        .ok_or_else(|| format!("{base}^{exponent} 超出 u32 范围"))
}

// 绑定只看模块声明。返回的函数才接收表达式，输出可读分组与求值结果。
type Pipeline = fn(&str, Associativity) -> Result<(String, u32), String>;

fn bind(mode: &str, parser: Parser, evaluator: Evaluator) -> Result<Pipeline, String> {
    match (parser, evaluator) {
        (Parser::Ast, Evaluator::Ast) => Ok(|text, order| {
            let tree = parse::<Ast>(text, order)?;
            Ok((tree.to_string(), tree.evaluate()?))
        }),
        (Parser::Prefix, Evaluator::Prefix) => Ok(|text, order| {
            let tokens = parse::<Prefix>(text, order)?;
            Ok((tokens.to_string(), tokens.evaluate()?))
        }),
        (output, input) => Err(format!(
            "模式「{mode}」接口不匹配，Parser::{output:?} 无法直连 Evaluator::{input:?}"
        )),
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let (text, evaluator) = match args {
        [] => ("2^3^2", Evaluator::Prefix),
        [arg] if arg == "--mismatch" => ("2^3^2", Evaluator::Ast),
        [arg] => (arg.as_str(), Evaluator::Prefix),
        _ => return Err("请传入一个用引号括起的表达式，或使用 --mismatch".into()),
    };
    let ast = bind("乘方", Parser::Ast, Evaluator::Ast)?;
    let prefix = bind("乘方", Parser::Prefix, evaluator)?;

    for (name, order) in [
        ("右结合", Associativity::Right),
        ("左结合", Associativity::Left),
    ] {
        let (group, ast_value) = ast(text, order)?;
        let (tokens, prefix_value) = prefix(text, order)?;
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
