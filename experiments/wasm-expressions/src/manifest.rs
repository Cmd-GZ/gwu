//! 本地清单与锁定快照。只读取显式选择的文件，校验和编译使用同一份字节。
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path};

use gwu_expressions::{Function, Mode, Plan};
use gwu_wasm_host::{Cache, Guest, MAX_MODULE};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Lab, Modules, pack, pipeline};

const MAX_JSON: usize = 256 * 1024;
// 锁文件会展开默认选择并写入摘要。限制要同时覆盖快照和落盘的末尾换行。
const MAX_LOCK: usize = 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    defaults: Option<Selections>,
    modules: Vec<Module>,
    packs: Vec<Pack>,
    modes: Vec<Profile>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Selections {
    parser: Option<String>,
    #[serde(default)]
    packs: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    id: String,
    title: String,
    parser: Option<String>,
    evaluator: String,
    packs: Option<Vec<String>>,
    #[serde(default)]
    required_functions: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    file: String,
    sha256: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Role {
    Parser,
    Evaluator,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Module {
    id: String,
    role: Role,
    abi: String,
    entry: String,
    format: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    implicit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_map: Option<String>,
    source: Source,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pack {
    id: String,
    source: Source,
}

fn read(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    if !path.is_file() {
        return Err(format!("缺少文件 {}", path.display()));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{}，{e}", path.display()))?;
    if bytes.len() > limit {
        return Err(format!("文件过大 {}", path.display()));
    }
    Ok(bytes)
}

impl Source {
    fn load(&mut self, root: &Path, locked: bool, limit: usize) -> Result<Vec<u8>, String> {
        let relative = Path::new(&self.file);
        if !relative
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
        {
            return Err(format!("需要相对文件路径 {}", self.file));
        }
        let path = root
            .join(relative)
            .canonicalize()
            .map_err(|e| format!("{}，{e}", self.file))?;
        if !path.starts_with(root) {
            return Err(format!("文件不在本地实验目录内 {}", self.file));
        }
        let bytes = read(&path, limit)?;
        let digest = format!("{:x}", Sha256::digest(&bytes));
        match &self.sha256 {
            Some(expected) if *expected != digest => {
                return Err(format!("{} 的 SHA-256 与声明不符", self.file));
            }
            None if locked => return Err(format!("{} 未锁定 SHA-256", self.file)),
            _ => self.sha256 = Some(digest),
        }
        Ok(bytes)
    }
}

impl Module {
    fn bind(
        &mut self,
        root: &Path,
        locked: bool,
        role: Role,
        cache: &mut Cache,
    ) -> Result<Guest, String> {
        let prefix = match role {
            Role::Parser => "gwu_parse_",
            Role::Evaluator => "gwu_eval_",
        };
        if self.role != role
            || !self.entry.starts_with(prefix)
            || !self.entry.ends_with("_postfix_v1")
        {
            return Err(format!("角色与导出入口「{}」不匹配", self.entry));
        }
        if self.abi != "buffer/v1" || self.format != "postfix/v1" {
            return Err(format!("不支持接口 {} 或格式 {}", self.abi, self.format));
        }
        if let Some(s) = &self.implicit
            && (role != Role::Parser || !pack::word(s))
        {
            return Err("隐式运算声明无效".into());
        }
        if let Some(format) = &self.source_map
            && (role != Role::Parser || format != "sites/v1")
        {
            return Err(format!("不支持原文位置格式「{format}」"));
        }
        let bytes = self.source.load(root, locked, MAX_MODULE)?;
        cache
            .bind(&bytes, &self.entry)
            .map_err(|e| format!("{}，{e}", self.source.file))
    }
}

fn unique<'a>(kind: &str, names: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for name in names {
        if !pack::identifier(name) || !seen.insert(name) {
            return Err(format!("{kind} ID「{}」无效或重复", name.escape_debug()));
        }
    }
    Ok(())
}

pub fn load<C, V>(
    root: &Path,
    lock: Option<&Path>,
    cache: &mut Cache,
    bind: impl Fn(&mut Modules<C, V>, &str, Guest) -> Result<(), String>,
) -> Result<Lab<C, V>, String> {
    let root = root
        .canonicalize()
        .map_err(|e| format!("{}，{e}", root.display()))?;
    let locked = lock.is_some();
    let manifest_path = root.join("core.json");
    let path = lock.unwrap_or(&manifest_path);
    let limit = if locked { MAX_LOCK } else { MAX_JSON };
    let mut manifest: Manifest = serde_json::from_slice(&read(path, limit)?)
        .map_err(|e| format!("{}，{e}", path.display()))?;
    if manifest.version != 1
        || !pack::identifier(&manifest.id)
        || !(1..=16).contains(&manifest.modes.len())
    {
        return Err("需要第一版声明、有效的表达式方案 ID 和 1 到 16 个模式".into());
    }
    if locked && manifest.defaults.is_some() {
        return Err("锁定清单不能依赖默认项".into());
    }
    unique("模式", manifest.modes.iter().map(|m| m.id.as_str()))?;
    unique("模块", manifest.modules.iter().map(|m| m.id.as_str()))?;
    unique("函数包", manifest.packs.iter().map(|p| p.id.as_str()))?;
    let defaults = manifest.defaults.take().unwrap_or_default();
    let mut registry = Modules::default();
    let mut plan = Plan {
        id: manifest.id.clone(),
        modes: Vec::new(),
    };
    let mut guests = BTreeMap::new();
    let mut packs = BTreeMap::<String, Vec<Function<String>>>::new();
    for mode in &mut manifest.modes {
        let context = format!("表达式方案「{}」模式「{}」", manifest.id, mode.id);
        if locked && (mode.parser.is_none() || mode.packs.is_none()) {
            return Err(format!("{context}，锁定清单未写明解析器或函数包"));
        }
        if mode.parser.is_none() {
            mode.parser.clone_from(&defaults.parser);
        }
        let parser = mode
            .parser
            .as_ref()
            .ok_or_else(|| format!("{context}，未提供解析器"))?;
        let selected = mode.packs.get_or_insert_with(|| defaults.packs.clone());
        for (id, role) in [(parser, Role::Parser), (&mode.evaluator, Role::Evaluator)] {
            let path = format!(
                "{context}，解析器「{parser}」与求值器「{}」中的模块「{id}」",
                mode.evaluator
            );
            let module = manifest
                .modules
                .iter_mut()
                .find(|m| m.id == *id)
                .ok_or_else(|| format!("{path}未声明"))?;
            if role != module.role {
                return Err(format!("{path}角色不符"));
            }
            if guests.contains_key(id) {
                continue;
            }
            let guest = module
                .bind(&root, locked, role, cache)
                .map_err(|e| format!("{path}，{e}"))?;
            match role {
                Role::Parser => pipeline::parser(
                    &mut registry,
                    id,
                    guest.clone(),
                    module.implicit.clone(),
                    module.source_map.is_some(),
                )?,
                Role::Evaluator => {
                    // 显式 packs: [] 也必须确认动态入口理解这套求值协议。
                    pipeline::check_pack(&guest, &[]).map_err(|e| format!("{path}，{e}"))?;
                    bind(&mut registry, id, guest.clone()).map_err(|e| format!("{path}，{e}"))?;
                }
            }
            guests.insert(id.clone(), guest);
        }

        for id in selected.iter() {
            let path = format!("{context}，函数包「{id}」");
            if !packs.contains_key(id) {
                let package = manifest
                    .packs
                    .iter_mut()
                    .find(|p| p.id == *id)
                    .ok_or_else(|| format!("{path}未声明"))?;
                let functions = package
                    .source
                    .load(&root, locked, MAX_JSON)
                    .and_then(|bytes| pack::load(&bytes))
                    .map_err(|e| format!("{path}，{e}"))?;
                registry.register_pack(id, functions.clone())?;
                packs.insert(id.clone(), functions);
            }
            pipeline::check_pack(&guests[&mode.evaluator], &packs[id])
                .map_err(|e| format!("{path}与求值器「{}」不匹配，{e}", mode.evaluator))?;
        }
        plan.modes.push(Mode {
            id: mode.id.clone(),
            title: mode.title.clone(),
            parser: Some(parser.clone()),
            evaluator: mode.evaluator.clone(),
            packs: Some(selected.clone()),
            required_functions: mode.required_functions.clone(),
        });
    }
    manifest.modules.retain(|m| guests.contains_key(&m.id));
    manifest.packs.retain(|p| packs.contains_key(&p.id));
    let snapshot = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    if snapshot.len() + 1 > MAX_LOCK {
        return Err(format!(
            "表达式方案「{}」的锁定清单展开后超过 1 MiB",
            manifest.id
        ));
    }
    Ok(Lab {
        registry,
        plan,
        snapshot,
    })
}
