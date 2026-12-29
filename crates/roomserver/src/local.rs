//! 一个本地连接复用多个房间。命令行与嵌入式客户端共用同一套请求处理。

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};

use gwu_complex_fields::{Complex64, Stop, Trajectory};
use gwu_framework::{Core, Defaults, Mode, Ruleset};
use gwu_protocol::{
    Event, Mode as ModeInfo, Plot, PowerSpan, Reply, Request, Symbol, receive, send,
};

use crate::{
    LocalRoom, Modules, assemble, both_fields, complex_core, complex_defaults, pack, practice,
};

type Output = (Trajectory, Vec<PowerSpan>);

pub fn local_modules(functions: &str) -> Result<Modules<Output>, String> {
    let mut registry = assemble(|path, powers| (path, powers))?;
    let pack = pack::load(functions).map_err(|e| format!("房间 B 函数包加载失败，{e}"))?;
    registry.register_pack("local", pack)?;
    Ok(registry)
}

pub struct LocalSession<'a> {
    rooms: BTreeMap<&'static str, LocalRoom<'a, Output>>,
    joined: Option<String>,
    arena: practice::Arena,
}

impl<'a> LocalSession<'a> {
    pub fn new(modules: &'a Modules<Output>) -> Result<Self, String> {
        let a = modules.open(
            &Core {
                id: "classic".into(),
                modes: vec![Mode::new("normal", "普通实函数", "graph")],
            },
            &Defaults {
                parser: Some("real".into()),
                packs: vec![],
            },
            &Ruleset::only(&["normal"]),
            Complex64::new(1.0, 2.0),
        )?;
        let b = modules.open(
            &complex_core(),
            &Defaults {
                packs: vec!["local".into()],
                ..complex_defaults()
            },
            &both_fields(),
            Complex64::ZERO,
        )?;
        Ok(Self {
            rooms: BTreeMap::from([
                ("A", a),
                ("B", b),
                (practice::NAME, practice::open(modules)?),
            ]),
            joined: None,
            arena: practice::Arena::default(),
        })
    }

    pub fn handle(&mut self, request: Request) -> Result<Reply, String> {
        match request {
            Request::Rooms => Ok(Reply::Rooms {
                rooms: std::iter::once(practice::NAME)
                    .chain(
                        self.rooms
                            .keys()
                            .copied()
                            .filter(|id| *id != practice::NAME),
                    )
                    .map(String::from)
                    .collect(),
            }),
            Request::Join { room } => {
                let target = self
                    .rooms
                    .get(room.as_str())
                    .ok_or_else(|| format!("找不到房间「{room}」"))?;
                let modes = target
                    .modes()
                    .map(|mode| ModeInfo {
                        id: mode.id.into(),
                        title: mode.title.into(),
                        plot: plot(&room, mode.id, &self.arena),
                        symbols: mode
                            .symbols
                            .iter()
                            .map(|symbol| Symbol {
                                text: symbol.text.clone(),
                                usage: symbol.usage.clone(),
                                description: symbol.description.clone(),
                            })
                            .collect(),
                    })
                    .collect();
                self.joined = Some(room.clone());
                Ok(Reply::Joined { room, modes })
            }
            Request::Reset => {
                let room = self.joined.as_deref().ok_or("请先加入房间")?;
                if room != practice::NAME {
                    return Err("本房间不支持重置地图".into());
                }
                self.arena = practice::Arena::default();
                self.handle(Request::Join {
                    room: practice::NAME.into(),
                })
            }
            Request::Preview { mode, expression } => {
                let room = self.joined.as_deref().ok_or("请先加入房间")?;
                let target = self.rooms.get(room).ok_or("房间已关闭")?;
                let (path, powers) = target
                    .evaluate(&mode, &expression)
                    .map_err(|e| e.to_string())?;
                let (events, stop) = encode(path, None);
                Ok(Reply::Preview {
                    events,
                    stop,
                    powers,
                })
            }
            Request::Submit { mode, expression } => {
                let room = self.joined.as_deref().ok_or("请先加入房间")?;
                let target = self.rooms.get_mut(room).ok_or("房间已关闭")?;
                let shot = target
                    .submit(&mode, &expression)
                    .map_err(|e| e.to_string())?;
                let (mut path, powers) = shot.result;
                let (effects, end) = if room == practice::NAME {
                    self.arena.resolve(&mut path)
                } else {
                    (Vec::new(), None)
                };
                let (events, stop) = encode(path, end);
                Ok(Reply::Shot {
                    room: room.into(),
                    id: shot.id,
                    mode,
                    events,
                    powers,
                    effects,
                    stop,
                })
            }
        }
    }
}

fn plot(room: &str, mode: &str, arena: &practice::Arena) -> Option<Plot> {
    let (notation, bounds, examples): (_, _, &[&str]) = match (room, mode) {
        (practice::NAME, _) => return Some(arena.plot()),
        ("A", "normal") => ("f(x)", [-2., 4., -1., 6.], &["x^2", "x", "(x-1.5)^-1"]),
        ("B", "map") => ("f(z)", [-3., 3., -2., 2.], &["4*z*(z-1)+i*z", "i", "i*z"]),
        ("B", "velocity") => ("dz/dt", [-3., 3., -1., 3.], &["i", "1+4*i*z"]),
        _ => return None,
    };
    Some(Plot {
        notation: notation.into(),
        examples: examples.iter().map(|s| s.to_string()).collect(),
        bounds,
        world: None,
        discs: vec![],
        can_reset: false,
    })
}

fn encode(path: Trajectory, impact: Option<&str>) -> (Vec<Event>, String) {
    let stop = impact.unwrap_or(match path.stop {
        Stop::ParameterLimit => "ParameterLimit",
        Stop::StepMismatch => "StepMismatch",
        Stop::NonFinite => "NonFinite",
    });
    let events = path
        .samples
        .into_iter()
        .map(|s| Event::Point {
            t: s.t,
            x: s.position.re,
            y: s.position.im,
        })
        .collect();
    (events, stop.into())
}

/// 在本地管道中交替读取一条请求、回复一条结果。普通请求错误不结束会话。
pub fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    functions: &str,
) -> Result<(), String> {
    let registry = local_modules(functions)?;
    let mut session = LocalSession::new(&registry)?;
    loop {
        let result = match receive(&mut input) {
            Ok(Some(request)) => session.handle(request),
            Ok(None) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                Err(format!("请求格式错误，{error}"))
            }
            Err(error) => return Err(error.to_string()),
        };
        let reply = result.unwrap_or_else(|reason| Reply::Rejected { reason });
        send(&mut output, &reply).map_err(|error| error.to_string())?;
    }
}
