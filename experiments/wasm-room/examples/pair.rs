//! 供 tools/check-isolation.py --godot 的双连接测试使用。
//! 只在回环临时端口收两个测试连接，顺序分配测试身份，无公网认证能力。
use std::{
    io::{self, Write},
    net::TcpListener,
    path::Path,
    time::{Duration, Instant},
};

use gwu_framework::Ruleset;
use gwu_roomserver::{Context, Limits, Plan, Routing, TcpRoom};
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use serde_json::Value;

struct Once;

impl Routing<Value> for Once {
    fn plan(&self, ctx: &Context, _: &Value, _: &Value, result: Value) -> Result<Plan, String> {
        let mut plan = Plan::reply(result.clone());
        // 本例仅允许首个连接使用一次命令。其他动作使用同一个投递方式。
        if ctx.action == "run" {
            if ctx.actor != "first" {
                return Err("仅首个连接可执行命令".into());
            }
            plan.rules = Some(Ruleset::only(&["set", "move"]));
        }
        for peer in ctx.members().filter(|id| *id != ctx.actor) {
            plan.notices.push((peer.to_owned(), result.clone()));
        }
        Ok(plan)
    }
}

fn main() -> Result<(), String> {
    let root = std::env::args_os().nth(1).ok_or("需要测试房间目录")?;
    let bundle = Bundle::load(Path::new(&root), None, &mut Cache::new())?;
    let room = bundle.open_shared("pair", Once, Limits::default())?;
    let mut host = TcpRoom::new(room, None)?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    println!(
        "{}",
        listener.local_addr().map_err(|e| e.to_string())?.port()
    );
    io::stdout().flush().map_err(|e| e.to_string())?;

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut names = ["first", "second"].into_iter();
    let mut clients = Vec::new();
    while Instant::now() < deadline {
        if names.len() > 0 {
            match listener.accept() {
                Ok((stream, _)) => clients.push(host.attach(names.next().unwrap(), stream)?),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
                Err(e) => return Err(e.to_string()),
            }
        }
        host.poll()?;
        if names.len() == 0 && clients.iter().all(|id| !host.shared().connected(id)) {
            println!("closed {}", host.shared().room().state());
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Err("等待测试客户端超时".into())
}
