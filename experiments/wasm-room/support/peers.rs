//! 测试中仍走请求解码与逐连接队列。身份由宿主给定。
use gwu_protocol::{Reply, decode};
use gwu_roomserver::{Connection, Incoming, Shared};
use gwu_wasm_room::Policies;
use serde_json::{Value, json};

pub type Host = Shared<'static, Value, Policies>;

pub fn queue(room: &mut Host, who: &Connection, request: Value) {
    let input = Incoming::parse(&serde_json::to_vec(&request).unwrap());
    room.receive(who, input).unwrap();
}

pub fn read(room: &mut Host, who: &Connection) -> Reply {
    decode(&room.pop(who).expect("缺少回执")).unwrap()
}

pub fn request(room: &mut Host, who: &Connection, request: Value) -> Reply {
    queue(room, who, request);
    read(room, who)
}

pub fn join(room: &mut Host, id: &str) -> Connection {
    let who = room.connect(id).unwrap();
    let reply = request(room, &who, json!({"type":"join","room":"R"}));
    assert!(matches!(reply, Reply::Joined { .. }), "{reply:?}");
    who
}
