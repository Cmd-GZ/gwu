//! 单个本地连接和两个长驻房间。加入另一间房时只改变请求的去向。

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};

use gwu_complex_fields::{Complex64, Stop};
use gwu_framework::{Core, Defaults, Mode, Ruleset};
use gwu_protocol::{Event, Mode as ModeInfo, Reply, Request, Symbol, receive, send};

use crate::{LocalRoom, Modules, both_fields, complex_core, complex_defaults, modules, pack};

struct Session<'a> {
    rooms: BTreeMap<&'static str, LocalRoom<'a>>,
    joined: Option<String>,
}

impl<'a> Session<'a> {
    fn new(modules: &'a Modules) -> Result<Self, String> {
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
            rooms: BTreeMap::from([("A", a), ("B", b)]),
            joined: None,
        })
    }

    fn handle(&mut self, request: Request) -> Result<Reply, String> {
        match request {
            Request::Rooms => Ok(Reply::Rooms {
                rooms: self.rooms.keys().map(|name| name.to_string()).collect(),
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
            Request::Submit { mode, expression } => {
                let room = self.joined.as_deref().ok_or("请先加入房间")?;
                let target = self.rooms.get_mut(room).ok_or("房间已关闭")?;
                let shot = target
                    .submit(&mode, &expression)
                    .map_err(|e| e.to_string())?;
                let events = shot
                    .result
                    .samples
                    .into_iter()
                    .map(|s| Event::Point {
                        t: s.t,
                        x: s.position.re,
                        y: s.position.im,
                    })
                    .collect();
                let stop = match shot.result.stop {
                    Stop::ParameterLimit => "ParameterLimit",
                    Stop::StepMismatch => "StepMismatch",
                    Stop::NonFinite => "NonFinite",
                };
                Ok(Reply::Shot {
                    room: room.into(),
                    id: shot.id,
                    mode,
                    events,
                    stop: stop.into(),
                })
            }
        }
    }
}

/// 在本地管道中交替读取一条请求、回复一条结果。普通请求错误不结束会话。
pub fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    functions: &str,
) -> Result<(), String> {
    let mut registry = modules()?;
    let pack = pack::load(functions).map_err(|e| format!("房间 B 函数包加载失败，{e}"))?;
    registry.register_pack("local", pack)?;
    let mut session = Session::new(&registry)?;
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
