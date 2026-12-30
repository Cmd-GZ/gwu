//! 作者声明动作和任务，部署方给出模块目录与默认选择。锁定后只消费已选文件。
mod export;
mod save;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::{
    Bundle, Modules, Policies,
    adapter::{self, TickInput},
    routing::Phase,
    state::{Scope, State, encode_state},
};
use gwu_framework::{Core, Defaults, Interface, Route, Source};
use gwu_protocol::{Request, json};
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
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "parameters"
    )]
    parameters: Option<Private>,
    #[serde(default, deserialize_with = "json::objects")]
    actions: Vec<Action>,
    #[serde(default, deserialize_with = "json::objects")]
    tasks: Vec<Task>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "routing"
    )]
    routing: BTreeMap<Phase, Private>,
}

fn parameters<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Private>, D::Error> {
    let validator = Private::deserialize(d)?;
    if !matches!(validator.0.field, Scope::Field(_)) {
        return Err(serde::de::Error::custom("parameters 需要绑定具名状态字段"));
    }
    Ok(Some(validator))
}

fn routing<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<Phase, Private>, D::Error> {
    let hooks: BTreeMap<Phase, Private> = json::object(d)?;
    if hooks.is_empty() {
        return Err(serde::de::Error::custom("routing 至少需要一个策略绑定"));
    }
    Ok(hooks)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    id: String,
    input: String,
    output: String,
    #[serde(default)]
    preview: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    publish_parameters: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "named"
    )]
    publish_snapshot: Option<String>,
    #[serde(deserialize_with = "json::objects")]
    steps: Vec<Selection>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Task {
    Published {
        stream: String,
        #[serde(default, skip_serializing_if = "TickInput::is_number")]
        input: TickInput,
        #[serde(deserialize_with = "json::object")]
        source: Selection,
        output: String,
    },
    Internal {
        #[serde(default, skip_serializing_if = "TickInput::is_number")]
        input: TickInput,
        #[serde(deserialize_with = "json::object")]
        source: Selection,
    },
}

// 两层含义不同。uses 的空值不提供子组件，field 的空值只切断状态访问。
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "named"
    )]
    module: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "named"
    )]
    default: Option<String>,
    #[serde(default, skip_serializing_if = "Scope::is_shared")]
    field: Scope,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    uses: BTreeMap<String, Option<Private>>,
}

#[derive(Serialize, Deserialize)]
struct Private(#[serde(deserialize_with = "json::object")] Selection);

// 允许省略 module 或 default，显式 null 不能代替有效标识。
fn named<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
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

impl Snapshot {
    fn read(path: &Path) -> Result<Self, String> {
        let bytes = artifact::read(path, MAX_LOCK)?;
        let snapshot: Self =
            json::decode(&bytes).map_err(|e| format!("{}，{e}", path.display()))?;
        if snapshot.version != 1 {
            return Err("不支持该锁定清单版本".into());
        }
        Ok(snapshot)
    }

    fn text(&self) -> Result<String, String> {
        let mut text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        if text.len() > MAX_LOCK {
            text = serde_json::to_string(self).map_err(|e| e.to_string())?;
        }
        if text.len() > MAX_LOCK {
            return Err("展开后的锁定清单超过 1 MiB".into());
        }
        // 文件和标准输出写同一份字节。恰好达到上限时省略末尾换行。
        if text.len() < MAX_LOCK {
            text.push('\n');
        }
        // 锁文件比作者声明多一层对象。导出前也要通过实际恢复时的嵌套深度限制。
        json::decode::<Snapshot>(text.as_bytes())
            .map_err(|e| format!("生成的锁定清单无法读回，{e}"))?;
        Ok(text)
    }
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
        return Ok((Snapshot::read(path)?, Defaults::new()));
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

// 依赖必须在 Core 内逐层展开。没有按名称追踪的全局依赖边，也没有隐式递归。
const MAX_DEPTH: usize = 8;
const MAX_BINDINGS: usize = 256;

struct Loader<'a> {
    inputs: artifact::Files,
    files: BTreeMap<String, artifact::Source>,
    selected: BTreeSet<String>,
    defaults: Defaults,
    locked: bool,
    cache: &'a mut Cache,
    state: &'a State,
    parameter_scope: Option<Scope>,
    initial: &'a serde_json::Value,
    count: usize,
}

impl Loader<'_> {
    fn bind(
        &mut self,
        item: &mut Selection,
        path: &str,
        depth: usize,
    ) -> Result<adapter::Binding, String> {
        if depth > MAX_DEPTH {
            return Err(format!("{path} 依赖深度超过 {MAX_DEPTH}"));
        }
        self.count += 1;
        if self.count > MAX_BINDINGS {
            return Err(format!("{path} 绑定总数超过 {MAX_BINDINGS}"));
        }
        let source = match (&item.module, &item.default) {
            (Some(module), None) => Source::Module(module.clone()),
            (None, Some(_)) if self.locked => return Err(format!("{path} 锁定后仍依赖默认项")),
            (None, Some(slot)) => Source::Default(slot.clone()),
            _ => {
                return Err(format!(
                    "{path} 需要在 module 与 default 中指定且仅指定一项"
                ));
            }
        };
        let id = source
            .resolve(&self.defaults)
            .map_err(|e| format!("{path} {e}"))?
            .to_owned();
        item.module = Some(id.clone());
        item.default = None;
        if self.state.is_empty() && item.field.is_shared() {
            item.field = Scope::Stateless;
        }
        let name = match &item.field {
            Scope::Shared => id.clone(),
            Scope::Stateless => format!("{id:?}，无状态"),
            Scope::Field(key) => format!("{id:?}，字段 {key:?}"),
        };
        let context = format!("{path} 模块「{name}」");
        let required = self
            .state
            .format(&item.field)
            .map_err(|e| format!("{context}，{e}"))?;
        let mut children = adapter::Children::new();
        for (slot, child) in &mut item.uses {
            let binding = child
                .as_mut()
                .map(|c| self.bind(&mut c.0, &format!("{context} 依赖「{slot}」"), depth + 1))
                .transpose()?;
            children.insert(slot.clone(), binding);
        }
        let file = self
            .files
            .get_mut(&id)
            .ok_or_else(|| format!("{context} 不在目录中"))?;
        self.selected.insert(id);
        let bytes = self
            .inputs
            .load(file, MAX_MODULE)
            .map_err(|e| format!("{context}，{e}"))?;
        let mut binding = adapter::bind(
            self.cache,
            bytes,
            &name,
            required,
            self.initial,
            item.field.clone(),
            children,
        )
        .map_err(|e| format!("{context}，{}，{e}", file.file))?;
        // 与模块名和调用位置无关。包括嵌套子调用、任务与同一模块的不同绑定。
        if self.parameter_scope.as_ref() == Some(&item.field) {
            binding.protect_parameters();
        }
        Ok(binding)
    }

    fn assemble(
        &mut self,
        actions: &mut [Action],
        tasks: &mut [Task],
        routing: &mut BTreeMap<Phase, Private>,
        parameters: Option<&mut Private>,
        id: &str,
        registry: &mut Modules,
    ) -> Result<(Core, Policies), String> {
        const PARAMETERS: &str = "parameters";
        let parameter_format = if let Some(validator) = parameters {
            let path = format!("Core「{id}」parameters");
            let binding = self.bind(&mut validator.0, &path, 1)?;
            let format = self
                .state
                .format(&validator.0.field)?
                .ok_or("缺少局内参数格式")?;
            binding
                .register_parameters(registry, PARAMETERS, format, self.initial)
                .map_err(|e| format!("{path}，{e}"))?;
            Some(format)
        } else {
            None
        };
        let mut policies = Policies::default();
        let preview = actions.iter().any(|a| a.preview);
        for (&phase, selection) in routing {
            let path = format!("Core「{id}」routing.{}", phase.name());
            if actions.is_empty() {
                return Err(format!("{path} 需要至少一个动作"));
            }
            let binding = self.bind(&mut selection.0, &path, 1)?;
            policies
                .bind(phase, binding, preview)
                .map_err(|e| format!("{path}，{e}"))?;
        }
        // 仅入口步骤可以公开元数据。必须点名字段，重新绑定后不能误将其他状态公开。
        let mut routes = Vec::new();
        for action in actions {
            let path = format!("Core「{id}」动作「{}」", action.id);
            let (first, rest) = action
                .steps
                .split_first_mut()
                .ok_or_else(|| format!("{path} 缺少处理步骤"))?;
            let interface = Interface {
                input: action.input.clone(),
                output: action.output.clone(),
                preview: action.preview,
            };
            let first_path = format!("{path} 步骤 1");
            let mut binding = self.bind(first, &first_path, 1)?;
            if action.publish_parameters {
                let format = parameter_format.ok_or_else(|| format!("{path} 未声明局内参数"))?;
                binding
                    .publish_parameters(format)
                    .map_err(|e| format!("{path}，{e}"))?;
            }
            if let Some(key) = &action.publish_snapshot {
                if !matches!(&first.field, Scope::Field(id) if id == key) {
                    return Err(format!("{path} 只能公布入口绑定的具名字段快照"));
                }
                let format = self.state.format(&first.field)?.ok_or("快照缺少状态格式")?;
                binding
                    .publish_snapshot(format)
                    .map_err(|e| format!("{path}，{e}"))?;
            }
            let name = binding
                .register_step(registry, self.count)
                .map_err(|e| format!("{first_path}，{e}"))?;
            let mut route = Route::new(&action.id, name, interface);
            for (i, step) in rest.iter_mut().enumerate() {
                let path = format!("{path} 步骤 {}", i + 2);
                let step = self
                    .bind(step, &path, 1)?
                    .register_step(registry, self.count)
                    .map_err(|e| format!("{path}，{e}"))?;
                route = route.then(step);
            }
            routes.push(route);
        }
        let mut core = Core::new(id, routes);
        if parameter_format.is_some() {
            core = core.with_parameters(PARAMETERS);
        }
        for (index, task) in tasks.iter_mut().enumerate() {
            core = match task {
                Task::Published {
                    stream,
                    input,
                    source,
                    output,
                } => {
                    let path = format!("Core「{id}」事件流「{stream}」");
                    core.with_task(
                        stream,
                        self.register_task(source, &path, *input, registry)?,
                        output,
                    )
                }
                Task::Internal { source, input } => {
                    let path = format!("Core「{id}」内部定时任务 {}", index + 1);
                    core.with_internal_task(self.register_task(source, &path, *input, registry)?)
                }
            };
        }
        Ok((core, policies))
    }

    fn register_task(
        &mut self,
        item: &mut Selection,
        path: &str,
        input: TickInput,
        registry: &mut Modules,
    ) -> Result<String, String> {
        self.bind(item, path, 1)?
            .register_task(registry, self.count, input)
            .map_err(|e| format!("{path}，{e}"))
    }
}

pub(super) fn load(root: &Path, lock: Option<&Path>, cache: &mut Cache) -> Result<Bundle, String> {
    let locked = lock.is_some();
    let mut inputs = artifact::Files::new(root, locked)?;
    let (mut snapshot, defaults) = read(&mut inputs, lock)?;
    if snapshot.core.version != 1 {
        return Err("需要第一版 Core 声明".into());
    }
    let initial = snapshot.core.state.initial()?;
    encode_state(&initial)?;
    let mut files = BTreeMap::new();
    for Package { id, source } in snapshot.modules.drain(..) {
        if id.trim().is_empty() || files.insert(id.clone(), source).is_some() {
            return Err(format!("模块标识「{id}」为空或重复"));
        }
    }
    let mut registry = Modules::default();
    let mut loader = Loader {
        inputs,
        files,
        selected: Default::default(),
        defaults,
        locked,
        cache,
        state: &snapshot.core.state,
        parameter_scope: snapshot.core.parameters.as_ref().map(|p| p.0.field.clone()),
        initial: &initial,
        count: 0,
    };
    let (core, policies) = loader
        .assemble(
            &mut snapshot.core.actions,
            &mut snapshot.core.tasks,
            &mut snapshot.core.routing,
            snapshot.core.parameters.as_mut(),
            &snapshot.core.id,
            &mut registry,
        )
        .map_err(|e| {
            if locked {
                format!("锁定清单，{e}")
            } else {
                format!("core.json，{e}")
            }
        })?;
    for (id, source) in loader.files {
        if loader.selected.contains(&id) {
            snapshot.modules.push(Package { id, source });
        } else if locked {
            return Err("锁定清单含未使用的模块".into());
        }
    }
    let text = snapshot.text()?;
    let bundle = Bundle {
        registry,
        core,
        initial,
        policies,
        snapshot: text,
    };
    // 校验整条链，并让客户端的实际解码器读取最终清单。入口元数据被包装进
    // joined.actions 后比在模块描述中更深，单独解码描述并不足够。
    let name = snapshot.core.id;
    if bundle.policies.is_empty() {
        bundle
            .open(&name)?
            .handle(Request::Join { room: name })
            .map_err(|e| format!("无法读回入房清单，{e}"))?;
    } else {
        // Shared 在创建时按实际收发策略编码并回读一次入房清单。
        bundle.open_routed(&name, Default::default())?;
    }
    Ok(bundle)
}
