use std::fmt;

use crate::{checked_pow, parser::Build};

pub enum Ast {
    Number(u32),
    Pow(Box<Ast>, Box<Ast>),
}

impl Build for Ast {
    fn number(value: u32) -> Self {
        Self::Number(value)
    }

    fn pow(base: Self, exponent: Self) -> Self {
        Self::Pow(Box::new(base), Box::new(exponent))
    }
}

impl Ast {
    pub fn evaluate(&self) -> Result<u32, String> {
        match self {
            Self::Number(value) => Ok(*value),
            Self::Pow(base, exponent) => checked_pow(base.evaluate()?, exponent.evaluate()?),
        }
    }
}

impl fmt::Display for Ast {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(value) => write!(f, "{value}"),
            Self::Pow(base, exponent) => write!(f, "({base}^{exponent})"),
        }
    }
}
