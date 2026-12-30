//! 用真实 TCP 套接字驱动测试房间。接入时由宿主分配身份。
use gwu_protocol::{Reply, receive};
use gwu_roomserver::{Routing, TcpRoom};
use serde_json::Value;
use std::{
    io::BufReader,
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};

type Host<R> = TcpRoom<'static, Value, R>;
pub type Client = BufReader<TcpStream>;

pub fn attach<R: Routing<Value>>(
    host: &mut Host<R>,
    id: &str,
) -> (Client, gwu_roomserver::Connection) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    client.set_nodelay(true).unwrap();
    let link = host.attach(id, listener.accept().unwrap().0).unwrap();
    (BufReader::new(client), link)
}

pub fn pump<R: Routing<Value>>(host: &mut Host<R>, mut ready: impl FnMut(&Host<R>) -> bool) {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        host.poll().unwrap();
        if ready(host) {
            return;
        }
        assert!(Instant::now() < until, "房间没有及时推进");
        std::thread::yield_now();
    }
}

pub fn read<R: Routing<Value>>(host: &mut Host<R>, client: &mut Client) -> Reply {
    // 小回复在一行内。缓冲器中已解码的下一行无需再等 socket 可读。
    if client.buffer().is_empty() {
        client.get_mut().set_nonblocking(true).unwrap();
        pump(host, |_| {
            matches!(client.get_ref().peek(&mut [0; 1]), Ok(1))
        });
        client.get_mut().set_nonblocking(false).unwrap();
    }
    receive(client).unwrap().unwrap()
}
