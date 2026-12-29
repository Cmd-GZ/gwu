//! 普通函数模式。解析器与求值器共享实数表达式，轨迹仍按位移场采样。

use gwu_complex_fields::{Complex64, Trajectory, displacement};
use gwu_framework::{Grammar, Symbol};

const MAX_BYTES: usize = 256;

pub(crate) fn register(modules: &mut crate::Modules) -> Result<(), String> {
    let grammar = Grammar {
        symbols: vec![
            Symbol::new("x", "x", "实数自变量"),
            Symbol::new("+", "a+b", "相加"),
            Symbol::new("-", "-a 或 a-b", "取负或相减"),
            Symbol::new("*", "a*b", "显式相乘"),
            Symbol::new("^", "a^b", "乘方，右结合，优先于取负"),
            Symbol::new("(", "(a)", "圆括号分组"),
        ],
        valid_function_name: |_| false,
    };
    modules.register_parser("real", grammar, |text, _| parse(text))?;
    modules.register_evaluator(
        "graph",
        |a, expression: Expression| Ok(expression.graph(*a)),
    )
}

#[derive(Debug)]
enum Expression {
    Number(f64),
    X,
    Neg(Box<Self>),
    Add(Box<Self>, Box<Self>),
    Sub(Box<Self>, Box<Self>),
    Mul(Box<Self>, Box<Self>),
    Pow(Box<Self>, Box<Self>),
}

impl Expression {
    fn at(&self, x: f64) -> Option<f64> {
        let value = match self {
            Self::Number(n) => *n,
            Self::X => x,
            Self::Neg(a) => -a.at(x)?,
            Self::Add(a, b) => a.at(x)? + b.at(x)?,
            Self::Sub(a, b) => a.at(x)? - b.at(x)?,
            Self::Mul(a, b) => a.at(x)? * b.at(x)?,
            Self::Pow(a, b) => a.at(x)?.powf(b.at(x)?),
        };
        // 即使外层再取零次方，也不能掩盖子表达式的定义域错误。
        value.is_finite().then_some(value)
    }

    fn graph(&self, origin: Complex64) -> Trajectory {
        displacement(origin, |w| {
            Complex64::new(w.re, self.at(w.re).unwrap_or(f64::NAN))
        })
    }
}

fn parse(source: &str) -> Result<Expression, String> {
    // 每层括号、负号或右结合乘方至少消耗一个字节，长度同时限制递归深度。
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
    };
    let expression = cursor.sum()?;
    if !cursor.rest.is_empty() {
        return Err(cursor.error("预期为 +、-、*、^ 或表达式结束"));
    }
    Ok(expression)
}

struct Cursor<'a> {
    source: &'a str,
    rest: &'a str,
}

impl Cursor<'_> {
    fn sum(&mut self) -> Result<Expression, String> {
        let mut left = self.product()?;
        loop {
            left = if self.eat('+') {
                Expression::Add(Box::new(left), Box::new(self.product()?))
            } else if self.eat('-') {
                Expression::Sub(Box::new(left), Box::new(self.product()?))
            } else {
                return Ok(left);
            };
        }
    }

    fn product(&mut self) -> Result<Expression, String> {
        let mut left = self.signed_power()?;
        while self.eat('*') {
            left = Expression::Mul(Box::new(left), Box::new(self.signed_power()?));
        }
        Ok(left)
    }

    // 负号作用于完整的幂，指数本身也允许带负号或继续乘方。
    fn signed_power(&mut self) -> Result<Expression, String> {
        if self.eat('-') {
            return Ok(Expression::Neg(Box::new(self.signed_power()?)));
        }
        let base = self.atom()?;
        if self.eat('^') {
            return Ok(Expression::Pow(
                Box::new(base),
                Box::new(self.signed_power()?),
            ));
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<Expression, String> {
        if self.eat('x') {
            return Ok(Expression::X);
        }
        if self.eat('(') {
            let inner = self.sum()?;
            if !self.eat(')') {
                return Err(self.error("缺少右括号 )"));
            }
            return Ok(inner);
        }

        let mut len = self.rest.bytes().take_while(u8::is_ascii_digit).count();
        if let Some(tail) = self.rest[len..].strip_prefix('.') {
            len += 1 + tail.bytes().take_while(u8::is_ascii_digit).count();
        }
        let (literal, rest) = self.rest.split_at(len);
        let value = literal
            .parse()
            .map_err(|_| self.error("预期为实数、x 或左括号 ("))?;
        self.rest = rest.trim_start();
        Ok(Expression::Number(value))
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

#[cfg(test)]
mod tests {
    use super::*;
    use gwu_complex_fields::{STEPS, Stop};

    #[test]
    fn operators_preserve_precedence_and_grouping() {
        for (text, expected) in [
            ("2^3^2", 512.0),
            ("(2^3)^2", 64.0),
            ("-x^2", -9.0),
            ("(-x)^2", 9.0),
            ("2^-2", 0.25),
            ("2^-2^2", 0.0625),
            (" .5 + 2 * x^2 - 1.5 ", 17.0),
            ("10-3-2", 5.0),
        ] {
            assert_eq!(parse(text).unwrap().at(3.0), Some(expected), "{text}");
        }
    }

    #[test]
    fn graph_offsets_the_curve_at_the_launch_point() {
        let origin = Complex64::new(1.0, 2.0);
        for text in ["x^2", "x^2 + 7"] {
            let trace = parse(text).unwrap().graph(origin);
            assert_eq!(trace.stop, Stop::ParameterLimit);
            for sample in trace.samples {
                let x = origin.re + sample.t;
                assert_eq!(sample.position, Complex64::new(x, 1.0 + x * x));
            }
        }
    }

    #[test]
    fn graph_stops_before_the_first_non_finite_value() {
        for text in ["(-1)^.5", "10^400", "(0^-1)^0"] {
            let trace = parse(text).unwrap().graph(Complex64::ZERO);
            assert_eq!(trace.stop, Stop::NonFinite, "{text}");
            assert!(trace.samples.is_empty());
        }
        let trace = parse("(x-.5)^-1").unwrap().graph(Complex64::ZERO);
        assert_eq!(trace.stop, Stop::NonFinite);
        assert_eq!(trace.samples.len(), STEPS / 2);
        assert!(trace.samples.iter().all(|s| s.position.is_finite()));
    }

    #[test]
    fn diagnostics_count_characters_and_reject_implicit_products() {
        for (text, position) in [
            ("", 1),
            ("i", 1),
            ("z", 1),
            ("sin(x)", 1),
            ("2x", 2),
            ("x(x)", 2),
            ("(x)2", 4),
            ("(x", 3),
            ("2^", 3),
            ("x+　π", 4),
            ("2.3.4", 4),
            ("x/2", 2),
            ("NaN", 1),
        ] {
            let error = parse(text).unwrap_err();
            assert!(
                error.starts_with(&format!("第 {position} 个字符处")),
                "{text}: {error}"
            );
        }
    }

    #[test]
    fn byte_limit_bounds_recursion_even_for_unclosed_groups() {
        let deep = format!("{}x", "-".repeat(255));
        assert_eq!(parse(&deep).unwrap().at(1.0), Some(-1.0));
        let powers = format!("{}x", "1^".repeat(127));
        assert_eq!(parse(&powers).unwrap().at(1.0), Some(1.0));
        assert!(parse(&"(".repeat(256)).is_err());
        let over = format!("{}x", "　".repeat(86));
        assert_eq!(
            parse(&over).unwrap_err(),
            "第 86 个字符处表达式超过 256 字节"
        );
    }
}
