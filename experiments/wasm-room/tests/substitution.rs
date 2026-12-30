//! 独立的原生对照。一个 Rust 动作自行完成交换，文件装配则由 Haskell 算出目标、C 写入。
//! 客户端和宿主发送相同的操作，不读取清单，也不根据模块个数、名称或语言作选择。
use std::path::Path;

use gwu_framework::{Change, Core, Interface, Module, Registry, Route, Ruleset, Task};
use gwu_protocol::Reply;
use gwu_roomserver::Session;
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use serde_json::{Value, json};

type Point = [i32; 2];
const VECTOR: &str = "vec2i/v1";

enum Builtin {
    Set,
    Swap,
}

impl Module<Point, Value> for Builtin {
    fn metadata(&self, _: &Point) -> Option<Value> {
        matches!(self, Self::Swap).then(|| json!({"commands":["/swap"]}))
    }

    fn apply(&self, &[x, y]: &Point, input: Value) -> Result<Change<Point, Value>, String> {
        let point = match self {
            Self::Set => serde_json::from_value::<Point>(input)
                .ok()
                .filter(|v| v.iter().all(|n| (-1_000_000..=1_000_000).contains(n)))
                .ok_or("invalid vec2i/v1 input")?,
            Self::Swap if input == "/swap" => [y, x],
            Self::Swap => return Err("expected /swap".into()),
        };
        Ok(Change::replace(point, json!(point)))
    }
}

struct Rotate;
impl Task<Point, Value> for Rotate {
    fn tick(&self, &[x, y]: &Point, _: u64) -> Result<Change<Point, Option<Value>>, String> {
        Ok(Change::replace([-y, x], Some(json!([-y, x]))))
    }
}

fn native() -> Result<Session<'static, Point>, String> {
    let mut registry = Registry::default();
    let vector = Interface::new(VECTOR, VECTOR).with_preview();
    let command = Interface::new("command/v1", VECTOR).with_preview();
    registry.register("write", vector.clone(), || Ok(Builtin::Set))?;
    registry.register("swap", command.clone(), || Ok(Builtin::Swap))?;
    registry.register_task("rotate", VECTOR, || Ok(Rotate))?;
    let core = Core::new(
        "coordinates",
        vec![
            Route::new("set", "write", vector),
            Route::new("run", "swap", command),
        ],
    )
    .with_task("position", "rotate", VECTOR);
    Session::new("lab", registry.open(&core, &Ruleset::all(&core), [0, 0])?)
}

#[test]
fn extracting_builtins_preserves_the_conversation_and_room_state() -> Result<(), String> {
    let mut local = native()?;
    let mut wasm = Bundle::load(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        None,
        &mut Cache::new(),
    )?
    .open("lab")?;

    let compare = |a: &Session<Point>, b: &Session<Value>| {
        assert_eq!(json!(a.room().state()), *b.room().state());
        assert_eq!(a.room().clock(), b.room().clock());
    };
    let send = |a: &mut Session<Point>, b: &mut Session<Value>, msg: Value| {
        let bytes = serde_json::to_vec(&msg).unwrap();
        let expected = a.exchange(&bytes);
        let actual = b.exchange(&bytes);
        match (&expected, &actual) {
            // 客体报错可带模块位置。要求保留原诊断，不能把任意两次拒绝当成一致。
            (Reply::Rejected { reason }, Reply::Rejected { reason: text }) => {
                assert!(
                    text == reason || text.ends_with(&format!("，{reason}")),
                    "{msg}: {text}"
                );
            }
            _ => assert_eq!(expected, actual, "{msg}"),
        }
        compare(a, b);
        actual
    };
    let join = json!({"type":"join","room":"lab"});
    let swap = json!({"type":"submit","action":"run","payload":"/swap"});
    for msg in [
        json!({"type":"rooms"}),
        swap.clone(),
        join.clone(),
        json!({"type":"submit","action":"store","payload":[8,4]}),
        json!({"type":"submit","action":"run","payload":"交换"}),
    ] {
        send(&mut local, &mut wasm, msg);
    }
    // 直接发送原始行。经 json! 宏或中间浮点值转一圈就无法区分这两种拼写。
    let zero = br#"{"type":"preview","action":"set","payload":[-0,7]}"#;
    let float = br#"{"type":"preview","action":"set","payload":[-0.0,7]}"#;
    for reply in [local.exchange(zero), wasm.exchange(zero)] {
        assert_eq!(
            reply,
            Reply::Preview {
                action: "set".into(),
                payload: json!([0, 7])
            }
        );
    }
    for reply in [local.exchange(float), wasm.exchange(float)] {
        assert!(matches!(reply, Reply::Rejected { .. }));
    }
    compare(&local, &wasm);
    for point in [
        json!([2, -3]),
        json!([1.0, 2]),
        json!([-1000000, 1000000]),
        json!([1000001, 0]),
        json!([0, -2147483648_i32]),
        json!([0, null]),
        json!([1, 2, 3]),
        json!([0, 0]),
        json!([-7, 8]),
    ] {
        for kind in ["preview", "submit"] {
            send(
                &mut local,
                &mut wasm,
                json!({"type":kind,"action":"set","payload":point}),
            );
            send(
                &mut local,
                &mut wasm,
                json!({"type":kind,"action":"run","payload":"/swap"}),
            );
        }
        assert_eq!(local.tick()?, wasm.tick()?);
        compare(&local, &wasm);
    }
    for rules in [Ruleset::only(&[]), Ruleset::only(&["run"])] {
        assert_eq!(local.set_rules(&rules)?, wasm.set_rules(&rules)?);
        send(&mut local, &mut wasm, swap.clone());
        assert_eq!(local.tick()?, wasm.tick()?);
        compare(&local, &wasm);
    }
    local.disconnect();
    wasm.disconnect();
    assert_eq!(local.tick()?, wasm.tick()?);
    compare(&local, &wasm);
    send(&mut local, &mut wasm, join);
    let last = send(&mut local, &mut wasm, swap);
    assert!(matches!(last, Reply::Accepted { id: 15, .. }), "{last:?}");
    Ok(())
}
