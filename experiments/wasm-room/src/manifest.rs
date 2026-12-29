//! 作者声明动作和任务，部署方给出模块目录与默认选择。锁定后只消费已选文件。
use std::collections::BTreeMap;
use std::path::Path;

use gwu_framework::{Core, Defaults, Interface, Route, Source};
use gwu_protocol::json;
use gwu_wasm_host::{Cache, MAX_MODULE, artifact};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{Bundle, Modules, adapter};

const MAX_DOCUMENT: usize = 256 * 1024;
const MAX_LOCK: usize = 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Declaration {
    version: u32,
    id: String,
    #[serde(deserialize_with = "json::object")]
    state: State,
    #[serde(default, deserialize_with = "json::objects")]
    actions: Vec<Action>,
    #[serde(default, deserialize_with = "json::objects")]
    tasks: Vec<Task>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    format: String,
    initial: Value,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    id: String,
    input: String,
    output: String,
    #[serde(default)]
    preview: bool,
    steps: Vec<Selection>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {
    stream: String,
    source: Selection,
    output: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Selection {
    Module(String),
    Default(String),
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

// 先将槽位替换为确切的模块 ID，同时记下引用位置。未选中的文件无需存在。
fn resolve(
    spec: &mut Declaration,
    defaults: &Defaults,
    locked: bool,
) -> Result<(Core, BTreeMap<String, String>), String> {
    if spec.version != 1 || spec.state.format.trim().is_empty() {
        return Err("需要第一版 Core 声明与房间状态格式".into());
    }
    let mut needed = BTreeMap::new();
    let mut select = |item: &mut Selection, path: &str| -> Result<String, String> {
        let source = match item {
            Selection::Module(id) => Source::Module(id.clone()),
            Selection::Default(_) if locked => return Err(format!("{path} 锁定后仍依赖默认项")),
            Selection::Default(slot) => Source::Default(slot.clone()),
        };
        let id = source
            .resolve(defaults)
            .map_err(|e| format!("{path} {e}"))?;
        needed
            .entry(id.to_owned())
            .or_insert_with(|| path.to_owned());
        *item = Selection::Module(id.to_owned());
        Ok(id.to_owned())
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
        let path = format!("Core「{}」事件流「{}」", spec.id, task.stream);
        core = core.with_task(&task.stream, select(&mut task.source, &path)?, &task.output);
    }
    Ok((core, needed))
}

pub(super) fn load(root: &Path, lock: Option<&Path>, cache: &mut Cache) -> Result<Bundle, String> {
    let locked = lock.is_some();
    let mut inputs = artifact::Files::new(root, locked)?;
    let (mut snapshot, defaults) = read(&mut inputs, lock)?;
    let (core, needed) = resolve(&mut snapshot.core, &defaults, locked)?;
    let initial = adapter::encode_state(&snapshot.core.state.initial)?;
    let mut files = BTreeMap::new();
    for Package { id, source } in snapshot.modules.drain(..) {
        if id.trim().is_empty() || files.insert(id.clone(), source).is_some() {
            return Err(format!("模块标识「{id}」为空或重复"));
        }
    }
    let mut registry = Modules::default();
    for (id, path) in needed {
        let context = format!("{path} 模块「{id}」");
        let mut source = files
            .remove(&id)
            .ok_or_else(|| format!("{context} 不在目录中"))?;
        let bytes = inputs
            .load(&mut source, MAX_MODULE)
            .map_err(|e| format!("{context}，{e}"))?;
        adapter::register(
            &mut registry,
            cache,
            bytes,
            &id,
            &snapshot.core.state.format,
            &initial,
        )
        .map_err(|e| format!("{context}，{}，{e}", source.file))?;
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
        initial: snapshot.core.state.initial,
        snapshot: text,
    };
    // 用正式开房路径完成整条链的角色、预览和格式校验，成功后才允许导出锁。
    bundle.room()?;
    Ok(bundle)
}
