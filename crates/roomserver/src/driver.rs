use std::io::{self, BufRead, Read, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use gwu_protocol::{Reply, Request, decode, send};

use crate::Session;

/// 本地宿主接收一条请求的字节上限，不含 LF 或 CRLF。与动作格式、客体缓冲区无关。
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;

/// 一条已解码的请求或其拒绝原因。无效行也占一个队列位置，回复顺序不变。
pub struct Incoming(Result<Request, String>);

impl Incoming {
    pub fn parse(bytes: &[u8]) -> Self {
        let line = bytes
            .strip_suffix(b"\r\n")
            .or_else(|| bytes.strip_suffix(b"\n"))
            .unwrap_or(bytes);
        if line.len() > MAX_REQUEST_BYTES {
            return Self(Err(format!("请求超过 {MAX_REQUEST_BYTES} 字节")));
        }
        Self(decode(line).map_err(|e| format!("请求格式错误，{e}")))
    }

    /// 先限制读取量，再做 JSON 解码。超长行只生成一次拒绝，保留后续完整请求。
    pub fn read(input: &mut impl BufRead) -> io::Result<Option<Self>> {
        let mut line = Vec::new();
        let mut limited = input.take((MAX_REQUEST_BYTES + 2) as u64);
        if limited.read_until(b'\n', &mut line)? == 0 {
            return Ok(None);
        }
        if limited.limit() == 0 && !line.ends_with(b"\n") {
            input.skip_until(b'\n')?;
        }
        Ok(Some(Self::parse(&line)))
    }
}

impl From<Vec<u8>> for Incoming {
    fn from(bytes: Vec<u8>) -> Self {
        Self::parse(&bytes)
    }
}

impl<S> Session<'_, S> {
    pub(super) fn respond(&mut self, request: Incoming) -> Reply {
        request
            .0
            .and_then(|request| self.handle(request))
            .unwrap_or_else(|reason| Reply::Rejected { reason })
    }

    /// 按需运行的本地管道。每个请求产生一条回复，带定时任务的房间须改用 drive。
    pub fn serve(
        &mut self,
        mut input: impl BufRead,
        mut output: impl Write,
    ) -> std::io::Result<()> {
        if self.room.streams().next().is_some() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "阻塞管道不能推进定时任务，请使用 drive 或由宿主调用 tick",
            ));
        }
        let result = (|| {
            while let Some(request) = Incoming::read(&mut input)? {
                send(&mut output, &self.respond(request))?;
            }
            Ok(())
        })();
        self.disconnect();
        result
    }

    /// 由宿主提供时钟间隔与接收队列。输入到达不会重置下次推进时间。
    /// 若处理一拍已超过间隔，不补发积压的拍。每轮都会检查输入与断连。
    pub fn drive(
        &mut self,
        interval: Duration,
        requests: &Receiver<impl Into<Incoming>>,
        mut emit: impl FnMut(Reply) -> Result<(), String>,
    ) -> Result<(), String> {
        if interval.is_zero() {
            return Err("时钟间隔必须大于零".into());
        }
        let result = (|| {
            let mut last = Instant::now();
            loop {
                if last.elapsed() >= interval {
                    last = Instant::now();
                    for update in self.tick()? {
                        emit(update)?;
                    }
                }
                match requests.recv_timeout(interval.saturating_sub(last.elapsed())) {
                    Ok(request) => emit(self.respond(request.into()))?,
                    Err(RecvTimeoutError::Timeout) => (),
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                }
            }
        })();
        self.disconnect();
        result
    }
}
