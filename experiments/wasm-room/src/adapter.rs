//! 房间适配器。公共层只看见一次 apply 或 tick，不解释父组件的调用过程。
use std::collections::BTreeMap;
use std::rc::Rc;

use gwu_framework::{Change, Interface, Module, Task};
use gwu_protocol::json;
use gwu_wasm_host::{Cache, Guest};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::{
    Modules,
    state::{Scope, encode_state},
};

const BUFFER: usize = 16 * 1024;
const ABI: &str = "room-json/v1";
const CALL_ABI: &str = "room-call/v1";
// 父入口、每次子调用和恢复都要创建新 Wasm 实例。整棵调用树共用这一份上限。
const MAX_CALLS: usize = 32;

/// 旧任务只接收拍号。额外输入需要 Core 和客体在同一绑定上明确同意。
#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String")]
pub(super) enum TickInput {
    #[default]
    #[serde(skip)]
    Number,
    #[serde(rename = "gwu.tick-count/v1")]
    Count,
}

// 只接受格式字符串。派生的枚举反序列化还会接受 {"gwu.tick-count/v1":null}。
impl TryFrom<String> for TickInput {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        match name.as_str() {
            "gwu.tick-count/v1" => Ok(Self::Count),
            _ => Err(format!("未知的时钟输入格式「{name}」")),
        }
    }
}

impl TickInput {
    pub fn is_number(&self) -> bool {
        *self == Self::Number
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Descriptor {
    Step {
        abi: String,
        #[serde(default, deserialize_with = "state_format")]
        state: Option<String>,
        input: String,
        output: String,
        #[serde(default)]
        preview: bool,
        #[serde(default)]
        meta: Value,
        #[serde(default, deserialize_with = "json::objects")]
        requires: Vec<Port>,
    },
    Task {
        abi: String,
        #[serde(default, deserialize_with = "state_format")]
        state: Option<String>,
        #[serde(default)]
        input: TickInput,
        output: Option<String>,
        #[serde(default, deserialize_with = "json::objects")]
        requires: Vec<Port>,
    },
}

// 组件声明的 state 指定格式名，只有省略时才表示无状态。
fn state_format<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some).map_err(|e| {
        serde::de::Error::custom(format!("state 应为格式字符串，无状态组件须省略此项，{e}"))
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Port {
    id: String,
    input: String,
    output: String,
    #[serde(default)]
    optional: bool,
}

// 缺少 next 表示保留原状态。显式 null 表示将状态改为 JSON null。
// 同理，任务可以静默执行，也可以发出一条值为 null 的消息。
fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    #[serde(default, deserialize_with = "present")]
    next: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    payload: Option<Value>,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Response {
    Done(Reply),
    Call {
        call: String,
        input: Value,
        context: Value,
    },
}

// 可选槽未绑定时没有 payload。已绑定的组件返回 null 时仍带有这个键。
#[derive(Serialize)]
struct Resume {
    context: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    payload: Option<Value>,
}

struct Calls {
    resume: Guest,
    slots: BTreeMap<String, Option<Adapter>>,
}

#[derive(Clone)]
struct Adapter {
    id: String,
    scope: Scope,
    guest: Guest,
    meta: Value,
    // 写保护与向客户端公布快照相互独立。
    protected: bool,
    publication: Option<(&'static str, String)>,
    calls: Option<Rc<Calls>>,
}

// 只在一次顶层步骤中存活。子组件的写入先留在这里，失败直接丢弃整个对象。
struct Work<'a> {
    initial: &'a Value,
    next: Option<Value>,
    remaining: usize,
    read_only: bool,
}

impl<'a> Work<'a> {
    fn new(initial: &'a Value) -> Self {
        Self {
            initial,
            next: None,
            remaining: MAX_CALLS,
            read_only: false,
        }
    }

    fn state(&self) -> &Value {
        self.next.as_ref().unwrap_or(self.initial)
    }

    fn finish<P>(self, payload: P) -> Change<Value, P> {
        match self.next {
            Some(state) => Change::replace(state, payload),
            None => Change::reply(payload),
        }
    }
}

impl Adapter {
    fn invoke(
        &self,
        work: &mut Work,
        guest: &Guest,
        argument: impl Serialize,
    ) -> Result<Response, String> {
        work.remaining = work
            .remaining
            .checked_sub(1)
            .ok_or_else(|| format!("模块「{}」调用次数超过 {MAX_CALLS}", self.id))?;
        // 每次恢复重新取当前作用域的值，不能把调用前的旧状态覆盖回去。
        let mut request = self.scope.encode(work.state())?;
        let split = request.len();
        serde_json::to_writer(&mut request, &argument).map_err(|e| e.to_string())?;
        let bytes = guest
            .call_bytes(&request, split as i32, BUFFER)
            .map_err(|e| format!("模块「{}」，{e}", self.id))?;
        json::decode(&bytes).map_err(|e| format!("模块「{}」返回无效结果，{e}", self.id))
    }

    fn run(&self, work: &mut Work, argument: impl Serialize) -> Result<Option<Value>, String> {
        let mut response = self.invoke(work, &self.guest, argument)?;
        loop {
            match response {
                Response::Done(reply) => {
                    if let Some(next) = reply.next {
                        if work.read_only {
                            return Err(format!("只读调用中的模块「{}」不能返回 next", self.id));
                        }
                        if self.protected {
                            return Err(format!("模块「{}」不能通过 next 改写局内参数", self.id));
                        }
                        let updated = self
                            .scope
                            .replace(work.state(), next)
                            .map_err(|e| format!("模块「{}」，{e}", self.id))?;
                        encode_state(&updated).map_err(|e| format!("模块「{}」，{e}", self.id))?;
                        work.next = Some(updated);
                    }
                    return Ok(reply.payload);
                }
                Response::Call {
                    call,
                    input,
                    context,
                } => {
                    let calls = self
                        .calls
                        .as_ref()
                        .ok_or_else(|| format!("模块「{}」不支持子调用", self.id))?;
                    let child = calls
                        .slots
                        .get(&call)
                        .ok_or_else(|| format!("模块「{}」未声明依赖「{call}」", self.id))?;
                    let payload = child
                        .as_ref()
                        .map(|c| c.step(work, input))
                        .transpose()
                        .map_err(|e| format!("模块「{}」依赖「{call}」，{e}", self.id))?;
                    response = self.invoke(work, &calls.resume, Resume { context, payload })?;
                }
            }
        }
    }

    fn step(&self, work: &mut Work, input: impl Serialize) -> Result<Value, String> {
        self.run(work, input)?
            .ok_or_else(|| format!("模块「{}」未返回 payload", self.id))
    }
}

impl Module<Value, Value> for Adapter {
    fn metadata(&self, state: &Value) -> Option<Value> {
        let mut meta = self.meta.clone();
        if let Some((key, format)) = &self.publication {
            // 装配时已核对具名字段。每次从该房间的实际状态或候选状态读取。
            let value = self.scope.visible(state).ok()??;
            meta[*key] = serde_json::json!({"format":format, "value":value});
        }
        Some(meta)
    }

    fn apply(&self, state: &Value, payload: Value) -> Result<Change<Value, Value>, String> {
        let mut work = Work::new(state);
        let result = self.step(&mut work, payload)?;
        Ok(work.finish(result))
    }
}

#[derive(Clone)]
struct Timer {
    adapter: Adapter,
    input: TickInput,
}

impl Timer {
    fn run(
        &self,
        state: &Value,
        input: impl Serialize,
    ) -> Result<Change<Value, Option<Value>>, String> {
        let mut work = Work::new(state);
        let result = self.adapter.run(&mut work, input)?;
        Ok(work.finish(result))
    }
}

impl Task<Value, Value> for Timer {
    fn tick(&self, state: &Value, tick: u64) -> Result<Change<Value, Option<Value>>, String> {
        if !self.input.is_number() {
            return Err("宿主没有提供本拍的已加入人数".into());
        }
        self.run(state, tick)
    }

    fn tick_with_input(
        &self,
        state: &Value,
        tick: u64,
        input: &Value,
    ) -> Result<Change<Value, Option<Value>>, String> {
        match self.input {
            TickInput::Number => self.run(state, tick),
            TickInput::Count => {
                #[derive(Serialize)]
                struct Sample {
                    tick: u64,
                    joined: u64,
                }
                let joined = input.as_u64().ok_or("已加入人数须为非负整数")?;
                self.run(state, Sample { tick, joined })
            }
        }
    }
}

enum Role {
    Step(Interface),
    Task(TickInput, Option<String>),
}

pub(super) struct Binding {
    role: Role,
    adapter: Adapter,
}

pub(super) type Children = BTreeMap<String, Option<Binding>>;

/// 复用步骤的 ABI 和依赖绑定。只读限制覆盖整棵调用树，包括父组件恢复。
#[derive(Clone)]
pub(super) struct ReadOnly(Adapter);

impl ReadOnly {
    pub fn visible<'a>(&self, state: &'a Value) -> Result<Option<&'a Value>, String> {
        self.0.scope.visible(state)
    }

    pub fn call(&self, state: &Value, input: impl Serialize) -> Result<Value, String> {
        let mut work = Work::new(state);
        work.read_only = true;
        self.0.step(&mut work, input)
    }

    fn validate(&self, state: &Value, value: &Value) -> Result<(), String> {
        match self.call(state, value)? {
            Value::Bool(true) => Ok(()),
            Value::Bool(false) => Err("组件拒绝了局内参数".into()),
            _ => Err("局内参数校验须返回布尔值".into()),
        }
    }
}

impl Binding {
    pub fn protect_parameters(&mut self) {
        self.adapter.protected = true;
    }

    pub fn publish_parameters(&mut self, format: &str) -> Result<(), String> {
        if !self.adapter.protected {
            return Err("只允许绑定参数字段的第一步公布参数".into());
        }
        self.publish("parameters", format)
    }

    pub fn publish_snapshot(&mut self, format: &str) -> Result<(), String> {
        if self.adapter.protected {
            return Err("参数字段只能通过 publish_parameters 公布".into());
        }
        self.publish("snapshot", format)
    }

    fn publish(&mut self, key: &'static str, format: &str) -> Result<(), String> {
        let meta = &self.adapter.meta;
        if !meta.is_null() && (!meta.is_object() || meta.get(key).is_some()) {
            return Err(format!("公布字段时 meta 须为空或不含 {key} 的对象"));
        }
        self.adapter.publication = Some((key, format.to_owned()));
        Ok(())
    }

    /// 普通 Wasm 步骤只对新值作判断。写入目标由装配决定，不接受客体提供的字段名。
    pub fn register_parameters(
        self,
        registry: &mut Modules,
        name: &str,
        format: &str,
        initial: &Value,
    ) -> Result<(), String> {
        let validator = self.read_only(format, "gwu.validation/v1", true)?;
        validator.validate(
            initial,
            validator.visible(initial)?.ok_or("缺少局内参数初值")?,
        )?;
        registry.register_parameters(name, format, move || {
            let validator = validator.clone();
            Ok(move |state: &Value, value: &Value| {
                validator.validate(state, value)?;
                let next = validator.0.scope.replace(state, value.clone())?;
                encode_state(&next)?;
                Ok(next)
            })
        })
    }

    fn into_step(self, input: &str, output: &str, preview: bool) -> Result<Adapter, String> {
        let name = &self.adapter.id;
        let Role::Step(actual) = self.role else {
            return Err(format!("不能调用定时模块「{name}」"));
        };
        if actual.input != input || actual.output != output {
            return Err(format!(
                "模块「{name}」格式不匹配，要求 {input} → {output}，实际 {} → {}",
                actual.input, actual.output
            ));
        }
        if preview && !actual.preview {
            return Err(format!("模块「{name}」不支持预览"));
        }
        Ok(self.adapter)
    }

    pub fn read_only(self, input: &str, output: &str, preview: bool) -> Result<ReadOnly, String> {
        self.into_step(input, output, preview).map(ReadOnly)
    }

    // 位置独立编号，避免把用户提供的动作名和组件名拼成有歧义的键。
    fn key(&self, ordinal: usize) -> String {
        format!("{ordinal} · {}", self.adapter.id)
    }

    /// 只有公开路线上的步骤进入注册表。私有绑定只交给父组件。
    pub fn register_step(self, registry: &mut Modules, ordinal: usize) -> Result<String, String> {
        let name = self.key(ordinal);
        let Role::Step(interface) = self.role else {
            return Err(format!("需要动作模块，无法调用「{name}」"));
        };
        registry.register(&name, interface, move || Ok(self.adapter.clone()))?;
        Ok(name)
    }

    pub fn register_task(
        self,
        registry: &mut Modules,
        ordinal: usize,
        expected: TickInput,
    ) -> Result<String, String> {
        let name = self.key(ordinal);
        let Role::Task(input, output) = self.role else {
            return Err(format!("需要定时模块，无法调度「{name}」"));
        };
        if input != expected {
            return Err(format!("定时模块「{name}」与 Core 声明的时钟输入不一致"));
        }
        let task = Timer {
            adapter: self.adapter,
            input,
        };
        registry.register_task(&name, output.as_deref(), move || Ok(task.clone()))?;
        Ok(name)
    }
}

fn ports(
    requires: Vec<Port>,
    mut children: Children,
    preview: bool,
) -> Result<BTreeMap<String, Option<Adapter>>, String> {
    let mut slots = BTreeMap::new();
    for port in requires {
        let id = port.id;
        if id.trim().is_empty()
            || port.input.trim().is_empty()
            || port.output.trim().is_empty()
            || slots.contains_key(&id)
        {
            return Err(format!("依赖「{id}」为空、重复或缺少格式"));
        }
        let Some(child) = children.remove(&id).flatten() else {
            if !port.optional {
                return Err(format!("缺少必需依赖「{id}」"));
            }
            slots.insert(id, None);
            continue;
        };
        let step = child
            .into_step(&port.input, &port.output, preview)
            .map_err(|e| format!("依赖「{id}」{e}"))?;
        slots.insert(id, Some(step));
    }
    if let Some(id) = children.keys().next() {
        return Err(format!("未声明依赖「{id}」"));
    }
    Ok(slots)
}

/// 接口来自选中的模块。清单可以要求一个接口，不能代替模块声明自己支持它。
pub(super) fn bind(
    cache: &mut Cache,
    bytes: &[u8],
    id: &str,
    required_state: Option<&str>,
    initial: &Value,
    scope: Scope,
    children: Children,
) -> Result<Binding, String> {
    let visible = scope.encode(initial)?;
    let describe = cache
        .bind(bytes, "gwu_describe_v1")
        .map_err(|e| e.to_string())?;
    let raw = describe
        .call_bytes(&visible, 0, BUFFER)
        .map_err(|e| e.to_string())?;
    let description: Descriptor = json::decode(&raw).map_err(|e| format!("无效的模块声明，{e}"))?;
    let state = match &description {
        Descriptor::Step { state, .. } | Descriptor::Task { state, .. } => state,
    };
    if state.as_deref() != required_state {
        return Err(format!(
            "状态格式为 {}，房间要求 {}",
            state.as_deref().unwrap_or("无状态"),
            required_state.unwrap_or("无状态")
        ));
    }
    let (role, export, meta, abi, requires) = match description {
        Descriptor::Step {
            abi,
            input,
            output,
            preview,
            meta,
            requires,
            ..
        } => (
            Role::Step(Interface {
                input,
                output,
                preview,
            }),
            "gwu_apply_v1",
            meta,
            abi,
            requires,
        ),
        Descriptor::Task {
            abi,
            input,
            output,
            requires,
            ..
        } => (
            Role::Task(input, output),
            "gwu_tick_v1",
            Value::Null,
            abi,
            requires,
        ),
    };
    let mut entry = |name| cache.bind(bytes, name).map_err(|e| e.to_string());
    let preview = matches!(&role, Role::Step(interface) if interface.preview);
    let calls = match abi.as_str() {
        ABI if requires.is_empty() && children.is_empty() => None,
        CALL_ABI if !requires.is_empty() => Some(Rc::new(Calls {
            slots: ports(requires, children, preview)?,
            resume: entry("gwu_resume_v1")?,
        })),
        ABI => return Err(format!("{ABI} 不能声明私有依赖")),
        CALL_ABI => return Err(format!("{CALL_ABI} 缺少依赖声明")),
        _ => return Err(format!("不支持 ABI「{abi}」")),
    };
    Ok(Binding {
        role,
        adapter: Adapter {
            id: id.to_owned(),
            scope,
            guest: entry(export)?,
            meta,
            protected: false,
            publication: None,
            calls,
        },
    })
}

#[test]
fn an_unbound_slot_differs_from_a_bound_component_returning_null() {
    use serde_json::json;
    let reply = |payload| {
        serde_json::to_value(Resume {
            context: Value::Null,
            payload,
        })
        .unwrap()
    };
    assert_eq!(reply(None), json!({"context":null}));
    assert_eq!(
        reply(Some(Value::Null)),
        json!({"context":null,"payload":null})
    );
}
