//! 只用本地 WAT 样本检查装配和响应边界，不需要编译示例客体。
use std::{fs, path::PathBuf, time::SystemTime};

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
    wat::parse_str(format!(
        r#"(module
            (memory (export "memory") 2)
            (func (export "_initialize"))
            (func (export "malloc") (param i32) (result i32) (i32.const 1024))
            (data (i32.const 0) {info:?})
            (data (i32.const 256) {one:?})
            (data (i32.const 512) {two:?})
            (func $copy (param i32 i32 i32) (result i32)
                (memory.copy (local.get 0) (local.get 1) (local.get 2)) (local.get 2))
            (func (export "gwu_describe_v1") (param i32 i32 i32 i32) (result i32)
                (call $copy (local.get 0) (i32.const 0) (i32.const {})))
            (func (export "{entry}") (param i32 i32 i32 i32) (result i32)
                (if (result i32)
                    (i32.eq (i32.load8_u (i32.add (local.get 0) (local.get 3))) (i32.const 49))
                    (then (call $copy (local.get 0) (i32.const 256) (i32.const {})))
                    (else (call $copy (local.get 0) (i32.const 512) (i32.const {}))))))"#,
        info.len(),
        one.len(),
        two.len()
    ))
    .unwrap()
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("gwu-abi-{}-{stamp}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let dir = Self(path);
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

    fn join(&self) -> Result<gwu_roomserver::Session<'static, Value>, String> {
        let mut session = Bundle::load(&self.0, None, &mut Cache::new())?.open("R")?;
        session.handle(Request::Join { room: "R".into() })?;
        Ok(session)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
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
