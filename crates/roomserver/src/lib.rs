//! 单房间宿主。Session 用于单连接，Shared 在多个本地连接间共享一个房间。
//! 只解释会话信封，把载荷交给房间选择的模块。
//! 嵌入程序可自行调用 tick，也可让 drive 在等待输入期间维持固定节拍。

mod driver;
mod shared;
mod tcp;

pub use tcp::TcpRoom;

pub use shared::{Connection, Context, Direct, Limits, Plan, Routing, Shared};

pub use driver::{Incoming, MAX_REQUEST_BYTES};

use gwu_framework::{Candidate, Room, Ruleset};
use gwu_protocol::{Offer, Reply, Request, decode};
use serde_json::Value;

pub struct Session<'a, S> {
    name: String,
    room: Room<'a, S, Value>,
    joined: bool,
}

impl<'a, S> Session<'a, S> {
    pub fn new(name: &str, room: Room<'a, S, Value>) -> Result<Self, String> {
        if name.trim().is_empty() {
            return Err("房间名称不能为空".into());
        }
        Ok(Self {
            name: name.into(),
            room,
            joined: false,
        })
    }

    pub fn room(&self) -> &Room<'a, S, Value> {
        &self.room
    }

    pub fn disconnect(&mut self) {
        self.joined = false;
    }

    fn description(&self) -> Result<Reply, String> {
        description::<S>(&self.name, self.room.offers(), self.room.streams(), &Direct)
    }

    /// 由宿主切换。已加入的连接同时得到新的动作清单。
    pub fn set_rules(&mut self, rules: &Ruleset<Value>) -> Result<Option<Reply>, String> {
        self.room.set_rules_checked(rules, |candidate| {
            let reply = readable(candidate_description(&self.name, candidate, &Direct)?)?;
            Ok(self.joined.then_some(reply))
        })
    }

    pub fn handle(&mut self, request: Request) -> Result<Reply, String> {
        match request {
            Request::Rooms => Ok(Reply::Rooms {
                rooms: vec![self.name.clone()],
            }),
            Request::Join { room } => {
                if room != self.name {
                    return Err(format!("找不到房间「{room}」"));
                }
                let reply = readable(self.description()?)?;
                self.joined = true;
                Ok(reply)
            }
            _ if !self.joined => Err("请先加入房间".into()),
            Request::Preview { action, payload } => readable(Reply::Preview {
                payload: self.room.preview(&action, payload)?,
                action,
            }),
            Request::Submit { action, payload } => self.room.submit_checked(
                &action,
                |_| Ok(payload),
                |candidate, receipt| {
                    if candidate.has_write() {
                        readable(candidate_description(&self.name, candidate, &Direct)?)?;
                    }
                    readable(Reply::Accepted {
                        room: self.name.clone(),
                        id: receipt.id,
                        action: action.clone(),
                        payload: receipt.result,
                    })
                },
            ),
        }
    }

    /// 错误仅拒绝当前消息，后续请求仍能处理。
    pub fn exchange(&mut self, input: &[u8]) -> Reply {
        self.respond(Incoming::parse(input))
    }

    /// 断开连接会停止投递，但不会阻止宿主推进房间。
    pub fn tick(&mut self) -> Result<Vec<Reply>, String> {
        let joined = Value::from(usize::from(self.joined));
        self.room
            .tick_with_input(Some(&joined), |candidate, events| {
                if candidate.has_write() {
                    readable(candidate_description(&self.name, candidate, &Direct)?)?;
                }
                if !self.joined {
                    return Ok(Vec::new());
                }
                events
                    .into_iter()
                    .map(|event| {
                        readable(Reply::Update {
                            room: self.name.clone(),
                            tick: event.tick,
                            stream: event.stream,
                            payload: event.payload,
                        })
                    })
                    .collect()
            })
    }
}

// 单连接按值返回回复。连同信封一起校验，以免客体合法的 JSON 包装后无法读回。
fn readable(reply: Reply) -> Result<Reply, String> {
    let bytes = serde_json::to_vec(&reply).map_err(|e| e.to_string())?;
    decode::<Reply>(&bytes).map_err(|e| format!("房间回复无法读回，{e}"))?;
    Ok(reply)
}

fn candidate_description<S>(
    name: &str,
    candidate: &Candidate<S, Value>,
    routing: &impl Routing<S>,
) -> Result<Reply, String> {
    description(name, candidate.offers(), candidate.streams(), routing)
}

fn description<'a, S>(
    name: &str,
    offers: Vec<gwu_framework::Offer<Value>>,
    streams: impl Iterator<Item = &'a gwu_framework::Stream>,
    routing: &impl Routing<S>,
) -> Result<Reply, String> {
    let mut actions = Vec::with_capacity(offers.len());
    for offer in offers {
        let interface = offer.interface;
        let (input, output) = routing
            .public_formats(&offer.id, interface.input, interface.output)
            .map_err(|e| format!("动作「{}」公开格式无效，{e}", offer.id))?;
        if input.trim().is_empty() || output.trim().is_empty() {
            return Err(format!("动作「{}」缺少公开输入或回执格式", offer.id));
        }
        actions.push(Offer {
            id: offer.id,
            input,
            output,
            preview: interface.preview,
            meta: offer.meta.unwrap_or(Value::Null),
        });
    }
    Ok(Reply::Joined {
        room: name.to_owned(),
        actions,
        streams: streams
            .map(|s| gwu_protocol::Stream {
                id: s.id.clone(),
                output: s.output.clone(),
            })
            .collect(),
    })
}
