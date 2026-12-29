use super::*;

const ENTRY: &str = "sample_v1";

// 最小 Wasm 夹具可以独立触发边界条件，不依赖某一版 GHC 的生成细节。
fn sample(imports: &str, body: &str) -> String {
    format!(
        r#"(module
        {imports}
        (memory (export "memory") 1)
        (func (export "_initialize"))
        (func (export "malloc") (param i32) (result i32) i32.const 16)
        (func (export "{ENTRY}") (param i32 i32 i32 i32) (result i32) {body}))"#
    )
}

#[test]
fn cache_compares_bytes_but_does_not_share_mutable_state() -> Result<()> {
    let text = sample(
        "",
        r#"
        local.get 0
        i32.const 0 i32.load8_u i32.const 65 i32.add
        i32.store8
        i32.const 0 i32.const 1 i32.store8
        i32.const 1"#,
    );
    let bytes = wat::parse_str(&text)?;
    let mut cache = Cache::new();
    let a = cache.bind(&bytes, ENTRY)?;
    let b = cache.bind(&bytes.clone(), ENTRY)?;
    assert!(Rc::ptr_eq(&a.code, &b.code));
    assert!(cache.bind(&bytes, "sample_v2").is_err());
    assert_eq!(a.call("", 0)?, "A");
    assert_eq!(b.call("", 0)?, "A");
    assert_eq!(a.call("", 0)?, "A");

    let changed = wat::parse_str(text.replace("const 65", "const 66"))?;
    let c = cache.bind(&changed, ENTRY)?;
    assert_eq!(c.call("", 0)?, "B");
    assert_eq!(a.call("", 0)?, "A");
    assert_eq!(cache.len(), 2);
    Ok(())
}

#[test]
fn invalid_modules_fail_before_registration() -> Result<()> {
    let mut cache = Cache::new();
    assert!(cache.bind(b"not wasm", ENTRY).is_err());
    assert!(cache.bind(&vec![0; MAX_MODULE + 1], ENTRY).is_err());
    let valid = sample("", "i32.const 1");
    for bad in [
        valid.replace("i32 i32 i32 i32", "i32 i32"),
        valid.replace("malloc", "no_allocator"),
        valid.replace(r#""memory") 1"#, r#""memory") 513"#),
        sample(r#"(import "host" "open" (func))"#, "i32.const 1"),
        sample("(func $start) (start $start)", "i32.const 1"),
    ] {
        assert!(cache.bind(&wat::parse_str(&bad)?, ENTRY).is_err(), "{bad}");
    }
    assert_eq!(cache.len(), 0);
    Ok(())
}

#[test]
fn guest_memory_and_return_lengths_are_checked() -> Result<()> {
    let mut cache = Cache::new();
    for bad in [
        sample("", "i32.const 1").replace("const 16", "const 65535"),
        sample("", "i32.const 0"),
        sample("", "i32.const -2147483648"),
        sample("", "i32.const 2049"),
        sample("", "local.get 0 i32.const 255 i32.store8 i32.const 1"),
        sample("", "i32.const 512 memory.grow drop i32.const 1"),
    ] {
        let guest = cache.bind(&wat::parse_str(&bad)?, ENTRY)?;
        assert!(guest.call("x", 0).is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn unavailable_host_calls_and_exhausted_fuel_do_not_stop_the_host() -> Result<()> {
    let blocked = sample(
        r#"(import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))"#,
        "i32.const 0 call $exit i32.const 1",
    );
    let mut cache = Cache::new();
    let exit = cache.bind(&wat::parse_str(blocked)?, ENTRY)?;
    assert!(
        exit.call("x", 0)
            .unwrap_err()
            .to_string()
            .contains("proc_exit")
    );
    let spin = sample("", "local.get 3 if (loop br 0) end i32.const 1");
    let guest = cache.bind(&wat::parse_str(spin)?, ENTRY)?;
    let error = guest.call("x", 1).unwrap_err();
    assert!(error.to_string().contains("fuel"), "{error}");
    assert_eq!(guest.call("x", 0)?, "x");
    Ok(())
}
