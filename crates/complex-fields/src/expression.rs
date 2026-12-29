//! 本实验的最小复数表达式。解析时不选择模式，求值时由外部提供 z。

use std::{collections::BTreeMap, rc::Rc};

use num_complex::Complex64;

const MAX_BYTES: usize = 256;

/// 接受一个复数并返回一个复数的函数。多个调用节点可共享同一份实现。
pub type Unary = Rc<dyn Fn(Complex64) -> Complex64>;

/// 函数名区分大小写，须符合 `[A-Za-z_][A-Za-z0-9_]*`，
/// 避开保留字 `i`、`z`，并为最短调用的 `(z)` 留出空间。
pub fn valid_function_name(name: &str) -> bool {
    name.len() <= MAX_BYTES - "(z)".len()
        && !matches!(name, "i" | "z")
        && matches!(identifier(name), Some((_, "")))
}

fn identifier(text: &str) -> Option<(&str, &str)> {
    let mut bytes = text.bytes();
    let first = bytes.next()?;
    if !first.is_ascii_alphabetic() && first != b'_' {
        return None;
    }
    let len = 1 + bytes
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    Some(text.split_at(len))
}

enum Expression {
    Constant(Complex64),
    Z,
    Call(Unary, Box<Self>),
    Neg(Box<Self>),
    Add(Box<Self>, Box<Self>),
    Mul(Box<Self>, Box<Self>),
}

impl Expression {
    fn at(&self, z: Complex64) -> Complex64 {
        match self {
            Self::Constant(c) => *c,
            Self::Z => z,
            Self::Call(f, x) => f(x.at(z)),
            Self::Neg(x) => -x.at(z),
            Self::Add(x, y) => x.at(z) + y.at(z),
            Self::Mul(x, y) => x.at(z) * y.at(z),
        }
    }
}

/// 使用空函数表解析表达式，调用时仅需给出 z。
pub fn parse(source: &str) -> Result<impl Fn(Complex64) -> Complex64 + use<>, String> {
    parse_with(source, &BTreeMap::new())
}

/// 按当前词表解析一元函数调用。返回的表达式已绑定用到的函数，
/// 求值时无需保留源文本或词表。
pub fn parse_with(
    source: &str,
    functions: &BTreeMap<String, Unary>,
) -> Result<impl Fn(Complex64) -> Complex64 + use<>, String> {
    if source.len() > MAX_BYTES {
        let position = source
            .char_indices()
            .take_while(|(i, c)| i + c.len_utf8() <= MAX_BYTES)
            .count()
            + 1;
        return Err(format!("第 {position} 个字符处表达式超过 {MAX_BYTES} 字节"));
    }
    let mut cursor = Cursor {
        source,
        rest: source.trim_start(),
        functions,
    };
    let expression = cursor.sum()?;
    if !cursor.rest.is_empty() {
        return Err(cursor.error("预期为 +、-、* 或表达式结束"));
    }
    Ok(move |z| expression.at(z))
}

struct Cursor<'a> {
    source: &'a str,
    rest: &'a str,
    functions: &'a BTreeMap<String, Unary>,
}

impl<'a> Cursor<'a> {
    fn sum(&mut self) -> Result<Expression, String> {
        let mut left = self.product()?;
        loop {
            let right = if self.eat('+') {
                self.product()?
            } else if self.eat('-') {
                Expression::Neg(Box::new(self.product()?))
            } else {
                return Ok(left);
            };
            left = Expression::Add(Box::new(left), Box::new(right));
        }
    }

    fn product(&mut self) -> Result<Expression, String> {
        let mut left = self.atom()?;
        while self.eat('*') {
            left = Expression::Mul(Box::new(left), Box::new(self.atom()?));
        }
        Ok(left)
    }

    fn atom(&mut self) -> Result<Expression, String> {
        if self.eat('-') {
            return Ok(Expression::Neg(Box::new(self.atom()?)));
        }
        if self.eat('(') {
            return self.group();
        }
        if let Some((name, rest)) = identifier(self.rest) {
            let value = match name {
                "z" => Expression::Z,
                "i" => Expression::Constant(Complex64::I),
                _ => return self.call(name, rest),
            };
            self.rest = rest.trim_start();
            return Ok(value);
        }

        let mut len = self.rest.bytes().take_while(u8::is_ascii_digit).count();
        if let Some(tail) = self.rest[len..].strip_prefix('.') {
            len += 1 + tail.bytes().take_while(u8::is_ascii_digit).count();
        }
        let (literal, rest) = self.rest.split_at(len);
        let value = literal
            .parse::<f64>()
            .map_err(|_| self.error("预期为实数、i、z 或左括号 ("))?;
        self.rest = rest.trim_start();
        Ok(Expression::Constant(Complex64::from(value)))
    }

    fn call(&mut self, name: &str, rest: &'a str) -> Result<Expression, String> {
        let Some(function) = self.functions.get(name) else {
            return Err(self.error(&format!("未知函数「{name}」")));
        };
        self.rest = rest.trim_start();
        if !self.eat('(') {
            return Err(self.error("函数名后缺少左括号 ("));
        }
        if self.rest.starts_with(')') {
            return Err(self.error("函数调用缺少参数"));
        }
        let argument = self.group()?;
        Ok(Expression::Call(function.clone(), Box::new(argument)))
    }

    fn group(&mut self) -> Result<Expression, String> {
        let inner = self.sum()?;
        if self.rest.starts_with(',') {
            return Err(self.error("括号内只允许一个表达式"));
        }
        if !self.eat(')') {
            return Err(self.error("缺少右括号 )"));
        }
        Ok(inner)
    }

    fn eat(&mut self, symbol: char) -> bool {
        if let Some(rest) = self.rest.strip_prefix(symbol) {
            self.rest = rest.trim_start();
            true
        } else {
            false
        }
    }

    fn error(&self, message: &str) -> String {
        let consumed = self.source.len() - self.rest.len();
        let position = self.source[..consumed].chars().count() + 1;
        format!("第 {position} 个字符处{message}")
    }
}
