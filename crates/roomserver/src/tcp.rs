//! 由嵌入方提供已接入的流和可信身份。这里不监听端口，也不从首包推断身份。
//! 每轮每个连接只读取一个缓冲块或一条请求，慢连接不能独占读写循环。
use std::{
    io::{self, BufRead, BufReader, Write},
    net::TcpStream,
    sync::Arc,
    time::{Duration, Instant},
};

use crate::{Connection, Direct, Incoming, MAX_REQUEST_BYTES, Routing, Shared};

struct Client {
    link: Connection,
    stream: BufReader<TcpStream>,
    input: Vec<u8>,
    output: Option<(Arc<[u8]>, usize)>,
}

impl Client {
    fn read(&mut self) -> io::Result<Option<Incoming>> {
        let chunk = self.stream.fill_buf()?;
        if chunk.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let end = chunk.iter().position(|&b| b == b'\n');
        let consumed = end.map_or(chunk.len(), |i| i + 1);
        // 最长合法行可带 CRLF。超长行保留足以判错的前缀，继续读到 LF 才拒绝一次。
        let take = consumed.min(MAX_REQUEST_BYTES + 2 - self.input.len());
        self.input.extend_from_slice(&chunk[..take]);
        self.stream.consume(consumed);
        Ok(end.map(|_| {
            let line = Incoming::parse(&self.input);
            self.input.clear();
            line
        }))
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some((line, offset)) = &mut self.output {
            let n = self.stream.get_mut().write(&line[*offset..])?;
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            *offset += n;
            if *offset == line.len() {
                self.output = None;
            }
        }
        Ok(())
    }
}

fn retry(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

/// 本地多连接驱动。调用方在自己的事件循环内运行 poll，包括无人在线时。
pub struct TcpRoom<'a, S, R = Direct> {
    shared: Shared<'a, S, R>,
    clients: Vec<Client>,
    interval: Option<Duration>,
    last: Instant,
}

impl<'a, S, R: Routing<S>> TcpRoom<'a, S, R> {
    pub fn new(shared: Shared<'a, S, R>, interval: Option<Duration>) -> Result<Self, String> {
        if interval.is_some_and(|t| t.is_zero())
            || (interval.is_none() && shared.room().has_tasks())
        {
            return Err("有定时任务时需要节拍，指定的间隔须为正".into());
        }
        Ok(Self {
            shared,
            clients: Vec::new(),
            interval,
            last: Instant::now(),
        })
    }

    pub fn shared(&self) -> &Shared<'a, S, R> {
        &self.shared
    }

    pub fn attach(&mut self, player: &str, stream: TcpStream) -> Result<Connection, String> {
        stream.set_nonblocking(true).map_err(|e| e.to_string())?;
        stream.set_nodelay(true).map_err(|e| e.to_string())?;
        let link = self.shared.connect(player)?;
        self.clients.retain(|c| self.shared.connected(&c.link));
        self.clients.push(Client {
            link: link.clone(),
            stream: BufReader::new(stream),
            input: Vec::new(),
            output: None,
        });
        Ok(link)
    }

    pub fn disconnect(&mut self, link: &Connection) {
        self.shared.disconnect(link);
        self.clients.retain(|c| self.shared.connected(&c.link));
    }

    /// 整间房只检查一次时钟。失败的拍不提交，仍处理各连接，最后报告时钟错误。
    /// 否则导致广播超额的连接即便关闭，也可能一直收不到它的 EOF。
    pub fn poll(&mut self) -> Result<(), String> {
        let tick = if self.interval.is_some_and(|t| self.last.elapsed() >= t) {
            self.last = Instant::now();
            self.shared.tick()
        } else {
            Ok(())
        };
        for client in &mut self.clients {
            if !self.shared.connected(&client.link) {
                continue;
            }
            match client.read() {
                Ok(Some(line)) => self.shared.receive(&client.link, line)?,
                Err(e) if !retry(&e) => self.shared.disconnect(&client.link),
                _ => {}
            }
        }
        self.clients.retain_mut(|client| {
            if !self.shared.connected(&client.link) {
                return false;
            }
            // 一次请求可能产生回执、通知和清单，一拍也可能发出多条事件。
            // 限制写调用次数，部分写入时保留原帧和偏移，下一轮继续。
            for _ in 0..64 {
                if client.output.is_none() {
                    let Some(line) = self.shared.pop(&client.link) else {
                        break;
                    };
                    client.output = Some((line, 0));
                }
                match client.flush() {
                    Ok(()) if client.output.is_none() => continue,
                    Ok(()) => break,
                    Err(e) if retry(&e) => break,
                    Err(_) => {
                        self.shared.disconnect(&client.link);
                        return false;
                    }
                }
            }
            true
        });
        tick
    }
}
