//! 本地声明式表达式实验，独立于游戏客户端与原生实数模式。
mod manifest;
mod pack;
mod pipeline;

use gwu_framework::{Core, Defaults, Registry, Room, Ruleset};
use gwu_wasm_host::Cache;
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, PartialEq)]
pub struct Answer {
    pub postfix: String,
    pub value: f64,
}

type Modules = Registry<Point, Answer, String>;

pub struct Lab {
    registry: Modules,
    core: Core,
    snapshot: String,
}

impl Lab {
    pub fn load(root: &Path, lock: Option<&Path>, cache: &mut Cache) -> Result<Self, String> {
        manifest::load(root, lock, cache)
    }

    pub fn all_modes(&self) -> Ruleset {
        Ruleset::only(
            &self
                .core
                .modes
                .iter()
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>(),
        )
    }

    pub fn open(
        &self,
        rules: &Ruleset,
        point: Point,
    ) -> Result<Room<'_, Point, Answer, String>, String> {
        self.registry
            .open(&self.core, &Defaults::default(), rules, point)
    }

    pub fn snapshot(&self) -> &str {
        &self.snapshot
    }
}
