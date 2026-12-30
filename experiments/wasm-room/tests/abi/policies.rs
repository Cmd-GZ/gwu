//! 用可控的客体检查收发调用的边界。真实的 Haskell 交接见 tests/routing.rs。
use super::{APPLY, CALL, Fixture, NULL_REPLY, PORT, STEP, guest, guest_if, parent_step};
use gwu_protocol::Reply;
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use serde_json::{Value, json};
use std::fs;

#[path = "../../support/peers.rs"]
mod peers;
use peers::{Host, join, read, request};

const CLOSE: &str = r#"{"payload":{"allow":true,"actions":[]}}"#;
const SEND: &str = r#"{"payload":{"reply":"ok","notices":[{"to":"B","payload":0}]}}"#;

fn descriptor(phase: &str) -> String {
    let output = match phase {
        "receive" => "input",
        "authorize" => "decision",
        "send" => "delivery",
        _ => unreachable!(),
    };
    STEP.replacen("other/v1", &format!("gwu.{phase}/v1"), 1)
        .replace("other/v1", &format!("gwu.{output}/v1"))
}

fn routed(bindings: &[(&str, &str)]) -> Fixture {
    let dir = Fixture::new();
    let mut core = dir.core();
    let mut catalog: Value =
        serde_json::from_slice(&fs::read(dir.0.join("catalog.json")).unwrap()).unwrap();
    for &(phase, reply) in bindings {
        core["routing"][phase] = json!({"module":phase});
        let file = format!("{phase}.wasm");
        catalog["modules"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":phase,"source":{"file":file}}));
        dir.write(&file, guest(&descriptor(phase), APPLY, reply, reply));
    }
    dir.write("core.json", core.to_string());
    dir.write("catalog.json", catalog.to_string());
    dir
}

fn open(dir: &Fixture, cache: &mut Cache) -> Result<Host, String> {
    Bundle::load(&dir.0, None, cache)?.open_routed("R", Default::default())
}

fn action(kind: &str) -> Value {
    json!({"type":kind,"action":"send","payload":1})
}

#[test]
fn policy_like_keys_in_an_action_result_are_only_data() -> Result<(), String> {
    let dir = Fixture::new();
    let body = json!({"allow":false,"actions":[],"notices":[{"to":"B","payload":1}]});
    let raw = json!({"payload":body}).to_string();
    dir.write("step.wasm", guest(STEP, APPLY, &raw, &raw));
    let mut room = open(&dir, &mut Cache::new())?;
    let a = join(&mut room, "A");
    let b = join(&mut room, "B");
    let reply = request(&mut room, &a, action("submit"));
    assert!(matches!(reply, Reply::Accepted { id:1, payload, .. } if payload == body));
    assert!(room.pop(&a).is_none() && room.pop(&b).is_none());
    assert_eq!(room.room().offers().len(), 1);
    Ok(())
}

#[test]
fn policies_only_see_their_field_at_the_right_time() -> Result<(), String> {
    let dir = routed(&[("receive", "{}"), ("authorize", "{}"), ("send", "{}")]);
    let mut core = dir.core();
    core["state"] = json!({"fields":[
        {"id":"visible","format":"counter/v1","initial":1234},
        {"id":"private","format":"counter/v1","initial":"hidden"}
    ]});
    core["actions"][0]["steps"][0]["field"] = json!("visible");
    core["tasks"] = json!([]);
    // 正常动作会将 1234 改为 JSON null。校验三次客体调用实际看到的状态字节，
    // 不依赖参数对象中各键的顺序。状态段为 4 字节也排除了传入整个房间的情况。
    for (phase, expected, response) in [
        ("receive", b"1234", r#"{"payload":1}"#),
        ("authorize", b"1234", r#"{"payload":{"allow":true}}"#),
        ("send", b"null", r#"{"payload":{"reply":"ok"}}"#),
    ] {
        core["routing"][phase]["field"] = json!("visible");
        let check = format!(
            "(i32.and (i32.eq (local.get 3) (i32.const 4))
                      (i32.eq (i32.load (local.get 0)) (i32.const {})))",
            u32::from_le_bytes(*expected)
        );
        dir.write(
            &format!("{phase}.wasm"),
            guest_if(&descriptor(phase), APPLY, &check, response, "{}"),
        );
    }
    dir.write("core.json", core.to_string());
    let mut room = open(&dir, &mut Cache::new())?;
    let a = join(&mut room, "A");
    assert!(
        matches!(request(&mut room, &a, action("preview")), Reply::Preview { payload, .. } if payload == "ok")
    );
    assert_eq!(room.room().state()["visible"], 1234);
    assert!(
        matches!(request(&mut room, &a, action("submit")), Reply::Accepted { id:1, payload, .. } if payload == "ok")
    );
    assert_eq!(
        room.room().state(),
        &json!({"visible":null,"private":"hidden"})
    );
    Ok(())
}

#[test]
fn policy_bindings_are_checked_even_before_the_first_connection() {
    let dir = routed(&[("authorize", CLOSE)]);
    let mut cache = Cache::new();
    let mut core = dir.core();
    let mut invalid = |why: &str| {
        let error = open(&dir, &mut cache).err().expect("错误绑定不应开房");
        assert!(error.contains(why), "{error}");
    };
    for bad in [
        Value::Null,
        json!({}),
        json!([]),
        json!({"authorize":null}),
        json!({"authorize":["authorize"]}),
        json!({"unknown":{"module":"step"}}),
        json!({"authorize":{"module":"step","extra":true}}),
    ] {
        let mut wrong = core.clone();
        wrong["routing"] = bad;
        dir.write("core.json", wrong.to_string());
        invalid("core.json");
    }
    for (binding, why) in [
        (json!({"module":"step"}), "格式不匹配"),
        (json!({"module":"task"}), "定时模块"),
        (json!({"module":"authorize","field":null}), "状态格式"),
        (json!({"module":"absent"}), "routing.authorize"),
        (json!({"module":"authorize","default":"x"}), "仅指定一项"),
    ] {
        let mut wrong = core.clone();
        wrong["routing"]["authorize"] = binding;
        dir.write("core.json", wrong.to_string());
        invalid(why);
    }
    dir.write("core.json", core.to_string());
    let info = descriptor("authorize").replace("true", "false");
    dir.write("authorize.wasm", guest(&info, APPLY, CLOSE, CLOSE));
    invalid("不支持预览");
    core["actions"] = json!([]);
    dir.write("core.json", core.to_string());
    invalid("至少一个动作");
}

#[test]
fn malformed_decisions_and_deliveries_cannot_commit_a_pending_action() -> Result<(), String> {
    let mut cache = Cache::new();
    for (phase, body, why) in [
        ("receive", NULL_REPLY, "只读"),
        ("authorize", r#"{"payload":{}}"#, "routing.authorize"),
        ("authorize", r#"{"payload":[true,[]]}"#, "具名对象"),
        (
            "authorize",
            r#"{"payload":{"allow":false,"actions":[]}}"#,
            "拒绝",
        ),
        (
            "authorize",
            r#"{"payload":{"allow":true,"actions":null}}"#,
            "routing.authorize",
        ),
        (
            "authorize",
            r#"{"payload":{"allow":true,"limits":4}}"#,
            "routing.authorize",
        ),
        (
            "authorize",
            r#"{"payload":{"allow":true,"\u0061llow":true}}"#,
            "重复",
        ),
        (
            "authorize",
            r#"{"payload":{"allow":true,"actions":["unknown"]}}"#,
            "未声明",
        ),
        (
            "authorize",
            r#"{"payload":{"allow":true,"actions":["send","send"]}}"#,
            "重复",
        ),
        (
            "send",
            r#"{"payload":{"reply":0,"actions":[]}}"#,
            "routing.send",
        ),
        (
            "send",
            r#"{"payload":{"reply":0,"notices":[["B",0]]}}"#,
            "routing.send",
        ),
        (
            "send",
            r#"{"payload":{"reply":0,"notices":[{"to":"X","payload":0}]}}"#,
            "未加入",
        ),
        (
            "send",
            r#"{"payload":{"reply":0,"notices":[{"to":"B","payload":1},{"to":"B","payload":2}]}}"#,
            "重复通知",
        ),
        ("send", r#"{"next":null,"payload":{"reply":0}}"#, "只读"),
    ] {
        // 发包失败时授权已通过且提议关掉所有动作。
        let dir = if phase == "send" {
            routed(&[("authorize", CLOSE), ("send", body)])
        } else {
            routed(&[(phase, body)])
        };
        let mut room = open(&dir, &mut cache)?;
        let a = join(&mut room, "A");
        let b = join(&mut room, "B");
        let _waiting = room.connect("X")?;
        for kind in ["preview", "submit"] {
            let reply = request(&mut room, &a, action(kind));
            assert!(
                matches!(&reply, Reply::Rejected {reason} if reason.contains(why)),
                "{phase} {body} {reply:?}"
            );
            assert!(room.pop(&b).is_none() && room.pop(&a).is_none());
            assert_eq!(room.room().state(), &json!("初"));
            assert_eq!(room.room().offers().len(), 1);
            assert_eq!(room.room().clock(), 0);
        }
    }
    Ok(())
}

#[test]
fn private_policy_calls_and_resumes_cannot_write_even_their_bound_field() -> Result<(), String> {
    let dir = routed(&[("authorize", CLOSE)]);
    let mut core = dir.core();
    core["routing"]["authorize"]["uses"] = json!({"part":{"module":"step"}});
    dir.write("core.json", core.to_string());
    let mut cache = Cache::new();
    for (child, resume, err) in [
        (NULL_REPLY, CLOSE, Some("依赖「part」")),
        (r#"{"payload":0}"#, NULL_REPLY, Some("只读")),
        (r#"{"payload":0}"#, CLOSE, None),
    ] {
        // 同一份 step 也用作正常动作。可否写入取决于本次调用的用途。
        dir.write("step.wasm", guest(STEP, APPLY, child, child));
        dir.write(
            "authorize.wasm",
            parent_step(&descriptor("authorize"), PORT, CALL, resume),
        );
        let mut room = open(&dir, &mut cache)?;
        let a = join(&mut room, "A");
        let reply = request(&mut room, &a, action("submit"));
        if let Some(why) = err {
            assert!(
                matches!(&reply, Reply::Rejected{reason} if reason.contains(why) && reason.contains("只读")),
                "{reply:?}"
            );
            assert_eq!(room.room().offers().len(), 1);
        } else {
            assert!(matches!(reply, Reply::Accepted { id: 1, .. }));
            assert!(room.room().offers().is_empty());
        }
        assert_eq!(room.room().state(), &json!("初"));
    }
    Ok(())
}

#[test]
fn swapping_a_policy_changes_only_new_rooms_and_can_close_all_actions_without_stopping_time()
-> Result<(), String> {
    let deny = r#"{"payload":{"allow":false}}"#;
    let dir = routed(&[("authorize", deny), ("send", SEND)]);
    let mut cache = Cache::new();
    let mut old = open(&dir, &mut cache)?;
    dir.write(
        "authorize.wasm",
        guest(&descriptor("authorize"), APPLY, CLOSE, CLOSE),
    );
    let mut new = open(&dir, &mut cache)?;
    let a = join(&mut old, "A");
    // B 未加入旧房间。此处仍应报拒绝，不能越过判权先尝试发包。
    assert!(
        matches!(request(&mut old,&a,action("submit")),Reply::Rejected{reason} if reason.contains("策略拒绝"))
    );
    let a = join(&mut new, "A");
    let b = join(&mut new, "B");
    assert!(
        matches!(request(&mut new,&a,action("preview")),Reply::Preview{payload,..} if payload == "ok")
    );
    assert!(new.pop(&b).is_none());
    assert!(
        matches!(request(&mut new,&a,action("submit")),Reply::Accepted{id:1,payload,..} if payload == "ok")
    );
    assert!(matches!(read(&mut new,&b),Reply::Notice{id:1,payload,..} if payload == 0));
    for link in [&a, &b] {
        assert!(matches!(read(&mut new,link),Reply::Joined{actions,..} if actions.is_empty()));
    }
    assert_eq!(new.room().state(), &Value::Null);
    new.tick()?;
    assert_eq!(new.room().state(), &json!(3));
    assert_eq!(old.room().state(), &json!("初"));
    assert_eq!(old.room().offers().len(), 1);
    Ok(())
}
