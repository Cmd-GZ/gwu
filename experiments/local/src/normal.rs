//! 普通函数模式。解析器与求值器共享实数表达式，轨迹仍按位移场采样。

use gwu_complex_fields::{Complex64, Trajectory, displacement};
use gwu_expressions::{Grammar, Symbol};
use gwu_plot_protocol::PowerSpan;
use std::f64::consts::{E, PI};

mod value;
use value::Value;

const MAX_BYTES: usize = 256;

pub(crate) fn register(modules: &mut crate::Modules) -> Result<(), String> {
    let grammar = Grammar {
        symbols: vec![
            Symbol::new("x", "x", "实数自变量"),
            Symbol::new("+", "a+b", "相加"),
            Symbol::new("-", "-a 或 a-b", "取负或相减"),
            Symbol::new("*", "a*b", "相乘，可简写为 2x 或 2(x+1)"),
            Symbol::new("/", "a/b", "相除，与乘法同级，从左往右计算"),
            Symbol::new("^", "a^b", "乘方，右结合，优先于取负"),
            Symbol::new("(", "(a)", "圆括号分组"),
            Symbol::new("sin", "sin(x)", "正弦，参数单位为弧度"),
            Symbol::new("cos", "cos(x)", "余弦，参数单位为弧度"),
            Symbol::new("exp", "exp(x)", "自然指数函数，与 e^x 等价"),
            Symbol::new("e", "e", "自然常数，可输入 e^x"),
            Symbol::new("pi", "pi", "圆周率"),
        ],
        valid_function_name: |_| false,
    };
    modules.register_parser("real", grammar, |text, _| parse(text))?;
    modules.register_evaluator("graph", |origin, parsed: Parsed| {
        Ok(crate::Output {
            path: parsed.expression.graph(*origin),
            powers: parsed.powers,
        })
    })
}

/// 按房间的实数语法解析一次，返回的函数可脱离源文本直接求值。
/// 横坐标非有限、超出定义域或结果无法表示为有限实数时返回 None。
pub fn parse_real(source: &str) -> Result<impl Fn(f64) -> Option<f64> + use<>, String> {
    let expression = parse(source)?.expression;
    Ok(move |x| expression.at(x))
}

#[derive(Debug)]
enum Expression {
    Number(f64),
    X,
    Neg(Box<Self>),
    Call(fn(f64) -> f64, Box<Self>),
    Exp(Box<Self>),
    Add(Box<Self>, Box<Self>),
    Sub(Box<Self>, Box<Self>),
    Mul(Box<Self>, Box<Self>),
    Div(Box<Self>, Box<Self>),
    Pow(Box<Self>, Box<Self>),
}

impl Expression {
    fn at(&self, x: f64) -> Option<f64> {
        if !x.is_finite() {
            return None;
        }
        self.eval(x)?.finish()
    }

    fn eval(&self, x: f64) -> Option<Value> {
        match self {
            Self::Number(n) => Some(Value::Number(*n)),
            Self::X => Some(Value::Number(x)),
            Self::Neg(a) => Some(a.eval(x)?.neg()),
            Self::Call(f, a) => Some(Value::Number(f(a.at(x)?))),
            Self::Exp(a) => a.eval(x)?.exp(),
            Self::Add(a, b) => a.eval(x)?.add(b.eval(x)?),
            Self::Sub(a, b) => a.eval(x)?.add(b.eval(x)?.neg()),
            Self::Mul(a, b) => a.eval(x)?.product(b.eval(x)?, false),
            Self::Div(a, b) => a.eval(x)?.product(b.eval(x)?, true),
            Self::Pow(a, b) => a.eval(x)?.pow(b.eval(x)?),
        }
    }

    fn graph(&self, origin: Complex64) -> Trajectory {
        displacement(origin, |w| {
            Complex64::new(w.re, self.at(w.re).unwrap_or(f64::NAN))
        })
    }
}

#[derive(Debug)]
struct Parsed {
    expression: Expression,
    powers: Vec<PowerSpan>,
}

fn parse(source: &str) -> Result<Parsed, String> {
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
        powers: vec![],
    };
    let expression = cursor.sum()?;
    if !cursor.rest.is_empty() {
        return Err(cursor.error("预期为运算符或表达式结束"));
    }
    Ok(Parsed {
        expression,
        powers: cursor.powers,
    })
}

struct Cursor<'a> {
    source: &'a str,
    rest: &'a str,
    powers: Vec<PowerSpan>,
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
        loop {
            // 直接消费原文，保留报错列号。相邻的两个数字不能当成省略乘号。
            let implicit = self
                .rest
                .starts_with(|c: char| c == '(' || c.is_ascii_alphabetic());
            left = if implicit || self.eat('*') {
                Expression::Mul(Box::new(left), Box::new(self.signed_power()?))
            } else if self.eat('/') {
                Expression::Div(Box::new(left), Box::new(self.signed_power()?))
            } else {
                return Ok(left);
            };
        }
    }

    // 负号作用于完整的幂，指数本身也允许带负号或继续乘方。
    fn signed_power(&mut self) -> Result<Expression, String> {
        if self.eat('-') {
            return Ok(Expression::Neg(Box::new(self.signed_power()?)));
        }
        let base = self.atom()?;
        if self.rest.starts_with('^') {
            let caret = self.consumed().chars().count();
            self.eat('^');
            if self.rest.is_empty() || self.rest.starts_with(')') {
                return Err(self.error("缺少指数，请在 ^ 后输入数值或表达式"));
            }
            let exponent = self.signed_power()?;
            let end = self.consumed().trim_end().chars().count();
            self.powers.push(PowerSpan { caret, end });
            return Ok(Expression::Pow(Box::new(base), Box::new(exponent)));
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<Expression, String> {
        if self.eat('x') {
            return Ok(Expression::X);
        }
        if self.rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
            // 先匹配长记法。exp 是函数，而 ex 和 pix 都是相邻的两个因子。
            let Some(name) = ["exp", "sin", "cos", "pi", "e"]
                .into_iter()
                .find(|name| self.rest.starts_with(name))
            else {
                let unknown = self
                    .rest
                    .split(|c: char| !c.is_ascii_alphabetic())
                    .next()
                    .unwrap();
                return Err(self.error(&format!("未知记法「{unknown}」")));
            };
            self.rest = self.rest[name.len()..].trim_start();
            if matches!(name, "pi" | "e") {
                return Ok(Expression::Number(if name == "pi" { PI } else { E }));
            }
            if !self.rest.starts_with('(') {
                return Err(self.error(&format!("{name} 后需要左括号 (")));
            }
            let argument = Box::new(self.group()?);
            return Ok(match name {
                "exp" => Expression::Exp(argument),
                "sin" => Expression::Call(f64::sin, argument),
                _ => Expression::Call(f64::cos, argument),
            });
        }
        if self.rest.starts_with('(') {
            return self.group();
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

    fn group(&mut self) -> Result<Expression, String> {
        self.eat('(');
        let inner = self.sum()?;
        if !self.eat(')') {
            return Err(self.error(if self.rest.is_empty() {
                "缺少右括号 )"
            } else {
                "预期为运算符或右括号 )"
            }));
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

    fn consumed(&self) -> &str {
        &self.source[..self.source.len() - self.rest.len()]
    }

    fn error(&self, message: &str) -> String {
        let position = self.consumed().chars().count() + 1;
        format!("第 {position} 个字符处{message}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gwu_complex_fields::{STEPS, Stop};

    fn evaluate(source: &str, x: f64) -> Option<f64> {
        parse_real(source).unwrap()(x)
    }

    #[test]
    fn standalone_function_uses_raw_coordinates_without_borrowing_the_source() {
        let curve = {
            let source = String::from("2x + cos(0) / exp(0)");
            parse_real(&source).unwrap()
        };
        assert_eq!(curve(-3.), Some(-5.));
        assert_eq!(curve(20.), Some(41.));
        assert_eq!(curve(f64::NAN), None);
        assert_eq!(curve(f64::INFINITY), None);
    }

    #[test]
    fn powers_follow_actual_groups_and_original_character_offsets() {
        for (source, expected) in [
            ("　2^3^2  x", vec!["^2", "^3^2"]),
            ("(2 ^ 3)^-2", vec!["^ 3", "^-2"]),
            ("x^(-99(x-1.5)) + 1", vec!["^(-99(x-1.5))"]),
            ("(1+e^(-x))^(-1)", vec!["^(-x)", "^(-1)"]),
        ] {
            let parsed = parse(source).unwrap();
            let ranges: Vec<_> = parsed
                .powers
                .iter()
                .map(|p| {
                    source
                        .chars()
                        .skip(p.caret)
                        .take(p.end - p.caret)
                        .collect::<String>()
                })
                .collect();
            assert_eq!(ranges, expected);
        }
    }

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
            assert_eq!(evaluate(text, 3.0), Some(expected), "{text}");
        }
    }

    #[test]
    fn implicit_factors_preserve_diagnostic_positions() {
        for (source, value) in [
            ("2x^2", 18.0),
            ("2 (x+1) (x-1)", 16.0),
            ("-99(x-1.5)", -148.5),
            ("2^-2x", 0.75),
            ("x(x-2)^2", 3.0),
            ("2sin(pi/2)cos(0)", 2.0),
            ("2pix", 6.0 * PI),
            ("ex", 3.0 * E),
            ("xexp(0)", 3.0),
            ("6/2x", 9.0),
            ("2^3^2", 512.0),
            ("e^0+exp(0)", 2.0),
        ] {
            assert_eq!(evaluate(source, 3.), Some(value), "{source}");
        }
        for bad in [
            "1..2", "1 2", "2sin x", "2exp()", "sin(x))", "2^", "(x+3", "()", "co(x)",
        ] {
            assert!(parse_real(bad).is_err(), "{bad}");
        }
        let err = parse("2(x+1)　@").unwrap_err();
        assert!(err.starts_with("第 8 个字符"), "{err}");
        assert!(
            parse("x^(2^)")
                .unwrap_err()
                .starts_with("第 6 个字符处缺少指数")
        );
    }

    #[test]
    fn large_exponential_inside_a_reciprocal_has_finite_tails() {
        for source in [
            "(1+(2.718281828)^(-99(x-1.5)))^(-1)",
            "(1+e^(-99(x-1.5)))^-1",
            "1/(1+exp(-99(x-1.5)))",
        ] {
            let curve = parse_real(source).unwrap();
            assert_eq!(curve(-19.), Some(0.));
            assert_eq!(curve(1.5), Some(0.5));
            assert_eq!(curve(25.), Some(1.));
            assert!((curve(1.51).unwrap() - 0.729087922).abs() < 1e-8);
        }
        for bad in [
            "0^-1",
            "(-1)^.5",
            "1/0",
            "1/(1/0)",
            "(0^-1)^0",
            "1/(0^-1)",
            "10^400",
            "exp(999)",
            "(exp(999)-exp(999))^-1",
            "1/((-1)^.5)",
        ] {
            assert_eq!(evaluate(bad, 0.), None, "{bad}");
        }
    }

    #[test]
    fn nested_powers_recover_magnitudes_on_both_sides_of_the_float_range() {
        for (text, want) in [
            ("(10^400)^(-0.001)", 10_f64.powf(-0.4)),
            ("(exp(-1000))^(-0.001)", E),
            ("(1+exp(1000))^(-0.001)", 1. / E),
            ("(2^2000)/(2^1999)", 2.),
            ("(-2)^2001 * 2^(-2000)", -2.),
            ("(exp(1000)-exp(999))/exp(1000)", 1. - 1. / E),
        ] {
            assert!((evaluate(text, 0.).unwrap() - want).abs() < 1e-12, "{text}");
        }
        assert!(evaluate("1/exp(710)", 0.).unwrap() > 0.);
        assert_eq!(evaluate("((-2)^2001)^(-.5)", 0.), None);
        assert_eq!(evaluate("0^(-exp(-1000))", 0.), None);
        assert_eq!(evaluate("0^exp(-1000)", 0.), Some(0.));
        for text in ["exp(-exp(-99(x-1.5)))", "e^(-e^(-99(x-1.5)))"] {
            let curve = parse_real(text).unwrap();
            assert_eq!(curve(-19.), Some(0.));
            assert!((curve(1.5).unwrap() - 1. / E).abs() < 1e-15);
            assert_eq!(curve(25.), Some(1.));
        }
    }

    #[test]
    fn graph_offsets_the_curve_at_the_launch_point() {
        let origin = Complex64::new(1.0, 2.0);
        for text in ["x^2", "x^2 + 7"] {
            let trace = parse(text).unwrap().expression.graph(origin);
            assert_eq!(trace.stop, Stop::ParameterLimit);
            assert_eq!(trace.samples.len(), STEPS + 1);
            assert_eq!(trace.samples[0].t, 0.);
            assert_eq!(trace.samples[STEPS].t, 1.);
            for sample in trace.samples {
                let x = origin.re + sample.t;
                assert_eq!(sample.position, Complex64::new(x, 1.0 + x * x));
            }
        }
    }

    #[test]
    fn graph_stops_before_the_first_non_finite_value() {
        for text in ["(-1)^.5", "10^400", "(0^-1)^0"] {
            let trace = parse(text).unwrap().expression.graph(Complex64::ZERO);
            assert_eq!(trace.stop, Stop::NonFinite, "{text}");
            assert!(trace.samples.is_empty());
        }
        let trace = parse("(x-.5)^-1")
            .unwrap()
            .expression
            .graph(Complex64::ZERO);
        assert_eq!(trace.stop, Stop::NonFinite);
        assert_eq!(trace.samples.len(), STEPS / 2);
        assert!(trace.samples.iter().all(|s| s.position.is_finite()));
    }

    #[test]
    fn diagnostics_count_characters_for_invalid_tokens() {
        for (text, position) in [
            ("", 1),
            ("i", 1),
            ("z", 1),
            ("tan(x)", 1),
            ("2z", 2),
            ("x()", 3),
            ("(x)2", 4),
            ("(x", 3),
            ("2^", 3),
            ("x+　π", 4),
            ("2.3.4", 4),
            ("x/", 3),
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
        assert_eq!(evaluate(&deep, 1.0), Some(-1.0));
        let powers = format!("{}x", "1^".repeat(127));
        assert_eq!(evaluate(&powers, 1.0), Some(1.0));
        assert!(parse(&"(".repeat(256)).is_err());
        let over = format!("{}x", "　".repeat(86));
        assert_eq!(
            parse(&over).unwrap_err(),
            "第 86 个字符处表达式超过 256 字节"
        );
    }
}
