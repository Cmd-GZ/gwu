use gwu_framework::{Change, Core, Defaults, Interface, Module, Registry, Route, Ruleset, Source};
use std::cell::Cell;

// 第一段把按钮编号映射成通道，并先记一条候选记录。第二段可以拒绝它。
struct Select(u8);

impl Module<Vec<u8>, u8> for Select {
    fn apply(&self, state: &Vec<u8>, button: u8) -> Result<Change<Vec<u8>, u8>, String> {
        let channel = self.0 ^ button;
        let mut next = state.clone();
        next.push(channel);
        Ok(Change::replace(next, channel))
    }
}

struct Confirm;

impl Module<Vec<u8>, u8> for Confirm {
    fn apply(&self, state: &Vec<u8>, channel: u8) -> Result<Change<Vec<u8>, u8>, String> {
        assert_eq!(state.last(), Some(&channel));
        if channel == 0 {
            return Err("通道关闭".into());
        }
        Ok(Change::reply(state.len().try_into().unwrap()))
    }
}

fn catalog(created: &Cell<usize>) -> Registry<'_, Vec<u8>, u8> {
    let mut modules = Registry::default();
    for (id, mask, output) in [
        ("identity", 0, "channel/v1"),
        ("swap", 1, "channel/v1"),
        ("old", 0, "channel/v0"),
    ] {
        modules
            .register(
                id,
                Interface::new("button/v1", output).with_preview(),
                move || {
                    created.set(created.get() + 1);
                    Ok(Select(mask))
                },
            )
            .unwrap();
    }
    modules
        .register(
            "confirm",
            Interface::new("channel/v1", "count/v1").with_preview(),
            || Ok(Confirm),
        )
        .unwrap();
    modules
}

fn bind(source: impl Into<Source>) -> Core {
    let route = Route::new(
        "press",
        source,
        Interface::new("button/v1", "count/v1").with_preview(),
    )
    .then("confirm");
    Core::new("console", vec![route])
}

fn default_key() -> Source {
    Source::Default("buttons".into())
}

#[test]
fn explicit_choices_do_not_follow_defaults_and_open_rooms_keep_their_bindings() {
    let created = Cell::new(0);
    let registry = catalog(&created);
    let core = bind(default_key());
    let fixed = bind("identity");
    let rules = Ruleset::all(&core);
    let mut defaults = Defaults::from([("buttons".into(), "identity".into())]);
    let mut a = registry
        .open_with_defaults(&core, &defaults, &rules, vec![])
        .unwrap();
    defaults.insert("buttons".into(), "swap".into());
    let mut b = registry
        .open_with_defaults(&core, &defaults, &rules, vec![])
        .unwrap();
    let mut c = registry
        .open_with_defaults(&fixed, &defaults, &rules, vec![])
        .unwrap();
    for room in [&mut a, &mut b, &mut c] {
        assert_eq!(room.submit("press", 2).unwrap().result, 1);
    }
    assert_eq!(a.state(), &[2]);
    assert_eq!(b.state(), &[3]);
    assert_eq!(c.state(), &[2]);
}

#[test]
fn missing_or_incompatible_links_are_rejected_even_when_a_default_exists() {
    let created = Cell::new(0);
    let registry = catalog(&created);
    let defaults = Defaults::from([("buttons".into(), "identity".into())]);
    let rules = Ruleset::only(&[]);
    assert!(registry.open(&bind(default_key()), &rules, vec![]).is_err());
    for (source, expected) in [
        ("missing", vec!["missing"]),
        ("old", vec!["old", "confirm", "channel/v0", "channel/v1"]),
    ] {
        let Err(error) = registry.open_with_defaults(&bind(source), &defaults, &rules, vec![])
        else {
            panic!("无效组合不应开房")
        };
        for name in ["console", "press"].into_iter().chain(expected) {
            assert!(error.contains(name), "{error}");
        }
    }
    assert_eq!(created.get(), 0);
}

#[test]
fn preview_and_second_stage_rejection_discard_first_stage_changes() {
    let created = Cell::new(0);
    let core = bind("identity");
    let mut room = catalog(&created)
        .open(&core, &Ruleset::all(&core), vec![])
        .unwrap();
    assert_eq!(room.preview("press", 7), Ok(1));
    assert!(room.submit("confirm", 7).is_err());
    assert_eq!(room.submit("press", 0).unwrap_err(), "通道关闭");
    assert!(room.state().is_empty());
    let accepted = room.submit("press", 4).unwrap();
    assert_eq!((accepted.id, accepted.result), (1, 1));
    assert_eq!(room.state(), &[4]);
}
