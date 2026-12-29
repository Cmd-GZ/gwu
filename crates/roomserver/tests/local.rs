//! 用正式客户端会话驱动单独的 RoomServer 进程，直接检查终端显示的轨迹。
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use gwu_client::{Options, run};
use gwu_protocol::{Reply, receive};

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

// 逐行比对同一个 t 上的解析解，四条基准轨迹在二进制浮点中都能精确表示。
fn check(output: &str, shot: &str, expected: impl Fn(f64) -> (f64, f64)) {
    let mut lines = output.lines();
    let header = format!("轨迹 {shot}  129 点  ParameterLimit");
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
fn one_client_four_trajectories_and_no_leftover_vocabulary() {
    let output = client(include_str!("../../../examples/local.txt"), None).unwrap();
    assert!(!output.contains("拒绝"));
    assert_eq!(output.matches("轨迹 ").count(), 4);
    assert!(output.contains("  twice  twice(z)"));
    assert!(output.contains("  twice(z)  将复数乘以 2"));
    check(&output, "A#1  normal", |t| (1.0 + t, 2.0 + 2.0 * t + t * t));
    check(&output, "B#1  map", |_| (0.0, 0.0));
    check(&output, "B#2  velocity", |t| (0.0, t));
    check(&output, "B#3  velocity", |t| (0.0, 2.0 * t));
    assert_eq!(output.matches("房间 A 的可用模式").count(), 2);
    let after = output.rsplit_once("房间 A 的可用模式").unwrap().1;
    assert!(after.contains("没有匹配的记法"));
    assert!(!after.contains("twice"));
    assert!(!after.contains("velocity"));
}

#[test]
fn practice_reports_midflight_hits_and_cuts_across_the_process_boundary() {
    let hit = "fire normal 0.2x-6.2sin(0.115(x+19))\n";
    let sigmoid = "fire normal (1+(2.718281828)^(-99(x-1.5)))^(-1)\n";
    let output = client(
        &format!("join 练习场\n{hit}{hit}{sigmoid}reset\n{hit}{sigmoid}"),
        None,
    )
    .unwrap();
    let shots: Vec<_> = output.split("轨迹 练习场#").skip(1).collect();
    assert_eq!(shots.len(), 5);
    for (index, shot) in shots.iter().enumerate() {
        assert!(shot.starts_with(&format!("{}  normal ", index + 1)));
        if matches!(index, 2 | 4) {
            assert!(shot.contains("ObstacleHit"));
            assert!(shot.contains("炸出弹坑"));
        } else {
            assert!(shot.contains("OutOfBounds"));
            assert!(shot.contains("  t=1  (25, "));
            assert_eq!(shot.contains("命中目标"), index != 1);
        }
    }
    let craters: Vec<_> = output.lines().filter(|s| s.contains("炸出弹坑")).collect();
    assert_eq!(craters[0], craters[1], "重置后同一个公式应炸在原处");
}

#[test]
fn both_grammars_report_the_first_invalid_character_and_recover() {
    let over = "　".repeat(86);
    let commands = format!(
        "join A\nfire normal 1..2\nfire normal {over}x\nfire normal x\n\
         join B\nfire map 1..2\nfire map {over}z\nfire map z"
    );
    let output = client(&commands, None).unwrap();
    assert_eq!(output.matches("解析失败，第 3 个字符").count(), 2);
    assert_eq!(output.matches("解析失败，第 86 个字符").count(), 2);
    check(&output, "A#1  normal", |t| (1.0 + t, 2.0 + t));
    check(&output, "B#1  map", |t| (t, 0.0));
}

#[test]
fn early_stops_keep_only_accepted_samples_and_allow_another_shot() {
    let commands = "join A\nfire normal (x-1.5)^-1\nfire normal (-1)^.5\n\
                    join B\nfire velocity z*z+100\nfire velocity i\n";
    let output = client(commands, None).unwrap();
    let mut lines = output.lines();
    assert!(lines.any(|line| line == "轨迹 A#1  normal  64 点  NonFinite"));
    for n in 0..64 {
        let t = n as f64 / 128.0;
        assert!(lines.next().unwrap().starts_with(&format!("  t={t}  ")));
    }
    assert_eq!(lines.next(), Some("轨迹 A#2  normal  0 点  NonFinite"));
    assert_eq!(lines.next(), Some("房间 B 的可用模式"));
    assert!(lines.any(|line| line.starts_with("轨迹 B#1 ") && line.ends_with("StepMismatch")));
    check(&output, "B#2  velocity", |t| (0.0, t));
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
        "join B\nhint velocity unknown\nhelp velocity {name}\nfire velocity {name}(i)\n\
         fire map alias(z)\nfire velocity twice(i)\njoin A\nhelp normal {name}\n\
         fire normal {name}(x)\nfire velocity i\nfire normal x"
    );
    let result = client(&script, Some(&path));
    fs::remove_file(path).unwrap();
    let output = result.unwrap();
    assert!(output.contains(&format!("  {name}  {name}(z)")));
    assert!(output.contains(&format!("  {name}(z)  临时函数 {pid}")));
    check(&output, "B#1  velocity", |t| (0.0 - t, t * k as f64));
    check(&output, "B#2  map", |t| (t * k as f64 + t * t, 0.0));
    assert!(output.contains("未知函数「twice」"));
    let after = output.split_once("房间 A 的可用模式").unwrap().1;
    assert!(after.contains("没有匹配的记法"));
    assert!(after.contains("拒绝  解析失败"));
    assert!(after.contains("拒绝  本局未开放模式"));
    check(after, "A#1  normal", |t| (1.0 + t, 2.0 + t));
}

#[test]
fn malformed_requests_do_not_change_origin_or_consume_ids() {
    let input = r#"{"type":"submit","mode":"normal","expression":"x"}
{"type":"join","room":"A"}
{"type":"submit","mode":"normal","expression":"x","origin":[0,0]}
{"type":"submit","mode":"normal","expression":"x","parser":"complex"}
{
{"type":"submit","mode":"normal","expression":"x"}
"#;
    let mut bytes = vec![];
    gwu_roomserver::serve(input.as_bytes(), &mut bytes, "[]").unwrap();
    let mut stream = bytes.as_slice();
    let mut next = || receive::<Reply>(&mut stream).unwrap();
    assert!(matches!(next(), Some(Reply::Rejected { reason }) if reason.contains("请先加入")));
    assert!(matches!(next(), Some(Reply::Joined { .. })));
    for _ in 0..3 {
        assert!(matches!(next(), Some(Reply::Rejected { .. })));
    }
    let Some(Reply::Shot { id: 1, events, .. }) = next() else {
        panic!("有效请求失败")
    };
    assert_eq!(
        events.first(),
        Some(&gwu_protocol::Event::Point {
            t: 0.0,
            x: 1.0,
            y: 2.0
        })
    );
    assert!(next().is_none());
}
