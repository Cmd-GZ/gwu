//! 本地实验用的 RoomServer 装配。框架只知道模块的接口，玩法与默认项在这里选择。

mod local;
mod normal;
mod pack;

pub use local::serve;
pub const EXAMPLE_PACK: &str = pack::EXAMPLE;

use gwu_complex_fields::{
    Complex64, Trajectory, Unary, displacement, parse_with, valid_function_name, velocity,
};
use gwu_framework::{Core, Defaults, Grammar, Mode, Registry, Room, Ruleset, Symbol};

pub type Modules = Registry<Complex64, Trajectory, Unary>;
pub type LocalRoom<'a> = Room<'a, Complex64, Trajectory, Unary>;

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
    modules.register_evaluator("anchor", |a, field: Field| Ok(displacement(*a, field)))?;
    modules.register_evaluator("rk4", |a, field: Field| Ok(velocity(*a, field)))?;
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
