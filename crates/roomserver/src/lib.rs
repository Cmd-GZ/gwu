//! 本地实验用的 RoomServer 装配。框架只知道模块的接口，玩法与默认项在这里选择。

mod local;
mod normal;
mod pack;
pub mod practice;

pub use local::{LocalSession, local_modules, serve};
pub const EXAMPLE_PACK: &str = pack::EXAMPLE;

use gwu_complex_fields::{
    Complex64, Trajectory, Unary, displacement, parse_with, valid_function_name, velocity,
};
use gwu_framework::{Core, Defaults, Grammar, Mode, Registry, Room, Ruleset, Symbol};

pub type Modules<O = Trajectory> = Registry<Complex64, O, Unary>;
pub type LocalRoom<'a, O = Trajectory> = Room<'a, Complex64, O, Unary>;

type Field = Box<dyn Fn(Complex64) -> Complex64>;

pub fn modules() -> Result<Modules, String> {
    assemble(|path, _| path)
}

// 纯数学实验只取轨迹。本地客户端还接收同一次解析给出的排版区间。
fn assemble<O: 'static>(
    output: fn(Trajectory, Vec<gwu_protocol::PowerSpan>) -> O,
) -> Result<Modules<O>, String> {
    let mut modules = Modules::<O>::default();
    normal::register(&mut modules, output)?;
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
    modules.register_evaluator("anchor", move |a, field: Field| {
        Ok(output(displacement(*a, field), vec![]))
    })?;
    modules.register_evaluator("rk4", move |a, field: Field| {
        Ok(output(velocity(*a, field), vec![]))
    })?;
    Ok(modules)
}

pub fn complex_defaults() -> Defaults {
    Defaults {
        parser: Some("complex".into()),
        packs: vec![],
    }
}

pub fn complex_core() -> Core {
    Core {
        id: "fields".into(),
        modes: vec![
            Mode::new("map", "复数位移场", "anchor"),
            Mode::new("velocity", "复数速度场", "rk4"),
        ],
    }
}

pub fn both_fields() -> Ruleset {
    Ruleset::only(&["map", "velocity"])
}
