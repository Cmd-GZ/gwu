//! 替换测试客体，验证控制权来自显式绑定，不能通过普通状态写入取得。
use super::{APPLY, CALL, Fixture, NULL_REPLY, PORT, STEP, guest, parent, parent_step};
use gwu_protocol::Reply;
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use serde_json::{Value, json};
use std::fs;

use super::peers::{Host, join, read, request};

const YES: &str = r#"{"payload":true}"#;
const ACCEPT: &str = r#"{"payload":{"allow":true,"actions":["send","display"],"parameters":{"format":"counter/v1","value":2}}}"#;

fn validator() -> String {
    STEP.replacen("other/v1", "counter/v1", 1)
        .replace("other/v1", "gwu.validation/v1")
}

fn decide(dir: &Fixture, reply: &str) {
    let info = STEP
        .replacen("other/v1", "gwu.authorize/v1", 1)
        .replace("other/v1", "gwu.decision/v1");
    dir.write("decide.wasm", guest(&info, APPLY, reply, reply));
}

fn fixture() -> Fixture {
    let dir = Fixture::new();
    let mut catalog: Value =
        serde_json::from_slice(&fs::read(dir.0.join("catalog.json")).unwrap()).unwrap();
    for id in ["validate", "decide", "parent"] {
        catalog["modules"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":id,"source":{"file":format!("{id}.wasm")}}));
    }
    dir.write("catalog.json", catalog.to_string());
    let mut core = dir.core();
    core["state"] = json!({"fields":[
        {"id":"data","format":"counter/v1","initial":0},
        {"id":"limit","format":"counter/v1","initial":1}
    ]});
    core["tasks"][0]["source"]["field"] = json!("limit");
    core["parameters"] = json!({"module":"validate","field":"limit"});
    core["routing"] = json!({"authorize":{"module":"decide","field":"data"}});
    core["actions"][0]["steps"][0]["field"] = json!("data");
    let mut display = core["actions"][0].clone();
    display["id"] = json!("display");
    display["steps"][0]["field"] = json!("limit");
    display["publish_parameters"] = json!(true);
    let mut private = display.clone();
    private["id"] = json!("hidden");
    private
        .as_object_mut()
        .unwrap()
        .remove("publish_parameters");
    core["actions"]
        .as_array_mut()
        .unwrap()
        .extend([display, private]);
    dir.write("core.json", core.to_string());
    decide(&dir, ACCEPT);
    dir.write("validate.wasm", guest(&validator(), APPLY, YES, YES));
    dir
}

fn open(dir: &Fixture, cache: &mut Cache) -> Result<Host, String> {
    Bundle::load(&dir.0, None, cache)?.open_routed("R", Default::default())
}

fn submit(action: &str) -> Value {
    json!({"type":"submit","action":action,"payload":1})
}

#[test]
fn sender_observes_validated_parameters_and_a_failure_still_reverts_everything()
-> Result<(), String> {
    let dir = fixture();
    let mut core = dir.core();
    core["routing"]["send"] = json!({"module":"sender","field":"limit"});
    dir.write("core.json", core.to_string());
    let mut catalog: Value =
        serde_json::from_slice(&fs::read(dir.0.join("catalog.json")).unwrap()).unwrap();
    catalog["modules"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"sender","source":{"file":"sender.wasm"}}));
    dir.write("catalog.json", catalog.to_string());
    let info = STEP
        .replacen("other/v1", "gwu.send/v1", 1)
        .replace("other/v1", "gwu.delivery/v1");
    // 限制字段的旧值是 1，新值是 2。按字段内容回执，避免只检查更新后的清单。
    let sees_two = "(i32.and (i32.eq (local.get 3) (i32.const 1)) (i32.eq (i32.load8_u (local.get 0)) (i32.const 50)))";
    let mut cache = Cache::new();
    for (body, valid) in [
        (r#"{"payload":{"reply":2}}"#, true),
        (
            r#"{"payload":{"reply":2,"notices":[{"to":"X","payload":0}]}}"#,
            false,
        ),
    ] {
        dir.write(
            "sender.wasm",
            super::guest_if(&info, APPLY, sees_two, body, r#"{"payload":{"reply":1}}"#),
        );
        let mut room = open(&dir, &mut cache)?;
        let actor = join(&mut room, "A");
        let reply = request(&mut room, &actor, submit("send"));
        if valid {
            assert!(
                matches!(&reply,Reply::Accepted{id:1,payload,..} if payload==2),
                "{reply:?}"
            );
            assert_eq!(room.room().state()["limit"], 2);
        } else {
            assert!(
                matches!(&reply,Reply::Rejected{reason} if reason.contains("未加入")),
                "{reply:?}"
            );
            assert_eq!(*room.room().state(), json!({"data":0,"limit":1}));
            assert_eq!(room.room().offers().len(), 3);
            assert!(room.pop(&actor).is_none());
        }
    }
    Ok(())
}

#[test]
fn writing_a_protected_field_fails_for_actions_ticks_and_private_calls() -> Result<(), String> {
    let dir = fixture();
    let mut core = dir.core();
    core["actions"][0]["steps"] = json!([
        {"module":"step","field":"data"},
        {"module":"parent","field":"data","uses":{"part":{"module":"step","field":"limit"}}}
    ]);
    dir.write("core.json", core.to_string());
    dir.write("parent.wasm", parent(PORT, CALL, NULL_REPLY));
    let mut host = open(&dir, &mut Cache::new())?;
    let who = join(&mut host, "A");
    let offers = host.room().offers();
    assert_eq!(offers[1].meta.as_ref().unwrap()["parameters"]["value"], 1);
    assert_eq!(offers[2].meta, Some(Value::Null));
    for action in ["display", "hidden", "send"] {
        let reply = request(&mut host, &who, submit(action));
        assert!(
            matches!(&reply,Reply::Rejected{reason} if reason.contains("不能通过 next") && (action!="send" || reason.contains("part"))),
            "{reply:?}"
        );
    }
    assert!(host.tick().unwrap_err().contains("不能通过 next"));
    assert_eq!(host.room().clock(), 0);
    assert_eq!(*host.room().state(), json!({"data":0,"limit":1}));
    assert_eq!(host.room().offers(), offers);
    assert!(host.pop(&who).is_none());
    Ok(())
}

#[test]
fn replacing_only_the_validator_affects_new_rooms_and_failed_updates_roll_back_the_action()
-> Result<(), String> {
    let dir = fixture();
    let mut cache = Cache::new();
    let mut first = open(&dir, &mut cache)?;
    let a = join(&mut first, "A");
    let b = join(&mut first, "B");
    for (bad, why) in [
        (r#"{"payload":false}"#, "拒绝"),
        (r#"{"payload":1}"#, "布尔"),
        (r#"{"payload":true,"next":2}"#, "只读"),
        (r#"{"payload":null}"#, "布尔"),
    ] {
        // 初值 1 合法，修改为 2 时才触发异常。
        dir.write("validate.wasm", guest(&validator(), APPLY, YES, bad));
        let mut new = open(&dir, &mut cache)?;
        let actor = join(&mut new, "A");
        let observer = join(&mut new, "B");
        let reply = request(&mut new, &actor, submit("send"));
        assert!(
            matches!(&reply,Reply::Rejected{reason} if reason.contains(why)),
            "{reply:?}"
        );
        assert!(new.pop(&observer).is_none() && new.pop(&actor).is_none());
        assert_eq!(*new.room().state(), json!({"data":0,"limit":1}));
        assert_eq!(new.room().offers(), first.room().offers());
    }
    assert!(matches!(
        request(&mut first, &a, submit("send")),
        Reply::Accepted { id: 1, .. }
    ));
    assert_eq!(*first.room().state(), json!({"data":null,"limit":2}));
    for who in [&a, &b] {
        let Reply::Joined { actions, .. } = read(&mut first, who) else {
            panic!("缺少刷新")
        };
        assert_eq!(actions.len(), 2);
        assert_eq!(
            actions[1].meta["parameters"],
            json!({"format":"counter/v1","value":2})
        );
        assert!(first.pop(who).is_none());
    }
    Ok(())
}

#[test]
fn malformed_and_undeclared_changes_never_take_effect() -> Result<(), String> {
    let dir = fixture();
    let mut cache = Cache::new();
    for bad in [
        json!(null),
        json!(["counter/v1", 2]),
        json!({"format":"counter/v1"}),
        json!({"value":2}),
        json!({"format":"wrong","value":2}),
        json!({"format":"counter/v1","value":2,"field":"data"}),
    ] {
        let raw = json!({"payload":{"allow":true,"actions":[],"parameters":bad}}).to_string();
        decide(&dir, &raw);
        let mut room = open(&dir, &mut cache)?;
        let actor = join(&mut room, "A");
        assert!(
            matches!(
                request(&mut room, &actor, submit("send")),
                Reply::Rejected { .. }
            ),
            "{raw}"
        );
        assert_eq!(*room.room().state(), json!({"data":0,"limit":1}));
        assert_eq!(room.room().offers().len(), 3);
    }
    let mut core = dir.core();
    core.as_object_mut().unwrap().remove("parameters");
    core["actions"][1]
        .as_object_mut()
        .unwrap()
        .remove("publish_parameters");
    dir.write("core.json", core.to_string());
    decide(&dir, ACCEPT);
    let mut room = open(&dir, &mut cache)?;
    let who = join(&mut room, "A");
    assert!(
        matches!(request(&mut room,&who,submit("send")),Reply::Rejected{reason} if reason.contains("未开放局内参数"))
    );
    assert_eq!(*room.room().state(), json!({"data":0,"limit":1}));
    Ok(())
}

#[test]
fn initial_validation_including_child_calls_is_read_only_and_publication_is_explicit() {
    let dir = fixture();
    let mut cache = Cache::new();
    let mut core = dir.core();
    for invalid in [
        json!(null),
        json!({"module":"validate"}),
        json!({"module":"validate","field":null}),
        json!({"module":"validate","field":"missing"}),
        json!({"module":"step","field":"limit"}),
        json!({"module":"task","field":"limit"}),
    ] {
        let mut bad = core.clone();
        bad["parameters"] = invalid;
        dir.write("core.json", bad.to_string());
        assert!(open(&dir, &mut cache).is_err(), "{bad}");
    }
    let mut bad = core.clone();
    bad["actions"][0]["publish_parameters"] = json!(true);
    dir.write("core.json", bad.to_string());
    assert!(open(&dir, &mut cache).err().unwrap().contains("公布"));
    for index in [1, 2] {
        let mut bad = core.clone();
        bad["actions"][index]["publish_snapshot"] = json!("limit");
        dir.write("core.json", bad.to_string());
        let error = open(&dir, &mut cache).err().unwrap();
        assert!(error.contains("publish_parameters"), "{error}");
    }
    dir.write("core.json", core.to_string());
    for meta in [json!([]), json!({"parameters":null})] {
        let mut info: Value = serde_json::from_str(STEP).unwrap();
        info["meta"] = meta;
        dir.write(
            "step.wasm",
            guest(&info.to_string(), APPLY, NULL_REPLY, NULL_REPLY),
        );
        assert!(open(&dir, &mut cache).err().unwrap().contains("meta"));
    }
    dir.write("step.wasm", guest(STEP, APPLY, NULL_REPLY, NULL_REPLY));
    core["parameters"]["uses"] = json!({"part":{"module":"step","field":"data"}});
    dir.write("core.json", core.to_string());
    dir.write("validate.wasm", parent_step(&validator(), PORT, CALL, YES));
    let err = open(&dir, &mut cache).err().unwrap();
    assert!(err.contains("只读") && err.contains("part"), "{err}");
}
