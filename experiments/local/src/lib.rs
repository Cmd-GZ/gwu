//! 本地房间的原生数学模块。模块不依赖 Godot 或传输方式。
mod local;
mod normal;
mod pack;

pub use local::{local_modules, local_session, serve};
pub use normal::parse_real;

use gwu_complex_fields::{
    Complex64, Trajectory, Unary, displacement, parse_with, valid_function_name, velocity,
};
use gwu_expressions::{Grammar, Pipelines, Registry, Symbol};
use gwu_plot_protocol::PowerSpan;

#[derive(Debug)]
pub struct Output {
    pub path: Trajectory,
    pub powers: Vec<PowerSpan>,
}

pub type Modules = Registry<Complex64, Output, Unary>;
pub type LocalPipelines<'a> = Pipelines<'a, Complex64, Output, Unary>;

type Field = Box<dyn Fn(Complex64) -> Complex64>;

pub fn modules() -> Result<Modules, String> {
    let mut modules = Modules::default();
    normal::register(&mut modules)?;
    let grammar = Grammar {
        symbols: vec![
            Symbol::new("z", "z", "复数自变量"),
            Symbol::new("i", "i", "虚数单位"),
            Symbol::new("+", "a+b", "相加"),
            Symbol::new("-", "-a 或 a-b", "取负或相减"),
            Symbol::new("*", "a*b", "显式相乘"),
            Symbol::new("(", "(a)", "圆括号分组"),
        ],
        valid_function_name,
    };
    modules.register_parser("complex", grammar, |text, functions| {
        let field: Field = Box::new(parse_with(text, functions)?);
        Ok(field)
    })?;
    modules.register_evaluator("anchor", |a, field: Field| {
        Ok(Output {
            path: displacement(*a, field),
            powers: vec![],
        })
    })?;
    modules.register_evaluator("rk4", |a, field: Field| {
        Ok(Output {
            path: velocity(*a, field),
            powers: vec![],
        })
    })?;
    Ok(modules)
}
