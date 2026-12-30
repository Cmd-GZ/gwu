//! ADR 0007 的房间装配。宿主只确认连接身份，房主、限时和可修改项由本例定义。
use gwu_framework::{Change, Core, Interface, Module, Registry, Route, Ruleset};
use gwu_protocol::{Reply, decode};
use gwu_roomserver::{Connection, Context, Incoming, Limits, Plan, Routing, Shared};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
struct Settings {
    owner: String,
    seconds: u64,
    commands: bool,
}

struct Command;
struct Edit;

impl Module<Settings, Value> for Command {
    fn apply(&self, _: &Settings, input: Value) -> Result<Change<Settings, Value>, String> {
        let seconds = input
            .as_str()
            .and_then(|s| s.strip_prefix("/time "))
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or("需要 /time 秒数")?;
        Ok(Change::reply(json!({"seconds":seconds})))
    }
}

impl Module<Settings, Value> for Edit {
    fn metadata(&self, state: &Settings) -> Option<Value> {
        Some(json!({"seconds":state.seconds, "owner":state.owner}))
    }

    fn apply(&self, _: &Settings, patch: Value) -> Result<Change<Settings, Value>, String> {
        Ok(Change::reply(patch))
    }
}

impl Settings {
    fn revise(&self, patch: &Value) -> Result<Self, String> {
        let fields = patch
            .as_object()
            .filter(|m| !m.is_empty())
            .ok_or("需要修改项")?;
        let mut next = self.clone();
        for (key, value) in fields {
            match key.as_str() {
                "seconds" => {
                    next.seconds = value
                        .as_u64()
                        .filter(|s| (1..=300).contains(s))
                        .ok_or("限时无效")?
                }
                "commands" => next.commands = value.as_bool().ok_or("命令开关无效")?,
                "owner" => next.owner = value.as_str().ok_or("房主无效")?.into(),
                _ => return Err("不属于局内规则".into()),
            }
        }
        Ok(next)
    }
}

// 只限定非房主能修改哪些局内选项。授权依据提交前的角色和整份修改请求。
enum GuestAccess {
    None,
    Timer,
    All,
}

impl Routing<Settings> for GuestAccess {
    fn authorize(
        &self,
        ctx: &Context,
        current: &Settings,
        _: &Settings,
        patch: &Value,
    ) -> Result<Option<Ruleset<Value>>, String> {
        let allowed = match self {
            Self::None => false,
            Self::Timer => patch
                .as_object()
                .is_some_and(|p| p.keys().all(|k| k == "seconds")),
            Self::All => true,
        };
        if ctx.actor != current.owner && !allowed {
            return Err("无权修改".into());
        }
        Ok(Some(match patch["commands"].as_bool() {
            Some(enabled) => Ruleset::only(if enabled {
                &["panel", "chat"]
            } else {
                &["panel"]
            })
            .with_parameters("patch/v1", patch.clone()),
            None => Ruleset::parameters("patch/v1", patch.clone()),
        }))
    }

    fn plan(
        &self,
        ctx: &Context,
        current: &Settings,
        next: &Settings,
        patch: Value,
    ) -> Result<Plan, String> {
        let mut plan = Plan::reply(patch);
        if current.owner != next.owner {
            if !ctx.members().any(|id| id == next.owner) {
                return Err("新房主尚未加入".into());
            }
            // 交接这一步不能因清单挤满队列而丢掉新房主。之后离线则为其可信身份保留角色。
            plan.require_enqueue.push(next.owner.clone());
        }
        Ok(plan)
    }
}

const ALICE: usize = 0;
const BOB: usize = 1;

struct Game {
    host: Shared<'static, Settings, GuestAccess>,
    peers: [Connection; 2],
}

impl Game {
    fn new(name: &str, owner: &str, access: GuestAccess) -> Self {
        Self::with_limits(name, owner, access, Limits::default())
    }

    fn with_limits(name: &str, owner: &str, access: GuestAccess, limits: Limits) -> Self {
        let mut modules = Registry::default();
        let panel = Interface::new("patch/v1", "patch/v1").with_preview();
        let chat = Interface::new("text/v1", "patch/v1").with_preview();
        modules
            .register("edit", panel.clone(), || Ok(Edit))
            .unwrap();
        modules
            .register("time", chat.clone(), || Ok(Command))
            .unwrap();
        modules
            .register_parameters("settings", "patch/v1", || Ok(Settings::revise))
            .unwrap();
        let core = Core::new(
            "settings",
            vec![
                Route::new("panel", "edit", panel),
                Route::new("chat", "time", chat),
            ],
        )
        .with_parameters("settings");
        let initial = Settings {
            owner: owner.into(),
            seconds: 60,
            commands: true,
        };
        let room = modules.open(&core, &Ruleset::all(&core), initial).unwrap();
        let mut host = Shared::new(name, room, access, limits).unwrap();
        let peers = ["alice", "bob"].map(|id| {
            let link = host.connect(id).unwrap();
            let join = json!({"type":"join","room":name});
            host.receive(&link, Incoming::parse(join.to_string().as_bytes()))
                .unwrap();
            link
        });
        let mut game = Self { host, peers };
        game.check_refresh();
        game
    }

    // 所有已加入连接（含请求者）各收到同一份按新状态生成的清单。
    fn check_refresh(&mut self) {
        let [a, b] = self.peers.each_ref().map(|p| self.host.pop(p).unwrap());
        assert_eq!(a, b);
        let Reply::Joined { actions, .. } = decode(&a).unwrap() else {
            panic!("缺少清单")
        };
        let state = self.host.room().state();
        let panel = actions.iter().find(|a| a.id == "panel").unwrap();
        assert_eq!(
            panel.meta,
            json!({"seconds":state.seconds,"owner":state.owner})
        );
        assert_eq!(actions.iter().any(|a| a.id == "chat"), state.commands);
    }

    fn request(&mut self, who: usize, kind: &str, action: &str, payload: Value) -> Reply {
        let room = self.host.room();
        let before = (room.state().clone(), room.offers());
        let link = &self.peers[who];
        let msg = json!({"type":kind,"action":action,"payload":payload});
        self.host
            .receive(link, Incoming::parse(msg.to_string().as_bytes()))
            .unwrap();
        let reply = decode(&self.host.pop(link).unwrap()).unwrap();
        if matches!(reply, Reply::Accepted { .. }) {
            self.check_refresh();
        } else {
            let room = self.host.room();
            assert_eq!((room.state().clone(), room.offers()), before);
        }
        assert!(self.peers.iter().all(|p| self.host.pop(p).is_none()));
        reply
    }

    fn submit(&mut self, who: usize, action: &str, payload: Value, id: u64) {
        let reply = self.request(who, "submit", action, payload);
        assert!(
            matches!(reply, Reply::Accepted {id:n,..} if n == id),
            "{reply:?}"
        );
    }

    fn reject(&mut self, who: usize, action: &str, payload: Value, why: &str) {
        let reply = self.request(who, "submit", action, payload);
        assert!(
            matches!(&reply, Reply::Rejected {reason} if reason.contains(why)),
            "{reply:?}"
        );
    }
}

#[test]
fn handoff_requires_space_for_the_new_owners_refresh() {
    let limits = Limits {
        line_bytes: 400,
        backlog_bytes: 400,
        ..Limits::default()
    };
    let mut game = Game::with_limits("r", "alice", GuestAccess::None, limits);
    let alice = &game.peers[ALICE];
    let bob = &game.peers[BOB];
    for _ in 0..7 {
        game.host
            .receive(bob, Incoming::parse(br#"{"type":"rooms"}"#))
            .unwrap();
    }
    let transfer = br#"{"type":"submit","action":"panel","payload":{"owner":"bob","seconds":20}}"#;
    game.host.receive(alice, Incoming::parse(transfer)).unwrap();
    let rejected: Reply = decode(&game.host.pop(alice).unwrap()).unwrap();
    assert!(matches!(rejected, Reply::Rejected { reason } if reason.contains("队列")));
    assert_eq!(game.host.room().state().owner, "alice");
    assert_eq!(game.host.room().state().seconds, 60);
    assert!(game.host.connected(bob));
    for _ in 0..7 {
        assert!(matches!(
            decode::<Reply>(&game.host.pop(bob).unwrap()).unwrap(),
            Reply::Rooms { .. }
        ));
    }
    assert!(game.host.pop(alice).is_none() && game.host.pop(bob).is_none());

    game.submit(ALICE, "panel", json!({"owner":"bob","seconds":20}), 1);
    let old = game.peers[BOB].clone();
    game.host.disconnect(&old);
    game.reject(ALICE, "panel", json!({"owner":"alice"}), "无权");
    let new = game.host.connect("bob").unwrap();
    game.host
        .receive(&new, Incoming::parse(br#"{"type":"join","room":"r"}"#))
        .unwrap();
    let Reply::Joined { actions, .. } = decode(&game.host.pop(&new).unwrap()).unwrap() else {
        panic!()
    };
    assert_eq!(actions[0].meta, json!({"owner":"bob","seconds":20}));
    assert!(game.host.receive(&old, Incoming::parse(transfer)).is_err());
    game.host.disconnect(&old);
    game.peers[BOB] = new;
    game.submit(BOB, "chat", json!("/time 30"), 2);
}

#[test]
fn roles_are_local_and_a_proposed_owner_cannot_approve_their_own_transfer() {
    let mut a = Game::new("a", "alice", GuestAccess::None);
    let mut b = Game::new("b", "bob", GuestAccess::None);
    a.submit(ALICE, "panel", json!({"seconds":45}), 1);
    b.reject(ALICE, "panel", json!({"seconds":45}), "无权");
    b.reject(
        ALICE,
        "panel",
        json!({"owner":"alice","seconds":45}),
        "无权",
    );
    b.reject(BOB, "panel", json!({"owner":"ghost"}), "未加入");
    b.submit(BOB, "panel", json!({"owner":"alice"}), 1);
    b.reject(BOB, "chat", json!("/time 20"), "无权");
    b.submit(ALICE, "chat", json!("/time 20"), 2);
    assert_eq!(a.host.room().state().seconds, 45);
    assert_eq!(b.host.room().state().seconds, 20);
}

#[test]
fn both_inputs_share_authorization_and_preview_cannot_disable_chat() {
    let mut game = Game::new("lab", "alice", GuestAccess::None);
    let patch = json!({"seconds":30});
    for (action, payload) in [("chat", json!("/time 30")), ("panel", patch.clone())] {
        game.reject(BOB, action, payload.clone(), "无权");
        assert_eq!(
            game.request(ALICE, "preview", action, payload),
            Reply::Preview {
                action: action.into(),
                payload: patch.clone()
            }
        );
    }
    let close = json!({"seconds":15,"commands":false});
    assert!(matches!(
        game.request(BOB, "preview", "panel", close.clone()),
        Reply::Rejected { .. }
    ));
    assert!(matches!(
        game.request(ALICE, "preview", "panel", close.clone()),
        Reply::Preview { .. }
    ));
    game.submit(ALICE, "chat", json!("/time 30"), 1);
    game.reject(
        ALICE,
        "panel",
        json!({"seconds":0,"commands":false}),
        "限时无效",
    );
    assert!(game.host.room().state().commands);
    game.submit(ALICE, "panel", close, 2);
    assert_eq!(game.host.room().state().seconds, 15);
    game.reject(ALICE, "chat", json!("/time 90"), "未开放");
    game.reject(BOB, "panel", patch.clone(), "无权");
    game.submit(ALICE, "panel", patch, 3);
    assert_eq!(game.host.room().state().seconds, 30);
    game.reject(ALICE, "chat", json!("/time 90"), "未开放");
}

#[test]
fn even_open_room_rules_cannot_include_host_resources() {
    let mut game = Game::new("lab", "alice", GuestAccess::All);
    for key in ["memory", "fuel"] {
        game.reject(
            BOB,
            "panel",
            json!({"seconds":10, (key):999999999}),
            "不属于局内规则",
        );
    }
    game.submit(BOB, "panel", json!({"seconds":10,"commands":false}), 1);
    assert!(!game.host.room().state().commands);
}

#[test]
fn one_forbidden_option_rejects_the_whole_change() {
    let mut game = Game::new("lab", "alice", GuestAccess::Timer);
    game.reject(BOB, "panel", json!({"seconds":25,"commands":false}), "无权");
    game.submit(BOB, "panel", json!({"seconds":25}), 1);
    assert_eq!(game.host.room().state().seconds, 25);
}
