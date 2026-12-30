//! 发送计划、规则刷新和定时事件在提交前计费。发送后的积压只关闭慢连接。
use gwu_framework::{Change, Core, Interface, Module, Registry, Route, Ruleset, Task};
use gwu_protocol::{Reply, Request, decode};
use gwu_roomserver::{Connection, Context, Incoming, Limits, Plan, Routing, Session, Shared};
use serde_json::{Value, json};

struct Echo;

impl Module<u64, Value> for Echo {
    fn apply(&self, n: &u64, input: Value) -> Result<Change<u64, Value>, String> {
        if input == "error" {
            return Err("e".repeat(1024));
        }
        let next = if input == "refresh" || input == "grow" {
            1000
        } else {
            n + 1
        };
        let reply = if input == "deep" {
            (0..130).fold(Value::Null, |v, _| Value::Array(vec![v]))
        } else {
            input
        };
        Ok(Change::replace(next, reply))
    }

    fn metadata(&self, n: &u64) -> Option<Value> {
        Some(json!("m".repeat(*n as usize)))
    }
}

impl Task<u64, Value> for Echo {
    fn tick(&self, n: &u64, _: u64) -> Result<Change<u64, Option<Value>>, String> {
        Ok(Change::replace(n + 1, Some(json!("t".repeat(240)))))
    }
}

impl Routing<u64> for Echo {
    fn authorize(
        &self,
        _: &Context,
        _: &u64,
        _: &u64,
        result: &Value,
    ) -> Result<Option<Ruleset<Value>>, String> {
        Ok((result == "refresh").then(|| Ruleset::only(&["echo"])))
    }

    fn plan(&self, ctx: &Context, _: &u64, _: &u64, result: Value) -> Result<Plan, String> {
        let mut plan = Plan::reply(Value::Null);
        match result.as_str() {
            Some("reply") => plan.reply = json!("r".repeat(1024)),
            Some("refresh") => (),
            Some("bad") => {
                plan.notices = vec![("a".into(), json!(1)), ("offline".into(), json!(2))]
            }
            Some("duplicate") => plan.notices = vec![("a".into(), json!(1)); 2],
            Some("offline") => plan.require_enqueue.push("offline".into()),
            Some("unaddressed") => plan.require_enqueue.push("b".into()),
            _ => {
                plan.notices = ctx
                    .members()
                    .map(|p| (p.to_owned(), result.clone()))
                    .collect()
            }
        };
        Ok(plan)
    }
}

type Host = Shared<'static, u64, Echo>;

fn room() -> Result<gwu_framework::Room<'static, u64, Value>, String> {
    let mut registry = Registry::default();
    let interface = Interface::new("v1", "v1").with_preview();
    registry.register("echo", interface.clone(), || Ok(Echo))?;
    registry.register_task("tick", "v1", || Ok(Echo))?;
    let core = Core::new("test", vec![Route::new("echo", "echo", interface)])
        .with_task("time", "tick", "v1");
    registry.open(&core, &Ruleset::all(&core), 0)
}

fn make(limits: Limits) -> Result<Host, String> {
    Shared::new("r", room()?, Echo, limits)
}

fn small() -> Limits {
    Limits {
        connections: 3,
        line_bytes: 512,
        batch_bytes: 550,
        backlog_bytes: 640,
    }
}

fn join(host: &mut Host, id: &str) -> Connection {
    let c = host.connect(id).unwrap();
    host.receive(&c, Incoming::parse(br#"{"type":"join","room":"r"}"#))
        .unwrap();
    assert!(matches!(read(host, &c), Reply::Joined { .. }));
    c
}

fn read(host: &mut Host, c: &Connection) -> Reply {
    decode(&host.pop(c).unwrap()).unwrap()
}

fn submit(host: &mut Host, c: &Connection, payload: &str) -> Reply {
    let line = json!({"type":"submit","action":"echo","payload":payload});
    host.receive(c, Incoming::parse(line.to_string().as_bytes()))
        .unwrap();
    read(host, c)
}

#[test]
fn malformed_or_oversized_output_discards_the_entire_transaction() {
    let mut host = make(small()).unwrap();
    let a = join(&mut host, "a");
    let b = join(&mut host, "b");
    let before = host.room().offers();
    for (payload, why) in [
        ("reply", "单条"),
        ("refresh", "单条"),
        ("grow", "单条"),
        ("bad", "未加入"),
        ("duplicate", "重复"),
        ("offline", "未加入"),
        ("unaddressed", "未向"),
        ("deep", "无法读回"),
        (&"x".repeat(220), "整步"),
        ("error", "过长"),
    ] {
        let reply = submit(&mut host, &a, payload);
        assert!(
            matches!(&reply,Reply::Rejected{reason} if reason.contains(why)),
            "{reply:?}"
        );
        assert!(host.pop(&a).is_none() && host.pop(&b).is_none());
        assert_eq!(*host.room().state(), 0);
        assert_eq!(host.room().offers(), before);
    }
    assert!(matches!(
        submit(&mut host, &a, "ok"),
        Reply::Accepted { id: 1, .. }
    ));
    for c in [&a, &b] {
        assert!(matches!(read(&mut host, c), Reply::Notice { id: 1, .. }));
    }
}

#[test]
fn only_actual_recipients_make_a_tick_subject_to_event_size_limits() -> Result<(), String> {
    let mut host = make(Limits {
        line_bytes: 256,
        ..small()
    })?;
    // 清单能发，更新消息过大。无接收者时状态和时钟仍应演化。
    host.tick()?;
    let a = host.connect("a")?;
    host.tick()?;
    assert!(host.pop(&a).is_none());
    host.receive(&a, Incoming::parse(br#"{"type":"join","room":"r"}"#))?;
    let Reply::Joined { actions, .. } = read(&mut host, &a) else {
        panic!()
    };
    assert_eq!(actions[0].meta, "mm");
    assert!(host.tick().unwrap_err().contains("单条"));
    assert!(host.pop(&a).is_none());
    assert_eq!((host.room().clock(), *host.room().state()), (2, 2));
    host.disconnect(&a);
    host.tick()?;
    assert_eq!((host.room().clock(), *host.room().state()), (3, 3));
    Ok(())
}

#[test]
fn revealing_an_invalid_public_format_rejects_the_whole_rule_change() -> Result<(), String> {
    struct Gate;
    impl Routing<u64> for Gate {
        fn public_formats(
            &self,
            action: &str,
            input: String,
            output: String,
        ) -> Result<(String, String), String> {
            match action {
                "missing" => Err("缺少对应格式".into()),
                "empty" => Ok((input, " ".into())),
                _ => Ok((input, output)),
            }
        }
        fn authorize(
            &self,
            _: &Context,
            _: &u64,
            _: &u64,
            result: &Value,
        ) -> Result<Option<Ruleset<Value>>, String> {
            Ok(result.as_str().map(|action| Ruleset::only(&[action])))
        }
    }
    let mut registry = Registry::default();
    let fmt = Interface::new("v1", "v1").with_preview();
    registry.register("echo", fmt.clone(), || Ok(Echo))?;
    let core = Core::new(
        "gate",
        ["enable", "empty", "missing"]
            .map(|id| Route::new(id, "echo", fmt.clone()))
            .into(),
    );
    let open = |rules: &Ruleset<Value>| {
        Shared::new(
            "r",
            registry.open(&core, rules, 0)?,
            Gate,
            Limits::default(),
        )
    };
    assert!(open(&Ruleset::all(&core)).is_err());
    let mut host = open(&Ruleset::only(&["enable"]))?;
    let a = host.connect("a")?;
    host.receive(&a, Incoming::parse(br#"{"type":"join","room":"r"}"#))?;
    host.pop(&a).unwrap();
    for action in ["empty", "missing"] {
        for kind in ["preview", "submit"] {
            let msg = json!({"type":kind,"action":"enable","payload":action});
            host.receive(&a, Incoming::parse(msg.to_string().as_bytes()))?;
            let reply: Reply = decode(&host.pop(&a).unwrap()).unwrap();
            assert!(matches!(reply,Reply::Rejected{reason} if reason.contains(action)));
            assert!(host.pop(&a).is_none());
            assert_eq!(*host.room().state(), 0);
        }
    }
    host.receive(
        &a,
        Incoming::parse(br#"{"type":"submit","action":"enable","payload":null}"#),
    )?;
    assert!(matches!(
        decode::<Reply>(&host.pop(&a).unwrap()).unwrap(),
        Reply::Accepted { id: 1, .. }
    ));
    Ok(())
}

#[test]
fn an_idle_room_must_remain_joinable_when_its_metadata_grows() {
    let mut host = make(small()).unwrap();
    for _ in 0..512 {
        if let Err(reason) = host.tick() {
            assert!(reason.contains("单条"), "{reason}");
            break;
        }
    }
    let n = *host.room().state();
    assert!(n > 0 && n < 512, "{n}");
    assert_eq!(host.room().clock(), n);
    let a = join(&mut host, "a");
    assert!(host.tick().is_err());
    assert!(host.pop(&a).is_none());
}

#[test]
fn a_session_must_not_commit_a_reply_the_client_cannot_decode() -> Result<(), String> {
    let mut session = Session::new("r", room()?)?;
    session.handle(Request::Join { room: "r".into() })?;
    let submit = |msg| Request::Submit {
        action: "echo".into(),
        payload: json!(msg),
    };
    assert!(session.handle(submit("deep")).is_err());
    assert_eq!(*session.room().state(), 0);
    assert!(matches!(
        session.handle(submit("ok"))?,
        Reply::Accepted { id: 1, .. }
    ));
    Ok(())
}

#[test]
fn failed_broadcast_preserves_clock_and_no_one_receives_a_partial_tick() {
    let mut host = make(small()).unwrap();
    let a = join(&mut host, "a");
    let b = join(&mut host, "b");
    assert!(host.tick().unwrap_err().contains("整步"));
    assert_eq!((host.room().clock(), *host.room().state()), (0, 0));
    assert!(host.pop(&a).is_none() && host.pop(&b).is_none());
    host.disconnect(&b);
    host.tick().unwrap();
    assert!(matches!(read(&mut host, &a), Reply::Update { tick: 1, .. }));
}

#[test]
fn slow_reader_is_dropped_without_undoing_commits_or_disturbing_the_others() {
    let mut host = make(small()).unwrap();
    let a = join(&mut host, "a");
    let slow = join(&mut host, "slow");
    let old = join(&mut host, "b");
    assert!(host.connect("over").is_err());
    let b = join(&mut host, "b");
    assert!(!host.connected(&old));
    for i in 1..=12 {
        assert!(matches!(submit(&mut host,&a,"queued"),Reply::Accepted{id,..} if id==i));
        for c in [&a, &b] {
            assert!(matches!(read(&mut host,c),Reply::Notice{id,..} if id==i));
        }
    }
    assert!(!host.connected(&slow));
    assert!(host.pop(&slow).is_none());
    let fresh = join(&mut host, "slow");
    assert!(host.pop(&fresh).is_none());
    assert_eq!(*host.room().state(), 12);
}

#[test]
fn a_single_batch_must_fit_each_recipient_even_with_an_empty_queue() {
    let limits = Limits {
        line_bytes: 256,
        batch_bytes: 1024,
        backlog_bytes: 256,
        connections: 2,
    };
    let mut host = make(limits).unwrap();
    let a = join(&mut host, "a");
    // 一条回执与一条通知各自都能装下，但两条不能一起放进 a 的空队列。
    let reply = submit(&mut host, &a, &"v".repeat(150));
    assert!(
        matches!(reply,Reply::Rejected{ref reason} if reason.contains("队列")),
        "{reply:?}"
    );
    assert!(host.connected(&a));
    assert_eq!(*host.room().state(), 0);
    assert!(matches!(
        submit(&mut host, &a, "ok"),
        Reply::Accepted { id: 1, .. }
    ));
}
