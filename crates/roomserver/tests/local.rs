//! 用正式客户端会话驱动单独的 RoomServer 进程，直接检查终端显示的轨迹。
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use gwu_client::{Options, run};
use gwu_protocol::{Event, PowerSpan, Reply, receive};

fn replies(input: &str) -> impl Iterator<Item = Reply> {
    let mut bytes = Vec::new();
    gwu_roomserver::serve(input.as_bytes(), &mut bytes, "[]").unwrap();
    let mut stream = io::Cursor::new(bytes);
    std::iter::from_fn(move || receive(&mut stream).unwrap())
}

fn client(script: &str, pack: Option<&Path>) -> io::Result<String> {
    let mut server = Command::new(env!("CARGO_BIN_EXE_gwu-roomserver"));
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
    let output = client(include_str!("../../../examples/local.txt"), None).unwrap();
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
{"type":"preview","mode":"normal","expression":"　2x ^ 2^3 \t"}
{"type":"submit","mode":"normal","expression":"　2x ^ 2^3 \t"}
"#,
    );
    let Some(Reply::Joined { room, modes }) = responses.next() else {
        panic!("未返回房间声明")
    };
    assert_eq!(room, "Local Room");
    let mut ids: Vec<_> = modes.iter().map(|mode| mode.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["map", "normal", "velocity"]);
    assert!(
        modes
            .iter()
            .all(|m| m.symbols.iter().all(|s| s.text != "twice"))
    );
    let Some(Reply::Preview {
        events,
        powers,
        stop,
    }) = responses.next()
    else {
        panic!("未返回预览")
    };
    assert_eq!(events.len(), 129);
    assert_eq!(stop, "ParameterLimit");
    assert_eq!(
        powers,
        [
            PowerSpan { caret: 7, end: 9 },
            PowerSpan { caret: 4, end: 9 }
        ]
    );
    assert_eq!(
        responses.next(),
        Some(Reply::Shot {
            room,
            id: 1,
            mode: "normal".into(),
            events,
            powers,
            stop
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
fn malformed_requests_do_not_change_origin_or_consume_ids() {
    let input = r#"{"type":"submit","mode":"normal","expression":"x"}
{"type":"join","room":"Local Room"}
{"type":"submit","mode":"normal","expression":"x","origin":[9,7]}
{"type":"submit","mode":"normal","expression":"x","parser":"complex"}
{"type":"submit","mode":"graph","expression":"x"}
{"type":"join","room":"missing"}
{
{"type":"submit","mode":"normal","expression":"x"}
{"type":"join","room":"Local Room"}
{"type":"submit","mode":"map","expression":"z"}
"#;
    let mut responses = replies(input);
    assert!(
        matches!(responses.next(), Some(Reply::Rejected { reason }) if reason.contains("请先加入"))
    );
    assert!(matches!(responses.next(), Some(Reply::Joined { .. })));
    for _ in 0..5 {
        assert!(matches!(responses.next(), Some(Reply::Rejected { .. })));
    }
    let Some(Reply::Shot { id: 1, events, .. }) = responses.next() else {
        panic!("有效请求失败")
    };
    assert_eq!(
        events.first(),
        Some(&Event::Point {
            t: 0.0,
            x: 0.0,
            y: 0.0
        })
    );
    assert!(matches!(responses.next(), Some(Reply::Joined { .. })));
    assert!(matches!(responses.next(), Some(Reply::Shot { id: 2, mode, .. }) if mode == "map"));
    assert!(responses.next().is_none());
}
