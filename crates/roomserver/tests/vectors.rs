//! 设计总览的通用性判据。宿主推进时钟，向量模块每步逆时针旋转 90°。

use gwu_framework::{Change, Core, Interface, Module, Registry, Route, Ruleset, Task};
use gwu_protocol::{Offer, Reply, Stream};
use gwu_roomserver::Session;
use serde_json::{Value, json};

type Vector = [f64; 2];
type Step = Change<Vector, Value>;
const VECTOR: &str = "vec2/v1";

fn replace(next: Vector) -> Step {
    Change::replace(next, json!(next))
}

struct Rotor;

impl Module<Vector, Value> for Rotor {
    fn apply(&self, _: &Vector, payload: Value) -> Result<Step, String> {
        serde_json::from_value(payload)
            .map(replace)
            .map_err(|e| e.to_string())
    }

    fn metadata(&self, state: &Vector) -> Option<Value> {
        Some(json!(state))
    }
}

struct Rotate;

impl Task<Vector, Value> for Rotate {
    fn tick(&self, &[x, y]: &Vector, _: u64) -> Result<Change<Vector, Option<Value>>, String> {
        let next = [-y, x];
        Ok(Change::replace(next, Some(json!(next))))
    }
}

fn rotor() -> (Registry<'static, Vector, Value>, Route) {
    let mut modules = Registry::default();
    modules
        .register(
            "rotor",
            Interface::new(VECTOR, VECTOR).with_preview(),
            || Ok(Rotor),
        )
        .unwrap();
    modules
        .register_task("rotate", VECTOR, || Ok(Rotate))
        .unwrap();
    (
        modules,
        Route::new("set", "rotor", Interface::new(VECTOR, VECTOR)),
    )
}

fn rotating(routes: Vec<Route>) -> Core {
    Core::new("rotation", routes).with_task("position", "rotate", VECTOR)
}

fn join(session: &mut Session<'_, Vector>, name: &str) -> Reply {
    let request = json!({"type":"join", "room":name});
    session.exchange(&serde_json::to_vec(&request).unwrap())
}

fn description(name: &str, editable: Option<Vector>) -> Reply {
    let actions = editable.map(|state| Offer {
        id: "set".into(),
        input: VECTOR.into(),
        output: VECTOR.into(),
        preview: false,
        meta: json!(state),
    });
    Reply::Joined {
        room: name.into(),
        actions: actions.into_iter().collect(),
        streams: vec![Stream {
            id: "position".into(),
            output: VECTOR.into(),
        }],
    }
}

fn advance(session: &mut Session<'_, Vector>, room: &str, tick: u64, expected: Vector) {
    assert_eq!(
        session.tick().unwrap(),
        [Reply::Update {
            room: room.into(),
            tick,
            stream: "position".into(),
            payload: json!(expected),
        }]
    );
}

#[test]
fn the_same_rotation_can_run_without_announcing_or_sending_a_stream() {
    let (modules, route) = rotor();
    let core = Core::new("silent", vec![route]).with_internal_task("rotate");
    let room = modules
        .open(&core, &Ruleset::all(&core), [2.0, 3.0])
        .unwrap();
    let mut session = Session::new("r", room).unwrap();
    assert!(session.room().has_tasks());
    // 没有公开流也不能让阻塞式管道把房间时钟暂停。
    assert_eq!(
        session.serve(&b""[..], Vec::new()).unwrap_err().kind(),
        std::io::ErrorKind::InvalidInput
    );
    assert!(matches!(join(&mut session, "r"), Reply::Joined {streams, ..} if streams.is_empty()));
    assert!(session.tick().unwrap().is_empty());
    assert_eq!(session.room().state(), &[-3.0, 2.0]);
    assert_eq!(session.room().clock(), 1);
}

const SET: &[u8] = br#"{"type":"submit","action":"set","payload":[2,3]}"#;

#[test]
fn vector_only_rooms_keep_ticking_independently_across_disconnects() {
    let (modules, route) = rotor();
    let core = rotating(vec![route]);
    let open = |name: &str| {
        let room = modules
            .open(&core, &Ruleset::only(&["set"]), [0.0, 0.0])
            .unwrap();
        Session::new(name, room).unwrap()
    };
    let (mut a, mut b) = (open("A"), open("B"));
    assert_eq!(join(&mut a, "A"), description("A", Some([0., 0.])));
    assert_eq!(join(&mut b, "B"), description("B", Some([0., 0.])));
    assert!(matches!(
        b.exchange(br#"{"type":"submit","action":"set","payload":[5,-1]}"#),
        Reply::Accepted { id: 1, .. }
    ));
    for invalid in [
        br#"{"type":"tick"}"#.as_slice(),
        br#"{"type":"preview","action":"set","payload":[1,2]}"#,
        br#"{"type":"submit","action":"set","payload":[1,2,3]}"#,
        br#"{"type":"submit","action":"rotor","payload":[1,2]}"#,
        br#"{"type":"submit","action":"rotate","payload":[1,2]}"#,
        br#"{"type":"submit","action":"position","payload":[1,2]}"#,
    ] {
        assert!(
            matches!(a.exchange(invalid), Reply::Rejected { .. }),
            "应拒绝请求 {}",
            String::from_utf8_lossy(invalid)
        );
    }
    assert!(matches!(a.exchange(SET), Reply::Accepted { id: 1, .. }));
    assert!(matches!(
        a.exchange(br#"{"type":"submit","action":"set","payload":[1,"x"]}"#),
        Reply::Rejected { .. }
    ));
    advance(&mut a, "A", 1, [-3.0, 2.0]);

    // 关闭所有动作后只剩更新流。非法规则不能重新开放 set 或将流变成动作。
    assert_eq!(
        a.set_rules(&Ruleset::only(&[])).unwrap(),
        Some(description("A", None))
    );
    assert!(a.set_rules(&Ruleset::only(&["set", "position"])).is_err());
    assert!(matches!(a.exchange(SET), Reply::Rejected { .. }));
    advance(&mut a, "A", 2, [-2.0, -3.0]);
    assert_eq!(
        a.set_rules(&Ruleset::only(&["set"])).unwrap(),
        Some(description("A", Some([-2., -3.])))
    );

    a.disconnect();
    assert!(matches!(a.exchange(SET), Reply::Rejected { .. }));
    assert!(a.tick().unwrap().is_empty());
    advance(&mut b, "B", 1, [1.0, 5.0]);
    assert_eq!(join(&mut a, "A"), description("A", Some([3., -2.])));
    advance(&mut a, "A", 4, [2.0, 3.0]);
    assert!(matches!(a.exchange(SET), Reply::Accepted { id: 2, .. }));
}

#[test]
fn adding_a_command_shares_state_and_ids_but_preview_does_not_commit() {
    struct Command;
    impl Module<Vector, Value> for Command {
        fn apply(&self, &[x, y]: &Vector, payload: Value) -> Result<Step, String> {
            match payload.as_str() {
                Some("/swap") => Ok(replace([y, x])),
                _ => Err("未知命令".into()),
            }
        }
    }

    // 提取后，命令只算出目标向量。写入职责直接复用已有的设置模块。
    struct Swap;
    impl Module<Vector, Value> for Swap {
        fn apply(&self, &[x, y]: &Vector, payload: Value) -> Result<Step, String> {
            match payload.as_str() {
                Some("/swap") => Ok(Change::reply(json!([y, x]))),
                _ => Err("未知命令".into()),
            }
        }
    }

    let (mut modules, set) = rotor();
    let interface = Interface::new("command/v1", VECTOR).with_preview();
    modules
        .register("commands", interface.clone(), || Ok(Command))
        .unwrap();
    modules
        .register("swap", interface.clone(), || Ok(Swap))
        .unwrap();
    let mut descriptions = Vec::new();
    for command in [
        Route::new("run", "commands", interface.clone()),
        Route::new("run", "swap", interface).then("rotor"),
    ] {
        let core = rotating(vec![set.clone(), command]);
        let room = modules
            .open(&core, &Ruleset::all(&core), [0.0, 0.0])
            .unwrap();
        let mut session = Session::new("C", room).unwrap();
        descriptions.push(join(&mut session, "C"));
        let Reply::Joined { actions, .. } = descriptions.last().unwrap() else {
            panic!("无法加入扩展房间")
        };
        assert!(
            actions
                .iter()
                .any(|a| a.id == "run" && a.input == "command/v1" && a.preview)
        );
        assert!(matches!(
            session.exchange(SET),
            Reply::Accepted { id: 1, .. }
        ));
        assert_eq!(
            session.exchange(br#"{"type":"preview","action":"run","payload":"/swap"}"#),
            Reply::Preview {
                action: "run".into(),
                payload: json!([3.0, 2.0])
            }
        );
        advance(&mut session, "C", 1, [-3.0, 2.0]);
        assert!(matches!(
            session.exchange(br#"{"type":"submit","action":"swap","payload":"/swap"}"#),
            Reply::Rejected { .. }
        ));
        assert_eq!(
            session.exchange(br#"{"type":"submit","action":"run","payload":"/bad"}"#),
            Reply::Rejected {
                reason: "未知命令".into()
            }
        );
        assert_eq!(
            session.exchange(br#"{"type":"submit","action":"run","payload":"/swap"}"#),
            Reply::Accepted {
                room: "C".into(),
                id: 2,
                action: "run".into(),
                payload: json!([2.0, -3.0])
            }
        );
        advance(&mut session, "C", 2, [3.0, 2.0]);
    }
    assert_eq!(descriptions[0], descriptions[1]);
}

#[test]
fn overlong_requests_are_rejected_once_without_consuming_the_next_line() {
    use gwu_roomserver::MAX_REQUEST_BYTES;
    use std::io::BufReader;

    let (modules, route) = rotor();
    let core = Core::new("coordinates", vec![route]);
    let room = modules.open(&core, &Ruleset::all(&core), [0., 0.]).unwrap();
    let mut session = Session::new("lab", room).unwrap();
    let padded = |size| {
        let mut line = SET.to_vec();
        line.resize(size, b' ');
        line
    };
    let exact = padded(MAX_REQUEST_BYTES);
    let extra = padded(MAX_REQUEST_BYTES + 1);
    let mut input = b"{\"type\":\"join\",\"room\":\"lab\"}\n".to_vec();
    for (line, eol) in [
        (extra.as_slice(), "\r\n"),
        (&exact, "\r\n"),
        (&padded(3 * MAX_REQUEST_BYTES), "\n"),
        (&exact, "\n"),
        (&extra, "\n"),
        (SET, ""),
    ] {
        input.extend_from_slice(line);
        input.extend_from_slice(eol.as_bytes());
    }
    let mut output = Vec::new();
    session
        .serve(BufReader::with_capacity(127, input.as_slice()), &mut output)
        .unwrap();
    let mut responses = output.as_slice();
    let mut next = || gwu_protocol::receive::<Reply>(&mut responses).unwrap();
    assert!(matches!(next(), Some(Reply::Joined { .. })));
    for expected in 1..=3 {
        assert!(matches!(next(), Some(Reply::Rejected { reason }) if reason.contains("超过")));
        assert!(matches!(next(), Some(Reply::Accepted { id, .. }) if id == expected));
    }
    assert!(next().is_none());

    // 进程内直接提交与管道使用相同上限。EOF 后可重新加入。
    join(&mut session, "lab");
    assert!(matches!(session.exchange(&extra), Reply::Rejected { .. }));
    assert!(matches!(
        session.exchange(&exact),
        Reply::Accepted { id: 4, .. }
    ));
}

#[test]
fn a_timed_room_rejects_an_incompatible_driver_before_consuming_input() {
    use std::{io::ErrorKind, sync::mpsc, time::Duration};

    let (modules, route) = rotor();
    let room = modules
        .open(&rotating(vec![route]), &Ruleset::only(&["set"]), [0., 0.])
        .unwrap();
    let mut session = Session::new("lab", room).unwrap();
    let mut input = SET;
    let err = session.serve(&mut input, std::io::sink()).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    assert_eq!(input, SET);

    let (sender, queue) = mpsc::channel();
    sender.send(SET.to_vec()).unwrap();
    drop(sender);
    assert!(session.drive(Duration::ZERO, &queue, |_| Ok(())).is_err());
    assert_eq!(queue.try_recv().unwrap(), SET);
    assert_eq!(session.room().clock(), 0);
}

#[test]
fn delivery_failure_detaches_the_connection_but_preserves_the_commit() {
    use std::{sync::mpsc, time::Duration};

    let (modules, route) = rotor();
    let room = modules
        .open(&rotating(vec![route]), &Ruleset::only(&["set"]), [0., 0.])
        .unwrap();
    let mut session = Session::new("lab", room).unwrap();
    join(&mut session, "lab");
    let (sender, queue) = mpsc::channel();
    sender.send(SET.to_vec()).unwrap();
    drop(sender);
    let result = session.drive(Duration::from_secs(60), &queue, |reply| {
        assert!(matches!(reply, Reply::Accepted { id: 1, .. }));
        Err("输出已关闭".into())
    });
    assert_eq!(result.unwrap_err(), "输出已关闭");
    assert!(matches!(session.exchange(SET), Reply::Rejected { .. }));
    assert_eq!(session.room().state(), &[2., 3.]);
    join(&mut session, "lab");
    assert!(matches!(
        session.exchange(SET),
        Reply::Accepted { id: 2, .. }
    ));
}

#[test]
fn host_emits_updates_while_the_input_channel_is_silent() {
    use std::{
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    let (input, requests) = mpsc::channel();
    let (output, replies) = mpsc::channel();
    let (done, finished) = mpsc::channel();
    let worker = thread::spawn(move || {
        let (modules, route) = rotor();
        let room = modules
            .open(&rotating(vec![route]), &Ruleset::only(&["set"]), [0., 0.])
            .unwrap();
        let mut session = Session::new("lab", room).unwrap();
        session
            .drive(Duration::from_millis(5), &requests, |reply| {
                output.send(reply).map_err(|e| e.to_string())
            })
            .unwrap();
        assert!(matches!(session.exchange(SET), Reply::Rejected { .. }));
        done.send(()).unwrap();
    });
    // 唯一一次输入。连接保持打开，既不轮询房间，也不发送时钟请求。
    input
        .send(br#"{"type":"join","room":"lab"}"#.to_vec())
        .unwrap();
    input.send(SET.to_vec()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let remaining = || {
        deadline
            .checked_duration_since(Instant::now())
            .expect("等待宿主超时")
    };
    let receive = || replies.recv_timeout(remaining()).unwrap();
    assert_eq!(receive(), description("lab", Some([0., 0.])));
    // 忽略入房和首次提交之间可能已产生的帧。
    let mut reply = receive();
    while matches!(reply, Reply::Update { .. }) {
        reply = receive();
    }
    assert!(matches!(reply, Reply::Accepted { id: 1, .. }));
    let mut previous = None;
    for expected in [[-3., 2.], [-2., -3.], [3., -2.]] {
        let Reply::Update { tick, payload, .. } = receive() else {
            panic!("应收到主动更新")
        };
        if let Some(n) = previous {
            assert_eq!(tick, n + 1);
        }
        previous = Some(tick);
        assert_eq!(payload, json!(expected));
    }
    drop(input);
    finished.recv_timeout(remaining()).unwrap();
    worker.join().unwrap();
}
