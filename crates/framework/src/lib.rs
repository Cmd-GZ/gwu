//! GWU 本地房间原型。模块实现、默认清单和玩法声明均由装配方提供。
//! 这里只处理进程内可信模块，类型检查依赖同一个 Rust 程序中的类型身份。

mod registry;
mod room;
mod vocabulary;

pub use registry::Registry;
pub use room::{OfferedMode, Receipt, Room, SubmitError};
pub use vocabulary::{
    Associativity, Fixity, Function, Grammar, Implementation, ModeRules, ParserTable, Position,
    Spelling, Symbol,
};

/// 每间房绑定一份 Core。同一声明可用于创建多个状态独立的房间。
#[derive(Debug, Clone)]
pub struct Core {
    pub id: String,
    pub modes: Vec<Mode>,
}

#[derive(Debug, Clone)]
pub struct Mode {
    pub id: String,
    pub title: String,
    pub evaluator: String,
    /// 省略时才查默认清单。
    pub parser: Option<String>,
    /// None 继承默认清单，Some(vec![]) 明确关闭所有可选函数包。
    pub packs: Option<Vec<String>>,
    /// 每个必需函数在生效词表中至少要有一种可用记法。
    pub required_functions: Vec<String>,
}

impl Mode {
    pub fn new(id: &str, title: &str, evaluator: &str) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            evaluator: evaluator.into(),
            parser: None,
            packs: None,
            required_functions: Vec::new(),
        }
    }
}

#[derive(Debug, Default)]
pub struct Defaults {
    pub parser: Option<String>,
    pub packs: Vec<String>,
}

/// 一份 Ruleset 列出本局开放的模式及各自的函数限制。
#[derive(Debug, Clone)]
pub struct Ruleset {
    pub modes: Vec<ModeRules>,
}

impl Ruleset {
    pub fn only(ids: &[&str]) -> Self {
        Self {
            modes: ids.iter().map(|id| ModeRules::new(id)).collect(),
        }
    }
}
