//! 本地装配实验。程序只识别房间声明和 Wasm 调用约定。
//! 具体操作、时钟任务及其载荷均由目录中的模块描述。
mod adapter;
mod manifest;
mod state;

use std::path::Path;

use gwu_framework::{Core, Registry, Room, Ruleset};
use gwu_roomserver::{Limits, Routing, Session, Shared};
use gwu_wasm_host::Cache;
use serde_json::Value;

type Modules = Registry<'static, Value, Value>;

/// 一份已校验的绑定。允许在不同房间复用只读代码和声明。
pub struct Bundle {
    registry: Modules,
    core: Core,
    initial: Value,
    snapshot: String,
}

impl Bundle {
    /// 有锁时只读取锁和它指向的文件。没有锁时从 core.json 与 catalog.json 装配。
    pub fn load(root: &Path, lock: Option<&Path>, cache: &mut Cache) -> Result<Self, String> {
        manifest::load(root, lock, cache)
    }

    pub fn snapshot(&self) -> &str {
        &self.snapshot
    }

    fn room(&self) -> Result<Room<'static, Value, Value>, String> {
        self.registry
            .open(&self.core, &Ruleset::all(&self.core), self.initial.clone())
    }

    /// 组件选择与单连接共用同一份装配。可信嵌入方提供收发策略和宿主限额。
    pub fn open_shared<R: Routing<Value>>(
        &self,
        name: &str,
        routing: R,
        limits: Limits,
    ) -> Result<Shared<'static, Value, R>, String> {
        Shared::new(name, self.room()?, routing, limits)
    }

    /// 实例可以比装配结果及临时编译缓存活得更久。运行中不再读取目录。
    pub fn open(&self, name: &str) -> Result<Session<'static, Value>, String> {
        Session::new(name, self.room()?)
    }
}
