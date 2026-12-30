//! 参数由房间实现解释。这里的状态和输入刻意不实现 Clone 或序列化。
use gwu_framework::{
    Change, Core, Defaults, Interface, Module, Registry, Route, Ruleset, Source, Task,
};

#[derive(Debug, PartialEq)]
struct State {
    total: u32,
    step: u32,
}

#[derive(Debug, PartialEq)]
struct Number(u32);

struct Counter;

impl Module<State, Number> for Counter {
    fn metadata(&self, state: &State) -> Option<Number> {
        Some(Number(state.step))
    }

    fn apply(&self, state: &State, input: Number) -> Result<Change<State, Number>, String> {
        if input.0 > state.step {
            return Err("过大".into());
        }
        Ok(Change::replace(
            State {
                total: state.total + input.0,
                ..*state
            },
            input,
        ))
    }
}

impl Task<State, Number> for Counter {
    fn tick(&self, state: &State, _: u64) -> Result<Change<State, Option<Number>>, String> {
        Ok(Change::replace(
            State {
                total: state.total + state.step,
                ..*state
            },
            None,
        ))
    }
}

fn check(state: &State, step: &Number) -> Result<State, String> {
    if !(1..=10).contains(&step.0) {
        return Err("步长无效".into());
    }
    Ok(State {
        step: step.0,
        ..*state
    })
}

fn fixture() -> (Registry<'static, State, Number>, Core) {
    let mut modules = Registry::default();
    let interface = Interface::new("n", "n").with_preview();
    modules
        .register("add", interface.clone(), || Ok(Counter))
        .unwrap();
    modules.register_task("auto", None, || Ok(Counter)).unwrap();
    modules
        .register_parameters("check", "step/v1", || Ok(check))
        .unwrap();
    let core =
        Core::new("one", vec![Route::new("add", "add", interface)]).with_internal_task("auto");
    (modules, core)
}

fn initial() -> State {
    State { total: 0, step: 2 }
}

#[test]
fn parameters_require_an_explicit_private_binding_and_an_initial_action_set() -> Result<(), String>
{
    let (mut modules, core) = fixture();
    let initial_rules = Ruleset::all(&core).with_parameters("step/v1", Number(7));
    assert!(modules.open(&core, &initial_rules, initial()).is_err());
    assert!(
        modules
            .open(
                &core.clone().with_parameters("add"),
                &initial_rules,
                initial()
            )
            .is_err()
    );
    let unbound = Core::new(
        "bad",
        vec![Route::new(
            "public",
            "check",
            Interface::new("step/v1", "n"),
        )],
    );
    assert!(
        modules
            .open(&unbound, &Ruleset::all(&unbound), initial())
            .is_err()
    );
    let core = core.with_parameters(Source::Default("limits".into()));
    assert!(modules.open(&core, &initial_rules, initial()).is_err());
    let defaults = Defaults::from([("limits".into(), "check".into())]);
    let room = modules.open_with_defaults(&core, &defaults, &initial_rules, initial())?;
    assert_eq!(room.state().step, 7);
    assert_eq!(room.offers()[0].meta, Some(Number(7)));
    assert!(room.preview("check", Number(4)).is_err());
    let invalid = Ruleset::all(&core).with_parameters("step/v1", Number(11));
    assert!(
        modules
            .open_with_defaults(&core, &defaults, &invalid, initial())
            .is_err()
    );

    // 结构错误要早于工厂执行，不能为了校验格式提前创建实例。
    type Revise = fn(&State, &Number) -> Result<State, String>;
    modules.register_parameters::<Revise>("never", "step/v1", || panic!("不应装配"))?;
    let core = core.with_parameters("never");
    for bad in [
        Ruleset::parameters("step/v1", Number(3)),
        Ruleset::all(&core).with_parameters("step/v2", Number(3)),
        Ruleset::only(&["unknown"]).with_parameters("step/v1", Number(3)),
    ] {
        assert!(modules.open(&core, &bad, initial()).is_err());
    }
    Ok(())
}

#[test]
fn parameter_only_changes_preserve_disabled_actions_and_reach_internal_ticks() -> Result<(), String>
{
    let (modules, core) = fixture();
    let core = core.with_parameters("check");
    let mut room = modules.open(&core, &Ruleset::only(&[]), initial())?;
    let mut other = modules.open(&core, &Ruleset::all(&core), initial())?;
    room.set_rules(&Ruleset::parameters("step/v1", Number(5)))?;
    assert!(room.offers().is_empty());
    assert!(room.submit("add", Number(1)).is_err());
    room.tick()?;
    other.tick()?;
    assert_eq!(room.state(), &State { total: 5, step: 5 });
    assert_eq!(other.state(), &State { total: 2, step: 2 });
    room.set_rules(&Ruleset::all(&core))?;
    assert_eq!(room.offers()[0].meta, Some(Number(5)));
    assert_eq!(room.submit("add", Number(5))?.id, 1);
    Ok(())
}

#[test]
fn action_state_parameters_and_offers_commit_together_or_not_at_all() -> Result<(), String> {
    let (modules, core) = fixture();
    let core = core.with_parameters("check");
    let mut room = modules.open(&core, &Ruleset::all(&core), initial())?;
    let before = room.offers();
    let combined = Ruleset::only(&[]).with_parameters("step/v1", Number(9));
    let inspect = |c: &mut gwu_framework::Candidate<State, Number>| {
        c.set_rules(&combined)?;
        assert_eq!(c.previous(), &initial());
        assert_eq!(c.state(), &State { total: 2, step: 9 });
        assert!(c.offers().is_empty());
        Ok(())
    };
    room.preview_checked("add", |_| Ok(Number(2)), |c, _| inspect(c))?;
    let failure = room.submit_checked(
        "add",
        |_| Ok(Number(2)),
        |c, _| {
            inspect(c)?;
            Err::<(), _>("不能发送".to_string())
        },
    );
    assert!(failure.is_err());
    for invalid in [
        Ruleset::only(&[]).with_parameters("step/v2", Number(1)),
        Ruleset::only(&[]).with_parameters("step/v1", Number(0)),
        Ruleset::only(&["unknown"]).with_parameters("step/v1", Number(4)),
    ] {
        assert!(
            room.submit_checked("add", |_| Ok(Number(2)), |c, _| c.set_rules(&invalid))
                .is_err()
        );
    }
    let error = room.set_rules_checked(&combined, |c| {
        assert_eq!(c.state().step, 9);
        assert!(c.offers().is_empty());
        Err::<(), _>("拒绝".into())
    });
    assert!(error.is_err());
    assert_eq!(room.state(), &initial());
    assert_eq!(room.offers(), before);
    assert_eq!(room.clock(), 0);
    room.submit_checked(
        "add",
        |_| Ok(Number(2)),
        |c, r| {
            assert_eq!(r.id, 1);
            inspect(c)
        },
    )?;
    assert_eq!(room.state(), &State { total: 2, step: 9 });
    assert!(room.offers().is_empty());
    Ok(())
}
