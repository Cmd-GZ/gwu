//! 具体参数格式、授权策略、入口说明和消费端都来自测试 Core。
use std::{fs, path::Path};

#[path = "../support/demo.rs"]
mod demo;
#[path = "../support/peers.rs"]
mod peers;

use demo::{Directory, ROOT};
use gwu_framework::Ruleset;
use gwu_protocol::{Reply, Request};
use gwu_roomserver::{Connection, Limits};
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use peers::{Host, join, queue, read, request};
use serde_json::{Value, json};

fn sample() -> Directory {
    let dir = Directory::copy();
    for id in [
        "advance",
        "shift",
        "authorize",
        "send",
        "handoff",
        "configure",
        "check_motion",
        "limit_motion",
    ] {
        let file = format!("target/guests/{id}.wasm");
        fs::copy(Path::new(ROOT).join(&file), dir.0.join(file)).expect("请先运行 build-guests.sh");
    }
    dir.write(
        "core.json",
        &serde_json::from_str(include_str!("parameters.json")).unwrap(),
    );
    dir
}

fn configure(patch: Value) -> Value {
    json!({"type":"submit","action":"configure","payload":patch})
}

fn movement(x: i32, y: i32) -> Value {
    json!({"type":"submit","action":"move","payload":{"x":x,"y":y}})
}

fn preview(mut msg: Value) -> Value {
    msg["type"] = json!("preview");
    msg
}

fn reject(room: &mut Host, who: &Connection, msg: Value, why: &str) {
    let before = (
        room.room().state().clone(),
        room.room().offers(),
        room.room().clock(),
    );
    let reply = request(room, who, msg);
    assert!(
        matches!(&reply, Reply::Rejected { reason } if reason.contains(why)),
        "{reply:?}"
    );
    assert_eq!(
        (
            room.room().state().clone(),
            room.room().offers(),
            room.room().clock()
        ),
        before
    );
    assert!(room.pop(who).is_none());
}

fn check_manifest(reply: Reply, expected: &Value) {
    let Reply::Joined { actions, .. } = reply else {
        panic!("缺少刷新清单 {reply:?}")
    };
    assert_eq!(actions.len(), 3);
    let params = json!({"format":"motion/v1","value":expected});
    assert_eq!(actions[0].meta, json!({"parameters":params}));
    assert_eq!(actions[1].meta["parameters"], params);
    assert_eq!(actions[1].meta["fields"][0]["id"], "x");
    assert_eq!(actions[1].meta["fields"][1]["id"], "y");
    assert!(actions[2].meta.is_null());
}

#[test]
fn preview_and_denials_do_not_change_limits_and_the_next_move_obeys_the_new_manifest()
-> Result<(), String> {
    let dir = sample();
    let bundle = Bundle::load(&dir.0, None, &mut Cache::new())?;
    let mut room = bundle.open_routed("R", Limits::default())?;
    let other = bundle.open_routed("R", Limits::default())?;
    let owner = join(&mut room, "first");
    let peer = join(&mut room, "second");
    let waiting = room.connect("waiting")?;
    let before = json!({"max":9,"axes":"xy"});
    let after = json!({"max":3,"axes":"x"});
    let edit = configure(after.clone());
    for refused in [preview(edit.clone()), edit.clone()] {
        reject(&mut room, &peer, refused, "拒绝");
    }
    for bad in [
        json!({}),
        json!({"max":3,"fuel":123}),
        json!({"actor":"first"}),
        json!({"owner":"second"}),
    ] {
        reject(&mut room, &owner, configure(bad), "patch");
    }
    for bad in [
        json!({"max":0}),
        json!({"max":101,"axes":"y"}),
        json!({"max":1.5}),
        json!({"max":"2"}),
        json!({"max":3,"axes":"z"}),
        json!({"axes":null}),
    ] {
        let msg = configure(bad);
        reject(&mut room, &owner, preview(msg.clone()), "参数");
        reject(&mut room, &owner, msg, "参数");
    }
    assert!(
        matches!(request(&mut room, &owner, preview(edit.clone())), Reply::Preview{payload,..} if payload == after)
    );
    assert_eq!(room.room().state()["bounds"], before);
    assert!(room.pop(&owner).is_none() && room.pop(&peer).is_none());
    assert!(
        matches!(request(&mut room, &peer, preview(movement(8,-9))), Reply::Preview{payload,..} if payload == json!([8,-9]))
    );
    assert!(
        matches!(request(&mut room, &owner, edit), Reply::Accepted{id:1,payload,..} if payload == after)
    );
    assert!(matches!(read(&mut room, &peer), Reply::Notice{id:1,payload,..} if payload == after));
    for conn in [&owner, &peer] {
        check_manifest(read(&mut room, conn), &after);
        assert!(room.pop(conn).is_none());
    }
    assert!(room.pop(&waiting).is_none());
    check_manifest(
        request(&mut room, &waiting, json!({"type":"join","room":"R"})),
        &after,
    );
    assert_eq!(other.room().state()["bounds"], before);
    assert_eq!(room.room().state()["bounds"], after);
    for invalid in [movement(4, 0), movement(0, -1)] {
        reject(&mut room, &peer, preview(invalid.clone()), "outside");
        reject(&mut room, &peer, invalid, "outside");
    }
    assert!(
        matches!(request(&mut room, &peer, movement(-3,0)), Reply::Accepted {id:2,payload,..} if payload==json!([-3,0]))
    );
    assert_eq!(room.room().state()["position"], json!([-3, 0]));
    assert!(matches!(
        read(&mut room, &owner),
        Reply::Notice { id: 2, .. }
    ));
    assert!(room.pop(&owner).is_none() && room.pop(&peer).is_none());
    Ok(())
}

#[test]
fn updates_follow_the_current_owner_and_preserve_omitted_values() -> Result<(), String> {
    let dir = sample();
    let mut room =
        Bundle::load(&dir.0, None, &mut Cache::new())?.open_routed("R", Limits::default())?;
    let first = join(&mut room, "first");
    let second = join(&mut room, "second");
    let transfer = json!({"type":"submit","action":"handoff","payload":"second"});
    assert!(matches!(
        request(&mut room, &first, transfer),
        Reply::Accepted { id: 1, .. }
    ));
    assert!(matches!(
        read(&mut room, &second),
        Reply::Notice { id: 1, .. }
    ));
    let mut id = 1;
    for (patch, expected) in [
        (json!({"axes":"y"}), json!({"axes":"y","max":9})),
        (json!({"max":100}), json!({"axes":"y","max":100})),
    ] {
        let msg = configure(patch);
        reject(&mut room, &first, msg.clone(), "拒绝");
        id += 1;
        assert!(
            matches!(request(&mut room,&second,msg),Reply::Accepted{id:n,payload,..} if n==id && payload==expected)
        );
        assert!(matches!(read(&mut room,&first),Reply::Notice{id:n,..} if n==id));
        for who in [&first, &second] {
            check_manifest(read(&mut room, who), &expected);
        }
    }
    assert!(matches!(
        request(&mut room, &second, movement(0, 100)),
        Reply::Accepted { id: 4, .. }
    ));
    Ok(())
}

#[test]
fn an_unsendable_refresh_cannot_commit_parameters_or_consume_an_id() -> Result<(), String> {
    let dir = sample();
    let bundle = Bundle::load(&dir.0, None, &mut Cache::new())?;
    let mut probe = bundle.open_routed("R", Limits::default())?;
    let who = probe.connect("first")?;
    queue(&mut probe, &who, json!({"type":"join","room":"R"}));
    let size = probe.pop(&who).unwrap().len();
    let mut room = bundle.open_routed(
        "R",
        Limits {
            line_bytes: size,
            ..Limits::default()
        },
    )?;
    let actor = join(&mut room, "first");
    let peer = join(&mut room, "second");
    let growing = configure(json!({"max":100}));
    for msg in [preview(growing.clone()), growing] {
        reject(&mut room, &actor, msg, "上限");
        assert!(room.pop(&peer).is_none());
    }
    assert!(matches!(
        request(&mut room, &actor, configure(json!({"max":1}))),
        Reply::Accepted { id: 1, .. }
    ));
    assert!(matches!(
        read(&mut room, &peer),
        Reply::Notice { id: 1, .. }
    ));
    check_manifest(read(&mut room, &peer), &json!({"max":1,"axes":"xy"}));
    Ok(())
}

#[test]
fn both_copies_of_the_refresh_must_fit_the_same_batch() -> Result<(), String> {
    let dir = sample();
    let bundle = Bundle::load(&dir.0, None, &mut Cache::new())?;
    let patch = configure(json!({"max":3}));
    let expected = json!({"max":3,"axes":"xy"});
    // 从真实编码获取回执、通知和两份刷新清单的总长度，不写死序列化细节。
    let mut probe = bundle.open_routed("R", Limits::default())?;
    let actor = join(&mut probe, "first");
    let peer = join(&mut probe, "second");
    queue(&mut probe, &actor, patch.clone());
    let mut total = 0;
    for who in [&actor, &peer] {
        total += probe.pop(who).unwrap().len();
        total += probe.pop(who).unwrap().len();
        assert!(probe.pop(who).is_none());
    }

    for budget in [total - 1, total] {
        let mut room = bundle.open_routed(
            "R",
            Limits {
                line_bytes: total - 1,
                batch_bytes: budget,
                ..Limits::default()
            },
        )?;
        let actor = join(&mut room, "first");
        let peer = join(&mut room, "second");
        if budget < total {
            reject(&mut room, &actor, patch.clone(), "整步");
            assert!(room.pop(&peer).is_none());
            // 接收人数减少后重试，之前的失败没有消耗编号。
            room.disconnect(&peer);
        }
        assert!(matches!(
            request(&mut room, &actor, patch.clone()),
            Reply::Accepted { id: 1, .. }
        ));
        check_manifest(read(&mut room, &actor), &expected);
        if budget == total {
            assert!(matches!(
                read(&mut room, &peer),
                Reply::Notice { id: 1, .. }
            ));
            check_manifest(read(&mut room, &peer), &expected);
        }
        assert_eq!(room.room().state()["bounds"], expected);
    }
    Ok(())
}

#[test]
fn no_policy_means_no_client_rule_change_and_the_trusted_session_uses_the_same_check()
-> Result<(), String> {
    let dir = sample();
    let mut core = dir.read("core.json");
    core.as_object_mut().unwrap().remove("routing");
    dir.write("core.json", &core);
    let mut room = Bundle::load(&dir.0, None, &mut Cache::new())?.open("R")?;
    check_manifest(
        room.handle(Request::Join { room: "R".into() })?,
        &json!({"max":9,"axes":"xy"}),
    );
    assert!(matches!(
        room.exchange(configure(json!({"max":2})).to_string().as_bytes()),
        Reply::Accepted { .. }
    ));
    assert_eq!(room.room().state()["bounds"]["max"], 9);
    let value = json!({"max":2,"axes":"x"});
    for bad in [
        Ruleset::parameters("other", value.clone()),
        Ruleset::only(&[]).with_parameters("motion/v1", json!({"max":0,"axes":"x"})),
    ] {
        assert!(room.set_rules(&bad).is_err());
        assert_eq!(room.room().offers().len(), 3);
        assert_eq!(room.room().state()["bounds"]["max"], 9);
    }
    check_manifest(
        room.set_rules(&Ruleset::parameters("motion/v1", value.clone()))?
            .unwrap(),
        &value,
    );
    Ok(())
}

#[test]
fn validator_defaults_are_locked_and_offline_open_rechecks_the_initial_value() -> Result<(), String>
{
    let dir = sample();
    let mut core = dir.read("core.json");
    core["parameters"] = json!({"default":"validation","field":"bounds"});
    dir.write("core.json", &core);
    let mut catalog = dir.read("catalog.json");
    catalog["defaults"]
        .as_array_mut()
        .unwrap()
        .push(json!({"slot":"validation","module":"check-motion"}));
    dir.write("catalog.json", &catalog);
    let mut cache = Cache::new();
    let bundle = Bundle::load(&dir.0, None, &mut cache)?;
    demo::select_default(&mut catalog, "validation", "transfer");
    dir.write("catalog.json", &catalog);
    assert!(Bundle::load(&dir.0, None, &mut cache).is_err());
    let destination = dir.0.join("offline");
    bundle.export(&dir.0, &destination, &mut cache)?;
    let lock = destination.join("room.lock.json");
    let mut snapshot: Value = serde_json::from_slice(&fs::read(&lock).unwrap()).unwrap();
    assert_eq!(
        snapshot["core"]["parameters"],
        json!({"module":"check-motion","field":"bounds"})
    );
    let offline = Bundle::load(&destination, Some(&lock), &mut cache)?;
    snapshot["core"]["state"]["fields"][2]["initial"]["max"] = json!(0);
    fs::write(&lock, snapshot.to_string()).unwrap();
    let error = Bundle::load(&destination, Some(&lock), &mut cache)
        .err()
        .unwrap();
    assert!(
        error.contains("parameters") && error.contains("拒绝"),
        "{error}"
    );
    drop(dir);
    let mut room = offline.open_routed("R", Limits::default())?;
    let owner = join(&mut room, "first");
    reject(&mut room, &owner, configure(json!({"max":101})), "参数");
    assert!(matches!(
        request(&mut room, &owner, configure(json!({"max":1}))),
        Reply::Accepted { id: 1, .. }
    ));
    Ok(())
}
