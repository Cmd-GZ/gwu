//! 不向 Rust 宿主注入房间策略。所有收发及判权均来自临时目录中的 Wasm 与 Core。
use std::{fs, path::Path, process::Command};

#[path = "../support/demo.rs"]
mod demo;
#[path = "../support/peers.rs"]
mod peers;

use demo::{Directory, ROOT};
use gwu_protocol::Reply;
use gwu_roomserver::{Direct, Incoming, Limits};
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use peers::{Host, join, queue, read, request};
use serde_json::{Value, json};

fn pair() -> Directory {
    let dir = Directory::copy();
    for id in [
        "advance",
        "shift",
        "receive",
        "authorize",
        "send",
        "handoff",
    ] {
        let file = format!("target/guests/{id}.wasm");
        fs::copy(Path::new(ROOT).join(&file), dir.0.join(file)).expect("请先运行 build-guests.sh");
    }
    dir.write(
        "core.json",
        &serde_json::from_str(include_str!("pair.json")).unwrap(),
    );
    dir
}

fn offers(room: &Host) -> Vec<String> {
    room.room().offers().into_iter().map(|a| a.id).collect()
}

fn run() -> Value {
    json!({"type":"submit","action":"run","payload":"  /swap "})
}

fn rejected(reply: Reply, why: &str) {
    assert!(
        matches!(&reply, Reply::Rejected { reason } if reason.contains(why)),
        "{reply:?}"
    );
}

#[test]
fn an_explicit_policy_cannot_be_dropped_by_the_entry_point() -> Result<(), String> {
    let dir = pair();
    let bundle = Bundle::load(&dir.0, None, &mut Cache::new())?;
    assert!(bundle.open("R").err().unwrap().contains("open_routed"));
    assert!(
        bundle
            .open_shared("R", Direct, Limits::default())
            .err()
            .unwrap()
            .contains("open_routed")
    );
    let out = Command::new(env!("CARGO_BIN_EXE_gwu-wasm-room"))
        .arg("stdio")
        .arg(&dir.0)
        .arg("R")
        .output()
        .unwrap();
    assert!(!out.status.success() && out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("open_routed"));
    Ok(())
}

#[test]
fn only_trusted_identity_can_authorize_and_refresh_both_connections() -> Result<(), String> {
    let dir = pair();
    let mut cache = Cache::new();
    let bundle = Bundle::load(&dir.0, None, &mut cache)?;
    let mut room = bundle.open_routed("R", Limits::default())?;
    let mut other = bundle.open_routed("R", Limits::default())?;
    drop(bundle);
    drop(dir);
    assert_eq!(cache.discard_unused(), 0);
    let actor = join(&mut room, "first");
    let peer = join(&mut room, "二号\",\"actor\":\"first");
    let waiting = room.connect("waiting")?;
    assert_eq!(offers(&room), ["set", "run", "move", "handoff"]);
    let mut fake = run();
    fake["actor"] = json!("first");
    rejected(request(&mut room, &peer, fake), "请求格式错误");
    let mut fake = run();
    fake["payload"] = json!({"actor":"first","command":"/swap"});
    rejected(request(&mut room, &peer, fake), "routing.receive");
    for private in ["trim", "once", "notify", "authorize"] {
        let mut fake = run();
        fake["action"] = json!(private);
        assert!(matches!(
            request(&mut room, &actor, fake),
            Reply::Rejected { .. }
        ));
    }
    let set = json!({"type":"submit","action":"set","payload":[2,9]});
    assert!(matches!(
        request(&mut room, &peer, set),
        Reply::Accepted { id: 1, .. }
    ));
    assert!(matches!(
        read(&mut room, &actor),
        Reply::Notice { id: 1, .. }
    ));
    let mut preview = run();
    preview["type"] = json!("preview");
    for denied in [preview.clone(), run()] {
        rejected(request(&mut room, &peer, denied), "拒绝");
    }
    assert!(
        matches!(request(&mut room, &actor, preview), Reply::Preview { payload, .. } if payload == json!([9,2]))
    );
    assert_eq!(room.room().state()["position"], json!([2, 9]));
    assert!(room.pop(&peer).is_none() && room.pop(&actor).is_none());
    assert!(
        matches!(request(&mut room, &actor, run()), Reply::Accepted { id:2, payload, .. } if payload == json!([9,2]))
    );
    assert!(
        matches!(read(&mut room, &peer), Reply::Notice { id:2, payload, .. } if payload == json!([9,2]))
    );
    for link in [&actor, &peer] {
        let Reply::Joined { actions, .. } = read(&mut room, link) else {
            panic!("清单没有刷新")
        };
        assert_eq!(
            actions.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["set", "move"]
        );
        assert!(room.pop(link).is_none());
    }
    assert!(room.pop(&waiting).is_none());
    assert!(matches!(
        request(&mut room, &actor, run()),
        Reply::Rejected { .. }
    ));
    assert_eq!(offers(&room), ["set", "move"]);
    assert_eq!(offers(&other), ["set", "run", "move", "handoff"]);
    assert_eq!(other.room().state()["position"], json!([0, 0]));
    let same = join(&mut other, "first");
    assert!(matches!(
        request(&mut other, &same, run()),
        Reply::Accepted { id: 1, .. }
    ));
    drop((room, other));
    assert!(cache.discard_unused() > 0 && cache.is_empty());
    Ok(())
}

#[test]
fn handoff_checks_the_old_owner_and_reserves_space_for_the_new_owner() -> Result<(), String> {
    let dir = pair();
    let bundle = Bundle::load(&dir.0, None, &mut Cache::new())?;
    let enter = json!({"type":"join","room":"R"});
    let mut probe = bundle.open_routed("R", Limits::default())?;
    let seat = probe.connect("size")?;
    queue(&mut probe, &seat, enter.clone());
    let size = probe.pop(&seat).unwrap().len();
    let limits = Limits {
        line_bytes: size,
        backlog_bytes: size,
        ..Limits::default()
    };
    let mut room = bundle.open_routed("R", limits)?;
    let first = join(&mut room, "first");
    let observer = join(&mut room, "observer");
    let name = "新房主 \"\\\\\", 👋";
    let transfer = json!({"type":"submit","action":"handoff","payload":name});
    let second = room.connect(name)?;
    let mut preview = transfer.clone();
    preview["type"] = json!("preview");
    rejected(request(&mut room, &first, preview.clone()), "未加入");
    rejected(request(&mut room, &first, transfer.clone()), "未加入");
    queue(&mut room, &second, enter);
    rejected(request(&mut room, &first, transfer.clone()), "队列");
    assert_eq!(room.room().state()["owner"], "first");
    assert!(matches!(read(&mut room, &second), Reply::Joined { .. }));
    assert!(room.pop(&second).is_none());
    rejected(request(&mut room, &second, transfer.clone()), "拒绝");
    assert!(
        matches!(request(&mut room, &first, preview), Reply::Preview { payload, .. } if payload == name)
    );
    assert_eq!(room.room().state()["owner"], "first");
    assert!(room.pop(&second).is_none());
    assert!(matches!(
        request(&mut room, &first, transfer),
        Reply::Accepted { id: 1, .. }
    ));
    assert!(
        matches!(read(&mut room, &second), Reply::Notice { id:1, payload, .. } if payload == name)
    );
    assert_eq!(room.room().state()["owner"], name);
    assert!(room.pop(&observer).is_none());
    room.disconnect(&observer);
    rejected(request(&mut room, &first, run()), "拒绝");
    let reconnected = join(&mut room, name);
    assert!(
        room.receive(&second, Incoming::parse(run().to_string().as_bytes()))
            .is_err()
    );
    assert!(matches!(
        request(&mut room, &reconnected, run()),
        Reply::Accepted { id: 2, .. }
    ));
    assert!(matches!(
        read(&mut room, &first),
        Reply::Notice { id: 2, .. }
    ));
    Ok(())
}

#[test]
fn policy_defaults_are_pinned_and_rechecked_when_reopening() -> Result<(), String> {
    let dir = pair();
    let mut cache = Cache::new();
    let bundle = Bundle::load(&dir.0, None, &mut cache)?;
    let lock = dir.0.join("room.lock.json");
    let snapshot: Value = serde_json::from_str(bundle.snapshot()).unwrap();
    assert_eq!(
        snapshot["core"]["routing"]["send"],
        json!({"module":"notify","field":null})
    );
    fs::write(&lock, bundle.snapshot()).unwrap();
    let mut catalog = dir.read("catalog.json");
    demo::select_default(&mut catalog, "delivery", "trim");
    dir.write("catalog.json", &catalog);
    let error = Bundle::load(&dir.0, None, &mut cache).err().unwrap();
    assert!(
        error.contains("routing.send") && error.contains("格式不匹配"),
        "{error}"
    );
    let copy = dir.0.join("offline");
    bundle.export(&dir.0, &copy, &mut cache)?;
    let live = Bundle::load(&copy, Some(&copy.join("room.lock.json")), &mut cache)?;
    fs::write(dir.0.join("target/guests/authorize.wasm"), b"changed").unwrap();
    let error = Bundle::load(&dir.0, Some(&lock), &mut cache).err().unwrap();
    assert!(
        error.contains("routing.authorize") && error.contains("SHA-256"),
        "{error}"
    );
    drop(dir);
    let mut room = live.open_routed("R", Limits::default())?;
    let b = join(&mut room, "second");
    rejected(request(&mut room, &b, run()), "拒绝");
    let a = join(&mut room, "first");
    assert!(matches!(
        request(&mut room, &a, run()),
        Reply::Accepted { id: 1, .. }
    ));
    assert!(matches!(read(&mut room, &b), Reply::Notice { id: 1, .. }));
    Ok(())
}
