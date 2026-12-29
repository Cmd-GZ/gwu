//! 进程内的表达式管线。调用方提供解析器、求值器、函数包和默认清单。
//! [Registry::bind] 按 [Plan] 校验中间表示的 Rust 类型并生成 [Pipelines]。
//! 每份绑定独立保存求值上下文和生效词表。

mod pipelines;
mod registry;
mod vocabulary;

pub use pipelines::{EvalError, OfferedMode, Pipelines};
pub use registry::Registry;
pub use vocabulary::{
    Associativity, Fixity, Function, Grammar, Implementation, ModeRules, ParserTable, Position,
    Spelling, Symbol,
};

/// 一组可复用的表达式模式声明。
#[derive(Debug, Clone)]
pub struct Plan {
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

/// 选择启用的表达式模式及各自的函数限制。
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
