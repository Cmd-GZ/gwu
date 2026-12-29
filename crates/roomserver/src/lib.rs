//! 单房间、单连接的本地宿主。只解释会话信封，把载荷交给房间选择的模块。
//! 嵌入程序可自行调用 tick，也可让 drive 在等待输入期间维持固定节拍。

mod driver;

use gwu_framework::{Room, Ruleset};
use gwu_protocol::{Offer, Reply, Request};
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

    fn description(&self) -> Reply {
        let actions = self
            .room
            .offers()
            .into_iter()
            .map(|offer| Offer {
                id: offer.id,
                input: offer.interface.input,
                output: offer.interface.output,
                preview: offer.interface.preview,
                meta: offer.meta.unwrap_or(Value::Null),
            })
            .collect();
        Reply::Joined {
            room: self.name.clone(),
            actions,
            streams: self
                .room
                .streams()
                .map(|s| gwu_protocol::Stream {
                    id: s.id.clone(),
                    output: s.output.clone(),
                })
                .collect(),
        }
    }

    /// 由宿主切换。已加入的连接同时得到新的动作清单。
    pub fn set_rules(&mut self, rules: &Ruleset) -> Result<Option<Reply>, String> {
        self.room.set_rules(rules)?;
        Ok(self.joined.then(|| self.description()))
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
                self.joined = true;
                Ok(self.description())
            }
            _ if !self.joined => Err("请先加入房间".into()),
            Request::Preview { action, payload } => Ok(Reply::Preview {
                payload: self.room.preview(&action, payload)?,
                action,
            }),
            Request::Submit { action, payload } => {
                let receipt = self.room.submit(&action, payload)?;
                Ok(Reply::Accepted {
                    room: self.name.clone(),
                    id: receipt.id,
                    action,
                    payload: receipt.result,
                })
            }
        }
    }

    /// 错误仅拒绝当前消息，后续请求仍能处理。
    pub fn exchange(&mut self, input: &[u8]) -> Reply {
        gwu_protocol::decode(input)
            .map_err(|error| format!("请求格式错误，{error}"))
            .and_then(|request| self.handle(request))
            .unwrap_or_else(|reason| Reply::Rejected { reason })
    }

    /// 断开连接会停止投递，但不会阻止宿主推进房间。
    pub fn tick(&mut self) -> Result<Vec<Reply>, String> {
        let events = self.room.tick()?;
        if !self.joined {
            return Ok(Vec::new());
        }
        Ok(events
            .into_iter()
            .map(|event| Reply::Update {
                room: self.name.clone(),
                tick: event.tick,
                stream: event.stream,
                payload: event.payload,
            })
            .collect())
    }
}
