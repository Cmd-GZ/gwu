use std::io::{BufRead, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use gwu_protocol::{Reply, send};

use crate::Session;

impl<S> Session<'_, S> {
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
            let mut line = Vec::new();
            while input.read_until(b'\n', &mut line)? != 0 {
                send(&mut output, &self.exchange(&line))?;
                line.clear();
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
        requests: &Receiver<Vec<u8>>,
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
                    Ok(request) => emit(self.exchange(&request))?,
                    Err(RecvTimeoutError::Timeout) => (),
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                }
            }
        })();
        self.disconnect();
        result
    }
}
