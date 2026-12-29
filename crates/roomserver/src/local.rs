//! 终端子进程和嵌入式客户端共用的单房间会话。

use std::io::{BufRead, Write};

use gwu_complex_fields::{Complex64, Stop};
use gwu_framework::{Core, Defaults, Mode, Ruleset};
use gwu_protocol::{Event, Mode as ModeInfo, Plot, Reply, Request, Symbol, send};

use crate::{LocalRoom, Modules, Output, modules, pack};

const NAME: &str = "Local Room";

pub fn local_modules(functions: &str) -> Result<Modules, String> {
    let mut registry = modules()?;
    registry.register_pack("local", pack::load(functions)?)?;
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

pub struct LocalSession<'a> {
    room: LocalRoom<'a>,
    joined: bool,
}

impl<'a> LocalSession<'a> {
    pub fn new(modules: &'a Modules) -> Result<Self, String> {
        let core = Core {
            id: "local".into(),
            modes: modes().into_iter().map(|(mode, _)| mode).collect(),
        };
        let defaults = Defaults {
            parser: Some("complex".into()),
            packs: vec!["local".into()],
        };
        let ids: Vec<_> = core.modes.iter().map(|mode| mode.id.as_str()).collect();
        let room = modules.open(&core, &defaults, &Ruleset::only(&ids), Complex64::ZERO)?;
        Ok(Self {
            room,
            joined: false,
        })
    }

    fn offers(&self) -> Vec<ModeInfo> {
        modes()
            .into_iter()
            .filter_map(|(mode, plot)| {
                let active = self.room.modes().find(|m| m.id == mode.id)?;
                Some(ModeInfo {
                    id: active.id.into(),
                    title: active.title.into(),
                    plot: Some(plot),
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
            })
            .collect()
    }

    pub fn handle(&mut self, request: Request) -> Result<Reply, String> {
        let (id, mode, output) = match request {
            Request::Rooms => {
                return Ok(Reply::Rooms {
                    rooms: vec![NAME.into()],
                });
            }
            Request::Join { room } => {
                if room != NAME {
                    return Err(format!("找不到房间「{room}」"));
                }
                self.joined = true;
                return Ok(Reply::Joined {
                    room,
                    modes: self.offers(),
                });
            }
            _ if !self.joined => return Err("请先加入房间".into()),
            Request::Preview { mode, expression } => {
                let result = self
                    .room
                    .evaluate(&mode, &expression)
                    .map_err(|e| e.to_string())?;
                (None, mode, result)
            }
            Request::Submit { mode, expression } => {
                let shot = self
                    .room
                    .submit(&mode, &expression)
                    .map_err(|e| e.to_string())?;
                (Some(shot.id), mode, shot.result)
            }
        };
        let Output { path, powers } = output;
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
        Ok(match id {
            None => Reply::Preview {
                events,
                powers,
                stop,
            },
            Some(id) => Reply::Shot {
                room: NAME.into(),
                id,
                mode,
                events,
                powers,
                stop,
            },
        })
    }

    /// 两种传输收到的每个请求都对应一条回复，拒绝后仍可提交下一条。
    pub fn exchange(&mut self, input: &[u8]) -> Reply {
        serde_json::from_slice(input)
            .map_err(|e| format!("请求格式错误，{e}"))
            .and_then(|request| self.handle(request))
            .unwrap_or_else(|reason| Reply::Rejected { reason })
    }
}

pub fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    functions: &str,
) -> Result<(), String> {
    let registry = local_modules(functions)?;
    let mut session = LocalSession::new(&registry)?;
    let mut line = Vec::new();
    while input
        .read_until(b'\n', &mut line)
        .map_err(|e| e.to_string())?
        != 0
    {
        send(&mut output, &session.exchange(&line)).map_err(|e| e.to_string())?;
        line.clear();
    }
    Ok(())
}
