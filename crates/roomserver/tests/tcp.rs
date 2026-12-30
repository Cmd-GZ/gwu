//! 本机回环，按实际 JSON 行大小收紧队列。定时事件与玩家提交分别计费。
use std::{
    io::{BufReader, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

use gwu_framework::{Change, Core, Interface, Module, Registry, Route, Ruleset, Task};
use gwu_protocol::{Reply, receive, send};
use gwu_roomserver::{Connection, Context, Incoming, Limits, Plan, Routing, Shared, TcpRoom};
use serde_json::{Value, json};

type Host = TcpRoom<'static, u64, Echo>;
const JOIN: &[u8] = b"{\"type\":\"join\",\"room\":\"r\"}\n";
const PERIOD: Duration = Duration::from_millis(1);
const TIMEOUT: Duration = Duration::from_secs(3);

struct Echo;

impl Module<u64, Value> for Echo {
    fn apply(&self, n: &u64, input: Value) -> Result<Change<u64, Value>, String> {
        Ok(Change::replace(n + 1, input))
    }
}

impl Task<u64, Value> for Echo {
    fn tick(&self, _: &u64, tick: u64) -> Result<Change<u64, Option<Value>>, String> {
        // 第 1 拍加入，第 2、3 拍发布，随后静默，允许限次写出的实现续写。
        Ok(Change::reply((2..=3).contains(&tick).then(|| json!(""))))
    }
}

impl Routing<u64> for Echo {
    fn plan(&self, ctx: &Context, _: &u64, _: &u64, result: Value) -> Result<Plan, String> {
        // 多人测试提交一个长度，发送者只收小回执，其他人接收指定大小的通知。
        let mut plan = Plan::reply(result);
        for peer in ctx.members().filter(|id| *id != ctx.actor) {
            let bytes = plan.reply.as_u64().unwrap() as usize;
            plan.notices.push((peer.into(), json!("x".repeat(bytes))));
        }
        Ok(plan)
    }
}

fn room(streams: usize, peers: usize, cap: usize, spare: usize) -> Shared<'static, u64, Echo> {
    let mut registry = Registry::default();
    let fmt = Interface::new("v", "v");
    registry.register("e", fmt.clone(), || Ok(Echo)).unwrap();
    registry.register_task("t", "v", || Ok(Echo)).unwrap();
    let mut core = Core::new("c", vec![Route::new("e", "e", fmt)]);
    for i in 0..streams {
        core = core.with_task(&format!("s{i}"), "t", "v");
    }
    let room = registry.open(&core, &Ruleset::all(&core), 0).unwrap();
    let limits = Limits {
        connections: peers,
        line_bytes: cap,
        batch_bytes: cap * peers,
        backlog_bytes: cap + spare,
    };
    Shared::new("r", room, Echo, limits).unwrap()
}

fn step(host: &mut Host) {
    // 只约束最短间隔。poll 每轮至多一拍，调度延迟不会多推进。
    let before = host.shared().room().clock();
    thread::sleep(PERIOD);
    host.poll().unwrap();
    assert_eq!(host.shared().room().clock(), before + 1);
}

struct Peer {
    link: Connection,
    reader: BufReader<TcpStream>,
    probe: TcpStream,
}

impl Peer {
    fn join(host: &mut Host, player: &str) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client.set_read_timeout(Some(TIMEOUT)).unwrap();
        let probe = listener.accept().unwrap().0;
        let link = host.attach(player, probe.try_clone().unwrap()).unwrap();
        let mut peer = Self {
            link,
            reader: BufReader::new(client),
            probe,
        };
        peer.send(JOIN);
        if host.shared().room().has_tasks() {
            step(host);
        } else {
            host.poll().unwrap();
        }
        assert!(matches!(peer.read(), Reply::Joined { .. }));
        assert!(peer.reader.buffer().is_empty() && host.shared().connected(&peer.link));
        peer
    }

    // 确认完整行已到达服务端，再让宿主推进。副本只窥读，不消费输入。
    fn send(&mut self, line: &[u8]) {
        self.reader.get_mut().write_all(line).unwrap();
        let until = Instant::now() + TIMEOUT;
        let mut buf = vec![0; line.len()];
        while !matches!(self.probe.peek(&mut buf), Ok(n) if n == line.len()) {
            assert!(Instant::now() < until, "未收到完整请求行");
            thread::yield_now();
        }
        assert_eq!(buf, line);
    }

    fn submit(&mut self, payload: Value) {
        let request = json!({"type":"submit","action":"e","payload":payload});
        self.send(format!("{request}\n").as_bytes());
    }

    fn read(&mut self) -> Reply {
        receive(&mut self.reader).unwrap().unwrap()
    }
}

fn update(tick: u64, i: usize) -> Reply {
    Reply::Update {
        room: "r".into(),
        tick,
        stream: format!("s{i}"),
        payload: json!(""),
    }
}

fn bytes(reply: &Reply) -> usize {
    let mut line = vec![];
    send(&mut line, reply).unwrap();
    line.len()
}

#[test]
fn writable_socket_survives_a_tick_and_submit_in_one_poll() {
    let payload = json!("a".repeat(150));
    let receipt = Reply::Accepted {
        room: "r".into(),
        id: 1,
        action: "e".into(),
        payload: payload.clone(),
    };
    let event = update(2, 0);
    let (a, b) = (bytes(&event), bytes(&receipt));
    assert!(a <= 256 && b <= 256 && a + b > 256);
    // 对照组多留恰好容纳两批的空间，单行和整步上限不变。
    for spare in [a + b - 256, 0] {
        let mut host = TcpRoom::new(room(1, 1, 256, spare), Some(PERIOD)).unwrap();
        let mut peer = Peer::join(&mut host, "a");
        peer.submit(payload.clone());
        step(&mut host);
        assert_eq!(*host.shared().room().state(), 1);
        assert!(host.shared().connected(&peer.link));
        assert_eq!(peer.read(), event);
        assert_eq!(peer.read(), receipt);
    }
}

#[test]
fn writable_socket_survives_two_full_ticks_of_65_events() {
    let batch = |tick| (0..65).map(|i| bytes(&update(tick, i))).sum::<usize>();
    let cap = batch(2);
    assert_eq!(cap, batch(3));
    // 对照组仅多留第 65 行的空间。允许下一轮再发完这一行。
    for spare in [bytes(&update(2, 64)), 0] {
        let mut host = TcpRoom::new(room(65, 1, cap, spare), Some(PERIOD)).unwrap();
        let mut peer = Peer::join(&mut host, "a");
        step(&mut host);
        for i in 0..64 {
            assert_eq!(peer.read(), update(2, i));
        }
        step(&mut host);
        assert!(host.shared().connected(&peer.link));
        step(&mut host);
        assert_eq!(peer.read(), update(2, 64));
        for i in 0..65 {
            assert_eq!(peer.read(), update(3, i));
        }
    }
}

#[test]
fn each_submitter_gives_the_same_observer_a_write_opportunity() {
    let mut host = TcpRoom::new(room(0, 3, 256, 0), None).unwrap();
    let mut a = Peer::join(&mut host, "a");
    let mut b = Peer::join(&mut host, "b");
    let mut observer = Peer::join(&mut host, "c");
    a.submit(json!(150));
    b.submit(json!(151));
    host.poll().unwrap();
    assert_eq!(*host.shared().room().state(), 2);
    assert!(host.shared().connected(&observer.link));
    assert!(matches!(a.read(), Reply::Accepted { id: 1, .. }));
    assert!(matches!(b.read(), Reply::Notice { id: 1, .. }));
    assert!(matches!(b.read(), Reply::Accepted { id: 2, .. }));
    assert!(matches!(a.read(), Reply::Notice { id: 2, .. }));
    for id in 1..=2 {
        assert!(matches!(observer.read(), Reply::Notice { id: n, .. } if n == id));
    }
}

#[test]
fn a_nonreading_socket_is_dropped_without_undoing_the_senders_commit() {
    const SIZE: usize = 128 * 1024;
    let mut host = TcpRoom::new(room(0, 2, SIZE + 128, 0), None).unwrap();
    let slow = Peer::join(&mut host, "slow");
    let mut sender = Peer::join(&mut host, "sender");
    drop(slow.probe);
    // 让实际 TCP 缓冲区填满，不假定短写或 WouldBlock 发生在哪一次投递。
    for id in 1..=256 {
        sender.submit(json!(SIZE));
        host.poll().unwrap();
        assert!(matches!(sender.read(), Reply::Accepted { id: n, .. } if n == id));
        if !host.shared().connected(&slow.link) {
            assert_eq!(*host.shared().room().state(), id);
            sender.submit(json!(1));
            host.poll().unwrap();
            assert!(matches!(sender.read(), Reply::Accepted { id: n, .. } if n == id + 1));
            return;
        }
    }
    panic!("停止读取后连续投递 32 MiB 仍未观察到背压");
}

#[test]
fn tcp_takeover_requires_all_previous_connections_to_be_detached() {
    for detach in [true, false] {
        let mut shared = room(0, 1, 256, 0);
        let old = shared.connect("a").unwrap();
        shared.receive(&old, Incoming::parse(JOIN)).unwrap();
        assert!(shared.pop(&old).is_some() && shared.pop(&old).is_none());
        if detach {
            shared.disconnect(&old);
        }
        drop(old);
        let host = TcpRoom::new(shared, None);
        if detach {
            Peer::join(&mut host.unwrap(), "b");
        } else {
            assert!(matches!(host, Err(e) if e.contains("已有连接")));
        }
    }
}
