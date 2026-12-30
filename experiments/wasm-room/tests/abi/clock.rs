//! 客体能看到的拍输入、私有调用和新加入者可见的状态都由装配限定。
use super::{APPLY, CALL, Fixture, NULL_REPLY, PORT, STEP, TASK, TICK, guest, parent_guest};
use gwu_protocol::{Reply, Request};
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use serde_json::{Value, json};

const COUNT: &str = "gwu.tick-count/v1";

fn counted(input: Value) -> String {
    let mut info: Value = serde_json::from_str(TASK).unwrap();
    info["input"] = input;
    info.to_string()
}

// 把整个实参原样作为下一状态返回，既能看到多传的字段，也不依赖 JSON 键序。
fn record_argument(description: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module
      (memory (export "memory") 1)
      (func (export "_initialize"))
      (func (export "malloc") (param i32) (result i32) (i32.const 1024))
      (data (i32.const 0) {description:?})
      (data (i32.const 500) "{{\"next\":")
      (func (export "gwu_describe_v1") (param i32 i32 i32 i32) (result i32)
        (memory.copy (local.get 0) (i32.const 0) (i32.const {length})) (i32.const {length}))
      (func (export "gwu_tick_v1") (param $buf i32) (param $len i32) (param i32) (param $split i32)
        (result i32)
        (local.set $len (i32.sub (local.get $len) (local.get $split)))
        (memory.copy (i32.add (local.get $buf) (i32.const 8))
                     (i32.add (local.get $buf) (local.get $split)) (local.get $len))
        (memory.copy (local.get $buf) (i32.const 500) (i32.const 8))
        (i32.store8 offset=8 (i32.add (local.get $buf) (local.get $len)) (i32.const 125))
        (i32.add (local.get $len) (i32.const 9))))"#,
        length = description.len()
    ))
    .unwrap()
}

#[test]
fn clock_input_requires_two_matching_declarations_and_only_counts_joined_peers()
-> Result<(), String> {
    let dir = Fixture::new();
    let mut core = dir.core();
    let mut cache = Cache::new();
    let mut load = || Bundle::load(&dir.0, None, &mut cache);
    dir.write("task.wasm", record_argument(TASK));
    let legacy = load()?;
    assert!(
        serde_json::from_str::<Value>(legacy.snapshot()).unwrap()["core"]["tasks"][0]
            .get("input")
            .is_none()
    );
    let mut old = legacy.open("R")?;
    old.tick()?;
    assert_eq!(old.room().state(), &json!(1));

    let info = counted(json!(COUNT));
    dir.write("task.wasm", record_argument(&info));
    let error = load().err().expect("不能仅凭客体请求提供人数");
    assert!(
        error.contains("时钟输入") && error.contains("事件流"),
        "{error}"
    );
    core["tasks"][0]["input"] = json!(COUNT);
    dir.write("core.json", core.to_string());
    dir.write("task.wasm", record_argument(TASK));
    assert!(load().err().unwrap().contains("时钟输入"));
    dir.write("task.wasm", record_argument(&info));
    let bundle = load()?;
    let mut session = bundle.open("R")?;
    for (tick, joined) in [(1, 0), (2, 1), (3, 0)] {
        if tick == 2 {
            session.handle(Request::Join { room: "R".into() })?;
        }
        if tick == 3 {
            session.disconnect();
        }
        assert!(session.tick()?.is_empty());
        assert_eq!(
            session.room().state(),
            &json!({"tick":tick,"joined":joined})
        );
    }
    // 内部任务也只拿拍号和已加入人数，不能读取成员名单和未加入者。
    core["tasks"] = json!([{"source":{"module":"task"},"input":COUNT}]);
    dir.write("core.json", core.to_string());
    let mut shared = load()?.open_routed("R", Default::default())?;
    let waiting = shared.connect("waiting")?;
    let a = super::peers::join(&mut shared, "first");
    let _b = super::peers::join(&mut shared, "second");
    shared.tick()?;
    assert_eq!(shared.room().state(), &json!({"tick":1,"joined":2}));
    shared.disconnect(&a);
    shared.tick()?;
    assert_eq!(shared.room().state(), &json!({"tick":2,"joined":1}));
    assert!(shared.pop(&waiting).is_none());
    Ok(())
}

#[test]
fn only_the_format_string_can_opt_in() {
    let dir = Fixture::new();
    let mut core = dir.core();
    for invalid in [
        Value::Null,
        json!("Number"),
        json!("unknown/v1"),
        json!({(COUNT):null}),
        json!([COUNT]),
    ] {
        core["tasks"][0]["input"] = invalid.clone();
        dir.write("core.json", core.to_string());
        dir.write("task.wasm", record_argument(&counted(json!(COUNT))));
        assert!(dir.join().is_err(), "Core 接受了 {invalid}");
        core["tasks"][0]["input"] = json!(COUNT);
        dir.write("core.json", core.to_string());
        dir.write("task.wasm", record_argument(&counted(invalid.clone())));
        assert!(dir.join().is_err(), "客体接受了 {invalid}");
    }
}

fn caller(resume: &str) -> Vec<u8> {
    let desc = format!(
        r#"{{"abi":"room-call/v1","kind":"task","state":"counter/v1","output":"other/v1","requires":[{PORT}]}}"#
    );
    parent_guest(&desc, TICK, CALL, resume)
}

#[test]
fn timed_calls_use_private_steps_and_share_rollback_and_budget() -> Result<(), String> {
    let dir = Fixture::new();
    let mut core = dir.core();
    core["actions"] = json!([]);
    dir.write("core.json", core.to_string());
    dir.write("task.wasm", caller("{}"));
    assert!(dir.join().err().unwrap().contains("part"));
    core["tasks"][0]["source"]["uses"] = json!({"part":{"module":"task"}});
    dir.write("core.json", core.to_string());
    assert!(dir.join().is_err());
    core["tasks"][0]["source"]["uses"] = json!({"part":{"module":"step"}});
    dir.write("core.json", core.to_string());
    let info = STEP.replace("true", "false");
    let child = |step: &str| dir.write("step.wasm", guest(step, APPLY, NULL_REPLY, NULL_REPLY));
    child(&info.replace("other/v1", "wrong/v1"));
    assert!(dir.join().err().unwrap().contains("格式"));
    child(&info);
    // 私有动作没有预览要求。子调用写了 null，即使没有公开事件也要提交。
    let mut live = dir.join()?;
    assert!(live.room().offers().is_empty());
    assert!(live.tick()?.is_empty());
    assert_eq!(live.room().state(), &Value::Null);
    for (resume, why) in [(CALL, "调用次数"), (r#"{"other":1}"#, "无效结果")] {
        dir.write("task.wasm", caller(resume));
        let mut live = dir.join()?;
        let err = live.tick().unwrap_err();
        assert!(err.contains(why), "{err}");
        assert_eq!(live.room().state(), &json!("初"));
        assert_eq!(live.room().clock(), 0);
    }
    Ok(())
}

fn split_fields(dir: &Fixture) -> Value {
    let mut core = dir.core();
    core["state"] = json!({"fields":[
        {"id":"public","format":"counter/v1","initial":"初"},
        {"id":"secret","format":"counter/v1","initial":"hidden"}
    ]});
    core["actions"][0]["steps"][0]["field"] = json!("public");
    core["tasks"][0]["source"]["field"] = json!("public");
    core
}

#[test]
fn only_the_named_entry_field_is_in_join_snapshots() -> Result<(), String> {
    let dir = Fixture::new();
    let mut core = split_fields(&dir);
    dir.write("core.json", core.to_string());
    assert_eq!(dir.join()?.room().offers()[0].meta, Some(Value::Null));
    for wrong in [Value::Null, json!("secret"), json!(""), json!(true)] {
        core["actions"][0]["publish_snapshot"] = wrong;
        dir.write("core.json", core.to_string());
        assert!(dir.join().is_err(), "{core}");
    }
    core["actions"][0]["publish_snapshot"] = json!("public");
    dir.write("core.json", core.to_string());
    for meta in [json!("text"), json!({"snapshot":null})] {
        let mut info: Value = serde_json::from_str(STEP).unwrap();
        info["meta"] = meta;
        dir.write(
            "step.wasm",
            guest(&info.to_string(), APPLY, NULL_REPLY, NULL_REPLY),
        );
        assert!(dir.join().err().unwrap().contains("snapshot"));
    }
    let info = STEP.replace(
        r#""preview":true"#,
        r#""preview":true,"meta":{"label":"counter"}"#,
    );
    dir.write("step.wasm", guest(&info, APPLY, NULL_REPLY, NULL_REPLY));
    let mut host = dir.join()?;
    let current =
        |value: Value| json!({"label":"counter","snapshot":{"format":"counter/v1","value":value}});
    assert_eq!(host.room().offers()[0].meta, Some(current(json!("初"))));
    host.tick()?;
    host.disconnect();
    let Reply::Joined { actions, .. } = host.handle(Request::Join { room: "R".into() })? else {
        panic!("缺少清单")
    };
    assert_eq!(actions[0].meta, current(json!(3)));
    host.handle(Request::Submit {
        action: "send".into(),
        payload: json!(1),
    })?;
    assert_eq!(host.room().offers()[0].meta, Some(current(Value::Null)));
    assert_eq!(host.room().state()["secret"], "hidden");
    Ok(())
}

#[test]
fn a_small_update_cannot_make_the_next_join_snapshot_unsendable() -> Result<(), String> {
    use super::peers::{join, queue, read};
    use gwu_roomserver::Limits;

    let dir = Fixture::new();
    let mut core = split_fields(&dir);
    core["actions"][0]["publish_snapshot"] = json!("public");
    dir.write("core.json", core.to_string());
    // "初" 占 3 字节，"abcd" 占 4 字节。事件本身始终能投递。
    dir.write(
        "task.wasm",
        guest(TASK, TICK, r#"{"next":"abcd","payload":1}"#, "{}"),
    );
    let bundle = Bundle::load(&dir.0, None, &mut Cache::new())?;
    let mut probe = bundle.open_routed("R", Limits::default())?;
    let who = probe.connect("A")?;
    queue(&mut probe, &who, json!({"type":"join","room":"R"}));
    let size = probe.pop(&who).unwrap().len();
    for line_bytes in [size, size + 1] {
        let mut host = bundle.open_routed(
            "R",
            Limits {
                line_bytes,
                ..Limits::default()
            },
        )?;
        let a = join(&mut host, "A");
        let expected = if line_bytes == size {
            assert!(host.tick().unwrap_err().contains("上限"));
            assert_eq!(host.room().clock(), 0);
            assert!(host.pop(&a).is_none());
            "初"
        } else {
            host.tick()?;
            assert!(matches!(read(&mut host,&a),Reply::Update{tick:1,payload,..} if payload==1));
            assert!(host.pop(&a).is_none());
            "abcd"
        };
        let b = host.connect("B")?;
        queue(&mut host, &b, json!({"type":"join","room":"R"}));
        let Reply::Joined { actions, .. } = read(&mut host, &b) else {
            panic!("应能取得当前快照")
        };
        assert_eq!(actions[0].meta["snapshot"]["value"], expected);
        assert_eq!(host.room().state()["public"], expected);
    }
    Ok(())
}
