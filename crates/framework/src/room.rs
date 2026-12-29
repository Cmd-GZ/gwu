use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use crate::registry::{Active, Binding};
use crate::{Ruleset, Symbol};

/// 只公布本局可用的模式和记法，客户端不需要知道模块名。
pub struct OfferedMode<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub symbols: &'a [Symbol],
}

#[derive(Debug)]
pub struct Receipt<O> {
    /// 房间内单调递增，切换规则时不重置。
    pub id: u64,
    pub result: O,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SubmitError {
    Unavailable(String),
    Parse(String),
    Evaluation(String),
    IdExhausted,
}

impl fmt::Display for SubmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(mode) => write!(f, "本局未开放模式「{mode}」"),
            Self::Parse(message) => write!(f, "解析失败，{message}"),
            Self::Evaluation(message) => write!(f, "求值失败，{message}"),
            Self::IdExhausted => f.write_str("房间操作编号已耗尽"),
        }
    }
}

impl std::error::Error for SubmitError {}

/// 一个本地房间，只有一个允许提交的本地玩家。
pub struct Room<'a, C, O, F> {
    bindings: BTreeMap<String, Binding<'a, C, O, F>>,
    active: BTreeMap<String, Rc<Active<F>>>,
    context: C,
    last_id: u64,
}

impl<'a, C, O, F: Clone> Room<'a, C, O, F> {
    pub(crate) fn new(
        bindings: BTreeMap<String, Binding<'a, C, O, F>>,
        rules: &Ruleset,
        context: C,
    ) -> Result<Self, String> {
        let mut room = Self {
            bindings,
            active: BTreeMap::new(),
            context,
            last_id: 0,
        };
        room.start_round(rules)?;
        Ok(room)
    }

    /// 全部新规则校验通过后才替换生效表。失败时原局仍可继续。
    pub fn start_round(&mut self, rules: &Ruleset) -> Result<(), String> {
        if rules.modes.is_empty() {
            return Err("本局至少需要一种模式".into());
        }
        let mut next = BTreeMap::new();
        for rule in &rules.modes {
            let id = &rule.id;
            let binding = self
                .bindings
                .get(id)
                .ok_or_else(|| format!("Core 未声明模式「{id}」"))?;
            let effective = binding
                .prepare(rule)
                .map_err(|err| format!("模式「{id}」，{err}"))?;
            if next.insert(id.clone(), effective).is_some() {
                return Err(format!("本局重复指定模式「{id}」"));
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

    /// 只读求值和正式提交共用当前词表、模式准入和上下文。
    pub fn evaluate(&self, mode: &str, text: &str) -> Result<O, SubmitError> {
        let active = self
            .active
            .get(mode)
            .ok_or_else(|| SubmitError::Unavailable(mode.into()))?;
        let binding = &self.bindings[mode];
        let parsed = (active.parse)(text, &active.table.functions).map_err(SubmitError::Parse)?;
        (binding.evaluate)(&self.context, parsed, &active.table.by_id)
            .map_err(SubmitError::Evaluation)
    }

    pub fn submit(&mut self, mode: &str, text: &str) -> Result<Receipt<O>, SubmitError> {
        let id = self
            .last_id
            .checked_add(1)
            .ok_or(SubmitError::IdExhausted)?;
        let result = self.evaluate(mode, text)?;
        self.last_id = id;
        Ok(Receipt { id, result })
    }
}
