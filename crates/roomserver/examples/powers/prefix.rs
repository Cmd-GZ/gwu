use std::fmt;

use crate::{checked_pow, parser::Build};

enum Token {
    Number(u32),
    Pow,
}

pub struct Prefix(Vec<Token>);

impl Build for Prefix {
    fn number(value: u32) -> Self {
        Self(vec![Token::Number(value)])
    }

    fn pow(base: Self, exponent: Self) -> Self {
        let mut tokens = Vec::with_capacity(1 + base.0.len() + exponent.0.len());
        tokens.push(Token::Pow);
        tokens.extend(base.0);
        tokens.extend(exponent.0);
        Self(tokens)
    }
}

impl Prefix {
    pub fn evaluate(&self) -> Result<u32, String> {
        let mut stack = Vec::new();
        // 从右向左读前缀序列，遇到 pow 时栈顶是底数，其次是指数。
        for token in self.0.iter().rev() {
            match token {
                Token::Number(value) => stack.push(*value),
                Token::Pow => {
                    let base = stack.pop().ok_or("pow 缺少底数")?;
                    let exponent = stack.pop().ok_or("pow 缺少指数")?;
                    stack.push(checked_pow(base, exponent)?);
                }
            }
        }
        match stack.as_slice() {
            [value] => Ok(*value),
            _ => Err("前缀序列未归约为单个值".into()),
        }
    }
}

impl fmt::Display for Prefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, token) in self.0.iter().enumerate() {
            if i > 0 {
                write!(f, " ")?;
            }
            match token {
                Token::Number(value) => write!(f, "{value}")?,
                Token::Pow => write!(f, "pow")?,
            }
        }
        Ok(())
    }
}
