//! 只用本地 WAT 样本检查装配和响应边界，不需要编译示例客体。
use std::{fs, path::PathBuf};

#[path = "abi/parameters.rs"]
mod parameters;
#[path = "../support/peers.rs"]
mod peers;
#[path = "abi/policies.rs"]
mod policies;
#[path = "../support/scratch.rs"]
mod scratch;

use gwu_protocol::{Reply, Request};
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use serde_json::{Value, json};

const STEP: &str = r#"{"abi":"room-json/v1","kind":"step","state":"counter/v1","input":"other/v1","output":"other/v1","preview":true}"#;
const TASK: &str =
    r#"{"abi":"room-json/v1","kind":"task","state":"counter/v1","output":"other/v1"}"#;
const APPLY: &str = "gwu_apply_v1";
const TICK: &str = "gwu_tick_v1";
const NULL_REPLY: &str = r#"{"next":null,"payload":null}"#;

// 初始状态含多字节字符。按字节偏移读取参数或时钟（1 或 2），选择原始回复。
fn guest(info: &str, entry: &str, one: &str, two: &str) -> Vec<u8> {
    guest_if(
        info,
        entry,
        "(i32.eq (i32.load8_u (i32.add (local.get 0) (local.get 3))) (i32.const 49))",
        one,
        two,
    )
}

fn guest_if(info: &str, entry: &str, condition: &str, one: &str, two: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module
            (memory (export "memory") 2)
            (func (export "_initialize"))
            (func (export "malloc") (param i32) (result i32) (i32.const 1024))
            (data (i32.const 0) {info:?})
            (data (i32.const 512) {one:?})
            (data (i32.const 768) {two:?})
            (func $copy (param i32 i32 i32) (result i32)
                (memory.copy (local.get 0) (local.get 1) (local.get 2)) (local.get 2))
            (func (export "gwu_describe_v1") (param i32 i32 i32 i32) (result i32)
                (call $copy (local.get 0) (i32.const 0) (i32.const {})))
            (func (export "{entry}") (param i32 i32 i32 i32) (result i32)
                (if (result i32)
                    {condition}
                    (then (call $copy (local.get 0) (i32.const 512) (i32.const {})))
                    (else (call $copy (local.get 0) (i32.const 768) (i32.const {}))))))"#,
        info.len(),
        one.len(),
        two.len()
    ))
    .unwrap()
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let dir = Self(scratch::create());
        dir.write(
            "core.json",
            r#"{
                "version":1,"id":"test","state":{"format":"counter/v1","initial":"初"},
                "actions":[{"id":"send","input":"other/v1","output":"other/v1",
                            "preview":true,"steps":[{"module":"step"}]}],
                "tasks":[{"stream":"count","source":{"module":"task"},"output":"other/v1"}]
            }"#,
        );
        dir.write(
            "catalog.json",
            r#"{
                "version":1,"modules":[
                    {"id":"step","source":{"file":"step.wasm"}},
                    {"id":"task","source":{"file":"task.wasm"}}]
            }"#,
        );
        dir.write("step.wasm", guest(STEP, APPLY, NULL_REPLY, NULL_REPLY));
        dir.write(
            "task.wasm",
            guest(TASK, TICK, r#"{"next":3}"#, r#"{"payload":null}"#),
        );
        dir
    }

    fn write(&self, file: &str, data: impl AsRef<[u8]>) {
        fs::write(self.0.join(file), data).unwrap();
    }

    fn core(&self) -> Value {
        serde_json::from_slice(&fs::read(self.0.join("core.json")).unwrap()).unwrap()
    }

    fn join(&self) -> Result<gwu_roomserver::Session<'static, Value>, String> {
        let mut session = Bundle::load(&self.0, None, &mut Cache::new())?.open("R")?;
        session.handle(Request::Join { room: "R".into() })?;
        Ok(session)
    }
}

fn stateless(info: &str) -> String {
    info.replace(r#""state":"counter/v1","#, "")
}

#[test]
fn stateless_descriptors_must_omit_state_even_when_field_is_null() -> Result<(), String> {
    let reply = r#"{"payload":null}"#;
    for (file, entry, info, binding, path) in [
        (
            "step.wasm",
            APPLY,
            STEP,
            "/actions/0/steps/0",
            "动作「send」 步骤 1",
        ),
        (
            "task.wasm",
            TICK,
            TASK,
            "/tasks/0/source",
            "事件流「count」",
        ),
    ] {
        let dir = Fixture::new();
        let mut spec = dir.core();
        spec.pointer_mut(binding).unwrap()["field"] = Value::Null;
        dir.write("core.json", spec.to_string());
        let invalid = info.replace(r#""state":"counter/v1""#, r#""state":null"#);
        dir.write(file, guest(&invalid, entry, reply, reply));
        let error = dir.join().err().expect("显式 state: null 必须拒绝");
        assert!(
            error.contains(path) && error.contains(file) && error.contains("state"),
            "{error}"
        );
        dir.write(file, guest(&stateless(info), entry, reply, reply));
        dir.join()?;
    }
    Ok(())
}

#[test]
fn registration_errors_identify_the_action_step_or_task() {
    for (file, entry, info, field, path) in [
        ("step", APPLY, STEP, "input", "动作「send」 步骤 1"),
        ("step", APPLY, STEP, "output", "动作「send」 步骤 1"),
        ("task", TICK, TASK, "output", "事件流「count」"),
    ] {
        let dir = Fixture::new();
        let mut invalid: Value = serde_json::from_str(info).unwrap();
        invalid[field] = json!(" ");
        dir.write(
            &format!("{file}.wasm"),
            guest(&invalid.to_string(), entry, "{}", "{}"),
        );
        let error = dir.join().err().expect("空白格式必须拒绝");
        assert!(
            error.contains("Core「test」")
                && error.contains(path)
                && error.contains(file)
                && error.contains("缺少"),
            "{error}"
        );
        if entry == TICK {
            let mut spec = dir.core();
            spec["tasks"][0] = json!({"source":{"module":"task"}});
            dir.write("core.json", spec.to_string());
            let error = dir.join().err().expect("内部任务也要校验已声明的格式");
            assert!(
                error.contains("内部定时任务 1") && error.contains(file),
                "{error}"
            );
        }
    }
}

#[test]
fn unbound_steps_and_tasks_cannot_change_state_even_to_null() -> Result<(), String> {
    let dir = Fixture::new();
    let mut spec = dir.core();
    spec["actions"][0]["steps"][0]["field"] = Value::Null;
    spec["tasks"][0]["source"]["field"] = Value::Null;
    dir.write("core.json", spec.to_string());
    dir.write(
        "step.wasm",
        guest(&stateless(STEP), APPLY, NULL_REPLY, r#"{"payload":3}"#),
    );
    dir.write(
        "task.wasm",
        guest(&stateless(TASK), TICK, r#"{"next":7,"payload":0}"#, "{}"),
    );
    let mut live = dir.join()?;
    let submit = |n| Request::Submit {
        action: "send".into(),
        payload: json!(n),
    };
    for action in [
        Request::Preview {
            action: "send".into(),
            payload: json!(1),
        },
        submit(1),
    ] {
        let err = live.handle(action).unwrap_err();
        assert!(err.contains("无状态"), "{err}");
    }
    let err = live.tick().unwrap_err();
    assert!(err.contains("无状态"), "{err}");
    assert_eq!(live.room().clock(), 0);
    assert!(
        matches!(live.handle(submit(2))?, Reply::Accepted {id:1, payload, ..} if payload == json!(3))
    );
    assert_eq!(live.room().state(), &json!("初"));
    Ok(())
}

#[test]
fn scope_must_agree_with_the_room_and_the_guest() -> Result<(), String> {
    let dir = Fixture::new();
    let mut spec = dir.core();
    let step = "/actions/0/steps/0/field";
    spec["actions"][0]["steps"][0]["field"] = Value::Null;
    dir.write("core.json", spec.to_string());
    let reason = dir.join().err().expect("有状态组件不能绑定为空");
    assert!(
        reason.contains("counter/v1") && reason.contains("无状态"),
        "{reason}"
    );
    dir.write("step.wasm", guest(&stateless(STEP), APPLY, "{}", "{}"));
    spec["state"] = json!({"fields":[{"id":"x","format":"counter/v1","initial":7}]});
    *spec.pointer_mut(step).unwrap() = json!("x");
    dir.write("core.json", spec.to_string());
    let reason = dir.join().err().expect("无状态组件不能绑定字段");
    assert!(
        reason.contains("counter/v1") && reason.contains("无状态"),
        "{reason}"
    );
    spec.as_object_mut().unwrap().remove("state");
    spec["tasks"] = json!([]);
    for invalid in [json!("x"), json!(false), json!([]), json!({})] {
        *spec.pointer_mut(step).unwrap() = invalid;
        dir.write("core.json", spec.to_string());
        assert!(dir.join().is_err(), "{spec}");
    }
    Ok(())
}

#[test]
fn an_internal_only_task_needs_no_public_format_and_cannot_be_published() -> Result<(), String> {
    let dir = Fixture::new();
    let info = r#"{"abi":"room-json/v1","kind":"task","state":"counter/v1"}"#;
    dir.write("task.wasm", guest(info, TICK, r#"{"next":1}"#, "{}"));
    let mut spec = dir.core();
    let err = dir.join().err().expect("任务没有声明公开输出");
    assert!(err.contains("未声明公开输出"), "{err}");
    for bad in [
        json!({"stream":"count"}),
        json!({"output":"other/v1"}),
        json!({"output":null,"stream":null}),
        json!({"streams":"typo"}),
    ] {
        spec["tasks"][0] = bad;
        spec["tasks"][0]["source"] = json!({"module":"task"});
        dir.write("core.json", spec.to_string());
        assert!(dir.join().is_err(), "流声明不完整时不应降为内部任务 {spec}");
    }
    spec["tasks"][0] = json!({"source":{"module":"task"}});
    dir.write("core.json", spec.to_string());
    let mut live = dir.join()?;
    assert!(live.tick()?.is_empty());
    assert_eq!(live.room().state(), &json!(1));
    Ok(())
}

#[test]
fn a_room_can_publish_clock_events_without_any_actions_or_state() -> Result<(), String> {
    let dir = Fixture::new();
    dir.write(
        "core.json",
        r#"{"version":1,"id":"ticks","tasks":[
        {"stream":"count","source":{"module":"task"},"output":"other/v1"}
    ]}"#,
    );
    dir.write(
        "task.wasm",
        guest(&stateless(TASK), TICK, "{}", r#"{"payload":2}"#),
    );
    let mut live = dir.join()?;
    assert!(live.tick()?.is_empty());
    assert!(
        matches!(live.tick()?.as_slice(), [Reply::Update {tick:2, payload, ..}] if payload == &json!(2))
    );
    Ok(())
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn records_need_field_names_even_inside_a_declaration_or_lock() -> Result<(), String> {
    let dir = Fixture::new();
    let mut cache = Cache::new();
    let lock = dir.0.join("locked.json");
    let original = Bundle::load(&dir.0, None, &mut cache)?;
    dir.write("locked.json", original.snapshot());
    for (file, field, order) in [
        ("core.json", "/state", "format initial"),
        ("core.json", "/actions/0", "id input output preview steps"),
        ("core.json", "/tasks/0", "stream source output"),
        ("catalog.json", "/modules/0", "id source"),
        ("catalog.json", "/modules/0/source", "file sha256"),
        ("locked.json", "/core", "version id state actions tasks"),
        ("locked.json", "/modules/0/source", "file sha256"),
    ] {
        let text = fs::read(dir.0.join(file)).unwrap();
        let mut doc: Value = serde_json::from_slice(&text).unwrap();
        let row = doc.pointer_mut(field).unwrap();
        *row = Value::Array(
            order
                .split_whitespace()
                .map(|name| row[name].clone())
                .collect(),
        );
        dir.write(file, doc.to_string());
        let pinned = (file == "locked.json").then_some(lock.as_path());
        let why = Bundle::load(&dir.0, pinned, &mut cache).err().expect(field);
        assert!(why.contains("JSON 对象"), "{field} {why}");
        dir.write(file, text);
    }
    let catalog = fs::read_to_string(dir.0.join("catalog.json")).unwrap();
    for invalid in [
        catalog.replace(r#""modules":"#, r#""defaults":[["x","step"]],"modules":"#),
        catalog.replace(r#""id":"step""#, r#""id":"step","id":"step""#),
    ] {
        dir.write("catalog.json", invalid);
        assert!(Bundle::load(&dir.0, None, &mut cache).is_err());
    }
    Ok(())
}

#[test]
fn cached_code_still_requires_compatible_declarations_and_exports() -> Result<(), String> {
    let dir = Fixture::new();
    let mut cache = Cache::new();
    Bundle::load(&dir.0, None, &mut cache)?;
    for (info, entry, expected) in [
        (
            STEP.replace("room-json/v1", "room-json/v2"),
            APPLY,
            "room-json/v2",
        ),
        (
            STEP.replace("counter/v1", "counter/v2"),
            APPLY,
            "counter/v2",
        ),
        (TASK.to_owned(), TICK, "send"),
        (STEP.to_owned(), "gwu_apply_v2", APPLY),
    ] {
        let wasm = guest(&info, entry, "{}", "{}");
        cache.bind(&wasm, "gwu_describe_v1").unwrap();
        dir.write("step.wasm", wasm);
        let err = Bundle::load(&dir.0, None, &mut cache)
            .err()
            .expect("错误绑定应被拒绝");
        assert!(err.contains(expected), "{entry} {info} {err}");
    }
    Ok(())
}

#[test]
fn invalid_replies_leave_state_and_id_available_for_a_null_reply() -> Result<(), String> {
    let dir = Fixture::new();
    let submit = |n| Request::Submit {
        action: "send".into(),
        payload: json!(n),
    };
    for bad in [
        r#"{"next":9}"#,
        r#"{"next":9,"payload":0,"extra":1}"#,
        r#"{"next":9,"payload":0,"payload":1}"#,
        r#"{"next":{"x":1,"\u0078":2},"payload":9}"#,
        r#"{"next":9,"payload":[{"x":0,"x":1}]}"#,
        r#"{"next":9,"payload":18446744073709551616}"#,
        r#"{"next":1e-500,"payload":0}"#,
        "[9,0]",
        "{",
    ] {
        dir.write("step.wasm", guest(STEP, APPLY, bad, NULL_REPLY));
        let mut session = dir.join()?;
        assert!(session.handle(submit(1)).is_err(), "{bad}");
        assert_eq!(session.room().state(), &json!("初"));
        assert!(matches!(
            session.handle(submit(2))?,
            Reply::Accepted {
                id: 1,
                payload: Value::Null,
                ..
            }
        ));
        assert_eq!(session.room().state(), &Value::Null);
    }
    Ok(())
}

#[test]
fn silent_tick_changes_state_and_a_null_event_preserves_it() -> Result<(), String> {
    let dir = Fixture::new();
    let mut session = dir.join()?;
    assert!(session.tick()?.is_empty());
    assert_eq!(session.room().clock(), 1);
    assert_eq!(session.room().state(), &json!(3));
    assert!(matches!(
        session.tick()?.as_slice(),
        [Reply::Update {
            tick: 2,
            payload: Value::Null,
            ..
        }]
    ));
    assert_eq!(session.room().state(), &json!(3));
    Ok(())
}

#[test]
fn a_deep_initial_value_cannot_produce_an_unreadable_lock() {
    let dir = Fixture::new();
    let file = dir.0.join("core.json");
    let source = fs::read_to_string(&file).unwrap();
    // 未锁定时恰好可读，套入锁定清单会多一层嵌套。
    let nested = format!("{}0{}", "[".repeat(125), "]".repeat(125));
    fs::write(file, source.replace("\"初\"", &nested)).unwrap();
    let error = Bundle::load(&dir.0, None, &mut Cache::new()).err().unwrap();
    assert!(error.contains("锁定清单无法读回"), "{error}");
}

#[test]
fn unsupported_initial_numbers_never_produce_a_rounded_lock() {
    let dir = Fixture::new();
    let text = fs::read_to_string(dir.0.join("core.json")).unwrap();
    for token in ["18446744073709551616", "18446744073709551617", "1e-500"] {
        dir.write("core.json", text.replace("\"初\"", token));
        let reason = Bundle::load(&dir.0, None, &mut Cache::new()).err().unwrap();
        assert!(
            reason.contains("core.json") && reason.contains("字节"),
            "{reason}"
        );
    }
}

#[test]
fn actions_and_ticks_commit_all_fields_or_none() -> Result<(), String> {
    let dir = Fixture::new();
    let state = json!({"fields":[
        {"id":"left","format":"counter/v1","initial":0},
        {"id":"right","format":"counter/v1","initial":1}
    ]});
    let mut spec = json!({"version":1,"id":"pair","state":state,"actions":[{
        "id":"send","input":"other/v1","output":"other/v1","preview":true,
        "steps":[{"module":"step","field":"left"},{"module":"task","field":"right"}]
    }]});
    dir.write("core.json", spec.to_string());
    let one = r#"{"next":7,"payload":1}"#;
    let two = r#"{"next":null,"payload":2}"#;
    dir.write("step.wasm", guest(STEP, APPLY, one, two));
    dir.write(
        "task.wasm",
        guest(STEP, APPLY, "{}", r#"{"next":4,"payload":5}"#),
    );
    let before = json!({"left":0,"right":1});
    let mut session = dir.join()?;
    let send = |payload| Request::Submit {
        action: "send".into(),
        payload,
    };
    assert!(session.handle(send(json!(1))).is_err());
    assert_eq!(session.room().state(), &before);
    let preview = session.handle(Request::Preview {
        action: "send".into(),
        payload: json!(2),
    })?;
    assert!(matches!(preview, Reply::Preview {payload,..} if payload==5));
    assert_eq!(session.room().state(), &before);
    assert!(matches!(
        session.handle(send(json!(2)))?,
        Reply::Accepted { id: 1, .. }
    ));
    assert_eq!(session.room().state(), &json!({"left":null,"right":4}));

    spec["actions"] = json!([]);
    spec["tasks"] = json!([
        {"stream":"a","source":{"module":"step","field":"left"},"output":"other/v1"},
        {"stream":"b","source":{"module":"task","field":"right"},"output":"other/v1"}
    ]);
    dir.write("core.json", spec.to_string());
    dir.write("step.wasm", guest(TASK, TICK, one, two));
    dir.write("task.wasm", guest(TASK, TICK, "[]", "{}"));
    let mut clock = dir.join()?;
    assert!(clock.tick().unwrap_err().contains("「b」"));
    assert_eq!(clock.room().state(), &before);
    assert_eq!(clock.room().clock(), 0);
    Ok(())
}

#[test]
fn a_small_patch_cannot_grow_the_combined_state_over_the_limit() -> Result<(), String> {
    let dir = Fixture::new();
    let state = json!({"a":0,"b":"x".repeat(8176)});
    assert!(serde_json::to_vec(&state).unwrap().len() <= 8192);
    let declaration = json!({"version":1,"id":"bounded","state":{"fields":[
        {"id":"a","format":"counter/v1","initial":0},
        {"id":"b","format":"text/v1","initial":state["b"]}
    ]},"actions":[{"id":"change","input":"other/v1","output":"other/v1",
        "steps":[{"module":"step","field":"a"}]}]});
    dir.write("core.json", declaration.to_string());
    dir.write(
        "step.wasm",
        guest(
            STEP,
            APPLY,
            r#"{"next":123456,"payload":0}"#,
            r#"{"next":2,"payload":0}"#,
        ),
    );
    let mut session = dir.join()?;
    let send = |n| Request::Submit {
        action: "change".into(),
        payload: json!(n),
    };
    assert!(session.handle(send(1)).unwrap_err().contains("8 KiB"));
    assert_eq!(session.room().state(), &state);
    assert!(matches!(
        session.handle(send(2))?,
        Reply::Accepted { id: 1, .. }
    ));
    assert_eq!(session.room().state()["a"], 2);
    Ok(())
}

#[test]
fn field_scopes_are_explicit_and_checked_before_open() {
    let dir = Fixture::new();
    let first = json!({"id":"i","format":"counter/v1","initial":1});
    let original = json!({"version":1,"id":"pair","state":{"fields":[first]},
        "tasks":[{"stream":"a","source":{"module":"task","field":"i"},"output":"other/v1"}]});
    let mut cache = Cache::new();
    for (pointer, replacement, why) in [
        ("/state/fields", json!([]), "非空"),
        ("/state/fields", json!([first, first]), "重复"),
        (
            "/state/fields/0/format",
            json!("unrelated/v2"),
            "unrelated/v2",
        ),
        ("/tasks/0/source", json!({"module":"task"}), "field"),
        ("/tasks/0/source/field", json!("j"), "字段「j」"),
        (
            "/state",
            json!({"format":"counter/v1","initial":0}),
            "没有字段",
        ),
    ] {
        let mut candidate = original.clone();
        *candidate.pointer_mut(pointer).unwrap() = replacement;
        dir.write("core.json", candidate.to_string());
        let error = Bundle::load(&dir.0, None, &mut cache).err().expect(why);
        assert!(error.contains(why), "{pointer} {error}");
    }
}

#[test]
fn metadata_must_still_be_readable_inside_the_joined_reply() -> Result<(), String> {
    let dir = Fixture::new();
    let mut cache = Cache::new();
    for depth in [124, 125] {
        let meta = format!("{}0{}", "[".repeat(depth), "]".repeat(depth));
        let desc = STEP.replace(
            r#""preview":true"#,
            &format!(r#""preview":true,"meta":{meta}"#),
        );
        dir.write("step.wasm", guest(&desc, APPLY, NULL_REPLY, NULL_REPLY));
        let load = Bundle::load(&dir.0, None, &mut cache);
        if depth == 124 {
            let reply = load?
                .open("R")?
                .handle(Request::Join { room: "R".into() })?;
            assert_eq!(
                gwu_protocol::decode::<Reply>(&serde_json::to_vec(&reply).unwrap()).unwrap(),
                reply
            );
        } else {
            let error = load.err().expect("拒绝无法读回的入房清单");
            assert!(error.contains("入房"), "{error}");
        }
    }
    Ok(())
}

#[test]
fn malformed_task_reply_preserves_clock_and_state() -> Result<(), String> {
    let dir = Fixture::new();
    dir.write(
        "task.wasm",
        guest(TASK, TICK, r#"{"next":9,"extra":1}"#, "{}"),
    );
    let mut session = dir.join()?;
    assert!(session.tick().is_err());
    assert_eq!(session.room().clock(), 0);
    assert_eq!(session.room().state(), &json!("初"));
    Ok(())
}

// 合成父步骤只用来检查宿主对回复形状、调用预算和恢复入口的约束。
// 真正使用条件分支的跨语言组合在 private_calls.rs 中执行。
const CALL: &str = r#"{"call":"part","input":1,"context":null}"#;
const PORT: &str = r#"{"id":"part","input":"other/v1","output":"other/v1"}"#;

fn parent(requires: &str, call: &str, resume: &str) -> Vec<u8> {
    parent_step(STEP, requires, call, resume)
}

fn parent_step(step: &str, requires: &str, call: &str, resume: &str) -> Vec<u8> {
    let description = step.replace("room-json", "room-call").replace(
        r#""preview":true"#,
        &format!(r#""preview":true,"requires":[{requires}]"#),
    );
    wat::parse_str(format!(
        r#"(module
        (memory (export "memory") 1)
        (func (export "_initialize"))
        (func (export "malloc") (param i32) (result i32) (i32.const 4096))
        (data (i32.const 0) {description:?})
        (data (i32.const 1024) {call:?})
        (data (i32.const 2048) {resume:?})
        (func $copy (param i32 i32 i32) (result i32)
            (memory.copy (local.get 0) (local.get 1) (local.get 2)) (local.get 2))
        (func (export "gwu_describe_v1") (param i32 i32 i32 i32) (result i32)
            (call $copy (local.get 0) (i32.const 0) (i32.const {})))
        (func (export "gwu_apply_v1") (param i32 i32 i32 i32) (result i32)
            (call $copy (local.get 0) (i32.const 1024) (i32.const {})))
        (func (export "gwu_resume_v1") (param i32 i32 i32 i32) (result i32)
            (call $copy (local.get 0) (i32.const 2048) (i32.const {}))))"#,
        description.len(),
        call.len(),
        resume.len()
    ))
    .unwrap()
}

fn nested(dir: &Fixture, depth: usize) {
    let mut core = dir.core();
    let mut call = json!({"module":"step"});
    for _ in 1..depth {
        call = json!({"module":"parent","uses":{"part":call}});
    }
    core["actions"][0]["steps"][0] = call;
    core["tasks"] = json!([]);
    dir.write("core.json", core.to_string());
    dir.write(
        "catalog.json",
        r#"{"version":1,"modules":[
        {"id":"step","source":{"file":"step.wasm"}},
        {"id":"parent","source":{"file":"parent.wasm"}}]}"#,
    );
}

#[test]
fn repeated_bindings_identify_the_failing_private_use() {
    let dir = Fixture::new();
    nested(&dir, 2);
    dir.write("parent.wasm", parent(PORT, CALL, NULL_REPLY));
    let mut core = dir.core();
    // 同一份 step 在第一步合法，在第二步的私有绑定却缺少所需状态。
    core["actions"][0]["steps"] = json!([
        {"module":"step"},
        {"module":"parent","uses":{"part":{"module":"step","field":null}}}
    ]);
    dir.write("core.json", core.to_string());
    let error = dir.join().err().expect("私有依赖必须独立校验");
    for part in [
        "动作「send」 步骤 2",
        "parent",
        "依赖「part」",
        "step.wasm",
        "counter/v1",
        "无状态",
    ] {
        assert!(error.contains(part), "{error}");
    }
}

#[test]
fn depth_and_call_budget_apply_to_the_whole_tree() -> Result<(), String> {
    let dir = Fixture::new();
    let done = r#"{"payload":"ok"}"#;
    dir.write("parent.wasm", parent(PORT, CALL, done));
    let send = || Request::Submit {
        action: "send".into(),
        payload: json!(1),
    };
    nested(&dir, 8);
    let mut ok = dir.join()?;
    assert!(matches!(ok.handle(send())?, Reply::Accepted { id: 1, .. }));
    assert_eq!(ok.room().state(), &Value::Null);
    nested(&dir, 9);
    assert!(dir.join().err().unwrap().contains("深度"));
    nested(&dir, 3);
    // 父组件即使在成功写入后反复请求同一个私有接口，也不能无限循环。
    dir.write("parent.wasm", parent(PORT, CALL, CALL));
    let mut looped = dir.join()?;
    assert!(looped.handle(send()).unwrap_err().contains("调用次数"));
    assert_eq!(*looped.room().state(), json!("初"));
    let mut core = dir.core();
    core["actions"][0]["steps"] = json!(vec![json!({"module":"step"}); 257]);
    dir.write("core.json", core.to_string());
    assert!(dir.join().err().unwrap().contains("绑定总数"));
    Ok(())
}

#[test]
fn callback_and_final_replies_are_exclusive_and_slots_are_checked() -> Result<(), String> {
    let dir = Fixture::new();
    nested(&dir, 2);
    for (call, resume, why) in [
        (
            r#"{"call":"other","input":1,"context":null}"#,
            NULL_REPLY,
            "未声明依赖",
        ),
        (r#"{"call":"part","input":1}"#, NULL_REPLY, "无效结果"),
        (
            r#"{"call":"part","input":1,"context":0,"next":0}"#,
            NULL_REPLY,
            "无效结果",
        ),
        (
            CALL,
            r#"{"call":"part","input":1,"context":0,"payload":null}"#,
            "无效结果",
        ),
        (CALL, "{}", "未返回 payload"),
    ] {
        dir.write("parent.wasm", parent(PORT, call, resume));
        let mut live = dir.join()?;
        let error = live
            .handle(Request::Submit {
                action: "send".into(),
                payload: json!(1),
            })
            .unwrap_err();
        assert!(error.contains(why), "{error}");
        assert_eq!(*live.room().state(), json!("初"));
    }
    for (declaration, why) in [
        (format!("{PORT},{PORT}"), "重复"),
        (String::new(), "缺少依赖"),
    ] {
        dir.write("parent.wasm", parent(&declaration, CALL, NULL_REPLY));
        assert!(dir.join().err().unwrap().contains(why));
    }
    dir.write("parent.wasm", parent(PORT, CALL, NULL_REPLY));
    dir.write(
        "step.wasm",
        guest(
            &STEP.replace("true", "false"),
            APPLY,
            NULL_REPLY,
            NULL_REPLY,
        ),
    );
    assert!(dir.join().err().unwrap().contains("预览"));
    dir.write("step.wasm", guest(STEP, APPLY, CALL, CALL));
    let mut live = dir.join()?;
    assert!(
        live.handle(Request::Submit {
            action: "send".into(),
            payload: json!(1)
        })
        .unwrap_err()
        .contains("不支持子调用")
    );
    Ok(())
}
