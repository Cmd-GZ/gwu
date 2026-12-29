//! 声明与界面提示来自同一份数据。实现名只供求值器绑定。
use gwu_expressions::{Associativity, Fixity, Function, Symbol};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    id: String,
    arity: u8,
    implementation: String,
    description: String,
    symbols: Vec<Notation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Notation {
    text: String,
    usage: String,
    form: Form,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
enum Form {
    Atom,
    Call,
    Prefix(u8),
    Infix {
        precedence: u8,
        associativity: Assoc,
    },
    Postfix(u8),
    Circumfix(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Assoc {
    Left,
    Right,
    None,
}

impl From<Form> for Fixity {
    fn from(value: Form) -> Self {
        match value {
            Form::Atom => Self::Atom,
            Form::Call => Self::Call,
            Form::Prefix(p) => Self::Prefix(p),
            Form::Infix {
                precedence,
                associativity,
            } => Self::Infix(
                precedence,
                match associativity {
                    Assoc::Left => Associativity::Left,
                    Assoc::Right => Associativity::Right,
                    Assoc::None => Associativity::NonAssoc,
                },
            ),
            Form::Postfix(p) => Self::Postfix(p),
            Form::Circumfix(end) => Self::Circumfix(end),
        }
    }
}

pub fn identifier(s: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

pub fn word(s: &str) -> bool {
    (1..=32).contains(&s.len()) && !s.contains(|c: char| c.is_whitespace() || c.is_control())
}

fn label(s: &str) -> bool {
    !s.trim().is_empty() && !s.contains(char::is_control)
}

pub fn load(bytes: &[u8]) -> Result<Vec<Function<String>>, String> {
    let specs: Vec<Spec> = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let mut functions = Vec::new();
    for spec in specs {
        if !identifier(&spec.id) || !identifier(&spec.implementation) || !label(&spec.description) {
            return Err(format!("无效函数声明「{}」", spec.id.escape_debug()));
        }
        let mut symbols = Vec::new();
        for item in spec.symbols {
            if !word(&item.text)
                || !label(&item.usage)
                || matches!(&item.form, Form::Circumfix(end) if !word(end))
            {
                return Err(format!("函数「{}」记法无效", spec.id));
            }
            symbols.push(
                Symbol::new(&item.text, &item.usage, &spec.description)
                    .with_fixity(item.form.into()),
            );
        }
        functions.push(Function {
            id: spec.id,
            arity: spec.arity,
            symbols,
            apply: spec.implementation,
        });
    }
    Ok(functions)
}
