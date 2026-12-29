use super::*;
use serde_json::json;

fn ink() -> Offer {
    Offer {
        id: "ink".into(),
        input: INPUT.into(),
        output: OUTPUT.into(),
        preview: false,
        meta: json!({
            "title": "墨迹",
            "symbols": [{"text": "glow", "usage": "glow[色]", "description": "点亮笔迹"}]
        }),
    }
}

fn submit() -> Request {
    Request::Submit {
        action: "ink".into(),
        payload: json!({"expression":"x"}),
    }
}

fn shot(events: Vec<Event>) -> Reply {
    Reply::Accepted {
        room: "studio".into(),
        id: 7,
        action: "ink".into(),
        payload: json!({"events": events, "stop": "墨尽"}),
    }
}

fn render(events: Vec<Event>, all: bool) -> String {
    let mut room = Some(Joined::new("studio".into(), vec![ink()]).unwrap());
    let mut out = Vec::new();
    show(&mut out, &mut room, &submit(), shot(events), all).unwrap();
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
            let reply = match request {
                Request::Rooms => Reply::Rooms {
                    rooms: vec!["Local Room".into()],
                },
                Request::Join { room } => Reply::Joined {
                    room: room.clone(),
                    actions: vec![],
                    streams: vec![],
                },
                other => panic!("意外请求 {other:?}"),
            };
            requests.push(request.clone());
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
    let exchange = |request: &Request| {
        Ok(match request {
            Request::Rooms => Reply::Rooms {
                rooms: vec!["studio".into()],
            },
            Request::Join { room } if room == "studio" => Reply::Joined {
                room: room.clone(),
                actions: vec![ink()],
                streams: vec![],
            },
            Request::Join { room } if room == "closed" => Reply::Rejected {
                reason: "已关闭".into(),
            },
            Request::Submit { action, payload } => {
                assert_eq!(action, "ink");
                assert_eq!(payload, &json!({"expression": "  glow[λ  + β]\t "}));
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

#[test]
fn only_matching_formats_enable_fire_and_join_replaces_them() {
    let commands = concat!(
        "join studio\nfire move x\nfire report y\n",
        "fire ink {\"type\":\"join\",\"room\":\"other\"}\n",
        "join other\nhint ink gl\nfire ink x\n",
    );
    let mut out = Vec::new();
    dialogue(
        commands.as_bytes(),
        &mut out,
        Options::default(),
        |request| {
            Ok(match request {
                Request::Rooms => Reply::Rooms {
                    rooms: vec!["studio".into(), "other".into()],
                },
                Request::Join { room } => {
                    let mut other = Offer {
                        id: "move".into(),
                        input: "vector/v1".into(),
                        meta: json!(null),
                        ..ink()
                    };
                    let actions = if room == "studio" {
                        vec![
                            other,
                            ink(),
                            Offer {
                                id: "report".into(),
                                output: "text/v1".into(),
                                ..ink()
                            },
                        ]
                    } else {
                        other.id = "ink".into();
                        vec![other]
                    };
                    Reply::Joined {
                        room: room.clone(),
                        actions,
                        streams: vec![],
                    }
                }
                Request::Submit { action, payload } => {
                    assert_eq!(action, "ink");
                    assert_eq!(
                        payload,
                        &json!({"expression": r#"{"type":"join","room":"other"}"#})
                    );
                    shot(vec![])
                }
                other => panic!("意外请求 {other:?}"),
            })
        },
    )
    .unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap().lines().collect::<Vec<_>>(),
        [
            "可加入房间  studio  other",
            "房间 studio 的可用模式",
            "  ink  墨迹",
            "房间 studio 未提供模式「move」",
            "房间 studio 未提供模式「report」",
            "轨迹 studio#7  ink  0 点  墨尽",
            "房间 other 的可用模式",
            "房间 other 未提供模式「ink」",
            "房间 other 未提供模式「ink」",
        ]
    );
}

#[test]
fn synchronous_client_refuses_streams_even_with_known_curve_output() {
    let mut out = Vec::new();
    let error = dialogue(
        "join studio\nfire ink x\n".as_bytes(),
        &mut out,
        Options::default(),
        |request| {
            Ok(match request {
                Request::Rooms => Reply::Rooms {
                    rooms: vec!["studio".into()],
                },
                Request::Join { room } => Reply::Joined {
                    room: room.clone(),
                    actions: vec![ink()],
                    streams: vec![gwu_protocol::Stream {
                        id: "trace".into(),
                        output: OUTPUT.into(),
                    }],
                },
                other => panic!("不应提交请求 {other:?}"),
            })
        },
    )
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    assert!(error.to_string().contains("主动推送"));
    assert_eq!(String::from_utf8(out).unwrap(), "可加入房间  studio\n");
}

#[test]
fn invalid_or_ambiguous_offers_never_install_partial_modes() {
    let mut bad_help = ink();
    bad_help.meta["symbols"][0]["description"] = json!("伪造\n轨迹");
    for actions in [
        vec![ink(), ink()],
        vec![bad_help],
        vec![Offer {
            meta: json!(["墨迹", [], null]),
            ..ink()
        }],
        vec![
            ink(),
            Offer {
                id: "bad".into(),
                meta: json!({"title": "缺词表"}),
                ..ink()
            },
        ],
        vec![Offer {
            id: "ink\u{1b}[J".into(),
            ..ink()
        }],
    ] {
        let mut current = None;
        let mut out = Vec::new();
        let request = Request::Join {
            room: "studio".into(),
        };
        let reply = Reply::Joined {
            room: "studio".into(),
            actions,
            streams: vec![],
        };
        let error = show(&mut out, &mut current, &request, reply, false).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(out.is_empty() && current.is_none());
    }
}

#[test]
fn malformed_or_unrelated_replies_cannot_print_results() {
    let mut current = Some(Joined::new("studio".into(), vec![ink()]).unwrap());
    let accepted = |room: &str, action: &str, payload| Reply::Accepted {
        room: room.into(),
        action: action.into(),
        id: 7,
        payload,
    };
    let curve = json!({"events": [], "stop": "墨尽"});
    for reply in [
        accepted("other", "ink", curve.clone()),
        accepted("studio", "other", curve.clone()),
        accepted("studio", "ink", json!([[], [], "墨尽"])),
        accepted("studio", "ink", json!({"events": [{}], "stop": "墨尽"})),
        accepted(
            "studio",
            "ink",
            json!({"events": [], "stop": "墨尽\u{1b}[J"}),
        ),
        Reply::Preview {
            action: "ink".into(),
            payload: curve.clone(),
        },
        Reply::Update {
            room: "studio".into(),
            tick: 7,
            stream: "ink".into(),
            payload: curve,
        },
        Reply::Rejected {
            reason: "拒绝\n轨迹 studio#7".into(),
        },
    ] {
        let mut out = Vec::new();
        let error = show(&mut out, &mut current, &submit(), reply, false).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(!error.to_string().contains(char::is_control));
        assert!(out.is_empty());
    }
}
