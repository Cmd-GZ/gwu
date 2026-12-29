use std::collections::BTreeMap;

use crate::{Change, Interface, Module, Ruleset, Task};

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
    /// 后续模块使用同一次调用的候选状态，任意一步失败会丢弃前面各步的变化。
    fn run(&self, state: &S, mut payload: P) -> Result<Change<S, P>, String> {
        let mut next = None;
        for module in &self.modules {
            let change = module.apply(next.as_ref().unwrap_or(state), payload)?;
            if change.next.is_some() {
                next = change.next;
            }
            payload = change.payload;
        }
        Ok(Change { next, payload })
    }
}

pub(crate) struct Job<'a, S, P> {
    pub stream: Stream,
    pub task: Box<dyn Task<S, P> + 'a>,
}

/// 动作和任务共享当前房间的状态。提交编号和时钟独立，外部输入不能指定这些值。
pub struct Room<'a, S, P> {
    core: String,
    slots: Vec<Slot<'a, S, P>>,
    indices: BTreeMap<String, usize>,
    enabled: Vec<bool>,
    jobs: Vec<Job<'a, S, P>>,
    state: S,
    clock: u64,
    last_id: u64,
}

impl<'a, S, P> Room<'a, S, P> {
    pub(crate) fn new(
        core: String,
        slots: Vec<Slot<'a, S, P>>,
        indices: BTreeMap<String, usize>,
        enabled: Vec<bool>,
        jobs: Vec<Job<'a, S, P>>,
        state: S,
    ) -> Self {
        Self {
            core,
            slots,
            indices,
            enabled,
            jobs,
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

    pub fn set_rules(&mut self, rules: &Ruleset) -> Result<(), String> {
        self.enabled = rules.resolve(&self.indices)?;
        Ok(())
    }

    fn resolve(&self, action: &str) -> Result<&Slot<'a, S, P>, String> {
        self.indices
            .get(action)
            .filter(|&&i| self.enabled[i])
            .map(|&i| &self.slots[i])
            .ok_or_else(|| format!("本局未开放动作「{action}」"))
    }

    pub fn offers(&self) -> Vec<Offer<P>> {
        self.slots
            .iter()
            .zip(&self.enabled)
            .filter(|(_, enabled)| **enabled)
            .map(|(slot, _)| Offer {
                id: slot.action.clone(),
                interface: slot.interface.clone(),
                meta: slot.modules[0].metadata(&self.state),
            })
            .collect()
    }

    pub fn streams(&self) -> impl Iterator<Item = &Stream> {
        self.jobs.iter().map(|job| &job.stream)
    }

    pub fn preview(&self, action: &str, payload: P) -> Result<P, String> {
        let slot = self.resolve(action)?;
        if !slot.interface.preview {
            return Err(format!("动作「{action}」未开放预览"));
        }
        Ok(slot.run(&self.state, payload)?.payload)
    }

    pub fn submit(&mut self, action: &str, payload: P) -> Result<Receipt<P>, String> {
        let slot = self.resolve(action)?;
        let id = self.last_id.checked_add(1).ok_or("房间操作编号已耗尽")?;
        let change = slot.run(&self.state, payload)?;
        if let Some(next) = change.next {
            self.state = next;
        }
        self.last_id = id;
        Ok(Receipt {
            id,
            result: change.payload,
        })
    }

    /// 即使没有任何公开动作，宿主也可继续推进。任务按 Core 声明顺序读取
    /// 本步前面产生的状态。整步失败时，状态、时钟与对外事件都不变。
    pub fn tick(&mut self) -> Result<Vec<Event<P>>, String> {
        let tick = self.clock.checked_add(1).ok_or("房间时钟已耗尽")?;
        let mut next = None;
        let mut events = Vec::new();
        for job in &self.jobs {
            let state = next.as_ref().unwrap_or(&self.state);
            let change = job
                .task
                .tick(state, tick)
                .map_err(|e| format!("事件流「{}」在第 {tick} 步失败，{e}", job.stream.id))?;
            if change.next.is_some() {
                next = change.next;
            }
            if let Some(payload) = change.payload {
                events.push(Event {
                    tick,
                    stream: job.stream.id.clone(),
                    payload,
                });
            }
        }
        if let Some(state) = next {
            self.state = state;
        }
        self.clock = tick;
        Ok(events)
    }
}
