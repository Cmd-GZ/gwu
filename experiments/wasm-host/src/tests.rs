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
fn unused_code_releases_its_engine_without_invalidating_live_guests() -> Result<()> {
    let bytes = wat::parse_str(sample("", "local.get 1"))?;
    let other = wat::parse_str(sample("", "i32.const 1"))?;
    let mut cache = Cache::new();
    let active = cache.bind(&bytes, ENTRY)?;
    let active_engine = active.code.module.engine().weak();
    let idle = cache.bind(&other, ENTRY)?;
    let idle_engine = idle.code.module.engine().weak();
    let second = cache.bind(&other, ENTRY)?;
    drop(idle);
    assert_eq!(cache.discard_unused(), 0);
    drop(second);

    // 对照弱引用，光是表里少了一行无法证明引擎内部的指令也被释放。
    assert_eq!(cache.discard_unused(), 1);
    assert!(idle_engine.upgrade().is_none());
    assert!(active_engine.upgrade().is_some());
    assert_eq!(cache.source_bytes(), bytes.len());
    assert_eq!(active.call("live", 0)?, "live");
    assert!(Rc::ptr_eq(&active.code, &cache.bind(&bytes, ENTRY)?.code));
    drop(active);
    assert_eq!(cache.discard_unused(), 1);
    assert!(active_engine.upgrade().is_none());
    assert!(cache.is_empty());
    assert_eq!(cache.discard_unused(), 0);
    Ok(())
}

#[test]
fn rebinding_cached_code_keeps_each_dynamic_entry() -> Result<()> {
    let bytes = wat::parse_str(sample(
        r#"(func (export "other_v1") (param i32 i32 i32 i32) (result i32)
               local.get 0 local.get 3 i32.store8 i32.const 1)
           (func (export "bad_v1") (param i32 i32 i32 i32) (result i64) i64.const 1)"#,
        "local.get 1",
    ))?;
    let mut cache = Cache::new();
    let echo = cache.bind(&bytes, ENTRY)?;
    for (name, detail) in [
        ("missing", "缺少入口"),
        ("bad_v1", "签名不匹配，实际为 (i32, i32, i32, i32) -> i64"),
        ("memory", "类型为线性内存"),
    ] {
        let error = cache
            .bind(&bytes, name)
            .err()
            .expect("错误入口应被拒绝")
            .to_string();
        for part in [name, detail, "期望 (i32, i32, i32, i32) -> i32"] {
            assert!(error.contains(part), "{error}");
        }
    }
    let entry = String::from("other_v1");
    let other = cache.bind(&bytes, &entry)?;
    drop(entry);
    assert!(Rc::ptr_eq(&echo.code, &other.code));
    assert_eq!(cache.len(), 1);
    drop(cache);
    assert_eq!(other.call("", 65)?, "A");
    assert_eq!(echo.call("原", 65)?, "原");
    Ok(())
}

#[test]
fn invalid_modules_fail_before_registration() -> Result<()> {
    let mut cache = Cache::new();
    assert!(cache.bind(b"not wasm", ENTRY).is_err());
    assert!(cache.bind(&vec![0; MAX_MODULE + 1], ENTRY).is_err());
    let valid = sample("", "i32.const 1");
    for bad in [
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
fn export_diagnostics_identify_the_failing_binding() -> Result<()> {
    let mut cache = Cache::new();
    let valid = sample("", "i32.const 1");
    let init = r#""_initialize"))"#;
    for (old, new, detail) in [
        (
            "i32 i32 i32 i32",
            "i32 i32",
            "sample_v1 签名不匹配，实际为 (i32, i32) -> i32",
        ),
        (
            "malloc",
            "no_allocator",
            "缺少入口 malloc，期望 (i32) -> i32",
        ),
        (
            "(param i32)",
            "(param i64)",
            "malloc 签名不匹配，实际为 (i64) -> i32",
        ),
        ("_initialize", "init", "缺少入口 _initialize，期望 () -> ()"),
        (
            init,
            r#""_initialize") (param i32))"#,
            "_initialize 签名不匹配，实际为 (i32) -> ()",
        ),
        (
            init,
            r#""_initialize") unreachable)"#,
            "调用 _initialize 失败",
        ),
        (r#""memory""#, r#""hidden""#, "缺少 memory"),
        (
            r#"(memory (export "memory") 1)"#,
            r#"(func (export "memory"))"#,
            "memory 需要线性内存类型",
        ),
    ] {
        let bytes = wat::parse_str(valid.replace(old, new))?;
        let error = cache.bind(&bytes, ENTRY).err().expect("错误导出应被拒绝");
        assert!(error.to_string().contains(detail), "{error}");
    }
    assert!(cache.is_empty());
    let trap = wat::parse_str(valid.replace("i32.const 16", "unreachable"))?;
    let error = cache.bind(&trap, ENTRY)?.call("", 0).unwrap_err();
    assert!(error.to_string().contains("调用 malloc"), "{error}");
    Ok(())
}

#[test]
fn capacity_is_a_byte_limit_for_both_allocation_and_reply() -> Result<()> {
    // 分配区恰好抵达第二页末尾。申请量和传入入口的容量必须一致。
    let wat = sample(
        "",
        "local.get 0 local.get 2 i32.add i32.const 131072 i32.ne if unreachable end
         local.get 1",
    )
    .replace(r#""memory") 1"#, r#""memory") 2"#)
    .replace("i32.const 16", "i32.const 131072 local.get 0 i32.sub");
    let guest = Cache::new().bind(&wat::parse_str(wat)?, ENTRY)?;
    for capacity in [0, MAX_BUFFER + 1, usize::MAX] {
        let error = guest.call_with_capacity("", 0, capacity).unwrap_err();
        assert!(error.to_string().contains("容量"), "{capacity}: {error}");
    }
    assert_eq!(guest.call_with_capacity("x", 0, 1)?, "x");
    let error = guest.call_with_capacity("π", 0, 1).unwrap_err();
    assert_eq!(error.to_string(), "输入超过模块缓冲区");
    assert_eq!(guest.call_with_capacity("π", 0, 2)?, "π");
    let default = "x".repeat(2048);
    assert_eq!(guest.call(&default, 0)?, default);
    assert!(guest.call(&format!("{default}x"), 0).is_err());
    let full = "π".repeat(MAX_BUFFER / 2);
    assert_eq!(guest.call_with_capacity(&full, 0, MAX_BUFFER)?, full);
    Ok(())
}

#[test]
fn binary_replies_are_raw_but_diagnostics_and_text_require_utf8() -> Result<()> {
    let bytes = wat::parse_str(sample("", "local.get 3"))?;
    let guest = Cache::new().bind(&bytes, ENTRY)?;
    let raw = [0xff, 0, 0x80];
    assert_eq!(guest.call_bytes(&raw, 3, 3)?, raw);
    let diagnostic = guest.call_bytes("π".as_bytes(), -2, 2).unwrap_err();
    assert_eq!(diagnostic.to_string(), "π");
    for error in [
        guest.call_bytes(&raw, -3, 3).unwrap_err(),
        guest.call_with_capacity("π", 1, 2).unwrap_err(),
    ] {
        assert!(error.is::<std::string::FromUtf8Error>(), "{error}");
    }
    Ok(())
}

#[test]
fn in_place_reply_and_diagnostics_obey_the_requested_capacity() -> Result<()> {
    // 把同一缓冲区中的输入右移一字节，前面补上 "!"。
    let wat = sample(
        "",
        "local.get 0 i32.const 1 i32.add local.get 0 local.get 1 memory.copy
         local.get 0 i32.const 33 i32.store8 local.get 3",
    );
    let guest = Cache::new().bind(&wat::parse_str(wat)?, ENTRY)?;
    for len in [0, 5, -5, i32::MIN, i32::MAX] {
        let error = guest.call_with_capacity("πx", len, 4).unwrap_err();
        assert_eq!(error.to_string(), "模块返回的长度无效");
    }
    let diagnostic = guest.call_with_capacity("πx", -4, 4).unwrap_err();
    assert_eq!(diagnostic.to_string(), "!πx");
    assert_eq!(guest.call_with_capacity("πx", 4, 4)?, "!πx");
    Ok(())
}

#[test]
fn guest_memory_and_return_lengths_are_checked() -> Result<()> {
    let mut cache = Cache::new();
    for ptr in [0, -1, i32::MIN, 65535, i32::MAX] {
        let wat = sample("", "i32.const 1").replace("const 16", &format!("const {ptr}"));
        let guest = cache.bind(&wat::parse_str(wat)?, ENTRY)?;
        let error = guest.call_with_capacity("x", 0, 2).unwrap_err();
        assert_eq!(error.to_string(), "模块缓冲区地址无效", "{ptr}");
    }
    for body in [
        "i32.const 2049",
        "local.get 0 i32.const 255 i32.store8 i32.const 1",
        "i32.const 512 memory.grow drop i32.const 1",
    ] {
        let guest = cache.bind(&wat::parse_str(sample("", body))?, ENTRY)?;
        assert!(guest.call("x", 0).is_err(), "{body}");
    }
    Ok(())
}

#[test]
fn wasi_clock_checks_the_entire_write() -> Result<()> {
    let wat = sample(
        r#"(import "wasi_snapshot_preview1" "clock_time_get"
                   (func $clock (param i32 i64 i32) (result i32)))"#,
        "i32.const 0 i64.const 0 local.get 3 call $clock drop local.get 1",
    );
    let guest = Cache::new().bind(&wat::parse_str(wat)?, ENTRY)?;
    for ptr in [-1, 65529] {
        let error = guest.call("x", ptr).unwrap_err();
        assert_eq!(error.to_string(), "WASI 写入越界");
    }
    assert_eq!(guest.call("x", 65528)?, "x");
    assert_eq!(guest.call("12345678", 16)?, "\0".repeat(8));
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
    let spin = sample(
        "(global $dirty (mut i32) (i32.const 0))",
        "local.get 3 if
            i32.const 1 global.set $dirty
            i32.const 0 i32.const 1 i32.store8
            (loop br 0)
         end
         global.get $dirty i32.const 0 i32.load8_u i32.or if unreachable end
         i32.const 1",
    );
    let guest = cache.bind(&wat::parse_str(spin)?, ENTRY)?;
    let error = guest.call("x", 1).unwrap_err();
    assert!(error.to_string().contains("fuel"), "{error}");
    assert_eq!(guest.call("x", 0)?, "x");
    Ok(())
}
