//! 图形端、文本端共用的本地协议。这里不依赖窗口、像素或游戏引擎。
use gwu_protocol::{Effect, Event, Plot, Reply, Request};
use gwu_roomserver::{EXAMPLE_PACK, LocalSession, local_modules};

fn join(session: &mut LocalSession<'_>, name: &str) -> Plot {
    let Reply::Joined { modes, .. } = session.handle(Request::Join { room: name.into() }).unwrap()
    else {
        panic!("无法加入 {name}")
    };
    modes.into_iter().next().unwrap().plot.unwrap()
}

fn preview(expression: &str) -> Request {
    Request::Preview {
        mode: "normal".into(),
        expression: expression.into(),
    }
}

fn fire(expression: &str) -> Request {
    Request::Submit {
        mode: "normal".into(),
        expression: expression.into(),
    }
}

#[test]
fn only_solid_terrain_truncates_a_shot_and_previews_never_cut() {
    let modules = local_modules(EXAMPLE_PACK).unwrap();
    let mut session = LocalSession::new(&modules).unwrap();
    assert!(session.handle(preview("x")).is_err());
    let plot = join(&mut session, "练习场");
    assert_eq!(plot.bounds, [-25., 25., -15., 15.]);
    assert_eq!(plot.world, Some(plot.bounds));
    assert_eq!(
        plot.discs.iter().filter(|d| d.kind == "obstacle").count(),
        4
    );
    let origin = plot.discs.iter().find(|d| d.kind == "origin").unwrap();
    for (number, expr, kind, expected, expected_t) in [
        (1, "0.25*x", "obstacle", "ObstacleHit", 0.30850558054347),
        (
            2,
            "0.2*x - 6.2*sin(0.115*(x + 19))",
            "target",
            "OutOfBounds",
            0.79141427773691,
        ),
    ] {
        assert!(plot.examples.iter().any(|e| e == expr));
        let Reply::Preview {
            events: full, stop, ..
        } = session.handle(preview(expr)).unwrap()
        else {
            panic!("缺少预览")
        };
        assert_eq!(stop, "ParameterLimit");
        assert_eq!(
            full[0],
            Event::Point {
                t: 0.,
                x: origin.x,
                y: origin.y
            }
        );
        assert!(matches!(
            full.last(),
            Some(Event::Point { t: 1., x: 25., .. })
        ));
        let Reply::Shot {
            id,
            events,
            effects,
            stop,
            ..
        } = session.handle(fire(expr)).unwrap()
        else {
            panic!("缺少正式结果")
        };
        assert_eq!(id, number);
        assert_eq!(stop, expected);
        let (t, x, y) = match *effects.as_slice() {
            [Effect::Crater { t, x, y, .. }] => {
                let (last, prefix) = events.split_last().unwrap();
                assert!(full.starts_with(prefix) && events.len() < full.len());
                assert_eq!(*last, Event::Point { t, x, y });
                (t, x, y)
            }
            [Effect::TargetHit { t, x, y, target }] => {
                assert_eq!(events, full, "命中后轨迹仍到达右边界");
                assert_eq!(plot.discs[target].kind, "target");
                (t, x, y)
            }
            _ => panic!("意外场景变化 {effects:?}"),
        };
        assert!((t - expected_t).abs() < 1e-11);
        assert!((x - (origin.x + (plot.bounds[1] - origin.x) * t)).abs() < 1e-11);
        assert!(
            plot.discs
                .iter()
                .any(|d| d.kind == kind && ((x - d.x).hypot(y - d.y) - d.radius).abs() < 1e-11)
        );
    }
}

#[test]
fn rejection_nonfinite_and_leaving_the_world_are_distinct() {
    let modules = local_modules("[]").unwrap();
    let mut session = LocalSession::new(&modules).unwrap();
    join(&mut session, "练习场");
    for bad in ["sin x", "sin(", "sin()", "x*"] {
        assert!(session.handle(preview(bad)).is_err());
        assert!(session.handle(fire(bad)).is_err());
    }
    assert!(matches!(session.handle(fire("(-1)^.5")).unwrap(),
        Reply::Shot { id: 1, stop, events, .. } if stop == "NonFinite" && events.is_empty()));
    assert_eq!(join(&mut session, "A").world, None);
    assert!(session.handle(preview("sin(x)")).is_err());
    assert!(session.handle(fire("sin(x)")).is_err());
    join(&mut session, "练习场");
    for (expr, side) in [("1000*x", 15.), ("-1000*x", -15.)] {
        let Reply::Shot { events, stop, .. } = session.handle(fire(expr)).unwrap() else {
            panic!("没有正常结束")
        };
        assert_eq!(stop, "OutOfBounds");
        assert!(matches!(events.last(), Some(Event::Point { y, t, .. })
            if (*y - side).abs() < 1e-12 && (0.0..1.0).contains(t)));
    }
    assert!(matches!(session.handle(fire("0.25*x")).unwrap(),
        Reply::Shot { id: 4, stop, .. } if stop == "ObstacleHit"));
}

#[test]
fn craters_persist_across_selections_and_reset_only_on_request() {
    let modules = local_modules("[]").unwrap();
    let mut session = LocalSession::new(&modules).unwrap();
    assert!(session.handle(Request::Reset).is_err());
    let plot = join(&mut session, "练习场");
    assert!(plot.can_reset);
    let mut hits: Vec<(f64, f64, f64)> = Vec::new();
    for number in 1..=6 {
        let _ = session.handle(preview("0.25x")).unwrap();
        let Reply::Shot {
            id, effects, stop, ..
        } = session.handle(fire("0.25x")).unwrap()
        else {
            panic!()
        };
        assert_eq!(id, number);
        assert_eq!(stop, "ObstacleHit");
        let &[Effect::Crater { x, y, radius, .. }] = effects.as_slice() else {
            panic!()
        };
        if let Some(&(px, py, r)) = hits.last() {
            let dist = f64::hypot(x - px, y - py);
            assert!((dist - r).abs() < 1e-10);
        }
        hits.push((x, y, radius));
        assert!(!join(&mut session, "A").can_reset);
        assert!(session.handle(Request::Reset).is_err());
        let saved = join(&mut session, "练习场");
        assert_eq!(
            saved.discs.iter().filter(|d| d.kind == "hole").count(),
            hits.len()
        );
    }
    assert!(matches!(session.handle(fire("0.25x")).unwrap(),
        Reply::Shot {id:7, stop, effects, ..} if stop=="OutOfBounds" && effects.is_empty()));
    let mut independent = LocalSession::new(&modules).unwrap();
    assert_eq!(join(&mut independent, "练习场"), plot);
    let Reply::Joined { modes, .. } = session.handle(Request::Reset).unwrap() else {
        panic!()
    };
    assert_eq!(modes[0].plot.as_ref(), Some(&plot));
    assert!(matches!(session.handle(fire("0.25x")).unwrap(),
        Reply::Shot {id:8, effects,..} if matches!(effects.as_slice(), &[Effect::Crater {x,y,..}] if (x,y)==(hits[0].0,hits[0].1))));
}

#[test]
fn no_duplicate_kill_and_target_is_restored_with_the_map() {
    let modules = local_modules("[]").unwrap();
    let mut session = LocalSession::new(&modules).unwrap();
    let expr = join(&mut session, "练习场").examples.remove(0);
    for (id, expect_hit) in [(1, true), (2, false), (3, true)] {
        if id == 3 {
            session.handle(Request::Reset).unwrap();
        }
        let Reply::Shot {
            id: shot,
            stop,
            effects,
            ..
        } = session.handle(fire(&expr)).unwrap()
        else {
            panic!()
        };
        assert_eq!(id, shot);
        assert_eq!(stop, "OutOfBounds");
        assert_eq!(effects.len(), usize::from(expect_hit));
        assert!(
            !join(&mut session, "练习场")
                .discs
                .iter()
                .any(|d| d.kind == "target")
        );
    }
}

#[test]
fn nested_exponential_from_the_editor_survives_launch_and_full_preview() {
    let modules = local_modules("[]").unwrap();
    let mut session = LocalSession::new(&modules).unwrap();
    join(&mut session, "练习场");
    let original = "(1+(2.718281828)^(-99(x-1.5)))^(-1)";
    let Reply::Preview {
        events,
        stop,
        powers,
    } = session.handle(preview(original)).unwrap()
    else {
        panic!()
    };
    assert_eq!(stop, "ParameterLimit");
    assert_eq!(powers.len(), 2);
    // 旧的等距折线在拐点附近偏差约为 0.192。检查显示与碰撞共用的折线。
    for pair in events.windows(2) {
        let [
            Event::Point { x: x0, y: y0, .. },
            Event::Point { x: x1, y: y1, .. },
        ] = pair
        else {
            panic!("练习场轨迹中断")
        };
        assert!(x0 < x1);
        for u in [0.25, 0.5, 0.75] {
            let x = x0 + (x1 - x0) * u;
            let y = y0 + (y1 - y0) * u;
            let expected = -3.5 + 1. / (1. + (-99.0_f64 * (x - 1.5)).exp());
            assert!(
                (expected - y).abs() < 0.001,
                "x={x}, y={y}, expected={expected}"
            );
        }
    }
    assert!(matches!(
        events.first(),
        Some(Event::Point {
            x: -19.,
            y: -3.5,
            ..
        })
    ));
    assert!(matches!(
        events.last(),
        Some(Event::Point {
            x: 25.,
            y: -2.5,
            ..
        })
    ));
    assert!(matches!(session.handle(fire(original)).unwrap(),
        Reply::Shot { id:1, effects,.. } if matches!(effects.as_slice(),
            &[Effect::Crater {x,y,..}] if (x-6.061250543).abs()<1e-8 && y == -2.5)));
    join(&mut session, "A");
    assert!(session.handle(preview(original)).is_err());
}
