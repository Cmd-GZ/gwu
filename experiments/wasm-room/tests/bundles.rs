//! 使用 Haskell 与 C 构建出的实际文件。缺少客体时不能将测试计为通过。
use std::fs;
use std::path::Path;

use gwu_framework::Ruleset;
use gwu_protocol::{Reply, Request};
use gwu_roomserver::Session;
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use serde_json::{Value, json};

#[path = "../support/demo.rs"]
mod demo;
use demo::{Directory, ROOT};

type Local = Session<'static, Value>;

fn join(bundle: &Bundle, name: &str) -> Local {
    let mut session = bundle.open(name).unwrap();
    let Reply::Joined {
        actions, streams, ..
    } = session.handle(Request::Join { room: name.into() }).unwrap()
    else {
        panic!("入房失败")
    };
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[1].meta["commands"], json!(["/swap"]));
    assert_eq!(streams[0].id, "position");
    session
}

fn submit(session: &mut Local, action: &str, payload: Value) -> Result<(u64, Value), String> {
    let Reply::Accepted { id, payload, .. } = session.handle(Request::Submit {
        action: action.into(),
        payload,
    })?
    else {
        panic!("缺少提交回执")
    };
    Ok((id, payload))
}

fn turn(session: &mut Local, step: u64, position: [i32; 2]) {
    let events = session.tick().unwrap();
    let [
        Reply::Update {
            tick,
            payload,
            stream,
            ..
        },
    ] = events.as_slice()
    else {
        panic!("每拍应有一次更新")
    };
    assert_eq!((*tick, stream.as_str()), (step, "position"));
    assert_eq!(*payload, json!(position));
    assert_eq!(session.room().state(), payload);
}

#[test]
fn two_rooms_share_compiled_guests_but_never_state_clock_or_permissions() -> Result<(), String> {
    let mut cache = Cache::new();
    let bundle = Bundle::load(Path::new(ROOT), None, &mut cache)?;
    let mut a = join(&bundle, "alpha");
    let mut b = join(&bundle, "beta");
    assert_eq!(cache.len(), 3);
    drop((bundle, cache));

    assert_eq!(submit(&mut a, "set", json!([2, 3]))?, (1, json!([2, 3])));
    for bad in [
        json!([1, 2, 3]),
        json!([3.0, 2]),
        json!([1000001, -2]),
        json!([-1000001, 1]),
        json!([null, 2]),
    ] {
        assert!(submit(&mut a, "set", bad).is_err());
    }
    for action in ["command", "store", "turn", "position"] {
        assert!(submit(&mut a, action, json!([0, 0])).is_err());
    }
    assert!(
        submit(&mut a, "run", json!("/bad"))
            .unwrap_err()
            .contains("/swap")
    );
    let preview = a.handle(Request::Preview {
        action: "run".into(),
        payload: json!("/swap"),
    })?;
    assert_eq!(
        preview,
        Reply::Preview {
            action: "run".into(),
            payload: json!([3, 2])
        }
    );
    assert_eq!(a.room().state(), &json!([2, 3]));
    assert_eq!(submit(&mut a, "run", json!("/swap"))?, (2, json!([3, 2])));
    a.set_rules(&Ruleset::only(&[]))?;
    assert!(submit(&mut a, "run", json!("/swap")).is_err());
    turn(&mut a, 1, [-2, 3]);
    assert_eq!(b.room().clock(), 0);
    assert_eq!(b.room().state(), &json!([0, 0]));
    let edge = json!([-1000000, 1000000]);
    assert_eq!(submit(&mut b, "set", edge.clone())?, (1, edge));
    turn(&mut b, 1, [-1000000, -1000000]);
    turn(&mut a, 2, [-3, -2]);
    Ok(())
}

#[test]
fn a_core_can_keep_rotations_internal_without_recompiling_any_guest() -> Result<(), String> {
    let dir = Directory::copy();
    let mut cache = Cache::new();
    let mut spec = dir.read("core.json");
    let public = Bundle::load(&dir.0, None, &mut cache)?;
    spec["tasks"][0] = json!({"source":{"default":"motion"}});
    dir.write("core.json", &spec);
    let silent = Bundle::load(&dir.0, None, &mut cache)?;
    let path = dir.0.join("locked.json");
    fs::write(&path, silent.snapshot()).unwrap();
    let restored = Bundle::load(&dir.0, Some(&path), &mut cache)?;
    assert_eq!(restored.snapshot(), silent.snapshot());
    assert_eq!(cache.len(), 3);
    let mut live = restored.open("r")?;
    assert!(matches!(
        live.handle(Request::Join {room:"r".into()})?,
        Reply::Joined {actions, streams, ..} if streams.is_empty() && actions.len()==2
    ));
    assert!(live.room().has_tasks());
    submit(&mut live, "set", json!([2, 3]))?;
    assert!(live.tick()?.is_empty());
    assert_eq!(live.room().state(), &json!([-3, 2]));
    assert_eq!(
        submit(&mut live, "run", json!("/swap"))?,
        (2, json!([2, -3]))
    );
    // 同样的三个文件仍可服务另一间公开推送的房间。
    let mut other = join(&public, "public");
    turn(&mut other, 1, [0, 0]);
    let missing_clock = std::process::Command::new(env!("CARGO_BIN_EXE_gwu-wasm-room"))
        .arg("stdio")
        .arg(&dir.0)
        .arg("r")
        .output()
        .unwrap();
    assert!(!missing_clock.status.success());
    assert!(String::from_utf8_lossy(&missing_clock.stderr).contains("毫秒数"));
    Ok(())
}

#[test]
fn a_vector_only_installation_can_add_a_command_without_touching_its_open_room()
-> Result<(), String> {
    let dir = Directory::copy();
    let mut cache = Cache::new();
    let spec = dir.read("core.json");
    let mut vectors = spec.clone();
    vectors["actions"].as_array_mut().unwrap().truncate(1);
    dir.write("core.json", &vectors);
    let command = dir.0.join("target/guests/swap.wasm");
    fs::remove_file(&command).unwrap();
    let original = Bundle::load(&dir.0, None, &mut cache)?;
    assert_eq!(cache.len(), 2);
    let mut old = original.open("lab")?;
    let Reply::Joined { actions, .. } = old.handle(Request::Join { room: "lab".into() })? else {
        panic!("无法加入向量房间");
    };
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].id, "set");
    submit(&mut old, "set", json!([2, 3]))?;
    turn(&mut old, 1, [-3, 2]);
    dir.write("core.json", &spec);
    let missing = Bundle::load(&dir.0, None, &mut cache).err().unwrap();
    assert!(
        missing.contains("run") && missing.contains("swap.wasm"),
        "{missing}"
    );
    fs::copy(Path::new(ROOT).join("target/guests/swap.wasm"), command).unwrap();
    let mut new = join(&Bundle::load(&dir.0, None, &mut cache)?, "lab");
    assert_eq!(cache.len(), 3);
    assert!(submit(&mut old, "run", json!("/swap")).is_err());
    turn(&mut old, 2, [-2, -3]);
    submit(&mut new, "set", json!([2, 3]))?;
    assert_eq!(submit(&mut new, "run", json!("/swap"))?, (2, json!([3, 2])));
    Ok(())
}

#[test]
fn one_binary_binds_to_two_coordinates_without_seeing_neighboring_fields() -> Result<(), String> {
    let dir = Directory::copy();
    let mut spec = dir.read("core.json");
    spec["state"] = json!({"fields":[
        {"id":"a","format":"vec2i/v1","initial":[2,3]},
        {"id":"b","format":"vec2i/v1","initial":[4,5]},
        {"id":"notes","format":"text/v1","initial":"留在房间内"}
    ]});
    spec["actions"][0]["steps"][0]["field"] = json!("a");
    // 取 a 的交换结果，写入 b。读写模块都只认识一个向量。
    spec["actions"][1]["steps"][0]["field"] = json!("a");
    spec["actions"][1]["steps"][1]["field"] = json!("b");
    spec["tasks"] = json!([
        {"stream":"A","source":{"default":"motion","field":"a"},"output":"vec2i/v1"},
        {"stream":"B","source":{"default":"motion","field":"b"},"output":"vec2i/v1"}
    ]);
    dir.write("core.json", &spec);
    let mut cache = Cache::new();
    let bundle = Bundle::load(&dir.0, None, &mut cache)?;
    let pinned: Value = serde_json::from_str(bundle.snapshot()).unwrap();
    assert_eq!(pinned["modules"].as_array().unwrap().len(), 3);
    assert_eq!(
        pinned["core"]["tasks"][1]["source"],
        json!({"module":"turn","field":"b"})
    );
    dir.write("locked.json", &pinned);
    let reopened = Bundle::load(&dir.0, Some(&dir.0.join("locked.json")), &mut cache)?;
    assert_eq!(reopened.snapshot(), bundle.snapshot());
    assert_eq!(cache.len(), 3);

    let mut live = reopened.open("lab")?;
    live.handle(Request::Join { room: "lab".into() })?;
    let state = |a: [i32; 2], b: [i32; 2]| json!({"a":a,"b":b,"notes":"留在房间内"});
    assert_eq!(live.room().state(), &state([2, 3], [4, 5]));
    let answer = live.handle(Request::Preview {
        action: "run".into(),
        payload: json!("/swap"),
    })?;
    assert!(matches!(answer, Reply::Preview {payload,..} if payload == json!([3,2])));
    assert_eq!(live.room().state(), &state([2, 3], [4, 5]));
    assert_eq!(
        submit(&mut live, "run", json!("/swap"))?,
        (1, json!([3, 2]))
    );
    assert_eq!(live.room().state(), &state([2, 3], [3, 2]));
    submit(&mut live, "set", json!([7, 8]))?;
    assert_eq!(live.room().state(), &state([7, 8], [3, 2]));
    let events = live.tick()?;
    assert!(matches!(events.as_slice(), [
        Reply::Update {stream:a, payload:x,..}, Reply::Update {stream:b, payload:y,..}
    ] if a=="A" && b=="B" && x==&json!([-8,7]) && y==&json!([-2,3])));
    assert_eq!(live.room().state(), &state([-8, 7], [-2, 3]));
    assert_eq!(bundle.open("lab")?.room().state(), &state([2, 3], [4, 5]));
    Ok(())
}

#[test]
fn a_stateless_form_is_reusable_alone_and_before_a_scoped_writer() -> Result<(), String> {
    let dir = Directory::copy();
    let wasm = "target/guests/point.wasm";
    fs::copy(Path::new(ROOT).join(wasm), dir.0.join(wasm)).expect("请先运行 build-guests.sh");
    let action: Value = serde_json::from_str(include_str!("point.json")).unwrap();
    let mut alone = action.clone();
    alone["steps"] = json!([{"module":"point"}]);
    let mut scoped = action.clone();
    scoped["steps"][1]["field"] = json!("pos");
    let shared = json!({"format":"vec2i/v1","initial":[1,2]});
    let split = json!({"fields":[
        {"id":"pos","format":"vec2i/v1","initial":[1,2]},
        {"id":"note","format":"text/v1","initial":"本地"}
    ]});
    let mut cache = Cache::new();
    for (entry, state, expected) in [
        (alone, None, Value::Null),
        (action, Some(shared), json!([-2, 3])),
        (scoped, Some(split), json!({"pos":[-2,3],"note":"本地"})),
    ] {
        let mut spec = json!({"version":1,"id":"point","actions":[entry]});
        if let Some(state) = state {
            spec["state"] = state;
        }
        dir.write("core.json", &spec);
        // 客体在探测和执行时都会主动拒绝非空状态字节。
        let bundle = Bundle::load(&dir.0, None, &mut cache)?;
        let locked: Value = serde_json::from_str(bundle.snapshot()).unwrap();
        assert_eq!(
            locked.pointer("/core/actions/0/steps/0/field"),
            Some(&Value::Null)
        );
        dir.write("locked.json", &locked);
        let restored = Bundle::load(&dir.0, Some(&dir.0.join("locked.json")), &mut cache)?;
        assert_eq!(restored.snapshot(), bundle.snapshot());
        let mut live = restored.open("test")?;
        let Reply::Joined { actions, .. } = live.handle(Request::Join {
            room: "test".into(),
        })?
        else {
            panic!("入房失败")
        };
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].meta["fields"][0]["id"], "x");
        assert_eq!(actions[0].meta["fields"][1]["id"], "y");
        let initial = live.room().state().clone();
        for bad in [
            json!([2, 3]),
            json!({"x":1}),
            json!({"x":1,"y":0,"z":3}),
            json!({"x":1.25,"y":2}),
            json!({"x":0,"y":1000001}),
        ] {
            assert!(submit(&mut live, "place", bad).is_err());
        }
        let payload = json!({"y":3,"x":-2});
        let result = live.handle(Request::Preview {
            action: "place".into(),
            payload: payload.clone(),
        })?;
        assert!(matches!(result,Reply::Preview { payload, .. } if payload == json!([-2,3])));
        assert_eq!(*live.room().state(), initial);
        assert_eq!(submit(&mut live, "place", payload)?, (1, json!([-2, 3])));
        assert_eq!(*live.room().state(), expected);
    }
    assert_eq!(cache.len(), 2);
    Ok(())
}

#[test]
fn field_diagnostics_do_not_depend_on_unrelated_action_order() -> Result<(), String> {
    let dir = Directory::copy();
    let mut catalog = dir.read("catalog.json");
    let mut alias = catalog["modules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == "store")
        .unwrap()
        .clone();
    alias["id"] = json!("store [a]");
    catalog["modules"].as_array_mut().unwrap().push(alias);
    dir.write("catalog.json", &catalog);

    let mut spec = dir.read("core.json");
    // 直接用方括号拼接标识会把这两个绑定都写成 store [a] [b]。
    spec["state"] = json!({"fields":[
        {"id":"a] [b","format":"vec2i/v1","initial":[2,3]},
        {"id":"b","format":"vec2i/v1","initial":[4,5]}
    ]});
    spec["actions"][0]["steps"] = json!([{"module":"store","field":"a] [b"}]);
    spec["actions"][1] = spec["actions"][0].clone();
    spec["actions"][1]["id"] = json!("other");
    spec["actions"][1]["steps"] = json!([{"module":"store [a]","field":"b"}]);
    spec["tasks"] = json!([]);
    let mut cache = Cache::new();
    let mut check = |declaration: &Value| -> Result<String, String> {
        dir.write("core.json", declaration);
        let mut live = Bundle::load(&dir.0, None, &mut cache)?.open("lab")?;
        live.handle(Request::Join { room: "lab".into() })?;
        let error = submit(&mut live, "set", json!("bad")).unwrap_err();
        assert_ne!(error, submit(&mut live, "other", json!("bad")).unwrap_err());
        assert_eq!(submit(&mut live, "set", json!([7, 8]))?.0, 1);
        assert_eq!(live.room().state(), &json!({"a] [b":[7,8],"b":[4,5]}));
        Ok(error)
    };
    let before = check(&spec)?;
    spec["actions"].as_array_mut().unwrap().reverse();
    assert_eq!(check(&spec)?, before);
    assert_eq!(cache.len(), 1);
    Ok(())
}

#[test]
fn a_new_default_and_an_in_place_replacement_cannot_rebind_an_open_room_or_lock()
-> Result<(), String> {
    let dir = Directory::copy();
    let mut cache = Cache::new();
    let load = |cache: &mut Cache| Bundle::load(&dir.0, None, cache);
    let first = load(&mut cache)?;
    let lock = dir.0.join("pinned.json");
    fs::write(&lock, first.snapshot()).unwrap();
    let pinned = dir.read("pinned.json");
    assert_eq!(
        pinned["core"]["tasks"][0]["source"],
        json!({"module":"turn"})
    );
    let modules = pinned["modules"].as_array().unwrap();
    assert_eq!(modules.len(), 3);
    assert!(
        modules
            .iter()
            .all(|m| m["source"]["sha256"].as_str().unwrap().len() == 64)
    );
    let mut a = join(&first, "a");
    let original = dir.read("catalog.json");
    let mut changed = original.clone();
    // 仅重排目录不能改变已展开的依赖，改动对应槽的默认值才应切换实现。
    for key in ["defaults", "modules"] {
        changed[key].as_array_mut().unwrap().reverse();
    }
    dir.write("catalog.json", &changed);
    assert_eq!(load(&mut cache)?.snapshot(), first.snapshot());
    demo::select_default(&mut changed, "motion", "back");
    dir.write("catalog.json", &changed);
    let mut b = join(&load(&mut cache)?, "b");
    assert_eq!(cache.len(), 4);

    // 已锁的绑定不读取作者声明和当前默认目录。
    fs::write(dir.0.join("catalog.json"), "invalid").unwrap();
    fs::write(dir.0.join("core.json"), "invalid").unwrap();
    let restored = Bundle::load(&dir.0, Some(&lock), &mut cache)?;
    assert_eq!(restored.snapshot(), first.snapshot());
    let mut c = join(&restored, "c");
    let guests = dir.0.join("target/guests");
    fs::copy(guests.join("reverse.wasm"), guests.join("rotate.wasm")).unwrap();
    let err = Bundle::load(&dir.0, Some(&lock), &mut cache).err().unwrap();
    assert!(err.contains("turn") && err.contains("SHA-256"), "{err}");

    fs::copy(Path::new(ROOT).join("core.json"), dir.0.join("core.json")).unwrap();
    dir.write("catalog.json", &original);
    let mut d = join(&load(&mut cache)?, "d");
    assert_eq!(cache.len(), 4, "同一份代码换路径不应多编译一次");
    for room in [&mut a, &mut b, &mut c, &mut d] {
        submit(room, "set", json!([2, 3]))?;
    }
    turn(&mut a, 1, [-3, 2]);
    turn(&mut b, 1, [3, -2]);
    turn(&mut c, 1, [-3, 2]);
    turn(&mut d, 1, [3, -2]);

    // 即便只剩一间旧房间或一份可开房的绑定，也不能提前回收旧版时钟。
    drop((a, first));
    assert_eq!(cache.discard_unused(), 0);
    drop(restored);
    assert_eq!(cache.discard_unused(), 0);
    turn(&mut c, 2, [-2, -3]);
    drop(c);
    assert_eq!(cache.discard_unused(), 1);
    assert_eq!(cache.len(), 3);
    turn(&mut b, 2, [-2, -3]);
    drop((b, d));
    assert_eq!(cache.discard_unused(), 3);
    assert!(cache.is_empty());
    Ok(())
}

#[test]
fn the_guests_check_the_initial_value_again_on_a_warm_cache() -> Result<(), String> {
    let dir = Directory::copy();
    let mut spec = dir.read("core.json");
    let mut cache = Cache::new();
    Bundle::load(&dir.0, None, &mut cache)?;
    // C 和 Haskell 各自解释坐标。标签相同也不能接受错误维数、类型和范围。
    for action in ["set", "run"] {
        spec["actions"]
            .as_array_mut()
            .unwrap()
            .retain(|a| a["id"] == action);
        for invalid in [
            json!([2]),
            json!("test"),
            json!([-1000001, 0]),
            json!([1, 2.5]),
        ] {
            spec["state"]["initial"] = invalid;
            dir.write("core.json", &spec);
            let why = Bundle::load(&dir.0, None, &mut cache).err().unwrap();
            assert!(
                why.contains("initial state") && why.contains(action),
                "{why}"
            );
        }
        spec = serde_json::from_str(include_str!("../core.json")).unwrap();
    }
    spec["state"]["initial"] = json!([3, 7]);
    dir.write("core.json", &spec);
    let mut restored = join(&Bundle::load(&dir.0, None, &mut cache)?, "valid");
    turn(&mut restored, 1, [-7, 3]);
    assert_eq!(cache.len(), 3);
    Ok(())
}

#[test]
fn a_named_task_never_falls_back_and_an_unselected_file_is_not_required() -> Result<(), String> {
    let dir = Directory::copy();
    let mut cache = Cache::new();
    let mut spec = dir.read("core.json");
    spec["tasks"][0]["source"] = json!({"module":"back"});
    dir.write("core.json", &spec);
    let guests = dir.0.join("target/guests");
    fs::remove_file(guests.join("rotate.wasm")).unwrap();
    let selected = Bundle::load(&dir.0, None, &mut cache)?;
    assert_eq!(cache.len(), 3);
    let mut live = join(&selected, "running");
    fs::remove_file(guests.join("reverse.wasm")).unwrap();
    fs::copy(
        Path::new(ROOT).join("target/guests/rotate.wasm"),
        guests.join("rotate.wasm"),
    )
    .unwrap();
    let err = Bundle::load(&dir.0, None, &mut cache).err().unwrap();
    for part in ["coordinates", "position", "back", "reverse.wasm"] {
        assert!(err.contains(part), "{err}");
    }
    submit(&mut live, "set", json!([5, 1]))?;
    turn(&mut live, 1, [1, -5]);
    Ok(())
}

#[test]
fn a_lock_must_be_closed_and_complete_and_missing_bytes_can_be_restored() -> Result<(), String> {
    let dir = Directory::copy();
    let lock = dir.0.join("pinned.json");
    let mut cache = Cache::new();
    let live = Bundle::load(&dir.0, None, &mut cache)?;
    let original: Value = serde_json::from_str(live.snapshot()).unwrap();
    let reload = |cache: &mut Cache| Bundle::load(&dir.0, Some(&lock), cache);
    let mut bad = original.clone();
    bad["modules"][0]["source"]["sha256"] = Value::Null;
    dir.write("pinned.json", &bad);
    assert!(reload(&mut cache).err().unwrap().contains("SHA-256"));
    let mut bad = original.clone();
    bad["core"]["tasks"][0]["source"] = json!({"default":"motion"});
    dir.write("pinned.json", &bad);
    assert!(reload(&mut cache).err().unwrap().contains("默认"));
    let mut bad = original.clone();
    bad["modules"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"extra","source":{"file":"absent.wasm"}}));
    dir.write("pinned.json", &bad);
    assert!(reload(&mut cache).err().unwrap().contains("未使用"));
    dir.write("pinned.json", &original);
    let guest = dir.0.join("target/guests/set.wasm");
    fs::remove_file(&guest).unwrap();
    let why = reload(&mut cache).err().unwrap();
    assert!(why.contains("store") && why.contains("set.wasm"), "{why}");
    fs::copy(Path::new(ROOT).join("target/guests/set.wasm"), guest).unwrap();
    assert_eq!(reload(&mut cache)?.snapshot(), live.snapshot());
    assert_eq!(cache.len(), 3);
    Ok(())
}

#[test]
fn invalid_declarations_fail_before_the_host_serves_a_room() {
    let dir = Directory::copy();
    let mut cache = Cache::new();
    let mut reject = |file: &str, document: &Value, part: &str| {
        dir.write(file, document);
        let reason = Bundle::load(&dir.0, None, &mut cache)
            .err()
            .expect("损坏的声明应被拒绝");
        assert!(reason.contains(part), "{reason}");
    };
    let catalog = dir.read("catalog.json");
    let mut bad = catalog.clone();
    bad["defaults"] = json!([]);
    reject("catalog.json", &bad, "motion");
    bad["defaults"] = json!([{"slot":"motion","module":"turn"},{"slot":"motion","module":"back"}]);
    reject("catalog.json", &bad, "重复");
    let mut bad = catalog.clone();
    bad["modules"]
        .as_array_mut()
        .unwrap()
        .push(catalog["modules"][0].clone());
    reject("catalog.json", &bad, "重复");
    dir.write("catalog.json", &catalog);
    let original = dir.read("core.json");
    let mut bad = original.clone();
    bad["actions"][1]["steps"] = json!([]);
    reject("core.json", &bad, "run");
    bad["actions"][1]["steps"] = json!([{"module":"command"},{"module":"command"}]);
    reject("core.json", &bad, "格式不匹配");
    let mut bad = original.clone();
    bad["tasks"][0]["source"] = json!({"module":"store"});
    reject("core.json", &bad, "position");
    let mut bad = original.clone();
    bad["actions"][0]["steps"] = json!([{"module":"store","default":"motion"}]);
    reject("core.json", &bad, "core.json");
    let mut bad = original;
    bad["state"]["initial"] = json!("a".repeat(8192));
    reject("core.json", &bad, "8 KiB");
}
