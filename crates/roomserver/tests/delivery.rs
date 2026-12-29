//! 可信进程内装配。两个独立输入控件共用消息入口，业务组件接触不到连接的写端。
use std::rc::Rc;

use gwu_framework::{Change, Core, Interface, Module, Registry, Room, Route, Ruleset};
use gwu_protocol::{Request, decode};
use serde_json::{Value, json};

struct Member {
    team: u8,
}
type Peer = Rc<Member>;
type Delivery = Vec<(Peer, Value)>;

struct Context {
    actor: Peer,
    members: Vec<Peer>,
}

enum Packet {
    Input(Context, Value),
    Announcement(Context, String),
    Marker(Context, [i32; 2]),
    Plan(Delivery),
}

// Core 为两个入口各选一个处理器，只有坐标标记改变房间状态。
struct Notice;
struct Mark;
struct Sender;

impl Module<u64, Packet> for Notice {
    fn apply(&self, _: &u64, input: Packet) -> Result<Change<u64, Packet>, String> {
        let Packet::Input(ctx, Value::String(text)) = input else {
            return Err("需要文本".into());
        };
        Ok(Change::reply(Packet::Announcement(ctx, text)))
    }
}

impl Module<u64, Packet> for Mark {
    fn apply(&self, count: &u64, input: Packet) -> Result<Change<u64, Packet>, String> {
        let Packet::Input(ctx, value) = input else {
            return Err("需要坐标".into());
        };
        let point = serde_json::from_value(value).map_err(|e| e.to_string())?;
        Ok(Change::replace(count + 1, Packet::Marker(ctx, point)))
    }
}

impl Module<u64, Packet> for Sender {
    fn apply(&self, count: &u64, input: Packet) -> Result<Change<u64, Packet>, String> {
        let deliveries = match input {
            Packet::Announcement(ctx, text) => ctx
                .members
                .into_iter()
                .map(|peer| (peer, json!(text)))
                .collect(),
            Packet::Marker(ctx, point) => {
                let mut targets = Vec::new();
                for peer in ctx.members {
                    if peer.team == ctx.actor.team && !Rc::ptr_eq(&peer, &ctx.actor) {
                        targets.push((peer, json!(point)));
                    }
                }
                if targets.is_empty() {
                    return Err("没有在线队友".into());
                }
                targets.push((ctx.actor, json!({"marked":count})));
                targets
            }
            _ => return Err("无法投递".into()),
        };
        Ok(Change::reply(Packet::Plan(deliveries)))
    }
}

// 对照版本由入口自己组织投递，无须为内部依赖注册独立组件或开放动作。
struct WithDelivery<M>(M);

impl<M: Module<u64, Packet>> Module<u64, Packet> for WithDelivery<M> {
    fn apply(&self, state: &u64, input: Packet) -> Result<Change<u64, Packet>, String> {
        self.0
            .apply(state, input)?
            .and_then(state, |candidate, intent| Sender.apply(candidate, intent))
    }
}

struct Host {
    room: Room<'static, u64, Packet>,
    links: Vec<(Peer, Vec<Value>)>,
}

impl Host {
    fn new(separate_sender: bool) -> Self {
        let mut registry = Registry::default();
        let interface = |a, b| Interface::new(a, b).with_preview();
        let mut routes = vec![
            Route::new("announce", "notice", interface("text", "plan")),
            Route::new("mark", "marker", interface("xy", "plan")),
        ];
        if separate_sender {
            registry
                .register("notice", interface("text", "intent"), || Ok(Notice))
                .unwrap();
            registry
                .register("marker", interface("xy", "intent"), || Ok(Mark))
                .unwrap();
            registry
                .register("sender", interface("intent", "plan"), || Ok(Sender))
                .unwrap();
            routes = routes.into_iter().map(|r| r.then("sender")).collect();
        } else {
            registry
                .register("notice", interface("text", "plan"), || {
                    Ok(WithDelivery(Notice))
                })
                .unwrap();
            registry
                .register("marker", interface("xy", "plan"), || Ok(WithDelivery(Mark)))
                .unwrap();
        }
        let core = Core::new("lab", routes);
        let room = registry.open(&core, &Ruleset::all(&core), 0).unwrap();
        Self {
            room,
            links: Vec::new(),
        }
    }

    fn connect(&mut self, team: u8) -> Peer {
        let peer = Rc::new(Member { team });
        self.links.push((peer.clone(), Vec::new()));
        peer
    }

    // 先按连接认人。宿主只认识通用信封，不解释动作或输入内容。
    fn receive(&mut self, actor: &Peer, bytes: &[u8]) -> Result<Option<u64>, String> {
        if !self.links.iter().any(|(p, _)| Rc::ptr_eq(p, actor)) {
            return Err("连接不属于本房间".into());
        }
        let ctx = Context {
            actor: actor.clone(),
            members: self.links.iter().map(|(p, _)| p.clone()).collect(),
        };
        match decode(bytes).map_err(|e| e.to_string())? {
            Request::Submit { action, payload } => {
                let receipt = self.room.submit(&action, Packet::Input(ctx, payload))?;
                let Packet::Plan(plan) = receipt.result else {
                    panic!("错误的发包组件")
                };
                self.publish(plan);
                Ok(Some(receipt.id))
            }
            Request::Preview { action, payload } => {
                self.room.preview(&action, Packet::Input(ctx, payload))?;
                Ok(None)
            }
            _ => Err("只接受已连接玩家的业务请求".into()),
        }
    }

    fn publish(&mut self, plan: Delivery) {
        for (target, msg) in plan {
            if let Some((_, inbox)) = self.links.iter_mut().find(|(p, _)| Rc::ptr_eq(p, &target)) {
                inbox.push(msg);
            }
        }
    }

    fn drain(&mut self) -> Vec<Vec<Value>> {
        self.links
            .iter_mut()
            .map(|(_, inbox)| std::mem::take(inbox))
            .collect()
    }
}

// 每个控件只提供自己的动作标识和参数，共用协议写入和投递入口。
fn submit(
    host: &mut Host,
    actor: &Peer,
    action: &str,
    payload: Value,
) -> Result<Option<u64>, String> {
    let mut line = Vec::new();
    let request = Request::Submit {
        action: action.into(),
        payload,
    };
    gwu_protocol::send(&mut line, &request).unwrap();
    host.receive(actor, &line)
}

#[test]
fn different_actions_share_transport_and_publish_only_after_commit() {
    for separate_sender in [false, true] {
        check_delivery(Host::new(separate_sender));
    }
}

fn check_delivery(mut host: Host) {
    let a = host.connect(1);
    let _b = host.connect(1);
    let c = host.connect(2);
    let offers: Vec<_> = host
        .room
        .offers()
        .into_iter()
        .map(|o| (o.id, o.interface.input))
        .collect();
    assert_eq!(
        offers,
        [
            ("announce".into(), "text".into()),
            ("mark".into(), "xy".into())
        ]
    );
    assert_eq!(
        submit(&mut host, &c, "announce", json!("!sin(x)")),
        Ok(Some(1))
    );
    assert_eq!(host.drain(), vec![vec![json!("!sin(x)")]; 3]);
    assert_eq!(
        host.receive(&a, br#"{"type":"preview","action":"mark","payload":[3,4]}"#),
        Ok(None)
    );
    assert_eq!(
        submit(&mut host, &c, "mark", json!([3, 4])).unwrap_err(),
        "没有在线队友"
    );
    assert_eq!(*host.room.state(), 0);
    assert!(host.drain().iter().all(Vec::is_empty));
    assert_eq!(submit(&mut host, &a, "mark", json!([3, 4])), Ok(Some(2)));
    assert_eq!(
        host.drain(),
        vec![vec![json!({"marked":1})], vec![json!([3, 4])], vec![]]
    );
    assert_eq!(*host.room.state(), 1);
}

#[test]
fn identities_and_destinations_cannot_be_supplied_or_reused_by_clients() {
    let mut host = Host::new(true);
    let a = host.connect(1);
    let b = host.connect(1);
    let mut other = Host::new(false);
    let foreign = other.connect(1);
    for bytes in [
        r#"{"type":"submit","action":"mark","payload":[3,4],"actor":"b"}"#,
        r#"{"type":"submit","action":"mark","payload":{"to":"all","point":[3,4]}}"#,
        r#"{"type":"submit","action":"sender","payload":"all"}"#,
    ] {
        assert!(host.receive(&a, bytes.as_bytes()).is_err());
    }
    assert!(submit(&mut host, &foreign, "mark", json!([3, 4])).is_err());
    let delayed = vec![(b.clone(), json!(42)), (foreign, json!(43))];
    host.links.pop();
    let _reconnected = host.connect(1);
    assert!(submit(&mut host, &b, "mark", json!([3, 4])).is_err());
    host.publish(delayed);
    assert!(other.drain().iter().all(Vec::is_empty));
    assert!(host.drain().iter().all(Vec::is_empty));
    assert_eq!(submit(&mut host, &a, "mark", json!([3, 4])), Ok(Some(1)));
    assert_eq!(host.drain()[1], vec![json!([3, 4])]);
}
