//! 供 tools/check-isolation.py --godot 的双连接测试使用。
//! 只在回环临时端口收两个测试连接，顺序分配测试身份，无公网认证能力。
use std::{
    io::{self, Write},
    net::TcpListener,
    path::Path,
    time::{Duration, Instant},
};

use gwu_roomserver::{Limits, TcpRoom};
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;

fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let root = args.next().ok_or("需要测试房间目录")?;
    let lock = args.next();
    let bundle = Bundle::load(
        Path::new(&root),
        lock.as_deref().map(Path::new),
        &mut Cache::new(),
    )?;
    let room = bundle.open_routed("pair", Limits::default())?;
    let interval = room.room().has_tasks().then_some(Duration::from_millis(70));
    let mut host = TcpRoom::new(room, interval)?;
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
