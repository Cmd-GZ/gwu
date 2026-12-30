use std::cell::Cell;

use gwu_framework::{Change, Core, Event, Interface, Module, Registry, Route, Ruleset, Task};

fn submit_only() -> Interface {
    Interface::new("input/v1", "output/v1")
}

fn interface() -> Interface {
    submit_only().with_preview()
}

#[derive(Default)]
struct Counts {
    created: Cell<usize>,
    dropped: Cell<usize>,
}

struct Handle<'a> {
    id: usize,
    counts: &'a Counts,
}

impl Drop for Handle<'_> {
    fn drop(&mut self) {
        self.counts.dropped.set(self.counts.dropped.get() + 1);
    }
}

impl Module<(), usize> for Handle<'_> {
    fn apply(&self, _: &(), _: usize) -> Result<Change<(), usize>, String> {
        Ok(Change::reply(self.id))
    }
}

impl Task<(), usize> for Handle<'_> {
    fn tick(&self, _: &(), _: u64) -> Result<Change<(), Option<usize>>, String> {
        Ok(Change::reply(Some(self.id)))
    }
}

fn registry(counts: &Counts) -> Registry<'_, (), usize> {
    let mut modules = Registry::default();
    let create = move || {
        let id = counts.created.get() + 1;
        counts.created.set(id);
        Ok(Handle { id, counts })
    };
    modules.register("tracked", interface(), create).unwrap();
    modules.register("limited", submit_only(), create).unwrap();
    modules.register_task("clock", "output/v1", create).unwrap();
    modules
}

fn tracked(action: &str) -> Route {
    Route::new(action, "tracked", interface())
}

#[test]
fn all_bindings_and_rules_are_checked_before_the_first_factory_runs() {
    let counts = Counts::default();
    let modules = registry(&counts);
    let rules = Ruleset::only(&["live"]);
    let off = |interface| Route::new("off", "tracked", interface);
    for bad in [
        tracked("live"),
        tracked(" "),
        Route::new("off", "missing", interface()),
        off(Interface::new("input/v2", "output/v1").with_preview()),
        off(Interface::new("input/v1", "output/v2").with_preview()),
        Route::new("off", "limited", interface()),
    ] {
        let core = Core::new("test", vec![tracked("live"), bad]);
        assert!(modules.open(&core, &rules, ()).is_err(), "{core:?}");
    }
    let core = Core::new("test", vec![tracked("live")]);
    for actions in [["live", "missing"], ["live", "live"]] {
        assert!(modules.open(&core, &Ruleset::only(&actions), ()).is_err());
    }
    assert_eq!(counts.created.get(), 0);
}

#[test]
fn only_the_host_may_run_tasks_and_each_stream_has_one_format() {
    let counts = Counts::default();
    let modules = registry(&counts);
    let core = Core::new("timed", vec![tracked("live")]);
    let scheduled = core.clone().with_task("updates", "clock", "output/v1");
    for bad in [
        Core::new("exposed", vec![Route::new("live", "clock", submit_only())]),
        core.clone().with_task("updates", "missing", "output/v1"),
        core.clone().with_task("updates", "tracked", "output/v1"),
        core.clone().with_task("updates", "clock", "output/v2"),
        core.with_task(" ", "clock", "output/v1"),
        scheduled.clone().with_task("updates", "clock", "output/v1"),
    ] {
        assert!(
            modules.open(&bad, &Ruleset::all(&bad), ()).is_err(),
            "{bad:?}"
        );
    }
    assert_eq!(counts.created.get(), 0);
    let mut room = modules
        .open(&scheduled, &Ruleset::all(&scheduled), ())
        .unwrap();
    assert_eq!(counts.created.get(), 2);
    assert!(room.submit("updates", 0).is_err());
    assert!(room.submit("clock", 0).is_err());
    assert_eq!(room.tick().unwrap()[0].stream, "updates");
    drop(room);
    assert_eq!(counts.dropped.get(), 2);
}

#[test]
fn failed_factory_releases_earlier_instances_and_reports_the_binding() {
    let counts = Counts::default();
    let mut modules = registry(&counts);
    let fail = || Err::<Handle, _>("unavailable".into());
    assert!(modules.register("tracked", interface(), fail).is_err());
    modules.register("broken", interface(), fail).unwrap();
    let routes = vec![
        tracked("a"),
        tracked("b"),
        Route::new("last", "broken", interface()),
    ];
    let core = Core::new("example", routes);
    let Err(error) = modules.open(&core, &Ruleset::only(&["a", "b", "last"]), ()) else {
        panic!("开房应失败");
    };
    for part in ["example", "last", "broken", "unavailable"] {
        assert!(error.contains(part), "{error}");
    }
    assert_eq!((counts.created.get(), counts.dropped.get()), (2, 2));
}

#[test]
fn each_binding_in_each_room_owns_an_instance_until_close() {
    let counts = Counts::default();
    let modules = registry(&counts);
    let core = Core::new("test", vec![tracked("a"), tracked("b")]);
    let rules = Ruleset::only(&["a", "b"]);
    let mut first = modules.open(&core, &rules, ()).unwrap();
    let second = modules.open(&core, &rules, ()).unwrap();
    let a = first.preview("a", 0).unwrap();
    let b = first.preview("b", 0).unwrap();
    first.set_rules(&Ruleset::only(&["b"])).unwrap();
    assert_eq!(counts.dropped.get(), 0);
    assert_eq!(second.offers().len(), 2);
    first.set_rules(&rules).unwrap();
    assert_eq!(first.preview("a", 0), Ok(a));
    assert_eq!(counts.created.get(), 4);
    drop(first);
    assert_eq!(counts.dropped.get(), 2);
    let mut ids = [
        a,
        b,
        second.preview("a", 0).unwrap(),
        second.preview("b", 0).unwrap(),
    ];
    ids.sort_unstable();
    assert_eq!(ids, [1, 2, 3, 4]);
    drop(second);
    assert_eq!(counts.dropped.get(), 4);
}

struct Subtract;

impl Module<u8, u8> for Subtract {
    fn apply(&self, state: &u8, input: u8) -> Result<Change<u8, u8>, String> {
        let next = state.checked_sub(input).ok_or("underflow")?;
        Ok(Change::replace(next, next))
    }
}

// 每步在末尾追加一位，观察者只回报当前值。u8 溢出模拟后序任务失败。
struct Digit(u8);

impl Task<u8, u8> for Digit {
    fn tick(&self, state: &u8, _: u64) -> Result<Change<u8, Option<u8>>, String> {
        if self.0 == 0 {
            return Ok(Change::reply(Some(*state)));
        }
        let next = state
            .checked_mul(10)
            .and_then(|n| n.checked_add(self.0))
            .ok_or("overflow")?;
        Ok(Change::replace(next, Some(next)))
    }
}

fn digits(initial: u8) -> gwu_framework::Room<'static, u8, u8> {
    let mut modules = Registry::default();
    modules
        .register("sub", interface(), || Ok(Subtract))
        .unwrap();
    let routes = vec![
        Route::new("open", "sub", interface()),
        Route::new("limited", "sub", submit_only()),
    ];
    let mut core = Core::new("digits", routes);
    for (name, digit) in [("z", 1), ("watch", 0), ("a", 2)] {
        modules
            .register_task(name, "byte/v1", move || Ok(Digit(digit)))
            .unwrap();
        core = core.with_task(name, name, "byte/v1");
    }
    modules.open(&core, &Ruleset::all(&core), initial).unwrap()
}

#[test]
fn internal_tasks_share_the_tick_transaction_without_exposing_a_stream() {
    let mut modules = Registry::default();
    modules
        .register_task("first", "byte/v1", || Ok(Digit(1)))
        .unwrap();
    modules
        .register_task("read", "byte/v1", || Ok(Digit(0)))
        .unwrap();
    modules
        .register_task("last", None, || Ok(Digit(2)))
        .unwrap();
    let core = Core::new("digits", vec![])
        .with_internal_task("first")
        .with_task("visible", "read", "byte/v1")
        .with_internal_task("last");
    let mut room = modules.open(&core, &Ruleset::all(&core), 0).unwrap();
    assert!(room.has_tasks());
    assert_eq!(
        room.streams().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["visible"]
    );
    assert_eq!(
        room.tick().unwrap(),
        [Event {
            tick: 1,
            stream: "visible".into(),
            payload: 1
        }]
    );
    assert_eq!((*room.state(), room.clock()), (12, 1));
    // 第二拍的最后一步溢出，先前的内部写入与待发事件一起丢弃。
    let reason = room.tick().unwrap_err();
    assert!(
        reason.contains("last") && reason.contains("overflow"),
        "{reason}"
    );
    assert_eq!((*room.state(), room.clock()), (12, 1));
    let invalid = core.with_task("oops", "last", "byte/v1");
    let err = modules
        .open(&invalid, &Ruleset::all(&invalid), 0)
        .err()
        .unwrap();
    assert!(err.contains("未声明公开输出"), "{err}");
}

#[test]
fn ticks_follow_core_order_and_late_failure_rolls_back_the_whole_step() {
    let mut room = digits(0);
    let event = |tick, stream: &str, payload| Event {
        tick,
        stream: stream.into(),
        payload,
    };
    assert_eq!(
        room.tick().unwrap(),
        [event(1, "z", 1), event(1, "watch", 1), event(1, "a", 12)]
    );
    let error = room.tick().unwrap_err();
    assert!(error.contains("overflow"), "{error}");
    assert_eq!((*room.state(), room.clock()), (12, 1));
    assert_eq!(room.submit("open", 11).unwrap().id, 1);
    room.set_rules(&Ruleset::only(&[])).unwrap();
    assert!(room.submit("open", 1).is_err());
    assert_eq!(
        room.tick().unwrap(),
        [event(2, "z", 11), event(2, "watch", 11), event(2, "a", 112)]
    );
    assert_eq!((*room.state(), room.clock()), (112, 2));
}

#[test]
fn invalid_rule_changes_and_rejected_submissions_preserve_the_sequence() {
    let mut room = digits(8);
    room.set_rules(&Ruleset::only(&["open"])).unwrap();
    assert_eq!(room.submit("open", 4).unwrap().id, 1);
    let offers = room.offers();
    for actions in [["limited", "unknown"], ["limited", "limited"]] {
        assert!(room.set_rules(&Ruleset::only(&actions)).is_err());
        assert_eq!(room.offers(), offers);
        assert!(room.submit("limited", 1).is_err());
        assert_eq!(room.preview("open", 1), Ok(3));
    }
    assert!(room.submit("open", 255).is_err());
    assert_eq!(*room.state(), 4);
    room.set_rules(&Ruleset::only(&["limited"])).unwrap();
    assert!(!room.offers()[0].interface.preview);
    assert!(room.preview("limited", 1).is_err());
    assert_eq!(room.submit("limited", 2).unwrap().id, 2);
    assert_eq!(*room.state(), 2);
}

#[test]
fn task_only_room_advances_silently_until_the_scheduled_event() {
    #[derive(Debug, PartialEq)]
    struct Sample(u64);
    struct Pulse;

    impl Task<u64, Sample> for Pulse {
        fn tick(&self, state: &u64, tick: u64) -> Result<Change<u64, Option<Sample>>, String> {
            let next = state + 1;
            Ok(Change::replace(next, (tick == 3).then_some(Sample(next))))
        }
    }

    let mut modules = Registry::default();
    modules
        .register_task("pulse", "sample/v1", || Ok(Pulse))
        .unwrap();
    let core = Core::new("clock", vec![]).with_task("readings", "pulse", "sample/v1");
    let mut room = modules.open(&core, &Ruleset::only(&[]), 10).unwrap();
    assert!(room.offers().is_empty());
    assert!(room.tick().unwrap().is_empty());
    assert!(room.tick().unwrap().is_empty());
    assert_eq!((*room.state(), room.clock()), (12, 2));
    assert_eq!(
        room.tick().unwrap(),
        [Event {
            tick: 3,
            stream: "readings".into(),
            payload: Sample(13)
        }]
    );
    assert!(room.tick().unwrap().is_empty());
    assert_eq!((*room.state(), room.clock()), (14, 4));
}

#[test]
fn a_host_sample_is_borrowed_for_one_tick_and_is_not_part_of_the_room() -> Result<(), String> {
    #[derive(Debug, PartialEq)]
    struct Sample(u32);
    struct Accumulate;
    impl Task<u32, Sample> for Accumulate {
        fn tick(&self, _: &u32, _: u64) -> Result<Change<u32, Option<Sample>>, String> {
            Err("missing reading".into())
        }

        fn tick_with_input(
            &self,
            state: &u32,
            _: u64,
            input: &Sample,
        ) -> Result<Change<u32, Option<Sample>>, String> {
            let n = state + input.0;
            Ok(Change::replace(n, Some(Sample(n))))
        }
    }
    let mut registry = Registry::default();
    registry.register_task("add", "number", || Ok(Accumulate))?;
    let core = Core::new("sum", vec![])
        .with_internal_task("add")
        .with_task("result", "add", "number");
    let mut room = registry.open(&core, &Ruleset::all(&core), 100)?;
    let failed: Result<(), _> = room.tick_with_input(Some(&Sample(3)), |candidate, events| {
        assert_eq!((*candidate.state(), *candidate.previous()), (106, 100));
        assert_eq!(events[0].payload, Sample(106));
        Err("output refused".into())
    });
    assert_eq!(failed.unwrap_err(), "output refused");
    assert_eq!((room.clock(), *room.state()), (0, 100));
    let events = room.tick_with_input(Some(&Sample(1)), |_, events| Ok(events))?;
    assert_eq!((events[0].tick, &events[0].payload), (1, &Sample(102)));
    assert!(room.tick().unwrap_err().contains("missing reading"));
    assert_eq!((room.clock(), *room.state()), (1, 102));
    Ok(())
}

#[test]
fn final_checks_see_the_candidate_but_cannot_partially_publish_it() -> Result<(), String> {
    let mut room = digits(8);
    let original = room.offers();
    let rules = Ruleset::only(&["limited"]);
    let inspect = |next: &mut gwu_framework::Candidate<u8, u8>, result| {
        assert_eq!((*next.previous(), *next.state(), result), (8, 4, 4));
        next.set_rules(&rules)?;
        let offers = next.offers();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].id, "limited");
        Ok(offers)
    };
    let input = |s: &u8| {
        assert_eq!(*s, 8);
        Ok(4)
    };
    let preview = room.preview_checked("open", input, inspect)?;
    assert_eq!(room.offers(), original);
    let refused: Result<(), String> = room.set_rules_checked(&rules, |next| {
        assert_eq!(next.offers(), preview);
        Err("refresh rejected".into())
    });
    assert_eq!(refused.unwrap_err(), "refresh rejected");
    assert_eq!(room.offers(), original);
    let refused: Result<(), String> = room.submit_checked("open", input, |next, r| {
        assert_eq!(r.id, 1);
        inspect(next, r.result)?;
        Err("output rejected".into())
    });
    assert_eq!(refused.unwrap_err(), "output rejected");
    assert_eq!(*room.state(), 8);
    assert_eq!(room.offers(), original);
    assert!(
        room.submit_checked("open", input, |next, _| next
            .set_rules(&Ruleset::only(&["limited", "unknown"])))
            .is_err()
    );
    let accepted = room.submit_checked("open", input, |next, r| {
        assert_eq!(r.id, 1);
        inspect(next, r.result)
    })?;
    assert_eq!(accepted, preview);
    assert_eq!(*room.state(), 4);
    assert_eq!(room.offers(), accepted);
    let closed = |_: &u8| panic!("未开放的动作不能到达收包逻辑");
    assert!(
        room.preview_checked("limited", closed, |_, _| Ok(()))
            .is_err()
    );
    assert!(room.submit_checked("open", closed, |_, _| Ok(())).is_err());
    assert!(room.submit("open", 1).is_err());
    assert_eq!(room.submit("limited", 4)?.id, 2);
    let failed: Result<(), String> = room.tick_checked(|next, events| {
        assert!(next.has_write());
        assert_eq!((*next.previous(), *next.state()), (0, 12));
        assert_eq!(events.len(), 3);
        Err("cannot publish tick".into())
    });
    assert!(failed.is_err());
    assert_eq!((room.clock(), *room.state()), (0, 0));
    assert_eq!(room.tick()?[0].tick, 1);
    assert_eq!(*room.state(), 12);
    Ok(())
}
