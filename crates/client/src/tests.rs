use super::*;
use gwu_protocol::Symbol;

fn shot(events: Vec<Event>) -> Reply {
    Reply::Shot {
        room: "studio".into(),
        id: 7,
        mode: "ink".into(),
        events,
        powers: Vec::new(),
        stop: "墨尽".into(),
    }
}

fn render(events: Vec<Event>, all: bool) -> String {
    let mut out = Vec::new();
    show(&mut out, &mut None, shot(events), all).unwrap();
    String::from_utf8(out).unwrap()
}

fn point(t: i32, x: i32) -> Event {
    Event::Point {
        t: t.into(),
        x: x.into(),
        y: t.into(),
    }
}

#[test]
fn full_output_preserves_turns_and_explicit_breaks() {
    let events = vec![
        point(0, 0),
        point(1, 2),
        point(2, 1),
        point(3, 0),
        point(4, -1),
        point(5, 0),
        Event::Break,
        point(6, 9),
    ];
    assert_eq!(
        render(events, true).lines().collect::<Vec<_>>(),
        [
            "轨迹 studio#7  ink  7 点  墨尽",
            "  t=0  (0, 0)",
            "  t=1  (2, 1)",
            "  t=2  (1, 2)",
            "  t=3  (0, 3)",
            "  t=4  (-1, 4)",
            "  t=5  (0, 5)",
            "  ── 断点 ──",
            "  t=6  (9, 6)",
        ]
    );
}

#[test]
fn preview_keeps_both_ends_of_each_segment() {
    let events = (0..6)
        .map(|t| point(t, t))
        .chain([Event::Break])
        .chain((6..17).map(|t| point(t, t)))
        .collect();
    let preview = render(events, false);
    let (first, second) = preview.split_once("  ── 断点 ──\n").unwrap();
    assert!(first.starts_with("轨迹 studio#7  ink  17 点  墨尽\n  t=0  (0, 0)\n"));
    assert!(first.ends_with("  t=5  (5, 5)\n"));
    assert!(second.starts_with("  t=6  (6, 6)\n"));
    assert!(second.ends_with("  t=16  (16, 16)\n"));
    assert!(first.lines().count() < 7 && second.lines().count() < 11);
}

#[test]
fn join_requires_a_name_and_preserves_case_and_internal_spaces() {
    let commands =
        "fire ink x\njoin\njoin \t \njoin Local Room\njoin  MiXeD  Room 第 2 间  \nquit\n";
    let mut requests = Vec::new();
    let mut out = Vec::new();
    dialogue(
        commands.as_bytes(),
        &mut out,
        Options::default(),
        |request| {
            let reply = match &request {
                Request::Rooms => Reply::Rooms {
                    rooms: vec!["Local Room".into()],
                },
                Request::Join { room } => Reply::Joined {
                    room: room.clone(),
                    modes: vec![],
                },
                other => panic!("意外请求 {other:?}"),
            };
            requests.push(request);
            Ok(reply)
        },
    )
    .unwrap();
    assert_eq!(
        requests,
        [
            Request::Rooms,
            Request::Join {
                room: "Local Room".into()
            },
            Request::Join {
                room: "MiXeD  Room 第 2 间".into()
            }
        ]
    );
    let output = String::from_utf8(out).unwrap();
    assert!(output.contains("请先加入房间"));
    assert_eq!(output.matches("命令格式有误").count(), 2);
}

#[test]
fn rejected_join_preserves_room_help_and_fire_sends_verbatim_text() {
    let commands = concat!(
        "join studio\njoin closed\nmodes\n",
        "hint ink lo\nhint ink gl\n",
        "help ink gl\nhelp ink glow\n",
        "fire ink\t  glow[λ  + β]\t \n",
    );
    let exchange = |request| {
        Ok(match request {
            Request::Rooms => Reply::Rooms {
                rooms: vec!["studio".into()],
            },
            Request::Join { room } if room == "studio" => Reply::Joined {
                room,
                modes: vec![Mode {
                    id: "ink".into(),
                    title: "墨迹".into(),
                    plot: None,
                    symbols: vec![Symbol {
                        text: "glow".into(),
                        usage: "glow[色]".into(),
                        description: "点亮笔迹".into(),
                    }],
                }],
            },
            Request::Join { room } if room == "closed" => Reply::Rejected {
                reason: "已关闭".into(),
            },
            Request::Submit { mode, expression } => {
                assert_eq!(mode, "ink");
                assert_eq!(expression, "  glow[λ  + β]\t ");
                shot(vec![])
            }
            other => panic!("意外请求 {other:?}"),
        })
    };
    let mut out = Vec::new();
    dialogue(commands.as_bytes(), &mut out, Options::default(), exchange).unwrap();
    let output = String::from_utf8(out).unwrap();
    let (_, after_rejection) = output.split_once("拒绝  已关闭\n").unwrap();
    assert_eq!(
        after_rejection.lines().collect::<Vec<_>>(),
        [
            "房间 studio 的可用模式",
            "  ink  墨迹",
            "没有匹配的记法",
            "  glow  glow[色]",
            "没有匹配的记法",
            "  glow[色]  点亮笔迹",
            "轨迹 studio#7  ink  0 点  墨尽",
        ]
    );
}
