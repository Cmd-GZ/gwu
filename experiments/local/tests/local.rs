//! 使用终端客户端驱动 gwu-local 子进程，并核对同一套会话的逐行消息。
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use gwu_client::{Options, run};
use gwu_plot_protocol::{Curve, Event, INPUT, OUTPUT, PowerSpan, Presentation};
use gwu_protocol::{Reply, receive};

fn replies(input: &str) -> impl Iterator<Item = Reply> {
    let mut bytes = Vec::new();
    gwu_local::serve(input.as_bytes(), &mut bytes, None).unwrap();
    let mut stream = io::Cursor::new(bytes);
    std::iter::from_fn(move || receive(&mut stream).unwrap())
}

fn client(script: &str, pack: Option<&Path>) -> io::Result<String> {
    let mut server = Command::new(env!("CARGO_BIN_EXE_gwu-local"));
    server.arg("stdio");
    if let Some(path) = pack {
        server.arg("--pack").arg(path);
    }
    let mut bytes = Vec::new();
    run(
        &mut server,
        script.as_bytes(),
        &mut bytes,
        Options {
            all_points: true,
            interactive: false,
        },
    )?;
    Ok(String::from_utf8(bytes).unwrap())
}

// 逐行比对同一个 t 上的解析解。所选基准在二进制浮点中都能精确表示。
fn check(output: &str, shot: &str, expected: impl Fn(f64) -> (f64, f64)) {
    let mut lines = output.lines();
    let header = format!("轨迹 Local Room#{shot}  129 点  ParameterLimit");
    assert!(lines.any(|line| line == header), "未找到 {header}");
    for n in 0..=128 {
        let t = n as f64 / 128.0;
        let (x, y) = expected(t);
        assert_eq!(
            lines.next().unwrap(),
            format!("  t={t}  ({x}, {y})"),
            "{shot}"
        );
    }
    assert!(!lines.next().is_some_and(|line| line.starts_with("  t=")));
}

#[test]
fn default_script_switches_modes_in_one_room_with_shared_shot_ids() {
    let output = client(include_str!("../../inputs/local.txt"), None).unwrap();
    assert_eq!(output.lines().next(), Some("可加入房间  Local Room"));
    assert!(!output.contains("拒绝"));
    assert!(!output.contains("命令格式有误"));
    assert_eq!(output.matches("轨迹 ").count(), 4);
    assert!(output.contains("  sin  sin(x)"));
    assert!(output.contains("  sin(x)  正弦"));
    check(&output, "1  normal", |t| (t, t * t));
    check(&output, "2  map", |_| (0.0, 0.0));
    check(&output, "3  velocity", |t| (0.0, t));
    check(&output, "4  normal", |t| (t, 2.0 * t));
}

#[test]
fn preview_preserves_source_offsets_and_does_not_consume_a_shot() {
    let mut responses = replies(
        r#"{"type":"join","room":"Local Room"}
{"type":"preview","action":"normal","payload":{"expression":"　2x ^ 2^3 \t"}}
{"type":"submit","action":"normal","payload":{"expression":"　2x ^ 2^3 \t"}}
"#,
    );
    let Some(Reply::Joined { room, actions, .. }) = responses.next() else {
        panic!("未返回房间声明")
    };
    assert_eq!(room, "Local Room");
    let mut ids: Vec<_> = actions.iter().map(|action| action.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["map", "normal", "velocity"]);
    for offer in actions {
        assert_eq!(offer.input, INPUT);
        assert_eq!(offer.output, OUTPUT);
        assert!(offer.preview);
        let meta: Presentation = serde_json::from_value(offer.meta).unwrap();
        assert!(meta.plot.is_some());
        assert!(meta.symbols.iter().all(|s| s.text != "twice"));
    }
    let Some(Reply::Preview { action, payload }) = responses.next() else {
        panic!("未返回预览")
    };
    assert_eq!(action, "normal");
    let curve: Curve = serde_json::from_value(payload.clone()).unwrap();
    assert_eq!(curve.events.len(), 129);
    assert_eq!(curve.stop, "ParameterLimit");
    assert_eq!(
        curve.powers,
        [
            PowerSpan { caret: 7, end: 9 },
            PowerSpan { caret: 4, end: 9 }
        ]
    );
    assert_eq!(
        responses.next(),
        Some(Reply::Accepted {
            room,
            id: 1,
            action,
            payload,
        })
    );
    assert!(responses.next().is_none());
}

#[test]
fn both_grammars_report_the_first_invalid_character_and_recover() {
    let over = "　".repeat(86);
    let commands = format!(
        "join Local Room\nfire normal 1..2\nfire normal {over}x\nfire normal\t  2x　@\n\
         fire normal x\nfire map 1..2\nfire map {over}z\nfire velocity twice(i)\nfire map z"
    );
    let output = client(&commands, None).unwrap();
    assert_eq!(output.matches("解析失败，第 3 个字符").count(), 2);
    assert_eq!(output.matches("解析失败，第 86 个字符").count(), 2);
    assert!(output.contains("解析失败，第 6 个字符"));
    assert!(output.contains("未知函数「twice」"));
    check(&output, "1  normal", |t| (t, t));
    check(&output, "2  map", |t| (t, 0.0));
}

#[test]
fn early_stops_keep_only_accepted_samples_and_allow_another_shot() {
    let commands = "join Local Room\nfire normal (x-0.5)^-1\nfire normal (-1)^.5\n\
                    fire velocity z*z+100\nfire velocity i\n";
    let output = client(commands, None).unwrap();
    let mut lines = output.lines();
    assert!(lines.any(|line| line == "轨迹 Local Room#1  normal  64 点  NonFinite"));
    for n in 0..64 {
        let t = n as f64 / 128.0;
        assert!(lines.next().unwrap().starts_with(&format!("  t={t}  ")));
    }
    assert_eq!(
        lines.next(),
        Some("轨迹 Local Room#2  normal  0 点  NonFinite")
    );
    assert!(
        lines
            .next()
            .is_some_and(|line| line.starts_with("轨迹 Local Room#3  velocity ")
                && line.ends_with("StepMismatch"))
    );
    check(&output, "4  velocity", |t| (0.0, t));
}

#[test]
fn an_explicit_empty_file_is_not_an_omitted_pack() {
    let mut input = b"{\"type\":\"rooms\"}\n".as_slice();
    let mut output = Vec::new();
    let reason = gwu_local::serve(&mut input, &mut output, Some("")).unwrap_err();
    assert!(reason.contains("函数包 JSON"));
    assert!(output.is_empty());
    gwu_local::serve(&mut input, &mut output, Some("[]")).unwrap();
    assert!(matches!(
        receive(&mut output.as_slice()).unwrap(),
        Some(Reply::Rooms { .. })
    ));
}

#[test]
fn a_pack_created_after_compilation_needs_no_client_updates() {
    let pid = std::process::id();
    let name = format!("unknown_{pid}");
    let k = 3 + pid % 31;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("gwu-pack-{pid}-{nonce}.json"));
    let pack = serde_json::json!([{
        "id":"test.curve", "names": [&name, "alias"],
        "expression": format!("{k}*z+z*z"), "description": format!("临时函数 {pid}")
    }]);
    File::create_new(&path)
        .unwrap()
        .write_all(pack.to_string().as_bytes())
        .unwrap();
    let script = format!(
        "join Local Room\nhint velocity unknown\nhelp map {name}\nfire velocity {name}(i)\n\
         fire map alias(z)\nhelp normal {name}\nfire normal alias(x)\nfire normal x"
    );
    let result = client(&script, Some(&path));
    fs::remove_file(path).unwrap();
    let output = result.unwrap();
    assert!(output.contains(&format!("  {name}  {name}(z)")));
    assert!(output.contains(&format!("  {name}(z)  临时函数 {pid}")));
    check(&output, "1  velocity", |t| (0.0 - t, t * k as f64));
    check(&output, "2  map", |t| (t * k as f64 + t * t, 0.0));
    assert!(output.contains("没有匹配的记法"));
    assert!(output.contains("未知记法「alias」"));
    check(&output, "3  normal", |t| (t, t));
}

#[test]
fn clients_cannot_control_the_clock_rules_or_origin_and_rejections_keep_ids() {
    let invalid = r#"{"type":"tick"}
{"type":"set_rules","actions":["graph"]}
{"type":"submit","action":"normal","payload":{"expression":"x","origin":[9,7]}}
{"type":"submit","action":"normal","payload":{"expression":"x","parser":"complex"}}
{"type":"submit","action":"normal","payload":[1,2]}
{"type":"submit","action":"normal","payload":["x"]}
{"type":"submit","action":"graph","payload":{"expression":"x"}}
{"type":"join","room":"missing"}
{"#;
    let join = r#"{"type":"join","room":"Local Room"}"#;
    let normal = r#"{"type":"submit","action":"normal","payload":{"expression":"x"}}"#;
    let map = r#"{"type":"submit","action":"map","payload":{"expression":"z"}}"#;
    let input = [normal, join, invalid, normal, join, map].join("\n");
    let mut responses = replies(&input);
    assert!(matches!(responses.next(), Some(Reply::Rejected { .. })));
    assert!(matches!(responses.next(), Some(Reply::Joined { .. })));
    for request in invalid.lines() {
        assert!(
            matches!(responses.next(), Some(Reply::Rejected { .. })),
            "{request}"
        );
    }
    let Some(Reply::Accepted { id: 1, payload, .. }) = responses.next() else {
        panic!("有效请求失败")
    };
    let curve: Curve = serde_json::from_value(payload).unwrap();
    assert_eq!(
        curve.events.first(),
        Some(&Event::Point {
            t: 0.0,
            x: 0.0,
            y: 0.0
        })
    );
    assert!(matches!(responses.next(), Some(Reply::Joined { .. })));
    assert!(
        matches!(responses.next(), Some(Reply::Accepted { id: 2, action, .. }) if action == "map")
    );
    assert!(responses.next().is_none());
}
