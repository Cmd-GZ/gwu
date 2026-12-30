//! 真实的 Haskell 父组件决定每次调用，C 子组件更新候选位置。
//! 仅修改临时目录里的 Core 和目录，默认入口不选择这些模块。
use std::{
    fs,
    process::{Command, Stdio},
};

use gwu_protocol::{Reply, Request};
use gwu_roomserver::Session;
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use serde_json::{Value, json};

#[path = "../support/demo.rs"]
mod demo;
#[path = "../support/shift.rs"]
mod shift;
use shift::sample;

fn enter(bundle: &Bundle, ids: &[&str]) -> Session<'static, Value> {
    let mut session = bundle.open("lab").unwrap();
    let Reply::Joined { actions, .. } = session
        .handle(Request::Join { room: "lab".into() })
        .unwrap()
    else {
        panic!("缺少入房清单")
    };
    assert_eq!(
        actions.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ids
    );
    assert_eq!(actions[0].meta["fields"][1]["id"], "y");
    session
}

fn submit(
    session: &mut Session<Value>,
    action: &str,
    delta: [i32; 2],
) -> Result<(u64, Value), String> {
    let [x, y] = delta;
    let Reply::Accepted { id, payload, .. } = session.handle(Request::Submit {
        action: action.into(),
        payload: json!({"x":x,"y":y}),
    })?
    else {
        panic!("缺少回执")
    };
    Ok((id, payload))
}

#[test]
fn shift_resume_accepts_either_field_order_but_checks_the_whole_reply() {
    // 直接给真实的恢复入口传参，避免测试只覆盖当前宿主恰好采用的字段顺序。
    let wasm = fs::read(std::path::Path::new(demo::ROOT).join("target/guests/shift.wasm")).unwrap();
    let guest = Cache::new().bind(&wasm, "gwu_resume_v1").unwrap();
    let resume = |state: &str, reply: &str| {
        guest.call_with_capacity(&format!("{state}{reply}"), state.len() as i32, 16 * 1024)
    };
    let context = r#""context":[[2,3],[0,-4],[0,-4]]"#;
    let payload = r#""payload":[2,-1]"#;
    for fields in [
        format!("{context},{payload}"),
        format!("{payload},{context}"),
    ] {
        let reply = format!("{{{fields}}}");
        let result = resume("[2,-1]", &reply).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&result).unwrap(),
            json!({"payload":[2,-1]})
        );
        let error = resume("[2,7]", &reply).unwrap_err().to_string();
        assert!(error.contains("child result does not match"), "{error}");
    }
    // 省略回执才表示 y 未绑定，显式 null、错值和多余字段均不能触发回退。
    let unbound = format!("{{{context}}}");
    let fallback = resume("[2,3]", &unbound).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&fallback).unwrap(),
        json!({"call":"x","input":[0,-4],"context":[[2,3],[0,-4],[0,0]]})
    );
    assert!(resume("[2,-1]", &unbound).is_err());
    assert!(resume("[2,3]", &format!(r#"{{{context},"payload":null}}"#)).is_err());
    for bad in [
        format!(r#"{{{payload},{context},"extra":1}}"#),
        format!("{{{payload},{context},{payload}}}"),
        format!("{{{payload}}}"),
        format!(r#"{{"context":null,{payload}}}"#),
    ] {
        assert!(resume("[2,-1]", &bad).is_err(), "{bad}");
    }
}

#[test]
fn private_bindings_are_local_to_each_use_of_the_same_parent() -> Result<(), String> {
    let dir = sample();
    let mut core = dir.read("core.json");
    let add = core["actions"][0].clone();
    let mut flip = add.clone();
    flip["id"] = json!("flip");
    flip["steps"][0]["uses"]["y"] = json!({"module":"retreat"});
    let mut fallback = add.clone();
    fallback["id"] = json!("fallback");
    fallback["steps"][0]["uses"] = json!({"x":{"module":"retreat"},"y":null});
    core["actions"] = json!([add, flip, fallback]);
    dir.write("core.json", &core);
    let mut cache = Cache::new();
    let bundle = Bundle::load(&dir.0, None, &mut cache)?;
    assert_eq!(cache.len(), 3);
    let mut a = enter(&bundle, &["move", "flip", "fallback"]);
    let mut b = enter(&bundle, &["move", "flip", "fallback"]);
    for private in ["shift", "advance", "retreat", "x", "y"] {
        assert!(submit(&mut a, private, [3, 7]).is_err());
    }
    assert_eq!(submit(&mut a, "move", [0, 0])?, (1, json!([0, 0])));
    assert_eq!(submit(&mut a, "move", [3, 7])?, (2, json!([3, 7])));
    assert_eq!(submit(&mut a, "flip", [2, 6])?, (3, json!([5, 1])));
    // y 未绑定，父组件按自身规则复用 x，两个分量都减。
    assert_eq!(submit(&mut a, "fallback", [4, 6])?, (4, json!([1, -5])));
    assert_eq!(submit(&mut a, "move", [0, 1])?, (5, json!([1, -4])));
    assert_eq!(submit(&mut b, "flip", [2, 6])?, (1, json!([2, -6])));
    assert_eq!(*a.room().state(), json!([1, -4]));
    Ok(())
}

#[test]
fn matching_vector_formats_do_not_guarantee_relative_motion() -> Result<(), String> {
    let dir = sample();
    let mut core = dir.read("core.json");
    core["actions"][0]["steps"][0]["uses"]["x"] = json!({"module":"store"});
    dir.write("core.json", &core);
    let bundle = Bundle::load(&dir.0, None, &mut Cache::new())?;
    let mut live = enter(&bundle, &["move"]);
    // 从原点开始，直接写入恰好等于平移。第二次从非零起点才能识别错绑。
    assert_eq!(submit(&mut live, "move", [3, 0])?, (1, json!([3, 0])));
    let error = submit(&mut live, "move", [1, 0]).unwrap_err();
    assert!(error.contains("child result does not match"), "{error}");
    assert_eq!(*live.room().state(), json!([3, 0]));
    // x 为零时必须跳过 store，否则它会清空原位置。
    assert_eq!(submit(&mut live, "move", [0, 2])?, (2, json!([3, 2])));
    Ok(())
}

#[test]
fn a_later_step_can_reject_the_completed_private_call_tree() -> Result<(), String> {
    let dir = sample();
    let mut core = dir.read("core.json");
    core["state"]["initial"] = json!([500000, 0]);
    core["actions"][0]["steps"]
        .as_array_mut()
        .unwrap()
        .push(json!({"module":"advance"}));
    dir.write("core.json", &core);
    let bundle = Bundle::load(&dir.0, None, &mut Cache::new())?;
    let mut live = enter(&bundle, &["move"]);
    // 父组件返回 [500001,0] 后，下一步将它加到同一候选位置上才会越界。
    let error = submit(&mut live, "move", [1, 0]).unwrap_err();
    assert!(
        error.contains("advance") && error.contains("out of range"),
        "{error}"
    );
    assert_eq!(*live.room().state(), json!([500000, 0]));
    assert_eq!(submit(&mut live, "move", [-1, 0])?, (1, json!([999998, 0])));
    assert_eq!(*live.room().state(), json!([999998, 0]));
    Ok(())
}

#[test]
fn omitted_and_explicitly_empty_slots_both_reuse_the_scoped_child() -> Result<(), String> {
    let dir = sample();
    let mut core = dir.read("core.json");
    core["state"] = json!({"fields":[
        {"id":"a","format":"vec2i/v1","initial":[20,4]},
        {"id":"b","format":"vec2i/v1","initial":[79,12]}]});
    let mut cache = Cache::new();
    for uses in [
        json!({"x":{"module":"retreat","field":"a"}}),
        json!({"x":{"module":"retreat","field":"a"},"y":null}),
    ] {
        let step = &mut core["actions"][0]["steps"][0];
        step["field"] = json!("a");
        step["uses"] = uses;
        dir.write("core.json", &core);
        let bundle = Bundle::load(&dir.0, None, &mut cache)?;
        let mut live = enter(&bundle, &["move"]);
        assert_eq!(submit(&mut live, "move", [1, -2])?, (1, json!([19, 6])));
        assert_eq!(*live.room().state(), json!({"a":[19,6],"b":[79,12]}));
    }
    Ok(())
}

#[test]
fn preview_child_failure_and_failed_resume_discard_all_writes() -> Result<(), String> {
    let dir = sample();
    let mut core = dir.read("core.json");
    core["state"] = json!({"fields":[
        {"id":"a","format":"vec2i/v1","initial":[3,1000000]},
        {"id":"b","format":"vec2i/v1","initial":[0,0]}]});
    let parent = &mut core["actions"][0]["steps"][0];
    parent["field"] = json!("a");
    parent["uses"]["x"]["field"] = json!("a");
    parent["uses"]["y"]["field"] = json!("a");
    let mut other = core["actions"][0].clone();
    other["id"] = json!("cross");
    other["steps"][0]["uses"]["y"]["field"] = json!("b");
    core["actions"].as_array_mut().unwrap().push(other);
    dir.write("core.json", &core);
    let bundle = Bundle::load(&dir.0, None, &mut Cache::new())?;
    let mut live = enter(&bundle, &["move", "cross"]);
    let before = live.room().state().clone();
    let reply = live.handle(Request::Preview {
        action: "move".into(),
        payload: json!({"x":42,"y":-7}),
    })?;
    assert!(matches!(reply, Reply::Preview{payload,..} if payload==json!([45,999993])));
    assert_eq!(*live.room().state(), before);
    let error = submit(&mut live, "move", [42, 1]).unwrap_err();
    assert!(
        error.contains("依赖「y」") && error.contains("out of range"),
        "{error}"
    );
    assert_eq!(*live.room().state(), before);
    // 两个子组件都成功，第二个却写入 b，父组件据 a 检查后拒绝。
    let error = submit(&mut live, "cross", [42, 1]).unwrap_err();
    assert!(error.contains("child result does not match"), "{error}");
    assert_eq!(*live.room().state(), before);
    // 错写 b 后的值与 a 恰好相同。仍须检查 a 确实产生了约定的位移。
    let error = submit(&mut live, "cross", [-3, 1000000]).unwrap_err();
    assert!(error.contains("child result does not match"), "{error}");
    assert_eq!(*live.room().state(), before);
    assert_eq!(submit(&mut live, "move", [1, -2])?, (1, json!([4, 999998])));
    assert_eq!(*live.room().state(), json!({"a":[4,999998],"b":[0,0]}));
    // y 为零时必须跳过绑定到 b 的子组件，否则父组件会因回执不匹配而拒绝。
    assert_eq!(submit(&mut live, "cross", [1, 0])?, (2, json!([5, 999998])));
    assert_eq!(*live.room().state(), json!({"a":[5,999998],"b":[0,0]}));
    Ok(())
}

#[test]
fn locks_pin_transitive_selections_and_only_rebind_new_instances() -> Result<(), String> {
    let dir = sample();
    let mut cache = Cache::new();
    let a = Bundle::load(&dir.0, None, &mut cache)?;
    let mut old = enter(&a, &["move"]);
    let snapshot: Value = serde_json::from_str(a.snapshot()).unwrap();
    assert_eq!(snapshot["modules"].as_array().unwrap().len(), 2);
    assert_eq!(
        snapshot["core"]["actions"][0]["steps"][0]["uses"]["y"],
        json!({"module":"advance"})
    );
    let mut catalog = dir.read("catalog.json");
    demo::select_default(&mut catalog, "vertical", "retreat");
    dir.write("catalog.json", &catalog);
    let b = Bundle::load(&dir.0, None, &mut cache)?;
    let mut fresh = enter(&b, &["move"]);
    assert_eq!(submit(&mut old, "move", [1, 9])?, (1, json!([1, 9])));
    assert_eq!(submit(&mut fresh, "move", [1, 9])?, (1, json!([1, -9])));
    for name in ["core.json", "catalog.json"] {
        fs::remove_file(dir.0.join(name)).unwrap();
    }
    let lock = dir.0.join("lock.json");
    fs::write(&lock, a.snapshot()).unwrap();
    let reload = |cache: &mut Cache| Bundle::load(&dir.0, Some(&lock), cache);
    let restored = reload(&mut cache)?;
    assert_eq!(restored.snapshot(), a.snapshot());
    assert_eq!(
        submit(&mut enter(&restored, &["move"]), "move", [1, 9])?,
        (1, json!([1, 9]))
    );
    let mut bad = snapshot;
    bad["core"]["actions"][0]["steps"][0]["uses"]["y"] = json!({"default":"vertical"});
    dir.write("lock.json", &bad);
    let error = reload(&mut cache).err().unwrap();
    assert!(
        error.contains("默认") && error.contains("依赖「y」"),
        "{error}"
    );
    fs::write(&lock, b.snapshot()).unwrap();
    let files = dir.0.join("target/guests");
    fs::copy(files.join("advance.wasm"), files.join("retreat.wasm")).unwrap();
    let error = reload(&mut cache).err().unwrap();
    assert!(
        error.contains("SHA-256") && error.contains("依赖「y」"),
        "{error}"
    );
    assert_eq!(submit(&mut fresh, "move", [0, 1])?, (2, json!([1, -10])));
    Ok(())
}

#[test]
fn invalid_private_bindings_are_rejected_before_join() {
    let dir = sample();
    let core = dir.read("core.json");
    let mut cache = Cache::new();
    for (uses, why) in [
        (json!({}), "必需依赖"),
        (json!({"x":null}), "必需依赖"),
        (json!({"x":{"module":"advance"},"typo":null}), "typo"),
        (json!({"x":{"module":"turn"}}), "定时"),
        (json!({"x":{"module":"point","field":null}}), "格式不匹配"),
        (json!({"x":{"default":"absent"}}), "absent"),
        (json!({"x":{"module":"absent"}}), "absent"),
        (
            json!({"x":{"module":"advance","uses":{"bogus":null}}}),
            "room-json/v1",
        ),
        (
            json!({"x":{"module":"advance","default":"motion"}}),
            "module",
        ),
        (
            json!({"x":{"module":null,"default":"vertical"}}),
            "core.json",
        ),
        (json!({"x":["advance"]}), "core.json"),
    ] {
        let mut bad = core.clone();
        bad["actions"][0]["steps"][0]["uses"] = uses;
        dir.write("core.json", &bad);
        let error = Bundle::load(&dir.0, None, &mut cache).err().expect(why);
        assert!(error.contains(why), "{error}");
    }
}

#[test]
fn portable_room_needs_only_the_selected_distinct_bytes_and_the_lock() -> Result<(), String> {
    let dir = sample();
    let relocated = demo::Directory::empty();
    let moved = relocated.0.join("moved");
    let bin = env!("CARGO_BIN_EXE_gwu-wasm-room");
    // 两个标识指向不同文件，内容相同。三项绑定只应导出两份字节。
    let mut catalog = dir.read("catalog.json");
    catalog["modules"].as_array_mut().unwrap().push(json!({
        "id":"also","source":{"file":"another.wasm"}
    }));
    demo::select_default(&mut catalog, "vertical", "also");
    dir.write("catalog.json", &catalog);
    fs::copy(
        dir.0.join("target/guests/advance.wasm"),
        dir.0.join("another.wasm"),
    )
    .unwrap();
    let mut cache = Cache::new();
    let bundle = Bundle::load(&dir.0, None, &mut cache)?;
    let mut live = enter(&bundle, &["move"]);
    let path = dir.0.join("export");
    let run = Command::new(bin)
        .current_dir(&dir.0)
        .args(["export", ".", "export"])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let lock = dir.read("export/room.lock.json");
    assert_eq!(lock["modules"].as_array().unwrap().len(), 3);
    assert_eq!(fs::read_dir(&path).unwrap().count(), 3);
    for entry in lock["modules"].as_array().unwrap() {
        let source = &entry["source"];
        let digest = source["sha256"].as_str().unwrap();
        assert_eq!(source["file"], format!("{digest}.wasm"));
    }
    assert!(bundle.export(&dir.0, &path, &mut cache).is_err());
    assert_eq!(dir.read("export/room.lock.json"), lock);

    // 缓存和另一个同摘要文件仍在，也不能绕过变更检查。
    fs::write(dir.0.join("another.wasm"), b"changed").unwrap();
    let error = bundle.export(&dir.0, &moved, &mut cache).unwrap_err();
    assert!(
        error.contains("also") && error.contains("SHA-256"),
        "{error}"
    );
    assert!(!moved.exists());
    fs::rename(path, &moved).unwrap();
    drop(bundle);
    drop(dir);
    assert_eq!(cache.discard_unused(), 0);
    assert_eq!(submit(&mut live, "move", [2, 3])?, (1, json!([2, 3])));
    drop(live);
    assert_eq!(cache.discard_unused(), 2);

    cold_start(&moved);

    let run = Command::new(bin)
        .current_dir(&moved)
        .args(["--locked", "room.lock.json", "export", ".", "again"])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(relocated.read("moved/again/room.lock.json"), lock);
    let child = lock["modules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "advance")
        .unwrap();
    let file = moved.join(child["source"]["file"].as_str().unwrap());
    let reload = || {
        Bundle::load(
            &moved,
            Some(&moved.join("room.lock.json")),
            &mut Cache::new(),
        )
    };
    fs::write(&file, b"changed").unwrap();
    let why = reload().err().unwrap();
    assert!(
        why.contains("SHA-256") && why.contains("依赖「x」"),
        "{why}"
    );
    fs::remove_file(file).unwrap();
    let why = reload().err().unwrap();
    assert!(why.contains("依赖「x」"), "{why}");
    Ok(())
}

fn cold_start(moved: &std::path::Path) {
    // 冷启动另一个进程，既没有作者目录也没有旧缓存。
    let mut child = Command::new(env!("CARGO_BIN_EXE_gwu-wasm-room"))
        .current_dir(moved)
        .args(["--locked", "room.lock.json", "stdio", ".", "lab"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    gwu_protocol::send(&mut input, &Request::Join { room: "lab".into() }).unwrap();
    gwu_protocol::send(
        &mut input,
        &Request::Submit {
            action: "move".into(),
            payload: json!({"x":4,"y":-2}),
        },
    )
    .unwrap();
    drop(input);
    let run = child.wait_with_output().unwrap();
    assert!(run.status.success());
    let mut lines = run.stdout.as_slice();
    assert!(matches!(
        gwu_protocol::receive(&mut lines).unwrap(),
        Some(Reply::Joined { .. })
    ));
    assert!(
        matches!(gwu_protocol::receive(&mut lines).unwrap(), Some(Reply::Accepted{id:1,payload,..}) if payload == json!([4,-2]))
    );
    assert!(lines.is_empty());
}
