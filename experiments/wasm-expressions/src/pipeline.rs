//! grammar/v1 与 postfix/v1 只属于这组可替换模块。Framework 不解释它们。
use std::collections::BTreeMap;
use std::fmt::Write;

use gwu_expressions::{Associativity, Fixity, Function, Grammar, Implementation, ParserTable};
use gwu_wasm_host::Guest;

use crate::{Answer, Modules, Point, Site, pack, sites};

const BUFFER: usize = 32 * 1024;
const MAX_SOURCE: usize = 256;
const MAX_SPELLINGS: usize = 96;

struct Postfix {
    code: String,
    sites: Option<Vec<Site>>,
}

fn grammar(table: ParserTable<'_>, implicit: Option<&str>) -> Result<String, String> {
    if table.active.len() + table.reserved.len() > MAX_SPELLINGS {
        return Err(format!("记法数量超过 {MAX_SPELLINGS}"));
    }
    let mut result = "grammar/v1".to_owned();
    if let Some(name) = implicit {
        // 隐式运算只借用一项仍然开放的中缀记法。
        if table
            .active
            .iter()
            .any(|s| s.text == name && matches!(s.fixity, Fixity::Infix(..)))
        {
            write!(result, " {name}").unwrap();
        } else if table.reserved.is_empty() && !table.active.is_empty() {
            return Err(format!("隐式运算缺少有效的中缀记法「{name}」"));
        }
    }
    result.push('\n');
    for (text, fixity) in table.reserved {
        match fixity {
            Fixity::Call => writeln!(result, "? {text} call"),
            Fixity::Circumfix(end) => writeln!(result, "? {text}\n? {end}"),
            _ => writeln!(result, "? {text}"),
        }
        .unwrap();
    }
    for s in table.active {
        write!(result, "{} {} {} ", s.function, s.arity, s.text).unwrap();
        match &s.fixity {
            Fixity::Atom => writeln!(result, "atom"),
            Fixity::Call => writeln!(result, "call"),
            Fixity::Prefix(p) => writeln!(result, "prefix {p}"),
            Fixity::Postfix(p) => writeln!(result, "postfix {p}"),
            Fixity::Circumfix(end) => writeln!(result, "circumfix {end}"),
            Fixity::Infix(p, assoc) => {
                let assoc = match assoc {
                    Associativity::Left => "left",
                    Associativity::Right => "right",
                    Associativity::NonAssoc => "none",
                };
                writeln!(result, "infix {p} {assoc}")
            }
        }
        .unwrap();
    }
    result.push('\n');
    Ok(result)
}

pub fn parser<C, V>(
    modules: &mut Modules<C, V>,
    id: &str,
    guest: Guest,
    implicit: Option<String>,
    with_sites: bool,
) -> Result<(), String> {
    let syntax = Grammar {
        symbols: vec![],
        valid_function_name: pack::word,
    };
    modules.register_declared_parser(id, syntax, move |table| {
        let active = with_sites.then(|| table.active.to_vec());
        let prefix = grammar(table, implicit.as_deref())?;
        let implicit = implicit.clone();
        let guest = guest.clone();
        // 两种握手都会用同一份 grammar/v1 输入校验声明，只做一次。
        let (option, expected) = if with_sites {
            (2, "sites/v1")
        } else {
            (0, "grammar/v1")
        };
        let reply = guest
            .call_with_capacity(&prefix, option, BUFFER)
            .map_err(|e| format!("{expected}，{e}"))?;
        if reply != expected {
            return Err(format!("解析模块不支持 {expected}"));
        }
        Ok(move |text: &str| {
            if text.len() > MAX_SOURCE {
                let position = text
                    .char_indices()
                    .take_while(|(i, c)| i + c.len_utf8() <= MAX_SOURCE)
                    .count()
                    + 1;
                return Err(format!(
                    "第 {position} 个字符处表达式超过 {MAX_SOURCE} 字节"
                ));
            }
            let request = format!("{prefix}{text}");
            if let Some(active) = &active {
                let reply = guest
                    .call_bytes(request.as_bytes(), 3, 64 * 1024)
                    .map_err(|e| e.to_string())?;
                let (code, sites) = sites::decode(&reply, text, active, implicit.as_deref())?;
                Ok(Postfix {
                    code,
                    sites: Some(sites),
                })
            } else {
                let code = guest
                    .call_with_capacity(&request, 1, BUFFER)
                    .map_err(|e| e.to_string())?;
                Ok(Postfix { code, sites: None })
            }
        })
    })
}

pub fn check_pack(guest: &Guest, functions: &[Function<String>]) -> Result<(), String> {
    let mut request = String::new();
    for function in functions {
        write!(request, "@{}/{} ", function.apply, function.arity).unwrap();
    }
    let reply = guest
        .call_with_capacity(&request, 0, BUFFER)
        .map_err(|e| e.to_string())?;
    if reply != "real/v1" {
        return Err("求值模块不支持 real/v1".into());
    }
    Ok(())
}

// 任何客体输出都必须重新按本局 ID、参数个数和栈深验证，不能直接调用实现名。
fn link(
    postfix: &str,
    functions: &BTreeMap<String, Implementation<String>>,
) -> Result<String, String> {
    let mut request = String::new();
    let mut depth = 0usize;
    for (index, token) in postfix.split(' ').enumerate() {
        if index >= 2 * MAX_SOURCE {
            return Err("后缀指令过多".into());
        }
        if index > 0 {
            request.push(' ');
        }
        if let Some(n) = token.strip_prefix('#') {
            if !n.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                || !n.parse::<f64>().is_ok_and(f64::is_finite)
            {
                return Err("非法数字字面量".into());
            }
            write!(request, "#{n}").unwrap();
        } else {
            let (id, count) = token
                .strip_prefix('@')
                .and_then(|s| s.split_once('/'))
                .ok_or("非法后缀指令")?;
            let function = functions
                .get(id)
                .ok_or_else(|| format!("本局未开放函数「{id}」"))?;
            if count != function.arity.to_string() {
                return Err(format!("函数「{id}」参数个数不匹配"));
            }
            depth = depth
                .checked_sub(usize::from(function.arity))
                .ok_or("后缀指令缺少操作数")?;
            write!(request, "@{}/{count}", function.apply).unwrap();
        }
        depth += 1;
        if request.len() >= BUFFER {
            return Err("求值请求过长".into());
        }
    }
    if depth != 1 {
        return Err("后缀指令未归约为一个值".into());
    }
    Ok(request)
}

pub fn evaluator<C, V>(
    modules: &mut Modules<C, V>,
    id: &str,
    run: impl Fn(&C, &str) -> Result<V, String> + 'static,
) -> Result<(), String> {
    modules.register_function_evaluator(
        id,
        move |context,
              Postfix {
                  code: postfix,
                  sites,
              },
              functions| {
            let program = link(&postfix, functions)?;
            let value = run(context, &program)?;
            Ok(Answer {
                postfix,
                sites,
                value,
            })
        },
    )
}

pub fn scalar(modules: &mut Modules<Point, f64>, id: &str, guest: Guest) -> Result<(), String> {
    evaluator(modules, id, move |point, program| {
        let request = format!("{:e} {:e} {program}", point.x, point.y);
        let reply = guest
            .call_with_capacity(&request, 1, BUFFER)
            .map_err(|e| e.to_string())?;
        reply
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite())
            .ok_or_else(|| "求值结果不是有限实数".into())
    })
}
