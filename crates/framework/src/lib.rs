//! 将一份 Core 声明装配成独立房间。调用方选择状态 S 与载荷 P。
//! 这里的 Rust 接口用于可信的进程内适配器。独立交付模块的 ABI 和编码由适配器处理。

mod registry;
mod room;

pub use registry::Registry;
pub use room::{Candidate, Event, Offer, Receipt, Room, Stream};

/// 格式名含版本。声明只校验能否相接，数据本身由接收模块验证。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub input: String,
    pub output: String,
    pub preview: bool,
}

impl Interface {
    pub fn new(input: &str, output: &str) -> Self {
        Self {
            input: input.into(),
            output: output.into(),
            preview: false,
        }
    }

    pub fn with_preview(mut self) -> Self {
        self.preview = true;
        self
    }
}

/// 只有显式留给默认清单的槽位可以补全。点名的模块缺失时禁止回退。
#[derive(Clone, Debug)]
pub enum Source {
    Module(String),
    Default(String),
}

impl From<&str> for Source {
    fn from(id: &str) -> Self {
        Self::Module(id.into())
    }
}

impl From<String> for Source {
    fn from(id: String) -> Self {
        Self::Module(id)
    }
}

pub type Defaults = std::collections::BTreeMap<String, String>;

impl Source {
    /// 在加载任何文件之前确定实际需要的模块。装配和生成锁定清单使用同一条选择规则。
    pub fn resolve<'a>(&'a self, defaults: &'a Defaults) -> Result<&'a str, String> {
        match self {
            Self::Module(id) => Ok(id),
            Self::Default(slot) => defaults
                .get(slot)
                .filter(|_| !slot.trim().is_empty())
                .map(String::as_str)
                .ok_or_else(|| format!("缺少默认项「{slot}」")),
        }
    }
}

/// 对外只声明一个动作的输入和最终输出。中间各步由 Core 选择。
#[derive(Clone, Debug)]
pub struct Route {
    action: String,
    stages: Vec<Source>,
    interface: Interface,
}

impl Route {
    pub fn new(action: &str, first: impl Into<Source>, interface: Interface) -> Self {
        Self {
            action: action.into(),
            stages: vec![first.into()],
            interface,
        }
    }

    pub fn then(mut self, next: impl Into<Source>) -> Self {
        self.stages.push(next.into());
        self
    }
}

#[derive(Clone, Debug)]
struct Schedule {
    stream: Option<Stream>,
    source: Source,
}

#[derive(Clone, Debug)]
pub struct Core {
    id: String,
    routes: Vec<Route>,
    tasks: Vec<Schedule>,
    parameters: Option<Source>,
}

impl Core {
    pub fn new(id: &str, routes: Vec<Route>) -> Self {
        Self {
            id: id.into(),
            routes,
            tasks: Vec::new(),
            parameters: None,
        }
    }

    /// 由 Core 选择一处私有的参数校验与写入逻辑。公开动作不能直接调用它。
    pub fn with_parameters(mut self, source: impl Into<Source>) -> Self {
        self.parameters = Some(source.into());
        self
    }

    /// 每个任务每拍执行一次，声明顺序也是执行顺序。允许只有定时任务的房间。
    pub fn with_task(mut self, stream: &str, source: impl Into<Source>, output: &str) -> Self {
        self.tasks.push(Schedule {
            stream: Some(Stream {
                id: stream.into(),
                output: output.into(),
            }),
            source: source.into(),
        });
        self
    }

    /// 参与同一拍的状态演化，不向客户端声明事件流，也不投递任务返回的载荷。
    pub fn with_internal_task(mut self, source: impl Into<Source>) -> Self {
        self.tasks.push(Schedule {
            stream: None,
            source: source.into(),
        });
        self
    }
}

/// 开房时显式选择动作。局内可单独调整参数，也可与动作子集一起提交。
/// 参数的含义和存储位置由 Core 选定的实现决定，Framework 只核对格式和整步提交。
#[derive(Clone, Debug)]
pub struct Ruleset<P> {
    actions: Option<Vec<String>>,
    parameters: Option<(String, P)>,
}

impl<P> Ruleset<P> {
    pub fn only(actions: &[&str]) -> Self {
        Self {
            actions: Some(actions.iter().map(|s| (*s).into()).collect()),
            parameters: None,
        }
    }

    pub fn all(core: &Core) -> Self {
        Self {
            actions: Some(core.routes.iter().map(|r| r.action.clone()).collect()),
            parameters: None,
        }
    }

    /// 保留当前动作子集。开房时还没有可保留的子集，须用 only 或 all。
    pub fn parameters(format: &str, value: P) -> Self {
        Self {
            actions: None,
            parameters: Some((format.into(), value)),
        }
    }

    pub fn with_parameters(mut self, format: &str, value: P) -> Self {
        self.parameters = Some((format.into(), value));
        self
    }
}

/// 候选状态和结果一起返回。预览或后续步骤失败时，整次操作的候选状态都会丢弃。
pub struct Change<S, P> {
    next: Option<S>,
    payload: P,
}

impl<S, P> Change<S, P> {
    pub fn reply(payload: P) -> Self {
        Self {
            next: None,
            payload,
        }
    }

    pub fn replace(next: S, payload: P) -> Self {
        Self {
            next: Some(next),
            payload,
        }
    }

    /// 在同一次操作中继续处理。传入本次调用的起始状态，后续逻辑会看到最新候选值。
    /// 后续只回复时沿用前一步的变化，给出新状态时以新值为准，失败时丢弃全部变化。
    pub fn and_then<Q>(
        self,
        initial: &S,
        run: impl FnOnce(&S, P) -> Result<Change<S, Q>, String>,
    ) -> Result<Change<S, Q>, String> {
        let mut result = run(self.next.as_ref().unwrap_or(initial), self.payload)?;
        result.next = result.next.or(self.next);
        Ok(result)
    }
}

/// 每个绑定拥有独立实例。可变状态通过 S 和 Change 传递。内部可变性或外部
/// 副作用会绕过提交，可信适配器须自行避免。关闭房间时实例随之释放。
pub trait Module<S, P> {
    fn apply(&self, state: &S, payload: P) -> Result<Change<S, P>, String>;

    /// 首个模块可向客户端提供关于入口的说明。中间数据不随消息公开。
    fn metadata(&self, _state: &S) -> Option<P> {
        None
    }
}

/// 仅宿主可触发的模块。即使没有对外发布事件，也能用 Change::replace(next, None) 推进。
pub trait Task<S, P> {
    fn tick(&self, state: &S, tick: u64) -> Result<Change<S, Option<P>>, String>;

    /// 宿主可在一拍开始时提供一份只读输入。普通任务继续只依赖状态和拍号。
    /// 必须依赖输入的任务应在无输入的 tick 中报错，不能借用上一拍的值。
    fn tick_with_input(
        &self,
        state: &S,
        tick: u64,
        _input: &P,
    ) -> Result<Change<S, Option<P>>, String> {
        self.tick(state, tick)
    }
}
