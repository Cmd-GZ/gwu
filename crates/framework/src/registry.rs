use std::collections::{BTreeMap, BTreeSet};

use crate::{
    Core, Defaults, Interface, Module, Room, Ruleset, Source, Task,
    room::{Job, Slot},
};

type Factory<'a, M> = Box<dyn Fn() -> Result<Box<M>, String> + 'a>;
type Revise<'a, S, P> = dyn Fn(&S, &P) -> Result<S, String> + 'a;

pub(crate) struct Parameters<'a, S, P> {
    pub format: String,
    pub revise: Box<Revise<'a, S, P>>,
}

enum Entry<'a, S, P> {
    Action(Interface, Factory<'a, dyn Module<S, P> + 'a>),
    Task(Option<String>, Factory<'a, dyn Task<S, P> + 'a>),
    Parameters(String, Factory<'a, Revise<'a, S, P>>),
}

/// 跨房间复用构造器。实例及其资源只属于各自的房间。
pub struct Registry<'a, S, P> {
    entries: BTreeMap<String, Entry<'a, S, P>>,
}

impl<S, P> Default for Registry<'_, S, P> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }
}

impl<'a, S, P> Registry<'a, S, P> {
    fn insert(&mut self, id: &str, entry: Entry<'a, S, P>) -> Result<(), String> {
        if id.trim().is_empty() {
            return Err("模块标识不能为空".into());
        }
        if self.entries.contains_key(id) {
            return Err(format!("重复注册模块「{id}」"));
        }
        self.entries.insert(id.into(), entry);
        Ok(())
    }

    pub fn register<M: Module<S, P> + 'a>(
        &mut self,
        id: &str,
        interface: Interface,
        create: impl Fn() -> Result<M, String> + 'a,
    ) -> Result<(), String> {
        if interface.input.trim().is_empty() || interface.output.trim().is_empty() {
            return Err(format!("模块「{id}」缺少输入或输出格式"));
        }
        self.insert(
            id,
            Entry::Action(interface, Box::new(move || Ok(Box::new(create()?)))),
        )
    }

    /// 每间房创建自己的参数处理器。它从本步候选状态和整份参数生成新状态。
    /// 与动作模块一样，校验期间不得写外部状态。
    pub fn register_parameters<F>(
        &mut self,
        id: &str,
        format: &str,
        create: impl Fn() -> Result<F, String> + 'a,
    ) -> Result<(), String>
    where
        F: Fn(&S, &P) -> Result<S, String> + 'a,
    {
        if format.trim().is_empty() {
            return Err(format!("参数处理器「{id}」缺少格式"));
        }
        self.insert(
            id,
            Entry::Parameters(format.into(), Box::new(move || Ok(Box::new(create()?)))),
        )
    }

    /// 格式声明允许 Core 将结果接到事件流。传 None 时只能作为内部任务使用。
    pub fn register_task<'fmt, T: Task<S, P> + 'a>(
        &mut self,
        id: &str,
        output: impl Into<Option<&'fmt str>>,
        create: impl Fn() -> Result<T, String> + 'a,
    ) -> Result<(), String> {
        let output = output.into();
        if output.is_some_and(|format| format.trim().is_empty()) {
            return Err(format!("任务「{id}」缺少输出格式"));
        }
        self.insert(
            id,
            Entry::Task(
                output.map(str::to_owned),
                Box::new(move || Ok(Box::new(create()?))),
            ),
        )
    }

    fn lookup(
        &self,
        source: &Source,
        defaults: &Defaults,
        path: &str,
    ) -> Result<(&str, &Entry<'a, S, P>), String> {
        let id = source
            .resolve(defaults)
            .map_err(|e| format!("{path} {e}"))?;
        self.entries
            .get_key_value(id)
            .map(|(k, v)| (k.as_str(), v))
            .ok_or_else(|| format!("{path} 未注册模块「{id}」"))
    }

    pub fn open(
        &self,
        core: &Core,
        rules: &Ruleset<P>,
        state: S,
    ) -> Result<Room<'a, S, P>, String> {
        self.open_with_defaults(core, &Defaults::new(), rules, state)
    }

    /// 包括当前禁用的动作在内，所有静态检查都在第一个工厂调用之前完成。
    /// 工厂失败时，已创建的实例随临时计划一起释放。
    pub fn open_with_defaults(
        &self,
        core: &Core,
        defaults: &Defaults,
        rules: &Ruleset<P>,
        state: S,
    ) -> Result<Room<'a, S, P>, String> {
        if core.id.trim().is_empty() || (core.routes.is_empty() && core.tasks.is_empty()) {
            return Err("Core 需要标识和至少一个动作或定时任务".into());
        }
        let mut indices = BTreeMap::new();
        let mut actions = Vec::new();
        for (index, route) in core.routes.iter().enumerate() {
            let path = format!("Core「{}」动作「{}」", core.id, route.action);
            if route.action.trim().is_empty()
                || indices.insert(route.action.clone(), index).is_some()
            {
                return Err(format!("{path}，动作标识为空或重复"));
            }
            let mut stages = Vec::new();
            let (mut previous, mut format) = ("入口", route.interface.input.as_str());
            for source in &route.stages {
                let (name, entry) = self.lookup(source, defaults, &path)?;
                let Entry::Action(actual, create) = entry else {
                    return Err(format!("{path} 需要动作模块，无法调用「{name}」"));
                };
                if actual.input != format {
                    return Err(format!(
                        "{path}「{previous}」→「{name}」格式不匹配，{format} → {}",
                        actual.input
                    ));
                }
                if route.interface.preview && !actual.preview {
                    return Err(format!("{path} 模块「{name}」不支持预览"));
                }
                stages.push((name, create));
                (previous, format) = (name, &actual.output);
            }
            if format != route.interface.output {
                return Err(format!(
                    "{path}「{previous}」输出 {format}，要求 {}",
                    route.interface.output
                ));
            }
            actions.push((route, stages, path));
        }
        let handler = if let Some(source) = &core.parameters {
            let path = format!("Core「{}」局内参数", core.id);
            let (name, entry) = self.lookup(source, defaults, &path)?;
            let Entry::Parameters(format, create) = entry else {
                return Err(format!("{path} 需要参数处理器「{name}」"));
            };
            Some((name, format, create))
        } else {
            None
        };
        let enabled = rules
            .resolve(&indices, handler.map(|(_, format, _)| format.as_str()))?
            .ok_or("开房时须明确指定开放动作")?;
        let mut tasks = Vec::new();
        let mut streams = BTreeSet::new();
        for schedule in &core.tasks {
            let path = match &schedule.stream {
                Some(stream) => {
                    let path = format!("Core「{}」事件流「{}」", core.id, stream.id);
                    if stream.id.trim().is_empty() || !streams.insert(&stream.id) {
                        return Err(format!("{path}，事件流标识为空或重复"));
                    }
                    path
                }
                None => format!("Core「{}」内部定时任务", core.id),
            };
            let (name, entry) = self.lookup(&schedule.source, defaults, &path)?;
            let Entry::Task(output, create) = entry else {
                return Err(format!("{path} 需要定时模块，无法调度「{name}」"));
            };
            if let Some(stream) = &schedule.stream {
                let output = output
                    .as_ref()
                    .ok_or_else(|| format!("{path}「{name}」未声明公开输出"))?;
                if *output != stream.output {
                    return Err(format!(
                        "{path}「{name}」输出 {output}，要求 {}",
                        stream.output
                    ));
                }
            }
            tasks.push((&schedule.stream, create, format!("{path}「{name}」")));
        }
        let parameters = if let Some((name, format, create)) = handler {
            Some(Parameters {
                format: format.clone(),
                revise: create().map_err(|e| format!("参数处理器「{name}」，{e}"))?,
            })
        } else {
            None
        };
        let state = rules.revise(parameters.as_ref(), &state)?.unwrap_or(state);
        let mut slots = Vec::new();
        for (route, stages, path) in actions {
            let mut modules = Vec::new();
            for (name, create) in stages {
                modules.push(create().map_err(|e| format!("{path} 模块「{name}」，{e}"))?);
            }
            slots.push(Slot {
                action: route.action.clone(),
                interface: route.interface.clone(),
                modules,
            });
        }
        let mut jobs = Vec::new();
        for (stream, create, path) in tasks {
            jobs.push(Job {
                stream: stream.clone(),
                task: create().map_err(|e| format!("{path}，{e}"))?,
                path,
            });
        }
        Ok(Room::new(
            core.id.clone(),
            slots,
            indices,
            enabled,
            jobs,
            parameters,
            state,
        ))
    }
}

impl<P> Ruleset<P> {
    pub(crate) fn resolve(
        &self,
        indices: &BTreeMap<String, usize>,
        format: Option<&str>,
    ) -> Result<Option<Vec<bool>>, String> {
        if let Some((supplied, _)) = &self.parameters {
            let expected = format.ok_or("Core 未开放局内参数")?;
            if supplied != expected {
                return Err(format!(
                    "局内参数格式不匹配，要求 {expected}，实际 {supplied}"
                ));
            }
        }
        let Some(actions) = &self.actions else {
            return Ok(None);
        };
        let mut enabled = vec![false; indices.len()];
        for action in actions {
            let &index = indices
                .get(action)
                .ok_or_else(|| format!("Core 未声明动作「{action}」"))?;
            if enabled[index] {
                return Err(format!("规则重复指定动作「{action}」"));
            }
            enabled[index] = true;
        }
        Ok(Some(enabled))
    }

    pub(crate) fn revise<S>(
        &self,
        handler: Option<&Parameters<S, P>>,
        state: &S,
    ) -> Result<Option<S>, String> {
        match &self.parameters {
            Some((_, value)) => {
                let handler = handler.ok_or("Core 未开放局内参数")?;
                (handler.revise)(state, value).map(Some)
            }
            None => Ok(None),
        }
    }
}
