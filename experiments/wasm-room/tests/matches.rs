//! 同一宿主、同一房间、两名已确认身份的参与者。所有玩家动作走真实协议和 Wasm。
//! 逐拍控制时钟，以便精确核对回滚点。另由 Godot 在真实 TCP 连接上复核。
use std::{fs, path::Path};

#[path = "../support/peers.rs"]
mod peers;
#[path = "../support/scratch.rs"]
mod scratch;

use gwu_protocol::Reply;
use gwu_roomserver::{Connection, Incoming, Limits};
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use peers::{Host, join, queue, read, request};
use serde_json::{Value, json};

struct Fixture(std::path::PathBuf);

impl Fixture {
    fn new() -> Self {
        let dir = Self(scratch::create());
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        fs::create_dir_all(dir.0.join("target/guests")).unwrap();
        for name in ["catalog.json", "core.json"] {
            fs::copy(root.join("tests/match").join(name), dir.0.join(name)).unwrap();
        }
        let catalog: Value = serde_json::from_str(include_str!("match/catalog.json")).unwrap();
        for item in catalog["modules"].as_array().unwrap() {
            let file = item["source"]["file"].as_str().unwrap();
            fs::copy(root.join(file), dir.0.join(file)).expect("请先运行 build-guests.sh");
        }
        dir
    }

    fn load(&self) -> Result<Bundle, String> {
        Bundle::load(&self.0, None, &mut Cache::new())
    }

    fn extend(&self, id: &str, guest: &[u8], edit: impl FnOnce(&mut Value)) {
        let mut catalog: Value = serde_json::from_str(include_str!("match/catalog.json")).unwrap();
        let file = format!("{id}.wasm");
        catalog["modules"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":id,"source":{"file":file}}));
        let mut core: Value = serde_json::from_str(include_str!("match/core.json")).unwrap();
        edit(&mut core);
        fs::write(self.0.join("catalog.json"), catalog.to_string()).unwrap();
        fs::write(self.0.join("core.json"), core.to_string()).unwrap();
        fs::write(self.0.join(file), guest).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn configure(max: i32) -> Value {
    json!({"type":"submit","action":"configure","payload":{"max":max}})
}

fn start(previous: u32) -> Value {
    json!({"type":"submit","action":"start","payload":{"round":previous}})
}

fn movement(round: u32, x: i32, y: i32) -> Value {
    json!({"type":"submit","action":"move","payload":{"round":round,"x":x,"y":y}})
}

fn preview(mut msg: Value) -> Value {
    msg["type"] = json!("preview");
    msg
}

fn manifest(host: &Host, reply: Reply, max: i32) {
    let Reply::Joined {
        room,
        actions,
        streams,
    } = reply
    else {
        panic!("缺少清单 {reply:?}")
    };
    assert_eq!(room, "R");
    assert_eq!(
        actions.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ["configure", "start", "move"]
    );
    assert_eq!(
        actions[0].meta,
        json!({"parameters":{"format":"motion/v1","value":{"max":max,"axes":"xy"}}})
    );
    assert_eq!(
        actions[1].meta,
        json!({"snapshot":{"format":"round/v1","value":host.room().state()["flight"]}})
    );
    assert!(actions[2].meta.is_null());
    assert_eq!(streams.len(), 1);
    assert_eq!(
        (&*streams[0].id, &*streams[0].output),
        ("flight", "round/v1")
    );
}

fn reject(host: &mut Host, actor: &Connection, other: &Connection, msg: Value, reason: &str) {
    let before = (host.room().state().clone(), host.room().clock());
    let reply = request(host, actor, msg);
    assert!(
        matches!(&reply, Reply::Rejected{reason: why} if why.contains(reason)),
        "{reply:?}"
    );
    assert_eq!(
        (host.room().state(), host.room().clock()),
        (&before.0, before.1)
    );
    assert!(host.pop(actor).is_none() && host.pop(other).is_none());
}

fn commit(host: &mut Host, actor: &Connection, other: &Connection, id: u64, msg: Value) {
    let action = msg["action"].as_str().unwrap().to_owned();
    let clock = host.room().clock();
    let reply = request(host, actor, msg);
    let field = if action == "configure" {
        "bounds"
    } else {
        "flight"
    };
    let payload = host.room().state()[field].clone();
    assert_eq!(
        reply,
        Reply::Accepted {
            room: "R".into(),
            id,
            action: action.clone(),
            payload: payload.clone()
        }
    );
    assert_eq!(
        read(host, other),
        Reply::Notice {
            room: "R".into(),
            id,
            action,
            payload
        }
    );
    assert_eq!(host.room().clock(), clock);
}

fn update(host: &mut Host, to: &[&Connection]) -> Result<Value, String> {
    let tick = host.room().clock() + 1;
    host.tick()?;
    let payload = host.room().state()["flight"].clone();
    let expected = Reply::Update {
        room: "R".into(),
        tick,
        stream: "flight".into(),
        payload: payload.clone(),
    };
    for who in to {
        assert_eq!(read(host, who), expected);
        assert!(host.pop(who).is_none());
    }
    assert_eq!(host.room().clock(), tick);
    Ok(payload)
}

#[test]
fn two_rounds_keep_players_and_rules_but_reset_motion_and_result() -> Result<(), String> {
    let source = Fixture::new();
    let bundle = source.load()?;
    let mut host = bundle.open_routed("R", Limits::default())?;
    let mut control = bundle.open_routed("R", Limits::default())?;
    let initial = control.room().state().clone();
    let a = host.connect("first")?;
    let b = host.connect("second")?;
    let enter = json!({"type":"join","room":"R"});
    for who in [&a, &b] {
        let reply = request(&mut host, who, enter.clone());
        manifest(&host, reply, 9);
        if who.player() == "first" {
            assert_eq!(update(&mut host, &[&a])?["online"], 1);
            reject(&mut host, &a, &b, start(0), "two joined");
            reject(&mut host, &b, &a, movement(0, 1, 0), "加入");
            reject(&mut host, &a, &b, movement(0, 1, 0), "not ready");
        }
    }
    assert_eq!(update(&mut host, &[&a, &b])?["online"], 2);
    reject(&mut host, &b, &a, configure(3), "拒绝");
    reject(&mut host, &a, &b, configure(0), "参数");
    reject(&mut host, &b, &a, start(0), "拒绝");
    let before = host.room().state().clone();
    assert!(matches!(request(&mut host,&a,preview(configure(3))),
        Reply::Preview{payload,..} if payload==json!({"max":3,"axes":"xy"})));
    assert_eq!(host.room().state(), &before);
    assert!(host.pop(&a).is_none() && host.pop(&b).is_none());
    commit(&mut host, &a, &b, 1, configure(3));
    for who in [&a, &b] {
        let reply = read(&mut host, who);
        manifest(&host, reply, 3);
        assert!(host.pop(who).is_none());
    }

    for (round, id, x, y, score) in [(1, 2, 3, 0, 81), (2, 4, -2, 1, 45)] {
        commit(&mut host, &a, &b, id, start(round - 1));
        assert_eq!(
            host.room().state()["flight"],
            json!({
                "owner":"first","round":round,"phase":"Ready","online":2,
                "position":[0,0],"velocity":[0,0],"remaining":0,"score":null
            })
        );
        assert_eq!(host.room().state()["bounds"]["max"], 3);
        reject(&mut host, &a, &b, start(round), "cannot start");
        reject(&mut host, &a, &b, configure(9), "拒绝");
        reject(&mut host, &b, &a, movement(round - 1, 1, 0), "stale");
        reject(&mut host, &b, &a, movement(round, 4, 0), "outside");
        let msg = movement(round, x, y);
        let before = host.room().state().clone();
        assert!(matches!(request(&mut host,&b,preview(msg.clone())),
            Reply::Preview{payload,..} if payload["phase"]=="Running"));
        assert_eq!(host.room().state(), &before);
        assert!(host.pop(&a).is_none());
        commit(&mut host, &b, &a, id + 1, msg.clone());
        reject(&mut host, &b, &a, msg.clone(), "not ready");
        for i in 1..=3 {
            let flight = update(&mut host, &[&a, &b])?;
            assert_eq!(flight["position"], json!([x * i, y * i]));
            assert_eq!(flight["round"], round);
            assert_eq!(flight["remaining"], 3 - i);
            if i == 3 {
                assert_eq!(flight["phase"], "Settled");
                assert_eq!(flight["score"], score);
            } else {
                assert_eq!(flight["phase"], "Running");
                assert!(flight["score"].is_null());
            }
        }
        let settled = host.room().state().clone();
        reject(&mut host, &b, &a, msg, "not ready");
        reject(&mut host, &a, &b, start(round - 1), "stale");
        host.tick()?;
        host.tick()?;
        assert!(host.pop(&a).is_none() && host.pop(&b).is_none());
        assert_eq!(host.room().state(), &settled);
        assert_eq!(host.room().clock(), 2 + 5 * u64::from(round));
    }

    assert_eq!(
        (control.room().clock(), control.room().state()),
        (0, &initial)
    );
    host.disconnect(&b);
    let late = || Incoming::parse(start(2).to_string().as_bytes());
    assert!(host.receive(&b, late()).is_err());
    host.disconnect(&a);
    drop(host);
    let mut fresh = bundle.open_routed("R", Limits::default())?;
    assert_eq!((fresh.room().clock(), fresh.room().state()), (0, &initial));
    let new_a = join(&mut fresh, "first");
    let new_b = join(&mut fresh, "second");
    assert!(fresh.receive(&a, late()).is_err() && fresh.receive(&b, late()).is_err());
    assert!(fresh.pop(&new_a).is_none() && fresh.pop(&new_b).is_none());
    commit(&mut fresh, &new_a, &new_b, 1, start(0));
    let ca = join(&mut control, "first");
    let cb = join(&mut control, "second");
    commit(&mut control, &ca, &cb, 1, start(0));
    commit(&mut fresh, &new_b, &new_a, 2, movement(1, 0, 1));
    commit(&mut control, &cb, &ca, 2, movement(1, 0, 1));
    for _ in 0..3 {
        assert_eq!(
            update(&mut fresh, &[&new_a, &new_b])?,
            update(&mut control, &[&ca, &cb])?
        );
    }
    assert_eq!(fresh.room().clock(), control.room().clock());
    assert_eq!(fresh.room().state()["flight"]["score"], 9);
    assert_eq!(fresh.room().state(), control.room().state());
    Ok(())
}

fn rejoin(host: &mut Host, who: &Connection) {
    let reply = request(host, who, json!({"type":"join","room":"R"}));
    manifest(host, reply, 9);
    assert!(host.pop(who).is_none());
}

#[test]
fn replaced_links_and_disconnected_players_do_not_advance_the_round() -> Result<(), String> {
    let mut host = Fixture::new().load()?.open_routed("R", Limits::default())?;
    let a = join(&mut host, "first");
    let old = join(&mut host, "second");
    assert_eq!(update(&mut host, &[&a, &old])?["online"], 2);

    // 等待中顶替同名连接。旧连接留有未读回执，迟到的断开不能踢掉新连接。
    queue(&mut host, &old, json!({"type":"rooms"}));
    let b = host.connect("second")?;
    host.disconnect(&old);
    assert!(!host.connected(&old) && host.connected(&b));
    assert!(host.pop(&old).is_none() && host.pop(&b).is_none());
    let waiting = update(&mut host, &[&a])?;
    assert_eq!(waiting["phase"], "Waiting");
    assert_eq!(waiting["online"], 1);
    reject(&mut host, &a, &b, start(0), "two joined");
    rejoin(&mut host, &b);
    assert!(
        host.receive(&old, Incoming::parse(start(0).to_string().as_bytes()))
            .is_err()
    );
    commit(&mut host, &a, &b, 1, start(0));
    commit(&mut host, &b, &a, 2, movement(1, 3, 0));

    // 故意不读 B 的第一拍，重连只能得到新快照。
    host.tick()?;
    assert!(
        matches!(read(&mut host,&a),Reply::Update{payload,..} if payload["position"]==json!([3,0]))
    );
    host.disconnect(&b);
    let paused = update(&mut host, &[&a])?;
    assert_eq!(paused["phase"], "Paused");
    assert_eq!(paused["online"], 1);
    assert_eq!(paused["position"], json!([3, 0]));
    assert_eq!(paused["remaining"], 2);
    let replacement = host.connect("second")?;
    host.tick()?;
    assert_eq!(host.room().state()["flight"], paused);
    assert!(host.pop(&a).is_none() && host.pop(&b).is_none() && host.pop(&replacement).is_none());
    reject(&mut host, &a, &replacement, movement(1, 4, 0), "not ready");
    rejoin(&mut host, &replacement);
    let resumed = update(&mut host, &[&a, &replacement])?;
    assert_eq!(resumed["phase"], "Running");
    assert_eq!(resumed["online"], 2);
    assert_eq!(resumed["position"], paused["position"]);
    assert_eq!(resumed["remaining"], paused["remaining"]);
    assert_eq!(
        update(&mut host, &[&a, &replacement])?["position"],
        json!([6, 0])
    );
    let settled = update(&mut host, &[&a, &replacement])?;
    assert_eq!(settled["score"], 81);
    let late = host.connect("second")?;
    rejoin(&mut host, &late);
    host.tick()?;
    assert_eq!(host.room().state()["flight"], settled);
    assert!(host.pop(&a).is_none() && host.pop(&late).is_none());
    Ok(())
}

#[path = "../support/wat_guest.rs"]
mod wat_guest;

#[test]
fn failure_after_computing_the_score_aborts_the_entire_tick() -> Result<(), String> {
    let dir = Fixture::new();
    // 最后一个定时任务只在第 3 拍读到已经结算的候选状态时失败。
    // 在回滚后断开 B，让同一拍走暂停路径。无需在房间内装入操纵故障的玩家动作。
    let condition = format!(
        r#"
      (block $test (result i32)
        (if (i32.ne (i32.load8_u (i32.add (local.get 0) (local.get 3))) (i32.const 51))
            (then (br $test (i32.const 0))))
        (loop $scan
          (if (i32.lt_u (local.get 3) (i32.const 8)) (then (br $test (i32.const 0))))
          (local.set 3 (i32.sub (local.get 3) (i32.const 1)))
          (if (i64.eq (i64.load (i32.sub (i32.add (local.get 0) (local.get 3)) (i32.const 7)))
                      (i64.const {})) (then (br $test (i32.const 1))))
          (br $scan))
        unreachable)"#,
        u64::from_le_bytes(*b"Settled\"")
    );
    let guard = wat_guest::guest_if(
        r#"{"abi":"room-json/v1","kind":"task","state":"round/v1"}"#,
        "gwu_tick_v1",
        &condition,
        r#"{"invalid":true}"#,
        "{}",
    );
    dir.extend("guard", &guard, |core| {
        core["tasks"]
            .as_array_mut()
            .unwrap()
            .push(json!({"source":{"module":"guard","field":"flight"}}));
    });
    let mut host = dir.load()?.open_routed("R", Limits::default())?;
    let a = join(&mut host, "first");
    let b = join(&mut host, "second");
    commit(&mut host, &a, &b, 1, start(0));
    commit(&mut host, &b, &a, 2, movement(1, 3, 0));
    update(&mut host, &[&a, &b])?;
    update(&mut host, &[&a, &b])?;
    let before = host.room().state().clone();
    assert_eq!(before["flight"]["position"], json!([6, 0]));
    for _ in 0..2 {
        let error = host.tick().unwrap_err();
        assert!(
            error.contains("guard") && error.contains("无效结果"),
            "{error}"
        );
        assert_eq!(host.room().clock(), 2);
        assert_eq!(host.room().state(), &before);
        assert!(host.pop(&a).is_none() && host.pop(&b).is_none());
    }
    host.disconnect(&b);
    let paused = update(&mut host, &[&a])?;
    assert_eq!(host.room().clock(), 3);
    assert_eq!(paused["phase"], "Paused");
    assert_eq!(paused["remaining"], 1);
    assert_eq!(paused["position"], json!([6, 0]));
    assert!(paused["score"].is_null());
    let b = join(&mut host, "second");
    assert_eq!(update(&mut host, &[&a, &b])?["phase"], "Running");
    let result = update(&mut host, &[&a, &b])?;
    assert_eq!(result["phase"], "Settled");
    assert_eq!(result["score"], 81);
    host.tick()?;
    assert!(host.pop(&a).is_none() && host.pop(&b).is_none());
    Ok(())
}

#[test]
fn rebinding_only_the_private_scorer_changes_new_rooms_but_not_a_live_round() -> Result<(), String>
{
    let dir = Fixture::new();
    let mut cache = Cache::new();
    let begin = |cache: &mut Cache| -> Result<_, String> {
        let bundle = Bundle::load(&dir.0, None, cache)?;
        let mut host = bundle.open_routed("R", Limits::default())?;
        let a = join(&mut host, "first");
        let b = join(&mut host, "second");
        for hidden in ["score", "squared", "manhattan", "advance-round"] {
            reject(
                &mut host,
                &a,
                &b,
                json!({"type":"submit","action":hidden,"payload":[0,0]}),
                "未开放",
            );
        }
        commit(&mut host, &a, &b, 1, start(0));
        commit(&mut host, &b, &a, 2, movement(1, -2, 1));
        update(&mut host, &[&a, &b])?;
        Ok((host, a, b))
    };
    let original = begin(&mut cache)?;
    let other = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/guests/manhattan.wasm");
    dir.extend(
        "manhattan",
        &fs::read(other).expect("请先运行 build-guests.sh"),
        |core| {
            core["tasks"][0]["source"]["uses"]["score"]["module"] = json!("manhattan");
        },
    );
    let changed = begin(&mut cache)?;
    assert_eq!(original.0.room().offers(), changed.0.room().offers());
    assert_eq!(original.0.room().state(), changed.0.room().state());
    drop(cache);
    drop(dir);
    for ((mut host, a, b), expected) in [(changed, 9), (original, 45)] {
        update(&mut host, &[&a, &b])?;
        let result = update(&mut host, &[&a, &b])?;
        assert_eq!(result["position"], json!([-6, 3]));
        assert_eq!(result["score"], expected);
    }
    Ok(())
}

#[path = "../support/sockets.rs"]
mod sockets;

#[test]
fn reconnect_over_tcp_receives_a_snapshot_before_resumed_updates() -> Result<(), String> {
    use gwu_protocol::send;
    use sockets::{attach, pump, read};
    use std::time::Duration;
    let room = Fixture::new().load()?.open_routed("R", Limits::default())?;
    let mut host = gwu_roomserver::TcpRoom::new(room, Some(Duration::from_millis(25)))?;
    let (mut a, _) = attach(&mut host, "first");
    let (mut b, old) = attach(&mut host, "second");
    let enter = json!({"type":"join","room":"R"});
    send(a.get_mut(), &enter).unwrap();
    let reply = read(&mut host, &mut a);
    manifest(host.shared(), reply, 9);
    assert!(matches!(read(&mut host,&mut a),Reply::Update{payload,..} if payload["online"]==1));
    send(a.get_mut(), &start(0)).unwrap();
    assert!(matches!(read(&mut host, &mut a), Reply::Rejected { .. }));
    send(b.get_mut(), &enter).unwrap();
    assert!(matches!(read(&mut host, &mut b), Reply::Joined { .. }));
    let both = read(&mut host, &mut a);
    assert_eq!(both, read(&mut host, &mut b));
    assert!(matches!(both,Reply::Update{payload,..} if payload["online"]==2));

    send(a.get_mut(), &start(0)).unwrap();
    assert!(matches!(
        read(&mut host, &mut a),
        Reply::Accepted { id: 1, .. }
    ));
    assert!(matches!(
        read(&mut host, &mut b),
        Reply::Notice { id: 1, .. }
    ));
    send(b.get_mut(), &movement(1, -2, 1)).unwrap();
    // 在处理位移的那轮 poll 结束时切断旧连接，不依赖墙钟恰好停在某两拍之间。
    pump(&mut host, |tcp| {
        tcp.shared().room().state()["flight"]["phase"] == "Running"
    });
    host.disconnect(&old);
    assert!(matches!(
        read(&mut host, &mut a),
        Reply::Notice { id: 2, .. }
    ));
    let Reply::Update {
        payload: paused, ..
    } = read(&mut host, &mut a)
    else {
        panic!("缺少暂停通知")
    };
    assert_eq!(paused["phase"], "Paused");
    assert_eq!(paused["remaining"], 3);
    let (mut fresh, new_link) = attach(&mut host, "second");
    drop(b);
    send(fresh.get_mut(), &enter).unwrap();
    let Reply::Joined { actions, .. } = read(&mut host, &mut fresh) else {
        panic!("新连接没有先收到清单")
    };
    assert_eq!(actions[1].meta["snapshot"]["value"], paused);
    assert!(!host.shared().connected(&old) && host.shared().connected(&new_link));
    for remaining in (0..=3).rev() {
        let update = read(&mut host, &mut a);
        assert_eq!(update, read(&mut host, &mut fresh));
        let Reply::Update { payload, .. } = update else {
            panic!("缺少恢复或推进通知")
        };
        assert_eq!(payload["remaining"], remaining);
        if remaining == 0 {
            assert_eq!(payload["phase"], "Settled");
            assert_eq!(payload["score"], 45);
        } else {
            assert_eq!(payload["phase"], "Running");
            assert!(payload["score"].is_null());
        }
    }
    drop(fresh);
    pump(&mut host, |tcp| !tcp.shared().connected(&new_link));
    Ok(())
}
