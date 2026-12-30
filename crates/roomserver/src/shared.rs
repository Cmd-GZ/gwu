//! 一个 Shared 拥有一间房。嵌入方确认身份后交付连接，组件只得到身份与在线名单。
//! 所有输入和时钟在同一房间依次执行，读写端可以独立推进。
mod queue;

use gwu_framework::{Candidate, Room, Ruleset};
use gwu_protocol::{Reply, Request};
use serde_json::Value;
use std::{collections::BTreeSet, sync::Arc};

use super::{Incoming, candidate_description, description};
use queue::{Batch, Peer, Peers};

/// 相同玩家重新接入时创建新句柄。即便房间和玩家同名，旧句柄也不能复用。
#[derive(Clone, Debug)]
pub struct Connection(Arc<str>);

impl Connection {
    pub fn player(&self) -> &str {
        &self.0
    }

    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// 由宿主指定。字节数包括完整 JSON 信封及换行符，广播按每个接收者计费。
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub connections: usize,
    pub line_bytes: usize,
    pub batch_bytes: usize,
    pub backlog_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connections: 64,
            line_bytes: 1024 * 1024,
            batch_bytes: 4 * 1024 * 1024,
            backlog_bytes: 4 * 1024 * 1024,
        }
    }
}

pub struct Context<'r> {
    pub actor: &'r str,
    pub action: &'r str,
    peers: &'r Peers,
}

impl Context<'_> {
    pub fn members(&self) -> impl Iterator<Item = &str> {
        self.peers
            .values()
            .filter(|p| p.joined)
            .map(|p| p.connection.player())
    }
}

/// 由可信的房间装配生成。仅 reply 返回给请求者，通知在提交后才发布。
pub struct Plan {
    pub reply: Value,
    pub notices: Vec<(String, Value)>,
    /// 仅在提交时要求这些已加入者能排入本步给他们的全部消息。
    /// 例如转交职责时，房间可以要求新负责人能排入刷新清单。并不保证网络送达。
    pub require_enqueue: Vec<String>,
}

impl Plan {
    pub fn reply(payload: Value) -> Self {
        Self {
            reply: payload,
            notices: Vec::new(),
            require_enqueue: Vec::new(),
        }
    }
}

/// 可在同一装配处组合收包、授权与发包逻辑。预览走相同检查，不应产生外部副作用。
/// 宿主从不把普通 JSON 回复中的任意字段自动解释成规则变更或投递目标。
pub trait Routing<S> {
    /// 收发逻辑转换数据时，在同一处声明玩家提交和收到的格式。
    /// 只描述公开输入与回执，内部步骤之间的接口仍由装配校验。
    fn public_formats(
        &self,
        _action: &str,
        input: String,
        output: String,
    ) -> Result<(String, String), String> {
        Ok((input, output))
    }

    fn receive(&self, _ctx: &Context, _current: &S, payload: Value) -> Result<Value, String> {
        Ok(payload)
    }

    /// 按操作前的权限核对整项候选动作。返回 Err 拒绝，Ok(None) 放行且保留规则。
    /// 提议的规则须先通过 Framework 校验，才能供发包组件读取。
    fn authorize(
        &self,
        _ctx: &Context,
        _current: &S,
        _candidate: &S,
        _result: &Value,
    ) -> Result<Option<Ruleset<Value>>, String> {
        Ok(None)
    }

    /// 参数变更已进入候选状态。此处只准备消息，失败时连同变更一起丢弃。
    fn plan(
        &self,
        _ctx: &Context,
        _current: &S,
        _candidate: &S,
        result: Value,
    ) -> Result<Plan, String> {
        Ok(Plan::reply(result))
    }
}

/// 不改动动作载荷，只回给提交者。适用于原有单连接模块。
pub struct Direct;
impl<S> Routing<S> for Direct {}

pub struct Shared<'a, S, R = Direct> {
    name: String,
    room: Room<'a, S, Value>,
    routing: R,
    limits: Limits,
    peers: Peers,
}

impl<'a, S, R: Routing<S>> Shared<'a, S, R> {
    pub fn new(
        name: &str,
        room: Room<'a, S, Value>,
        routing: R,
        limits: Limits,
    ) -> Result<Self, String> {
        if name.trim().is_empty() {
            return Err("房间名称不能为空".into());
        }
        // 保留足够空间返回一条简短的拒绝消息。
        if limits.connections == 0
            || limits.line_bytes < 128
            || limits.line_bytes > limits.batch_bytes
            || limits.line_bytes > limits.backlog_bytes
        {
            return Err("连接数须为正，单条回复上限须至少 128 字节且不超过整步和积压上限".into());
        }
        let host = Self {
            name: name.to_owned(),
            room,
            routing,
            limits,
            peers: Peers::new(),
        };
        // 在接入前检查一份入房清单能否通过输出限制。
        Batch::new(limits).check(host.description()?)?;
        Ok(host)
    }

    pub fn room(&self) -> &Room<'a, S, Value> {
        &self.room
    }

    fn description(&self) -> Result<Reply, String> {
        description(
            &self.name,
            self.room.offers(),
            self.room.streams(),
            &self.routing,
        )
    }

    /// player 来自宿主可信入口，客户端协议没有指定自身身份的字段。
    pub fn connect(&mut self, player: &str) -> Result<Connection, String> {
        if player.trim().is_empty() {
            return Err("玩家标识不能为空".into());
        }
        if self.peers.len() >= self.limits.connections && !self.peers.contains_key(player) {
            return Err("连接数已满".into());
        }
        let link = Connection(Arc::from(player));
        self.peers
            .insert(player.to_owned(), Peer::new(link.clone()));
        Ok(link)
    }

    pub fn connected(&self, link: &Connection) -> bool {
        self.peers
            .get(link.player())
            .is_some_and(|p| p.connection.same(link))
    }

    pub(crate) fn has_connections(&self) -> bool {
        !self.peers.is_empty()
    }

    pub fn disconnect(&mut self, link: &Connection) {
        if self.connected(link) {
            self.peers.remove(link.player());
        }
    }

    /// 取出一条已编码的 JSON 行。传输层必须写到原连接，不能按用户名转投。
    pub fn pop(&mut self, link: &Connection) -> Option<Arc<[u8]>> {
        self.peers
            .get_mut(link.player())
            .filter(|p| p.connection.same(link))?
            .pop()
    }

    /// 写出前只借用，确认实际写入后才从原连接取走对应的行。
    pub(crate) fn queued(&self, link: &Connection) -> impl Iterator<Item = &[u8]> {
        self.peers
            .get(link.player())
            .filter(|p| p.connection.same(link))
            .into_iter()
            .flat_map(Peer::queued)
    }

    /// 客户端错误只生成一次私有拒绝。无效连接不能给新连接留下拒绝消息。
    pub fn receive(&mut self, link: &Connection, input: Incoming) -> Result<(), String> {
        self.receive_queued(link, input).map(drop)
    }

    pub(crate) fn receive_queued(
        &mut self,
        link: &Connection,
        input: Incoming,
    ) -> Result<impl Iterator<Item = Connection> + use<S, R>, String> {
        if !self.connected(link) {
            return Err("连接已失效或不属于该房间".into());
        }
        let batch = match input.0.and_then(|request| self.handle(link, request)) {
            Ok(batch) => batch,
            Err(reason) => {
                let mut batch = Batch::new(self.limits);
                if batch.one(link, Reply::Rejected { reason }).is_err() {
                    batch.one(
                        link,
                        Reply::Rejected {
                            reason: "请求被拒绝，诊断信息过长".into(),
                        },
                    )?;
                }
                batch
            }
        };
        Ok(batch.publish(&mut self.peers))
    }

    fn handle(&mut self, link: &Connection, request: Request) -> Result<Batch, String> {
        let mut batch = Batch::new(self.limits);
        match request {
            Request::Rooms => batch.one(
                link,
                Reply::Rooms {
                    rooms: vec![self.name.clone()],
                },
            )?,
            Request::Join { room } => {
                if room != self.name {
                    return Err(format!("找不到房间「{room}」"));
                }
                batch.one(link, self.description()?)?;
                self.peers.get_mut(link.player()).unwrap().joined = true;
            }
            _ if !self.peers[link.player()].joined => return Err("请先加入房间".into()),
            Request::Preview { action, payload } => {
                return self.action(link, &action, payload, true);
            }
            Request::Submit { action, payload } => {
                return self.action(link, &action, payload, false);
            }
        }
        Ok(batch)
    }

    fn action(
        &mut self,
        link: &Connection,
        action: &str,
        payload: Value,
        preview: bool,
    ) -> Result<Batch, String> {
        let ctx = Context {
            actor: link.player(),
            action,
            peers: &self.peers,
        };
        let input = |current: &S| self.routing.receive(&ctx, current, payload);
        let finish = |candidate: &mut Candidate<S, Value>, id: Option<u64>, result: Value| {
            let rules =
                self.routing
                    .authorize(&ctx, candidate.previous(), candidate.state(), &result)?;
            if let Some(rules) = &rules {
                candidate.set_rules(rules)?;
            }
            let plan = self
                .routing
                .plan(&ctx, candidate.previous(), candidate.state(), result)?;
            let mut batch = Batch::new(self.limits);
            let reply = match id {
                Some(id) => Reply::Accepted {
                    room: self.name.clone(),
                    id,
                    action: action.into(),
                    payload: plan.reply,
                },
                None => Reply::Preview {
                    action: action.into(),
                    payload: plan.reply,
                },
            };
            batch.one(link, reply)?;
            let mut targets = BTreeSet::new();
            for (player, payload) in plan.notices {
                let peer = self
                    .peers
                    .get(&player)
                    .filter(|p| p.joined)
                    .ok_or("通知目标未加入房间")?;
                if !targets.insert(player) {
                    return Err("本次提交重复通知同一玩家".into());
                }
                if let Some(id) = id {
                    batch.one(
                        &peer.connection,
                        Reply::Notice {
                            room: self.name.clone(),
                            id,
                            action: action.into(),
                            payload,
                        },
                    )?;
                }
            }
            if rules.is_some() {
                let refresh = candidate_description(&self.name, candidate, &self.routing)?;
                if id.is_some() {
                    batch.broadcast(&self.peers, refresh)?;
                } else {
                    batch.check(refresh)?;
                }
            } else if id.is_some() && candidate.has_write() {
                batch.check(candidate_description(&self.name, candidate, &self.routing)?)?;
            }
            if id.is_some() {
                for player in plan.require_enqueue {
                    batch.require_enqueue(&self.peers, &player)?;
                }
            }
            Ok(batch)
        };
        if preview {
            self.room
                .preview_checked(action, input, |c, result| finish(c, None, result))
        } else {
            self.room
                .submit_checked(action, input, |c, r| finish(c, Some(r.id), r.result))
        }
    }

    pub fn tick(&mut self) -> Result<(), String> {
        // 只传实际加入的人数。未加入的连接、旧句柄和身份列表均不交给定时任务。
        let joined = Value::from(self.peers.values().filter(|p| p.joined).count());
        let batch = self
            .room
            .tick_with_input(Some(&joined), |candidate, events| {
                let mut batch = Batch::new(self.limits);
                if candidate.has_write() {
                    batch.check(candidate_description(&self.name, candidate, &self.routing)?)?;
                }
                for event in events {
                    batch.broadcast(
                        &self.peers,
                        Reply::Update {
                            room: self.name.clone(),
                            tick: event.tick,
                            stream: event.stream,
                            payload: event.payload,
                        },
                    )?;
                }
                Ok(batch)
            })?;
        drop(batch.publish(&mut self.peers));
        Ok(())
    }
}
