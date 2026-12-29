//! 作者声明动作和任务，部署方给出模块目录与默认选择。锁定后只消费已选文件。
use std::collections::BTreeMap;
use std::path::Path;

use crate::{
    Bundle, Modules, adapter,
    state::{Scope, State, encode_state},
};
use gwu_framework::{Core, Defaults, Interface, Route, Source};
use gwu_protocol::{Reply, Request, json};
use gwu_wasm_host::{Cache, MAX_MODULE, artifact};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

const MAX_DOCUMENT: usize = 256 * 1024;
const MAX_LOCK: usize = 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Declaration {
    version: u32,
    id: String,
    #[serde(
        default,
        skip_serializing_if = "State::is_empty",
        deserialize_with = "json::object"
    )]
    state: State,
    #[serde(default, deserialize_with = "json::objects")]
    actions: Vec<Action>,
    #[serde(default, deserialize_with = "json::objects")]
    tasks: Vec<Task>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    id: String,
    input: String,
    output: String,
    #[serde(default)]
    preview: bool,
    #[serde(deserialize_with = "json::objects")]
    steps: Vec<Selection>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Task {
    Published {
        stream: String,
        #[serde(deserialize_with = "json::object")]
        source: Selection,
        output: String,
    },
    Internal {
        #[serde(deserialize_with = "json::object")]
        source: Selection,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Selection {
    Module {
        module: String,
        #[serde(default, skip_serializing_if = "Scope::is_shared")]
        field: Scope,
    },
    Default {
        default: String,
        #[serde(default, skip_serializing_if = "Scope::is_shared")]
        field: Scope,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    version: u32,
    #[serde(default, deserialize_with = "json::objects")]
    defaults: Vec<Fallback>,
    #[serde(deserialize_with = "json::objects")]
    modules: Vec<Package>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fallback {
    slot: String,
    module: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    id: String,
    #[serde(deserialize_with = "json::object")]
    source: artifact::Source,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    #[serde(deserialize_with = "json::object")]
    core: Declaration,
    #[serde(deserialize_with = "json::objects")]
    modules: Vec<Package>,
}

fn document<T: DeserializeOwned>(inputs: &mut artifact::Files, name: &str) -> Result<T, String> {
    let mut file = artifact::Source {
        file: name.into(),
        sha256: None,
    };
    let bytes = inputs.load(&mut file, MAX_DOCUMENT)?;
    json::decode(bytes).map_err(|e| format!("{name}，{e}"))
}

fn read(inputs: &mut artifact::Files, lock: Option<&Path>) -> Result<(Snapshot, Defaults), String> {
    if let Some(path) = lock {
        let bytes = artifact::read(path, MAX_LOCK)?;
        let snapshot: Snapshot =
            json::decode(&bytes).map_err(|e| format!("{}，{e}", path.display()))?;
        if snapshot.version != 1 {
            return Err("不支持该锁定清单版本".into());
        }
        return Ok((snapshot, Defaults::new()));
    }
    let core = document(inputs, "core.json")?;
    let catalog: Catalog = document(inputs, "catalog.json")?;
    if catalog.version != 1 {
        return Err("不支持该模块目录版本".into());
    }
    let mut defaults = Defaults::new();
    for Fallback { slot, module } in catalog.defaults {
        if slot.trim().is_empty() || defaults.insert(slot.clone(), module).is_some() {
            return Err(format!("默认槽位「{slot}」为空或重复"));
        }
    }
    Ok((
        Snapshot {
            version: 1,
            core,
            modules: catalog.modules,
        },
        defaults,
    ))
}

// 同一份文件可以绑定多个字段。模块 ID 用于选文件，内部名称只用于区分装配位置。
struct Binding {
    name: String,
    path: String,
}
type Bindings = BTreeMap<String, BTreeMap<Scope, Binding>>;

fn resolve(
    spec: &mut Declaration,
    defaults: &Defaults,
    locked: bool,
) -> Result<(Core, Bindings), String> {
    if spec.version != 1 {
        return Err("需要第一版 Core 声明".into());
    }
    let mut needed = Bindings::new();
    let mut select = |item: &mut Selection, path: &str| -> Result<String, String> {
        let (source, mut field) = match item {
            Selection::Module { module, field } => (Source::Module(module.clone()), field.clone()),
            Selection::Default { .. } if locked => {
                return Err(format!("{path} 锁定后仍依赖默认项"));
            }
            Selection::Default { default, field } => {
                (Source::Default(default.clone()), field.clone())
            }
        };
        if spec.state.is_empty() && field.is_shared() {
            field = Scope::Stateless;
        }
        let id = source
            .resolve(defaults)
            .map_err(|e| format!("{path} {e}"))?;
        let binding = needed
            .entry(id.to_owned())
            .or_default()
            .entry(field.clone())
            .or_insert_with(|| {
                // 两个标识都可包含括号、引号等字符。分别转义，避免歧义和位置编号。
                let name = match &field {
                    Scope::Field(key) => format!("{id:?}，字段 {key:?}"),
                    Scope::Stateless => format!("{id:?}，无状态"),
                    Scope::Shared => format!("{id:?}"),
                };
                Binding {
                    name,
                    path: path.to_owned(),
                }
            });
        *item = Selection::Module {
            module: id.to_owned(),
            field,
        };
        Ok(binding.name.clone())
    };
    let mut routes = Vec::new();
    for action in &mut spec.actions {
        let path = format!("Core「{}」动作「{}」", spec.id, action.id);
        let (first, rest) = action
            .steps
            .split_first_mut()
            .ok_or_else(|| format!("{path} 缺少处理步骤"))?;
        let interface = Interface {
            input: action.input.clone(),
            output: action.output.clone(),
            preview: action.preview,
        };
        let mut route = Route::new(&action.id, select(first, &path)?, interface);
        for step in rest {
            route = route.then(select(step, &path)?);
        }
        routes.push(route);
    }
    let mut core = Core::new(&spec.id, routes);
    for task in &mut spec.tasks {
        core = match task {
            Task::Published {
                stream,
                source,
                output,
            } => {
                let path = format!("Core「{}」事件流「{}」", spec.id, stream);
                core.with_task(stream, select(source, &path)?, output)
            }
            Task::Internal { source } => {
                let path = format!("Core「{}」内部定时任务", spec.id);
                core.with_internal_task(select(source, &path)?)
            }
        };
    }
    Ok((core, needed))
}

pub(super) fn load(root: &Path, lock: Option<&Path>, cache: &mut Cache) -> Result<Bundle, String> {
    let locked = lock.is_some();
    let mut inputs = artifact::Files::new(root, locked)?;
    let (mut snapshot, defaults) = read(&mut inputs, lock)?;
    let (core, needed) = resolve(&mut snapshot.core, &defaults, locked)?;
    let initial = snapshot.core.state.initial()?;
    encode_state(&initial)?;
    let mut files = BTreeMap::new();
    for Package { id, source } in snapshot.modules.drain(..) {
        if id.trim().is_empty() || files.insert(id.clone(), source).is_some() {
            return Err(format!("模块标识「{id}」为空或重复"));
        }
    }
    let mut registry = Modules::default();
    for (id, bindings) in needed {
        let path = &bindings
            .values()
            .next()
            .expect("每个选中的模块至少有一个绑定")
            .path;
        let context = format!("{path} 模块「{id}」");
        let mut source = files
            .remove(&id)
            .ok_or_else(|| format!("{context} 不在目录中"))?;
        let bytes = inputs
            .load(&mut source, MAX_MODULE)
            .map_err(|e| format!("{context}，{e}"))?;
        for (field, binding) in bindings {
            let error = |e: String| {
                format!(
                    "{} 模块「{}」，{}，{e}",
                    binding.path, binding.name, source.file
                )
            };
            let required = snapshot.core.state.format(&field).map_err(error)?;
            adapter::register(
                &mut registry,
                cache,
                bytes,
                &binding.name,
                required,
                &initial,
                field,
            )
            .map_err(error)?;
        }
        snapshot.modules.push(Package { id, source });
    }
    if locked && !files.is_empty() {
        return Err("锁定清单含未使用的模块".into());
    }
    let text = serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?;
    if text.len() + 1 > MAX_LOCK {
        return Err("展开后的锁定清单超过 1 MiB".into());
    }
    // 锁文件比作者声明多一层对象。导出前也要通过实际恢复时的嵌套深度限制。
    json::decode::<Snapshot>(text.as_bytes())
        .map_err(|e| format!("生成的锁定清单无法读回，{e}"))?;
    let bundle = Bundle {
        registry,
        core,
        initial,
        snapshot: text,
    };
    // 校验整条链，并让客户端的实际解码器读取最终清单。入口元数据被包装进
    // joined.actions 后比在模块描述中更深，单独解码描述并不足够。
    let name = snapshot.core.id;
    let joined = bundle.open(&name)?.handle(Request::Join { room: name })?;
    let bytes = serde_json::to_vec(&joined).map_err(|e| e.to_string())?;
    json::decode::<Reply>(&bytes).map_err(|e| format!("无法读回入房清单，{e}"))?;
    Ok(bundle)
}
