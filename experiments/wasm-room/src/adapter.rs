//! 在 buffer/v1 上试验 room-json/v1。所有可提交的状态变化都经过 Change。
use gwu_framework::{Change, Interface, Module, Task};
use gwu_protocol::json;
use gwu_wasm_host::{Cache, Guest};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::{Modules, state};

const BUFFER: usize = 16 * 1024;
const ABI: &str = "room-json/v1";

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Descriptor {
    Step {
        abi: String,
        state: String,
        input: String,
        output: String,
        #[serde(default)]
        preview: bool,
        #[serde(default)]
        meta: Value,
    },
    Task {
        abi: String,
        state: String,
        output: String,
    },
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

fn change<P>(next: Option<Value>, payload: P) -> Change<Value, P> {
    match next {
        Some(state) => Change::replace(state, payload),
        None => Change::reply(payload),
    }
}

pub(crate) fn encode_state(state: &Value) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec(state).map_err(|e| e.to_string())?;
    if bytes.len() > BUFFER / 2 {
        return Err("房间状态超过 8 KiB".into());
    }
    Ok(bytes)
}

#[derive(Clone)]
struct Adapter {
    id: String,
    field: Option<String>,
    guest: Guest,
    meta: Value,
}

impl Adapter {
    fn call(&self, state: &Value, argument: impl Serialize) -> Result<Reply, String> {
        // 前后两个紧凑 JSON 值的边界是字节偏移，不要求客体实现一种公共 JSON 外壳。
        let field = self.field.as_deref();
        let mut request = encode_state(state::read(state, field)?)?;
        let split = request.len();
        serde_json::to_writer(&mut request, &argument).map_err(|e| e.to_string())?;
        let bytes = self
            .guest
            .call_bytes(&request, split as i32, BUFFER)
            .map_err(|e| format!("模块「{}」，{e}", self.id))?;
        let mut reply: Reply =
            json::decode(&bytes).map_err(|e| format!("模块「{}」返回无效结果，{e}", self.id))?;
        if let Some(next) = reply.next.take() {
            let updated = state::replace(state, field, next)?;
            encode_state(&updated).map_err(|e| format!("模块「{}」，{e}", self.id))?;
            reply.next = Some(updated);
        }
        Ok(reply)
    }
}

impl Module<Value, Value> for Adapter {
    fn metadata(&self, _: &Value) -> Option<Value> {
        Some(self.meta.clone())
    }

    fn apply(&self, state: &Value, payload: Value) -> Result<Change<Value, Value>, String> {
        let reply = self.call(state, payload)?;
        let result = reply
            .payload
            .ok_or_else(|| format!("模块「{}」未返回 payload", self.id))?;
        Ok(change(reply.next, result))
    }
}

impl Task<Value, Value> for Adapter {
    fn tick(&self, state: &Value, tick: u64) -> Result<Change<Value, Option<Value>>, String> {
        let reply = self.call(state, tick)?;
        Ok(change(reply.next, reply.payload))
    }
}

/// 接口来自选中的模块。清单可以要求一个接口，不能代替模块声明自己支持它。
pub(crate) fn register(
    registry: &mut Modules,
    cache: &mut Cache,
    bytes: &[u8],
    id: &str,
    required_state: &str,
    initial: &Value,
    field: Option<String>,
) -> Result<(), String> {
    let visible = encode_state(state::read(initial, field.as_deref())?)?;
    let describe = cache
        .bind(bytes, "gwu_describe_v1")
        .map_err(|e| e.to_string())?;
    let raw = describe
        .call_bytes(&visible, 0, BUFFER)
        .map_err(|e| e.to_string())?;
    let description: Descriptor = json::decode(&raw).map_err(|e| format!("无效的模块声明，{e}"))?;
    let (abi, state) = match &description {
        Descriptor::Step { abi, state, .. } | Descriptor::Task { abi, state, .. } => (abi, state),
    };
    if abi != ABI {
        return Err(format!("不支持 ABI「{abi}」，需要 {ABI}"));
    }
    if state != required_state {
        return Err(format!("状态格式为 {state}，房间要求 {required_state}"));
    }
    let bind = |cache: &mut Cache, entry: &str, meta: Value| -> Result<Adapter, String> {
        let guest = cache.bind(bytes, entry).map_err(|e| e.to_string())?;
        Ok(Adapter {
            id: id.to_owned(),
            field,
            guest,
            meta,
        })
    };
    match description {
        Descriptor::Step {
            input,
            output,
            preview,
            meta,
            ..
        } => {
            let adapter = bind(cache, "gwu_apply_v1", meta)?;
            registry.register(
                id,
                Interface {
                    input,
                    output,
                    preview,
                },
                move || Ok(adapter.clone()),
            )
        }
        Descriptor::Task { output, .. } => {
            let adapter = bind(cache, "gwu_tick_v1", Value::Null)?;
            registry.register_task(id, &output, move || Ok(adapter.clone()))
        }
    }
}
