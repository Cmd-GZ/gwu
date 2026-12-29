//! 本实验的最小复数表达式。解析时不选择模式，求值时由外部提供 z。

use num_complex::Complex64;

enum Expression {
    Constant(Complex64),
    Z,
    Neg(Box<Self>),
    Add(Box<Self>, Box<Self>),
    Mul(Box<Self>, Box<Self>),
}

impl Expression {
    fn at(&self, z: Complex64) -> Complex64 {
        match self {
            Self::Constant(c) => *c,
            Self::Z => z,
            Self::Neg(x) => -x.at(z),
            Self::Add(x, y) => x.at(z) + y.at(z),
            Self::Mul(x, y) => x.at(z) * y.at(z),
        }
    }
}

/// 解析后返回拥有表达式的函数，调用时仅需给出 z。
pub fn parse(source: &str) -> Result<impl Fn(Complex64) -> Complex64 + use<>, String> {
    if source.len() > 256 {
        return Err("表达式超过 256 字节".into());
    }
    let mut cursor = Cursor {
        source,
        rest: source.trim_start(),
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
}

impl Cursor<'_> {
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
            let inner = self.sum()?;
            if !self.eat(')') {
                return Err(self.error("缺少右括号 )"));
            }
            return Ok(inner);
        }
        if self.eat('z') {
            return Ok(Expression::Z);
        }
        if self.eat('i') {
            return Ok(Expression::Constant(Complex64::I));
        }

        let len = self
            .rest
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b'.')
            .count();
        let (literal, rest) = self.rest.split_at(len);
        let value = literal
            .parse::<f64>()
            .map_err(|_| self.error("预期为实数、i、z 或左括号 ("))?;
        self.rest = rest.trim_start();
        Ok(Expression::Constant(Complex64::from(value)))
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
