//! 本地声明式表达式实验，独立于游戏客户端与原生实数模式。
mod manifest;
mod pack;
mod pipeline;
mod samples;
mod sites;

pub use samples::Sampler;
pub use sites::Site;

use gwu_expressions::{Defaults, Pipelines, Plan, Registry, Ruleset};
use gwu_wasm_host::Cache;
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, PartialEq)]
pub struct Answer<V = f64> {
    pub postfix: String,
    /// 未选择位置协议时为 None。纯数字即使开启该协议也没有应用记录。
    pub sites: Option<Vec<Site>>,
    pub value: V,
}

type Modules<C, V> = Registry<C, Answer<V>, String>;

/// C 是绑定时选定的上下文，V 是每次求值返回的数值、点列或轨迹。
pub struct Lab<C = Point, V = f64> {
    registry: Modules<C, V>,
    plan: Plan,
    snapshot: String,
}

impl Lab {
    pub fn load(root: &Path, lock: Option<&Path>, cache: &mut Cache) -> Result<Self, String> {
        manifest::load(root, lock, cache, pipeline::scalar)
    }

    /// 仅批量实验要求求值器支持 samples/v1，标量实验仍可装配旧模块。
    pub fn load_samples(
        root: &Path,
        lock: Option<&Path>,
        cache: &mut Cache,
    ) -> Result<SampleLab, String> {
        manifest::load::<Vec<Point>, _>(root, lock, cache, |modules, id, guest| {
            samples::bind(modules, id, guest, |points, f| f.sample(points))
        })
    }

    /// 每个表达式只解析和绑定一次，取样算法可据此多次求值。
    pub fn load_with_sampler<V: 'static>(
        root: &Path,
        lock: Option<&Path>,
        cache: &mut Cache,
        compute: fn(Point, &Sampler<'_>) -> Result<V, String>,
    ) -> Result<Lab<Point, V>, String> {
        manifest::load(root, lock, cache, |modules, id, guest| {
            samples::bind(modules, id, guest, move |point, f| compute(*point, f))
        })
    }
}

impl<V> Lab<Point, V> {
    pub fn bind(
        &self,
        rules: &Ruleset,
        point: Point,
    ) -> Result<Pipelines<'_, Point, Answer<V>, String>, String> {
        point.validate()?;
        self.bind_with(rules, point)
    }
}

impl Point {
    fn validate(&self) -> Result<(), String> {
        if self.x.is_finite() && self.y.is_finite() {
            Ok(())
        } else {
            Err("求值点必须有限".into())
        }
    }
}

/// None 只表示对应点的数学结果非有限，保留该点的序号。
pub type SampleLab = Lab<Vec<Point>, Vec<Option<f64>>>;
pub type SamplePipelines<'a> = Pipelines<'a, Vec<Point>, Answer<Vec<Option<f64>>>, String>;

impl SampleLab {
    pub fn bind(&self, rules: &Ruleset, points: Vec<Point>) -> Result<SamplePipelines<'_>, String> {
        samples::validate(&points)?;
        self.bind_with(rules, points)
    }
}

impl<C, V> Lab<C, V> {
    pub fn all_modes(&self) -> Ruleset {
        Ruleset::only(
            &self
                .plan
                .modes
                .iter()
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>(),
        )
    }

    fn bind_with(
        &self,
        rules: &Ruleset,
        context: C,
    ) -> Result<Pipelines<'_, C, Answer<V>, String>, String> {
        self.registry
            .bind(&self.plan, &Defaults::default(), rules, context)
    }

    pub fn snapshot(&self) -> &str {
        &self.snapshot
    }
}
