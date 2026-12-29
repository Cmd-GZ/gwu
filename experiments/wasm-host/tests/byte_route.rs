//! Rust 拆出帧头，Wasm 只接收剩余字节。两步共享一次房间提交。
use gwu_framework::{Change, Core, Interface, Module, Registry, Route, Ruleset};
use gwu_wasm_host::{Cache, Guest};

struct WasmBytes(Guest);

impl<S> Module<S, Vec<u8>> for WasmBytes {
    fn apply(&self, _: &S, payload: Vec<u8>) -> Result<Change<S, Vec<u8>>, String> {
        self.0
            .call_bytes(&payload, 0, 256)
            .map(Change::reply)
            .map_err(|e| e.to_string())
    }
}

struct Unframe;

impl Module<u8, Vec<u8>> for Unframe {
    fn apply(&self, _: &u8, frame: Vec<u8>) -> Result<Change<u8, Vec<u8>>, String> {
        let (&header, body) = frame.split_first().ok_or("缺少帧头")?;
        Ok(Change::replace(header, body.to_vec()))
    }
}

#[test]
fn wasm_swaps_raw_bytes_and_can_reject_the_rust_state_change()
-> Result<(), Box<dyn std::error::Error>> {
    let wasm = wat::parse_str(
        r#"(module
            (memory (export "memory") 1)
            (func (export "_initialize"))
            (func (export "malloc") (param i32) (result i32) (i32.const 256))
            (data (i32.const 0) "need pair")
            (func (export "swap") (param $p i32) (param $n i32) (param i32 i32) (result i32)
                (local $first i32)
                (if (i32.ne (local.get $n) (i32.const 2)) (then
                    (memory.copy (local.get $p) (i32.const 0) (i32.const 9))
                    (return (i32.const -9))))
                (local.set $first (i32.load8_u (local.get $p)))
                (i32.store8 (local.get $p) (i32.load8_u offset=1 (local.get $p)))
                (i32.store8 offset=1 (local.get $p) (local.get $first))
                (i32.const 2)))"#,
    )?;
    let guest = Cache::new().bind(&wasm, "swap")?;
    let mut registry = Registry::default();
    registry.register(
        "unframe",
        Interface::new("frame/v1", "bytes/v1").with_preview(),
        || Ok(Unframe),
    )?;
    registry.register(
        "swap",
        Interface::new("bytes/v1", "pair/v1").with_preview(),
        || Ok(WasmBytes(guest.clone())),
    )?;
    let public = Interface::new("frame/v1", "pair/v1").with_preview();
    let core = Core::new(
        "binary",
        vec![Route::new("send", "unframe", public).then("swap")],
    );
    let mut room = registry.open(&core, &Ruleset::all(&core), 0)?;

    let frame = vec![1, 0xff, 0x80];
    assert_eq!(room.preview("send", frame.clone())?, [0x80, 0xff]);
    assert_eq!(*room.state(), 0);
    let first = room.submit("send", frame)?;
    assert_eq!(first.id, 1);
    assert_eq!(first.result, [0x80, 0xff]);
    assert_eq!(*room.state(), 1);

    // 帧头已由 Rust 读取，正文长度由 Wasm 检查。负长度回复携带错误文本。
    assert_eq!(room.submit("send", vec![2, 0xff]).unwrap_err(), "need pair");
    assert_eq!(*room.state(), 1);
    let next = room.submit("send", vec![3, 0, 0xfe])?;
    assert_eq!(next.id, 2);
    assert_eq!(next.result, [0xfe, 0]);
    assert_eq!(*room.state(), 3);
    Ok(())
}
