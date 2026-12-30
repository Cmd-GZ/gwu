//! 只用本地回环。连接身份由测试宿主在接入时给定，不走房间报文。
use std::{
    io::{BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    time::{Duration, Instant},
};

use gwu_protocol::{Reply, Request, receive, send};
use gwu_roomserver::{Context, Limits, MAX_REQUEST_BYTES, Plan, Routing, TcpRoom};
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use serde_json::{Value, json};

struct Publish(fn(&Context, &str) -> bool);
const OTHERS: Publish = Publish(|ctx, player| player != ctx.actor);

impl Routing<Value> for Publish {
    fn plan(&self, ctx: &Context, _: &Value, _: &Value, result: Value) -> Result<Plan, String> {
        let mut plan = Plan::reply(result.clone());
        for other in ctx.members().filter(|p| (self.0)(ctx, p)) {
            plan.notices.push((other.into(), result.clone()));
        }
        Ok(plan)
    }
}

type Host = TcpRoom<'static, Value, Publish>;
type Client = BufReader<TcpStream>;

fn open(interval: Duration, routing: Publish) -> Result<Host, String> {
    let bundle = Bundle::load(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        None,
        &mut Cache::new(),
    )?;
    let room = bundle.open_shared("coordinates", routing, Limits::default())?;
    TcpRoom::new(room, Some(interval))
}

fn attach(host: &mut Host, id: &str) -> (Client, gwu_roomserver::Connection) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    client.set_nodelay(true).unwrap();
    let link = host.attach(id, listener.accept().unwrap().0).unwrap();
    (BufReader::new(client), link)
}

fn pump(host: &mut Host, mut ready: impl FnMut(&Host) -> bool) {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        host.poll().unwrap();
        if ready(host) {
            return;
        }
        assert!(Instant::now() < until, "房间没有及时推进");
        std::thread::yield_now();
    }
}

fn read(host: &mut Host, client: &mut Client) -> Reply {
    // 小回复在一行内。缓冲器中已解码的下一行无需再等 socket 可读。
    if client.buffer().is_empty() {
        client.get_mut().set_nonblocking(true).unwrap();
        pump(host, |_| {
            matches!(client.get_ref().peek(&mut [0; 1]), Ok(1))
        });
        client.get_mut().set_nonblocking(false).unwrap();
    }
    receive(client).unwrap().unwrap()
}

fn join(host: &mut Host, client: &mut Client) {
    send(
        client.get_mut(),
        &Request::Join {
            room: "coordinates".into(),
        },
    )
    .unwrap();
    assert!(matches!(read(host, client), Reply::Joined { .. }));
}

#[test]
fn two_sockets_share_one_wasm_room_and_retired_input_cannot_follow_a_reconnect()
-> Result<(), String> {
    let mut host = open(Duration::from_secs(60), OTHERS)?;
    let (mut a, old) = attach(&mut host, "alpha");
    let (mut b, b_link) = attach(&mut host, "beta");
    join(&mut host, &mut a);
    join(&mut host, &mut b);
    let set = Request::Submit {
        action: "set".into(),
        payload: json!([2, 9]),
    };
    let swap = Request::Submit {
        action: "run".into(),
        payload: json!("/swap"),
    };
    send(a.get_mut(), &set).unwrap();
    assert!(matches!(
        read(&mut host, &mut a),
        Reply::Accepted { id: 1, .. }
    ));
    assert!(
        matches!(read(&mut host,&mut b),Reply::Notice{id:1,payload,..} if payload==json!([2,9]))
    );
    send(b.get_mut(), &swap).unwrap();
    assert!(
        matches!(read(&mut host,&mut b),Reply::Accepted{id:2,payload,..} if payload==json!([9,2]))
    );
    assert!(matches!(
        read(&mut host, &mut a),
        Reply::Notice { id: 2, .. }
    ));
    // 请求已到旧连接的输入缓冲区，完整接收前宿主为 alpha 换接。
    a.get_mut()
        .write_all(br#"{"type":"submit","action":"run","payload":"/swap"}"#)
        .unwrap();
    host.poll()?;
    let (mut fresh, new) = attach(&mut host, "alpha");
    host.disconnect(&old);
    assert!(!host.shared().connected(&old) && host.shared().connected(&new));
    send(fresh.get_mut(), &swap).unwrap();
    assert!(matches!(
        read(&mut host, &mut fresh),
        Reply::Rejected { .. }
    ));
    join(&mut host, &mut fresh);
    // 两个请求在同一轮之前发出。两端看到相同的全局顺序，回执只发给各自的提交者。
    send(fresh.get_mut(), &swap).unwrap();
    send(b.get_mut(), &swap).unwrap();
    let left = [read(&mut host, &mut fresh), read(&mut host, &mut fresh)];
    let right = [read(&mut host, &mut b), read(&mut host, &mut b)];
    for (i, (l, r)) in left.iter().zip(&right).enumerate() {
        let (
            Reply::Accepted { id, payload, .. },
            Reply::Notice {
                id: n, payload: v, ..
            },
        ) = (if matches!(l, Reply::Accepted { .. }) {
            (l, r)
        } else {
            (r, l)
        })
        else {
            panic!("两端回执错位")
        };
        assert_eq!((*id, *n), (3 + i as u64, 3 + i as u64));
        assert_eq!(payload, v);
    }
    for pair in [left, right] {
        assert_eq!(
            pair.iter()
                .filter(|r| matches!(r, Reply::Accepted { .. }))
                .count(),
            1
        );
    }
    assert_eq!(*host.shared().room().state(), json!([9, 2]));
    drop(b);
    pump(&mut host, |h| !h.shared().connected(&b_link));
    send(fresh.get_mut(), &swap).unwrap();
    assert!(matches!(
        read(&mut host, &mut fresh),
        Reply::Accepted { id: 5, .. }
    ));
    Ok(())
}

#[test]
fn team_private_and_room_delivery_have_distinct_tcp_recipients() -> Result<(), String> {
    // 三名队友和一名裁判。队员写坐标时通知队友，命令结果单发裁判，裁判写坐标时全房通知。
    let routing = Publish(|ctx, peer| match ctx.action {
        "run" => peer == "ref",
        _ if ctx.actor == "ref" => true,
        _ => peer != ctx.actor && peer != "ref",
    });
    let mut host = open(Duration::from_secs(60), routing)?;
    let mut clients = ["a", "b", "c", "ref"].map(|name| {
        let (mut client, _) = attach(&mut host, name);
        join(&mut host, &mut client);
        (name, client)
    });
    for (id, actor, action, input, expected, recipients) in [
        (1, "a", "set", json!([1, 2]), json!([1, 2]), &["b", "c"][..]),
        (2, "a", "run", json!("/swap"), json!([2, 1]), &["ref"][..]),
        (
            3,
            "ref",
            "set",
            json!([3, 4]),
            json!([3, 4]),
            &["a", "b", "c", "ref"][..],
        ),
    ] {
        let (_, sender) = clients.iter_mut().find(|(name, _)| *name == actor).unwrap();
        send(
            sender.get_mut(),
            &Request::Submit {
                action: action.into(),
                payload: input,
            },
        )
        .unwrap();
        assert_eq!(
            read(&mut host, sender),
            Reply::Accepted {
                room: "coordinates".into(),
                id,
                action: action.into(),
                payload: expected.clone(),
            }
        );
        // 已收到提交回执。每条流上的下一次查询排在已发布的通知之后，无须靠超时推断未收到。
        for (name, peer) in &mut clients {
            send(peer.get_mut(), &Request::Rooms).unwrap();
            if recipients.contains(name) {
                assert_eq!(
                    read(&mut host, peer),
                    Reply::Notice {
                        room: "coordinates".into(),
                        id,
                        action: action.into(),
                        payload: expected.clone(),
                    }
                );
            }
            assert!(
                matches!(read(&mut host, peer), Reply::Rooms { .. }),
                "{name} 收到了额外消息"
            );
        }
    }
    Ok(())
}

#[test]
fn idle_and_partial_sockets_share_one_clock_even_after_everyone_leaves() -> Result<(), String> {
    let mut host = open(Duration::from_millis(20), OTHERS)?;
    let (mut a, first) = attach(&mut host, "alpha");
    let (mut b, second) = attach(&mut host, "beta");
    join(&mut host, &mut a);
    join(&mut host, &mut b);
    a.get_mut().write_all(br#"{"type":"submit","#).unwrap();
    let previous = host.shared().room().clock();
    pump(&mut host, |h| h.shared().room().clock() > previous);
    let Reply::Update { tick, payload, .. } = read(&mut host, &mut b) else {
        panic!()
    };
    // 客户端 A 可能更早入房，跳过只投给它的拍。
    loop {
        let Reply::Update {
            tick: n,
            payload: v,
            ..
        } = read(&mut host, &mut a)
        else {
            panic!()
        };
        if n >= tick {
            assert_eq!((n, v), (tick, payload));
            break;
        }
    }
    drop((a, b));
    pump(&mut host, |h| {
        !h.shared().connected(&first) && !h.shared().connected(&second)
    });
    let last = host.shared().room().clock();
    pump(&mut host, |h| h.shared().room().clock() > last);
    Ok(())
}

#[test]
fn overlong_tcp_frame_resynchronizes_at_lf_and_preserves_a_full_crlf_request() -> Result<(), String>
{
    let mut host = open(Duration::from_secs(60), OTHERS)?;
    let (mut client, _) = attach(&mut host, "sender");
    join(&mut host, &mut client);
    // 一条刚刚超长的行和一条恰好达到上限的行连续送入。写端不能阻塞宿主的读取。
    let mut socket = client.get_ref().try_clone().unwrap();
    let writing = std::thread::spawn(move || {
        let line = br#"{"type":"submit","action":"set","payload":[4,5]}"#;
        for bytes in [MAX_REQUEST_BYTES + 1, MAX_REQUEST_BYTES] {
            let mut frame = line.to_vec();
            frame.resize(bytes, b' ');
            frame.extend_from_slice(b"\r\n");
            socket.write_all(&frame).unwrap();
        }
    });
    let response = read(&mut host, &mut client);
    assert!(matches!(response, Reply::Rejected {reason} if reason.contains("超过")));
    assert_eq!(*host.shared().room().state(), json!([0, 0]));
    let response = read(&mut host, &mut client);
    assert!(matches!(response, Reply::Accepted{id:1,payload,..} if payload==json!([4,5])));
    writing.join().unwrap();
    Ok(())
}

#[path = "../support/demo.rs"]
mod demo;

// 四条流的单拍输出能发给一人，广播给两人超过本步限额。每次 poll 都到拍。
fn busy() -> Result<Host, String> {
    let dir = demo::Directory::copy();
    let mut catalog = dir.read("catalog.json");
    demo::select_default(&mut catalog, "motion", "back");
    dir.write("catalog.json", &catalog);
    let mut core = dir.read("core.json");
    core["state"]["initial"] = json!([1, 0]);
    core["actions"] = json!([]);
    core["tasks"] = (0..4)
        .map(|i| {
            json!({
                "stream":format!("s{i}"),"source":{"default":"motion"},"output":"vec2i/v1"
            })
        })
        .collect();
    dir.write("core.json", &core);
    let bundle = Bundle::load(&dir.0, None, &mut Cache::new())?;
    let limits = Limits {
        connections: 2,
        line_bytes: 400,
        batch_bytes: 500,
        backlog_bytes: 1024,
    };
    TcpRoom::new(
        bundle.open_shared("coordinates", OTHERS, limits)?,
        Some(Duration::from_nanos(1)),
    )
}

#[test]
fn failed_tick_still_allows_the_closed_socket_to_leave() -> Result<(), String> {
    let mut host = busy()?;
    let (mut a, first) = attach(&mut host, "a");
    let (mut b, second) = attach(&mut host, "b");
    join(&mut host, &mut a);
    join(&mut host, &mut b);
    let previous = host.shared().room().clock();
    assert!(host.poll().unwrap_err().contains("整步"));
    assert_eq!(host.shared().room().clock(), previous);
    drop(b);
    for _ in 0..100 {
        if !host.shared().connected(&second) {
            break;
        }
        assert!(host.poll().unwrap_err().contains("整步"));
    }
    assert!(!host.shared().connected(&second));
    host.poll()?;
    assert!(host.shared().connected(&first));
    assert_eq!(host.shared().room().clock(), previous + 1);
    Ok(())
}

#[test]
fn writable_socket_can_keep_up_with_more_than_one_event_per_poll() -> Result<(), String> {
    let mut host = busy()?;
    let (mut a, link) = attach(&mut host, "a");
    join(&mut host, &mut a);
    let previous = host.shared().room().clock();
    for _ in 0..12 {
        host.poll()?;
    }
    assert!(host.shared().connected(&link));
    for tick in previous + 1..=previous + 12 {
        let positions = [[0, -1], [-1, 0], [0, 1], [1, 0]];
        for (i, expected) in positions.into_iter().enumerate() {
            let Reply::Update {
                tick: n,
                stream,
                payload,
                ..
            } = receive(&mut a).unwrap().unwrap()
            else {
                panic!()
            };
            assert_eq!((n, stream), (tick, format!("s{i}")));
            assert_eq!(payload, json!(expected));
        }
    }
    Ok(())
}
