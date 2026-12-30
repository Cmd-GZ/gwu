//! 候选输出按实际 JSON 行计费。提交前只编排，提交后写入所属连接的队列。
use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, Write},
    sync::Arc,
};

use gwu_protocol::{Reply, decode, send};

use super::{Connection, Limits};

pub(super) type Peers = BTreeMap<String, Peer>;

#[derive(Default)]
struct Outbox {
    lines: VecDeque<Arc<[u8]>>,
    bytes: usize,
}

pub(super) struct Peer {
    pub connection: Connection,
    pub joined: bool,
    outbox: Outbox,
}

impl Peer {
    pub fn new(connection: Connection) -> Self {
        Self {
            connection,
            joined: false,
            outbox: Outbox::default(),
        }
    }

    pub fn pop(&mut self) -> Option<Arc<[u8]>> {
        let line = self.outbox.lines.pop_front()?;
        self.outbox.bytes -= line.len();
        Some(line)
    }

    pub fn queued(&self) -> impl Iterator<Item = &[u8]> {
        self.outbox.lines.iter().map(AsRef::as_ref)
    }

    fn fits(&self, bytes: usize, limits: Limits) -> bool {
        bytes <= limits.backlog_bytes - self.outbox.bytes
    }
}

struct BoundedLine {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for BoundedLine {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > self.limit - self.bytes.len() {
            return Err(io::Error::other("房间单条回复超过上限"));
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) struct Batch {
    limits: Limits,
    remaining: usize,
    per_peer: BTreeMap<Arc<str>, usize>,
    lines: Vec<(Connection, Arc<[u8]>)>,
}

impl Batch {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            remaining: limits.batch_bytes,
            per_peer: BTreeMap::new(),
            lines: Vec::new(),
        }
    }

    fn encode(&self, reply: &Reply) -> Result<Arc<[u8]>, String> {
        let mut line = BoundedLine {
            bytes: Vec::new(),
            limit: self.limits.line_bytes,
        };
        send(&mut line, reply).map_err(|e| e.to_string())?;
        // 包上信封后仍须能用公共协议读回，例如限制嵌套深度。
        decode::<Reply>(&line.bytes).map_err(|e| format!("房间回复无法读回，{e}"))?;
        Ok(line.bytes.into())
    }

    fn push(&mut self, connection: &Connection, line: Arc<[u8]>) -> Result<(), String> {
        self.remaining = self
            .remaining
            .checked_sub(line.len())
            .ok_or("整步投递超过上限")?;
        // 即使接收者队列为空，本次操作自身也必须放得下。
        let bytes = self.per_peer.entry(connection.0.clone()).or_default();
        *bytes += line.len();
        if *bytes > self.limits.backlog_bytes {
            return Err("单个接收者的整步输出超过队列上限".into());
        }
        self.lines.push((connection.clone(), line));
        Ok(())
    }

    pub fn one(&mut self, to: &Connection, reply: Reply) -> Result<(), String> {
        self.push(to, self.encode(&reply)?)
    }

    /// 检查下一次加入时的可发送性，不计入本次投递字节。
    pub fn check(&self, reply: Reply) -> Result<(), String> {
        self.encode(&reply).map(drop)
    }

    pub fn broadcast(&mut self, peers: &Peers, reply: Reply) -> Result<(), String> {
        let mut joined = peers.values().filter(|p| p.joined).peekable();
        if joined.peek().is_none() {
            return Ok(());
        }
        let line = self.encode(&reply)?;
        for peer in joined {
            self.push(&peer.connection, line.clone())?;
        }
        Ok(())
    }

    /// 已完成整步计费，仍在候选阶段。这里不预占队列，也不挪动以前的消息。
    pub fn require_enqueue(&self, peers: &Peers, player: &str) -> Result<(), String> {
        let peer = peers
            .get(player)
            .filter(|p| p.joined)
            .ok_or("必要接收者未加入房间")?;
        let bytes = self.per_peer.get(player).ok_or("未向必要接收者安排消息")?;
        if !peer.fits(*bytes, self.limits) {
            return Err("必要接收者的队列空间不足".into());
        }
        Ok(())
    }

    /// 已提交的业务不能因某个写端积压而撤销。只让该连接失效并丢弃它的队列。
    pub fn publish(self, peers: &mut Peers) -> impl Iterator<Item = Connection> + use<> {
        for (to, line) in self.lines {
            let Some(peer) = peers.get_mut(to.player()) else {
                continue;
            };
            if !peer.connection.same(&to) {
                continue;
            }
            if !peer.fits(line.len(), self.limits) {
                peers.remove(to.player());
                continue;
            }
            let out = &mut peer.outbox;
            out.bytes += line.len();
            out.lines.push_back(line);
        }
        // 复用计费表得到去重后的原连接，写出前仍须检查它是否已因积压失效。
        self.per_peer.into_keys().map(Connection)
    }
}
