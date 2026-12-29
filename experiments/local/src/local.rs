//! 本地绘图对照。只有此装配方同时了解房间接口、表达式管线与绘图格式。
use std::io::{BufRead, Write};

use gwu_complex_fields::{Complex64, Stop};
use gwu_expressions::{Defaults, Mode, Plan, Ruleset as Vocabulary};
use gwu_framework::{Change, Core, Interface, Module, Registry, Route, Ruleset};
use gwu_plot_protocol::{Curve, Event, Formula, INPUT, OUTPUT, Plot, Presentation, Symbol};
use gwu_roomserver::Session;
use serde_json::Value;

use crate::{LocalPipelines, Modules, Output, modules, pack};

pub fn local_modules(functions: Option<&str>) -> Result<Modules, String> {
    let mut registry = modules()?;
    let functions = functions.map(pack::load).transpose()?.unwrap_or_default();
    registry.register_pack("local", functions)?;
    Ok(registry)
}

// 本地原型的三个模式共享原点和操作编号。可选的外部函数包使用复数语法。
fn modes() -> [(Mode, Plot); 3] {
    let mut normal = Mode::new("normal", "普通实函数", "graph");
    normal.parser = Some("real".into());
    normal.packs = Some(vec![]);
    let plot = |notation: &str, examples: &[&str]| Plot {
        notation: notation.into(),
        bounds: [-1.5, 2.5, -1.5, 2.5],
        world: None,
        examples: examples.iter().map(|s| s.to_string()).collect(),
    };
    [
        (normal, plot("f(x)", &["x^2", "sin(2pi*x)"])),
        (
            Mode::new("map", "复数位移场", "anchor"),
            plot("f(z)", &["i*z", "z*z+i*z"]),
        ),
        (
            Mode::new("velocity", "复数速度场", "rk4"),
            plot("dz/dt", &["i", "1+4*i*z"]),
        ),
    ]
}

struct Drawing<'a> {
    mode: String,
    pipelines: LocalPipelines<'a>,
    meta: Value,
}

impl Module<(), Value> for Drawing<'_> {
    fn metadata(&self, _: &()) -> Option<Value> {
        Some(self.meta.clone())
    }

    fn apply(&self, _: &(), payload: Value) -> Result<Change<(), Value>, String> {
        if !payload.is_object() {
            return Err("公式载荷应为对象".into());
        }
        let request: Formula = serde_json::from_value(payload).map_err(|e| e.to_string())?;
        let Output { path, powers } = self
            .pipelines
            .evaluate(&self.mode, &request.expression)
            .map_err(|e| e.to_string())?;
        let stop = match path.stop {
            Stop::ParameterLimit => "ParameterLimit",
            Stop::StepMismatch => "StepMismatch",
            Stop::NonFinite => "NonFinite",
        }
        .into();
        let events = path
            .samples
            .into_iter()
            .map(|s| Event::Point {
                t: s.t,
                x: s.position.re,
                y: s.position.im,
            })
            .collect();
        let result = serde_json::to_value(Curve {
            stop,
            events,
            powers,
        })
        .map_err(|e| e.to_string())?;
        Ok(Change::reply(result))
    }
}

fn drawing<'a>(modules: &'a Modules, plan: &Plan, plot: &Plot) -> Result<Drawing<'a>, String> {
    let defaults = Defaults {
        parser: Some("complex".into()),
        packs: vec!["local".into()],
    };
    // 每条绘图管线都能独立求值。公开哪些动作由宿主的 Ruleset 统一决定。
    let [entry] = plan.modes.as_slice() else {
        return Err("绘图动作需要绑定一种表达式模式".into());
    };
    let mode = &entry.id;
    let pipelines = modules.bind(plan, &defaults, &Vocabulary::only(&[mode]), Complex64::ZERO)?;
    let active = pipelines.modes().next().ok_or("缺少绘图词表")?;
    let meta = serde_json::to_value(Presentation {
        title: active.title.into(),
        plot: Some(plot.clone()),
        symbols: active
            .symbols
            .iter()
            .map(|symbol| Symbol {
                text: symbol.text.clone(),
                usage: symbol.usage.clone(),
                description: symbol.description.clone(),
            })
            .collect(),
    })
    .map_err(|e| e.to_string())?;
    Ok(Drawing {
        mode: mode.clone(),
        pipelines,
        meta,
    })
}

/// 终端和图形端通过同一宿主创建本地会话。
pub fn local_session(modules: &Modules) -> Result<Session<'_, ()>, String> {
    let mut registry = Registry::default();
    let mut routes = Vec::new();
    for (mode, plot) in modes() {
        let module = format!("plot.{}", mode.id);
        let interface = Interface::new(INPUT, OUTPUT).with_preview();
        routes.push(Route::new(&mode.id, module.as_str(), interface.clone()));
        let plan = Plan {
            id: module.clone(),
            modes: vec![mode],
        };
        registry.register(&module, interface, move || drawing(modules, &plan, &plot))?;
    }
    let core = Core::new("local", routes);
    let room = registry.open(&core, &Ruleset::all(&core), ())?;
    Session::new("Local Room", room)
}

pub fn serve(
    input: impl BufRead,
    output: impl Write,
    functions: Option<&str>,
) -> Result<(), String> {
    let registry = local_modules(functions)?;
    local_session(&registry)?
        .serve(input, output)
        .map_err(|e| e.to_string())
}
