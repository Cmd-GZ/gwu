use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use crate::registry::{Active, Binding};
use crate::{Ruleset, Symbol};

/// 当前启用的模式和记法，来自解析与求值共用的有效词表。
pub struct OfferedMode<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub symbols: &'a [Symbol],
}

#[derive(Debug, PartialEq, Eq)]
pub enum EvalError {
    Unavailable(String),
    Parse(String),
    Evaluation(String),
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(mode) => write!(f, "未启用表达式模式「{mode}」"),
            Self::Parse(message) => write!(f, "解析失败，{message}"),
            Self::Evaluation(message) => write!(f, "求值失败，{message}"),
        }
    }
}

impl std::error::Error for EvalError {}

/// 同一求值上下文中的多条表达式管线，各自绑定解析器、求值器和词表。
pub struct Pipelines<'a, C, O, F> {
    bindings: BTreeMap<String, Binding<'a, C, O, F>>,
    active: BTreeMap<String, Rc<Active<F>>>,
    context: C,
}

impl<'a, C, O, F: Clone> Pipelines<'a, C, O, F> {
    pub(crate) fn new(
        bindings: BTreeMap<String, Binding<'a, C, O, F>>,
        rules: &Ruleset,
        context: C,
    ) -> Result<Self, String> {
        let mut pipelines = Self {
            bindings,
            active: BTreeMap::new(),
            context,
        };
        pipelines.configure(rules)?;
        Ok(pipelines)
    }

    /// 所有模式校验并准备成功后才替换生效表。失败时沿用原配置。
    pub fn configure(&mut self, rules: &Ruleset) -> Result<(), String> {
        if rules.modes.is_empty() {
            return Err("至少需要启用一种表达式模式".into());
        }
        let mut next = BTreeMap::new();
        for rule in &rules.modes {
            let id = &rule.id;
            let binding = self
                .bindings
                .get(id)
                .ok_or_else(|| format!("表达式方案未声明模式「{id}」"))?;
            let effective = binding
                .prepare(rule)
                .map_err(|err| format!("模式「{id}」，{err}"))?;
            if next.insert(id.clone(), effective).is_some() {
                return Err(format!("规则重复指定模式「{id}」"));
            }
        }
        self.active = next;
        Ok(())
    }

    pub fn modes(&self) -> impl Iterator<Item = OfferedMode<'_>> {
        self.active.iter().map(|(id, effective)| OfferedMode {
            id,
            title: &self.bindings[id].title,
            symbols: &effective.table.symbols,
        })
    }

    /// 使用指定模式当前生效的词表解析原文，并将中间表示交给配套求值器。
    pub fn evaluate(&self, mode: &str, text: &str) -> Result<O, EvalError> {
        let active = self
            .active
            .get(mode)
            .ok_or_else(|| EvalError::Unavailable(mode.into()))?;
        let binding = &self.bindings[mode];
        let parsed = (active.parse)(text, &active.table.functions).map_err(EvalError::Parse)?;
        (binding.evaluate)(&self.context, parsed, &active.table.by_id)
            .map_err(EvalError::Evaluation)
    }
}
