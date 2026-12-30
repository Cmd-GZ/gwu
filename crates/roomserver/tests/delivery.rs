//! 公告与坐标标记共用一个 Shared。房间维护队伍，宿主只提供可信身份和已加入的成员。
use std::collections::BTreeMap;

use gwu_framework::{Change, Core, Interface, Module, Registry, Route, Ruleset};
use gwu_protocol::{Offer, Reply, decode};
use gwu_roomserver::{Connection, Context, Incoming, Limits, Plan, Routing, Shared};
use serde_json::{Value, json};

#[derive(Clone)]
struct State {
    teams: BTreeMap<&'static str, u8>,
    marked: u64,
}

struct Messages;

impl Routing<State> for Messages {
    fn public_formats(
        &self,
        action: &str,
        input: String,
        output: String,
    ) -> Result<(String, String), String> {
        if input != "packet" || output != "plan" {
            return Err("收发组件需要带身份的请求和投递计划".into());
        }
        match action {
            "announce" => Ok(("text".into(), "unit/v1".into())),
            "mark" => Ok(("xy".into(), "mark-count/v1".into())),
            _ => Err("未声明公开格式".into()),
        }
    }

    fn receive(&self, ctx: &Context, _: &State, payload: Value) -> Result<Value, String> {
        Ok(json!({
            "actor": ctx.actor,
            "members": ctx.members().collect::<Vec<_>>(),
            "input": payload,
        }))
    }

    fn authorize(
        &self,
        ctx: &Context,
        _: &State,
        _: &State,
        _: &Value,
    ) -> Result<Option<Ruleset<Value>>, String> {
        // 只发一次公告。刷新后的标记仍应公布玩家看到的格式。
        Ok((ctx.action == "announce").then(|| Ruleset::only(&["mark"])))
    }

    fn plan(&self, _: &Context, _: &State, _: &State, result: Value) -> Result<Plan, String> {
        let (reply, notices) = serde_json::from_value(result).map_err(|e| e.to_string())?;
        Ok(Plan {
            notices,
            ..Plan::reply(reply)
        })
    }
}

#[derive(Clone, Copy)]
enum Handler {
    Announce,
    Mark,
}

impl Module<State, Value> for Handler {
    fn apply(&self, state: &State, mut packet: Value) -> Result<Change<State, Value>, String> {
        match self {
            Self::Announce => {
                packet["input"].as_str().ok_or("需要文本")?;
                packet["scope"] = json!("all");
                Ok(Change::reply(packet))
            }
            Self::Mark => {
                let _: [i32; 2] =
                    serde_json::from_value(packet["input"].clone()).map_err(|_| "需要一对坐标")?;
                packet["scope"] = json!("team");
                let mut next = state.clone();
                next.marked += 1;
                Ok(Change::replace(next, packet))
            }
        }
    }
}

struct Sender;

impl Module<State, Value> for Sender {
    fn apply(&self, state: &State, mut packet: Value) -> Result<Change<State, Value>, String> {
        let mut targets: Vec<String> =
            serde_json::from_value(packet["members"].take()).map_err(|e| e.to_string())?;
        let reply = match packet["scope"].as_str() {
            Some("all") => Value::Null,
            Some("team") => {
                let actor = packet["actor"].as_str().ok_or("缺少身份")?;
                let team = state.teams.get(actor).ok_or("尚未分队")?;
                targets.retain(|p| p != actor && state.teams.get(p.as_str()) == Some(team));
                if targets.is_empty() {
                    return Err("没有在线队友".into());
                }
                json!({"marked": state.marked})
            }
            _ => return Err("未知投递范围".into()),
        };
        let notices: Vec<_> = targets.into_iter().map(|p| (p, &packet["input"])).collect();
        Ok(Change::reply(json!([reply, notices])))
    }
}

struct WithDelivery(Handler);

impl Module<State, Value> for WithDelivery {
    fn apply(&self, state: &State, input: Value) -> Result<Change<State, Value>, String> {
        self.0
            .apply(state, input)?
            .and_then(state, |candidate, intent| Sender.apply(candidate, intent))
    }
}

type Host = Shared<'static, State, Messages>;

fn open(separate_sender: bool) -> Host {
    let mut registry = Registry::default();
    let interface = |input, output| Interface::new(input, output).with_preview();
    if separate_sender {
        registry
            .register("sender", interface("intent", "plan"), || Ok(Sender))
            .unwrap();
    }
    let mut routes = Vec::new();
    for (action, handler) in [("announce", Handler::Announce), ("mark", Handler::Mark)] {
        let route = Route::new(action, action, interface("packet", "plan"));
        if separate_sender {
            registry
                .register(action, interface("packet", "intent"), move || Ok(handler))
                .unwrap();
            routes.push(route.then("sender"));
        } else {
            registry
                .register(action, interface("packet", "plan"), move || {
                    Ok(WithDelivery(handler))
                })
                .unwrap();
            routes.push(route);
        }
    }
    let core = Core::new("lab", routes);
    let state = State {
        teams: BTreeMap::from([("a", 1), ("b", 1), ("c", 2)]),
        marked: 0,
    };
    let room = registry.open(&core, &Ruleset::all(&core), state).unwrap();
    Shared::new("lab", room, Messages, Limits::default()).unwrap()
}

fn pop(host: &mut Host, link: &Connection) -> Reply {
    decode(&host.pop(link).expect("缺少消息")).unwrap()
}

fn exchange(host: &mut Host, link: &Connection, bytes: &[u8]) -> Reply {
    host.receive(link, Incoming::parse(bytes)).unwrap();
    pop(host, link)
}

fn join(host: &mut Host, player: &str) -> Connection {
    let link = host.connect(player).unwrap();
    let Reply::Joined { actions, .. } = exchange(host, &link, JOIN) else {
        panic!("缺少入房清单")
    };
    assert_eq!(
        actions
            .iter()
            .map(|a| (a.id.as_str(), a.input.as_str(), a.output.as_str()))
            .collect::<Vec<_>>(),
        [
            ("announce", "text", "unit/v1"),
            ("mark", "xy", "mark-count/v1")
        ]
    );
    link
}

const JOIN: &[u8] = br#"{"type":"join","room":"lab"}"#;
const MARK: &[u8] = br#"{"type":"submit","action":"mark","payload":[3,4]}"#;
const PREVIEW: &[u8] = br#"{"type":"preview","action":"mark","payload":[3,4]}"#;

fn mark(host: &mut Host, actor: &Connection, id: u64) {
    let count = host.room().state().marked + 1;
    assert_eq!(
        exchange(host, actor, MARK),
        Reply::Accepted {
            room: "lab".into(),
            id,
            action: "mark".into(),
            payload: json!({"marked": count}),
        }
    );
    assert_eq!(host.room().state().marked, count);
}

// 按刷新后的公开声明选择解码方式。内部 plan 既不能出现在清单也不能作为回执。
fn mark_receipt(offer: &Offer, reply: Reply) -> (Option<u64>, u64) {
    let (id, action, payload) = match reply {
        Reply::Preview { action, payload } => (None, action, payload),
        Reply::Accepted {
            id,
            room,
            action,
            payload,
        } if room == "lab" => (Some(id), action, payload),
        other => panic!("回执异常 {other:?}"),
    };
    assert_eq!(action, offer.id);
    match offer.output.as_str() {
        "mark-count/v1" => {
            let fields = serde_json::from_value::<BTreeMap<String, u64>>(payload).unwrap();
            assert_eq!(fields.len(), 1);
            (id, fields["marked"])
        }
        other => panic!("没有该公开格式的解码器 {other}"),
    }
}

#[test]
fn different_actions_share_transport_and_publish_only_after_commit() {
    for separate in [false, true] {
        let mut host = open(separate);
        let a = join(&mut host, "a");
        let b = join(&mut host, "b");
        let c = join(&mut host, "c");
        let announce = br#"{"type":"submit","action":"announce","payload":"!sin(x)"}"#;
        assert!(matches!(
            exchange(&mut host, &c, announce),
            Reply::Accepted {
                id: 1,
                payload: Value::Null,
                ..
            }
        ));
        let [offer, ..] = [&a, &b, &c].map(|peer| {
            assert_eq!(
                pop(&mut host, peer),
                Reply::Notice {
                    room: "lab".into(),
                    id: 1,
                    action: "announce".into(),
                    payload: json!("!sin(x)"),
                }
            );
            let Reply::Joined { mut actions, .. } = pop(&mut host, peer) else {
                panic!("缺少刷新")
            };
            assert_eq!(actions.len(), 1);
            let mark = actions.pop().unwrap();
            assert_eq!(
                (mark.id.as_str(), mark.input.as_str(), mark.output.as_str()),
                ("mark", "xy", "mark-count/v1")
            );
            mark
        });

        assert_eq!(
            mark_receipt(&offer, exchange(&mut host, &a, PREVIEW)),
            (None, 1)
        );
        for request in [PREVIEW, MARK] {
            assert_eq!(
                exchange(&mut host, &c, request),
                Reply::Rejected {
                    reason: "没有在线队友".into()
                }
            );
        }
        assert_eq!(host.room().state().marked, 0);
        for peer in [&a, &b, &c] {
            assert!(host.pop(peer).is_none());
        }

        assert_eq!(
            mark_receipt(&offer, exchange(&mut host, &a, MARK)),
            (Some(2), 1)
        );
        assert_eq!(
            pop(&mut host, &b),
            Reply::Notice {
                room: "lab".into(),
                id: 2,
                action: "mark".into(),
                payload: json!([3, 4]),
            }
        );
        assert_eq!(host.room().state().marked, 1);
        for peer in [&a, &b, &c] {
            assert!(host.pop(peer).is_none());
        }
    }
}

#[test]
fn identities_and_destinations_cannot_be_supplied_or_reused_by_clients() {
    let mut host = open(true);
    let a = join(&mut host, "a");
    let b = join(&mut host, "b");
    let mut other = open(false);
    let foreign = join(&mut other, "a");
    for bytes in [
        r#"{"type":"submit","action":"mark","payload":[3,4],"actor":"b"}"#,
        r#"{"type":"submit","action":"mark","payload":{"to":"all","point":[3,4]}}"#,
        r#"{"type":"submit","action":"sender","payload":"all"}"#,
    ] {
        assert!(matches!(
            exchange(&mut host, &a, bytes.as_bytes()),
            Reply::Rejected { .. }
        ));
    }
    assert!(host.receive(&foreign, Incoming::parse(MARK)).is_err());
    assert!(other.pop(&foreign).is_none());
    assert!(host.pop(&b).is_none());
    assert_eq!(other.room().state().marked, 0);
    mark(&mut host, &a, 1);
}

#[test]
fn replacing_a_connection_drops_its_queue_and_ignores_late_input_and_disconnect() {
    let mut host = open(true);
    let a = join(&mut host, "a");
    let old = join(&mut host, "b");
    let delayed = Incoming::parse(MARK);
    // 第一条通知仍在旧连接的队列里。同名重连必须重新加入。
    mark(&mut host, &a, 1);
    let new = host.connect("b").unwrap();
    assert!(!host.connected(&old));
    assert!(host.pop(&new).is_none());
    assert!(matches!(
        exchange(&mut host, &new, MARK),
        Reply::Rejected { .. }
    ));
    assert!(matches!(
        exchange(&mut host, &a, MARK),
        Reply::Rejected { .. }
    ));
    assert!(matches!(
        exchange(&mut host, &new, JOIN),
        Reply::Joined { .. }
    ));

    mark(&mut host, &a, 2);
    assert!(host.receive(&old, delayed).is_err());
    host.disconnect(&old);
    assert!(host.connected(&new));
    assert!(host.pop(&old).is_none());
    assert!(matches!(pop(&mut host, &new), Reply::Notice { id: 2, .. }));
    assert!(host.pop(&new).is_none());
    mark(&mut host, &new, 3);
    assert!(matches!(pop(&mut host, &a), Reply::Notice { id: 3, .. }));
    host.disconnect(&new);
    assert!(matches!(
        exchange(&mut host, &a, MARK),
        Reply::Rejected { .. }
    ));
    assert_eq!(host.room().state().marked, 3);
}
