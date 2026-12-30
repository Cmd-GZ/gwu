use std::collections::BTreeMap;

use crate::{Change, Interface, Module, Ruleset, Task, registry::Parameters};

#[derive(Debug, PartialEq)]
pub struct Offer<P> {
    pub id: String,
    pub interface: Interface,
    pub meta: Option<P>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    pub id: String,
    pub output: String,
}

#[derive(Debug, PartialEq)]
pub struct Receipt<P> {
    pub id: u64,
    pub result: P,
}

#[derive(Debug, PartialEq)]
pub struct Event<P> {
    pub tick: u64,
    pub stream: String,
    pub payload: P,
}

pub(crate) struct Slot<'a, S, P> {
    pub action: String,
    pub interface: Interface,
    pub modules: Vec<Box<dyn Module<S, P> + 'a>>,
}

impl<S, P> Slot<'_, S, P> {
    fn run(&self, state: &S, payload: P) -> Result<Change<S, P>, String> {
        let mut change = Change::reply(payload);
        for module in &self.modules {
            change = change.and_then(state, |s, input| module.apply(s, input))?;
        }
        Ok(change)
    }
}

pub(crate) struct Job<'a, S, P> {
    pub stream: Option<Stream>,
    pub path: String,
    pub task: Box<dyn Task<S, P> + 'a>,
}

/// 动作和任务共享当前房间的状态。提交编号和时钟独立，外部输入不能指定这些值。
pub struct Room<'a, S, P> {
    core: String,
    slots: Vec<Slot<'a, S, P>>,
    indices: BTreeMap<String, usize>,
    enabled: Vec<bool>,
    jobs: Vec<Job<'a, S, P>>,
    parameters: Option<Parameters<'a, S, P>>,
    state: S,
    clock: u64,
    last_id: u64,
}

/// 供可信宿主在最后一步核对权限、投递和规则。只在本次调用内借用房间。
/// previous 始终指向操作前的状态，即使已经暂存了新规则。
pub struct Candidate<'r, S, P> {
    room: &'r Room<'r, S, P>,
    next: &'r mut Option<S>,
    enabled: Option<Vec<bool>>,
}

impl<S, P> Candidate<'_, S, P> {
    pub fn previous(&self) -> &S {
        self.room.state()
    }

    pub fn state(&self) -> &S {
        self.next.as_ref().unwrap_or_else(|| self.previous())
    }

    /// 有候选写入时，即使开放动作没有变化，依赖状态的入口元数据也可能变化。
    pub fn has_write(&self) -> bool {
        self.next.is_some()
    }

    pub fn offers(&self) -> Vec<Offer<P>> {
        let enabled = self.enabled.as_deref().unwrap_or(&self.room.enabled);
        self.room.offers_for(self.state(), enabled)
    }

    pub fn streams(&self) -> impl Iterator<Item = &Stream> {
        self.room.streams()
    }

    /// 先核对完整变更，再覆盖对应候选值。参数更新保留本步先前的动作写入。
    pub fn set_rules(&mut self, rules: &Ruleset<P>) -> Result<(), String> {
        let handler = self.room.parameters.as_ref();
        let enabled = rules.resolve(&self.room.indices, handler.map(|h| h.format.as_str()))?;
        if let Some(next) = rules.revise(handler, self.state())? {
            *self.next = Some(next);
        }
        if enabled.is_some() {
            self.enabled = enabled;
        }
        Ok(())
    }
}

impl<'a, S, P> Room<'a, S, P> {
    pub(crate) fn new(
        core: String,
        slots: Vec<Slot<'a, S, P>>,
        indices: BTreeMap<String, usize>,
        enabled: Vec<bool>,
        jobs: Vec<Job<'a, S, P>>,
        parameters: Option<Parameters<'a, S, P>>,
        state: S,
    ) -> Self {
        Self {
            core,
            slots,
            indices,
            enabled,
            jobs,
            parameters,
            state,
            clock: 0,
            last_id: 0,
        }
    }

    pub fn core(&self) -> &str {
        &self.core
    }

    pub fn state(&self) -> &S {
        &self.state
    }

    pub fn clock(&self) -> u64 {
        self.clock
    }

    pub fn set_rules(&mut self, rules: &Ruleset<P>) -> Result<(), String> {
        self.set_rules_checked(rules, |_| Ok(()))
    }

    pub fn set_rules_checked<R>(
        &mut self,
        rules: &Ruleset<P>,
        check: impl FnOnce(&Candidate<'_, S, P>) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut next = None;
        let mut candidate = self.candidate(&mut next);
        candidate.set_rules(rules)?;
        let result = check(&candidate)?;
        if let Some(enabled) = candidate.enabled {
            self.enabled = enabled;
        }
        if let Some(state) = next {
            self.state = state;
        }
        Ok(result)
    }

    fn resolve(&self, action: &str) -> Result<&Slot<'a, S, P>, String> {
        self.indices
            .get(action)
            .filter(|&&i| self.enabled[i])
            .map(|&i| &self.slots[i])
            .ok_or_else(|| format!("本局未开放动作「{action}」"))
    }

    pub fn offers(&self) -> Vec<Offer<P>> {
        self.offers_for(&self.state, &self.enabled)
    }

    fn offers_for(&self, state: &S, enabled: &[bool]) -> Vec<Offer<P>> {
        self.slots
            .iter()
            .zip(enabled)
            .filter(|(_, enabled)| **enabled)
            .map(|(slot, _)| Offer {
                id: slot.action.clone(),
                interface: slot.interface.clone(),
                meta: slot.modules[0].metadata(state),
            })
            .collect()
    }

    pub fn streams(&self) -> impl Iterator<Item = &Stream> {
        self.jobs.iter().filter_map(|job| job.stream.as_ref())
    }

    /// 内部任务也需要宿主驱动。不能从公开事件流的数量推断是否需要时钟。
    pub fn has_tasks(&self) -> bool {
        !self.jobs.is_empty()
    }

    fn candidate<'r>(&'r self, state: &'r mut Option<S>) -> Candidate<'r, S, P> {
        Candidate {
            room: self,
            next: state,
            enabled: None,
        }
    }

    pub fn preview(&self, action: &str, payload: P) -> Result<P, String> {
        self.preview_checked(action, |_| Ok(payload), |_, result| Ok(result))
    }

    /// 确认动作可预览后才交给收包逻辑。无论检查如何结束都丢弃候选值。
    pub fn preview_checked<R>(
        &self,
        action: &str,
        prepare: impl FnOnce(&S) -> Result<P, String>,
        check: impl FnOnce(&mut Candidate<'_, S, P>, P) -> Result<R, String>,
    ) -> Result<R, String> {
        let slot = self.resolve(action)?;
        if !slot.interface.preview {
            return Err(format!("动作「{action}」未开放预览"));
        }
        let mut change = slot.run(&self.state, prepare(&self.state)?)?;
        check(&mut self.candidate(&mut change.next), change.payload)
    }

    pub fn submit(&mut self, action: &str, payload: P) -> Result<Receipt<P>, String> {
        self.submit_checked(action, |_| Ok(payload), |_, receipt| Ok(receipt))
    }

    /// 确认动作已开放后，prepare 才能解释输入。check 只能准备输出。
    /// 返回成功后统一提交，调用方拿到结果后才实际投递。
    pub fn submit_checked<R>(
        &mut self,
        action: &str,
        prepare: impl FnOnce(&S) -> Result<P, String>,
        check: impl FnOnce(&mut Candidate<'_, S, P>, Receipt<P>) -> Result<R, String>,
    ) -> Result<R, String> {
        let slot = self.resolve(action)?;
        let id = self.last_id.checked_add(1).ok_or("房间操作编号已耗尽")?;
        let mut change = slot.run(&self.state, prepare(&self.state)?)?;
        let mut candidate = self.candidate(&mut change.next);
        let result = check(
            &mut candidate,
            Receipt {
                id,
                result: change.payload,
            },
        )?;
        if let Some(enabled) = candidate.enabled {
            self.enabled = enabled;
        }
        if let Some(next) = change.next {
            self.state = next;
        }
        self.last_id = id;
        Ok(result)
    }

    /// 即使没有任何公开动作，宿主也可继续推进。任务按 Core 声明顺序读取
    /// 本步前面产生的状态。整步失败时，状态、时钟与对外事件都不变。
    pub fn tick(&mut self) -> Result<Vec<Event<P>>, String> {
        self.tick_checked(|_, events| Ok(events))
    }

    /// 校验整拍事件后才提交时钟和状态。没有对外事件的拍次也参与校验。
    pub fn tick_checked<R>(
        &mut self,
        check: impl FnOnce(&Candidate<'_, S, P>, Vec<Event<P>>) -> Result<R, String>,
    ) -> Result<R, String> {
        self.tick_with_input(None, check)
    }

    /// 本拍所有任务共用同一份宿主输入，后续任务仍可看到前面的候选写入。
    /// 输入在本次调用结束后失效，失败重试时由宿主重新提供。
    pub fn tick_with_input<R>(
        &mut self,
        input: Option<&P>,
        check: impl FnOnce(&Candidate<'_, S, P>, Vec<Event<P>>) -> Result<R, String>,
    ) -> Result<R, String> {
        let tick = self.clock.checked_add(1).ok_or("房间时钟已耗尽")?;
        let mut step = Change::reply(None);
        let mut events = Vec::new();
        for job in &self.jobs {
            step = step
                .and_then(&self.state, |state, _| match input {
                    Some(input) => job.task.tick_with_input(state, tick, input),
                    None => job.task.tick(state, tick),
                })
                .map_err(|e| format!("{}在第 {tick} 步失败，{e}", job.path))?;
            if let (Some(stream), Some(payload)) = (&job.stream, step.payload.take()) {
                events.push(Event {
                    tick,
                    stream: stream.id.clone(),
                    payload,
                });
            }
        }
        let result = check(&self.candidate(&mut step.next), events)?;
        if let Some(state) = step.next {
            self.state = state;
        }
        self.clock = tick;
        Ok(result)
    }
}
