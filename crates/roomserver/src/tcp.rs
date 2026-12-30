//! 由嵌入方提供已接入的流和可信身份。这里不监听端口，也不从首包推断身份。
//! 每轮每个连接只读取一个缓冲块或一条请求，慢连接不能独占读写循环。
use std::{
    collections::BTreeMap,
    io::{self, BufRead, BufReader, IoSlice, Write},
    net::TcpStream,
    sync::Arc,
    time::{Duration, Instant},
};

use crate::{Connection, Direct, Incoming, MAX_REQUEST_BYTES, Routing, Shared};

const MAX_LINES_PER_WRITE: usize = 64;
const MAX_WRITES_WITHOUT_LINE: usize = 64;

struct Client<Stream = TcpStream> {
    link: Connection,
    stream: BufReader<Stream>,
    input: Vec<u8>,
    output: Option<(Arc<[u8]>, usize)>,
    blocked: bool,
}

impl<Stream: io::Read + Write> Client<Stream> {
    fn read(&mut self) -> io::Result<Option<Incoming>> {
        let chunk = self.stream.fill_buf()?;
        if chunk.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let end = chunk.iter().position(|&b| b == b'\n');
        let consumed = end.map_or(chunk.len(), |i| i + 1);
        // 最长合法行可带 CRLF。超长行保留足以判错的前缀，继续读到 LF 才拒绝一次。
        let take = consumed.min(MAX_REQUEST_BYTES + 2 - self.input.len());
        self.input.extend_from_slice(&chunk[..take]);
        self.stream.consume(consumed);
        Ok(end.map(|_| {
            let line = Incoming::parse(&self.input);
            self.input.clear();
            line
        }))
    }

    // 每排完一行，剩余工作量就严格下降。队列有字节上限，且写出期间不会
    // 增长。只对没有写完任何一行的尝试另设预算，避免把行数变成隐形上限。
    fn flush<S, R: Routing<S>>(&mut self, shared: &mut Shared<S, R>) {
        if self.blocked || !shared.connected(&self.link) {
            return;
        }
        let mut retries = MAX_WRITES_WITHOUT_LINE;
        while retries > 0 {
            // 多行共用一次写调用。先借用队首，未写到的行仍计入队列上限。
            let pending = self.output.as_ref().map(|(line, offset)| &line[*offset..]);
            let lines = pending.into_iter().chain(shared.queued(&self.link));
            let mut slices = [IoSlice::new(&[]); MAX_LINES_PER_WRITE];
            let mut count = 0;
            let mut bytes = 0;
            for (slice, line) in slices.iter_mut().zip(lines) {
                *slice = IoSlice::new(line);
                count += 1;
                bytes += line.len();
            }
            if count == 0 {
                return;
            }
            let n = match self.stream.get_mut().write_vectored(&slices[..count]) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                    retries -= 1;
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    self.blocked = true;
                    return;
                }
                Ok(0) | Err(_) => {
                    shared.disconnect(&self.link);
                    return;
                }
                Ok(n) => n,
            };
            if n < slices[0].len() {
                retries -= 1;
            }
            let drained = n == bytes && count < slices.len();
            advance(&mut self.output, n, || shared.pop(&self.link).unwrap());
            if drained {
                return;
            }
        }
        self.blocked = true;
    }
}

// 已写到的最后一行可能只发出了前缀。TCP 层至多另持这一行。
fn advance(
    pending: &mut Option<(Arc<[u8]>, usize)>,
    mut bytes: usize,
    mut pop: impl FnMut() -> Arc<[u8]>,
) {
    while bytes > 0 {
        let (line, offset) = pending.take().unwrap_or_else(|| (pop(), 0));
        let left = line.len() - offset;
        if bytes < left {
            *pending = Some((line, offset + bytes));
            break;
        }
        bytes -= left;
    }
}

fn retry(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

/// 本地多连接驱动。调用方在自己的事件循环内运行 poll，包括无人在线时。
pub struct TcpRoom<'a, S, R = Direct> {
    shared: Shared<'a, S, R>,
    // 按接入顺序读，每次请求只查找本次投递涉及的连接。
    clients: Vec<Client>,
    slots: BTreeMap<String, usize>,
    interval: Option<Duration>,
    last: Instant,
}

impl<'a, S, R: Routing<S>> TcpRoom<'a, S, R> {
    pub fn new(shared: Shared<'a, S, R>, interval: Option<Duration>) -> Result<Self, String> {
        if shared.has_connections() {
            return Err("移交 TCP 驱动前须先断开已有连接".into());
        }
        if interval.is_some_and(|t| t.is_zero())
            || (interval.is_none() && shared.room().has_tasks())
        {
            return Err("有定时任务时需要节拍，指定的间隔须为正".into());
        }
        Ok(Self {
            shared,
            clients: Vec::new(),
            slots: BTreeMap::new(),
            interval,
            last: Instant::now(),
        })
    }

    pub fn shared(&self) -> &Shared<'a, S, R> {
        &self.shared
    }

    pub fn attach(&mut self, player: &str, stream: TcpStream) -> Result<Connection, String> {
        stream.set_nonblocking(true).map_err(|e| e.to_string())?;
        stream.set_nodelay(true).map_err(|e| e.to_string())?;
        let link = self.shared.connect(player)?;
        self.prune();
        self.slots.insert(player.to_owned(), self.clients.len());
        self.clients.push(Client {
            link: link.clone(),
            stream: BufReader::new(stream),
            input: Vec::new(),
            output: None,
            blocked: false,
        });
        Ok(link)
    }

    pub fn disconnect(&mut self, link: &Connection) {
        self.shared.disconnect(link);
        self.prune();
    }

    fn prune(&mut self) {
        let before = self.clients.len();
        self.clients.retain(|c| self.shared.connected(&c.link));
        if before != self.clients.len() {
            self.slots.clear();
            for (i, client) in self.clients.iter().enumerate() {
                self.slots.insert(client.link.player().to_owned(), i);
            }
        }
    }

    /// 整间房只检查一次时钟。失败的拍不提交，仍处理各连接，最后报告时钟错误。
    /// 否则导致广播超额的连接即便关闭，也可能一直收不到它的 EOF。
    pub fn poll(&mut self) -> Result<(), String> {
        // 给上轮未发完的行一次续写机会，避免新一拍先占满队列。
        for client in &mut self.clients {
            client.blocked = false;
            client.flush(&mut self.shared);
        }
        let tick = if self.interval.is_some_and(|t| self.last.elapsed() >= t) {
            self.last = Instant::now();
            let result = self.shared.tick();
            if result.is_ok() {
                for client in &mut self.clients {
                    client.flush(&mut self.shared);
                }
            }
            result
        } else {
            Ok(())
        };
        for i in 0..self.clients.len() {
            let client = &mut self.clients[i];
            if !self.shared.connected(&client.link) {
                continue;
            }
            match client.read() {
                Ok(Some(line)) => {
                    for target in self.shared.receive_queued(&client.link, line)? {
                        if self.shared.connected(&target) {
                            let slot = self.slots[target.player()];
                            self.clients[slot].flush(&mut self.shared);
                        }
                    }
                }
                Err(e) if !retry(&e) => self.shared.disconnect(&client.link),
                _ => {}
            }
        }
        self.prune();
        tick
    }
}

#[test]
fn a_writable_stream_can_drain_many_small_lines_without_a_hidden_count_limit() {
    use crate::Limits;
    use gwu_framework::{Change, Core, Registry, Ruleset, Task};
    use serde_json::Value;

    struct Idle;
    impl Task<(), Value> for Idle {
        fn tick(&self, _: &(), _: u64) -> Result<Change<(), Option<Value>>, String> {
            Ok(Change::reply(None))
        }
    }
    let mut registry = Registry::default();
    registry.register_task("idle", None, || Ok(Idle)).unwrap();
    let core = Core::new("test", vec![]).with_internal_task("idle");
    let room = registry.open(&core, &Ruleset::all(&core), ()).unwrap();
    let mut shared = Shared::new("r", room, Direct, Limits::default()).unwrap();
    // 使用始终可写的流，不假定操作系统的套接字缓冲区能容纳数千行。
    let mut client = Client {
        link: shared.connect("a").unwrap(),
        stream: BufReader::new(io::Cursor::new(Vec::new())),
        input: vec![],
        output: None,
        blocked: false,
    };
    let count = 8193;
    for _ in 0..count {
        shared
            .receive(&client.link, Incoming::parse(br#"{"type":"rooms"}"#))
            .unwrap();
    }
    client.flush(&mut shared);
    assert!(shared.connected(&client.link));
    assert!(shared.pop(&client.link).is_none() && client.output.is_none());
    let mut line = Vec::new();
    gwu_protocol::send(
        &mut line,
        &gwu_protocol::Reply::Rooms {
            rooms: vec!["r".into()],
        },
    )
    .unwrap();
    let bytes = client.stream.into_inner().into_inner();
    assert_eq!(bytes.len(), line.len() * count);
    assert!(bytes.chunks(line.len()).all(|row| row == line));
}

#[test]
fn a_short_write_only_removes_lines_it_touched() {
    let mut queue = ["ab\n", "c\n", "def\n", "g\n"]
        .into_iter()
        .map(|line| Arc::from(line.as_bytes()));
    let mut pending = None;
    for (written, tail, queued) in [(1, "b\n", 3), (1, "\n", 3), (5, "f\n", 1), (2, "", 1)] {
        advance(&mut pending, written, || queue.next().unwrap());
        let rest = pending.as_ref().map(|(line, offset)| &line[*offset..]);
        assert_eq!(rest.unwrap_or_default(), tail.as_bytes());
        assert_eq!(queue.len(), queued);
    }
    assert!(pending.is_none());
}
