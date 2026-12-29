//! GWU 文本客户端。命令只选择房间、模式与表达式，所有数学内容来自房间。

#[cfg(test)]
mod tests;

use std::io::{self, BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use gwu_protocol::{Effect, Event, Mode, Reply, Request, receive, send};

pub const HELP: &str = "\
rooms                  列出本地房间
join 房间              加入房间并查看可用模式
modes                  显示当前房间的模式
hint 模式 [前缀]       按前缀查找可用记法
help 模式 [记法]       查看用法和说明
fire 模式 表达式       提交原文并查看有序轨迹
reset                  恢复支持重置的房间的初始地图
help                   显示这些命令
quit                   退出";

#[derive(Default)]
pub struct Options {
    pub interactive: bool,
    pub all_points: bool,
}

/// 在一次会话里复用同一个本地房间进程。退出或遇到错误时回收子进程。
pub fn run(
    server: &mut Command,
    input: impl BufRead,
    output: impl Write,
    options: Options,
) -> io::Result<()> {
    let mut child = server
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let result = {
        let mut tx = child.stdin.take().expect("已设置输入管道");
        let mut rx = BufReader::new(child.stdout.take().expect("已设置输出管道"));
        dialogue(input, output, options, |request| {
            send(&mut tx, &request)?;
            receive(&mut rx)?
                .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "房间进程在应答前关闭"))
        })
    };
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    if !status.success() {
        return Err(io::Error::other(format!("房间进程退出异常，{status}")));
    }
    Ok(())
}

fn dialogue(
    input: impl BufRead,
    mut out: impl Write,
    options: Options,
    mut exchange: impl FnMut(Request) -> io::Result<Reply>,
) -> io::Result<()> {
    let mut current = None;
    if options.interactive {
        writeln!(out, "GWU · 输入 help 查看命令，输入 join 房间名 开始")?;
    }
    // 启动时先向服务端索取目录，以便及时发现房间初始化错误。
    show(
        &mut out,
        &mut current,
        exchange(Request::Rooms)?,
        options.all_points,
    )?;
    let mut lines = input.lines();
    loop {
        if options.interactive {
            let name = current.as_ref().map_or("GWU", |r| r.name.as_str());
            write!(out, "{name}> ")?;
        }
        out.flush()?;
        let Some(line) = lines.next() else {
            return Ok(());
        };
        let line = line?;
        let (command, rest) = word(&line);
        let args: Vec<_> = rest.split_whitespace().take(3).collect();
        let request = match (command, args.as_slice()) {
            ("", _) => continue,
            ("quit", []) => return Ok(()),
            ("rooms", []) => Request::Rooms,
            ("reset", []) => Request::Reset,
            ("join", [name]) => Request::Join {
                room: (*name).into(),
            },
            ("fire", [_, ..]) => {
                // 只移除 mode 后的一个分隔符。表达式内的空白也影响错误位置。
                let (mode, expression) = word(rest);
                Request::Submit {
                    mode: mode.into(),
                    expression: expression.into(),
                }
            }
            ("help", []) => {
                writeln!(out, "{HELP}")?;
                continue;
            }
            ("modes", []) | ("help" | "hint", [_] | [_, _]) => {
                match &current {
                    None => writeln!(out, "请先加入房间")?,
                    Some(room) if command == "modes" => room.list(&mut out)?,
                    Some(room) => room.lookup(&mut out, command, args[0], args.get(1).copied())?,
                }
                continue;
            }
            _ => {
                writeln!(out, "命令格式有误，输入 help 查看用法")?;
                continue;
            }
        };
        show(
            &mut out,
            &mut current,
            exchange(request)?,
            options.all_points,
        )?;
    }
}

fn word(line: &str) -> (&str, &str) {
    let line = line.trim_start();
    line.split_once(char::is_whitespace).unwrap_or((line, ""))
}

struct Joined {
    name: String,
    modes: Vec<Mode>,
}

impl Joined {
    fn list(&self, out: &mut impl Write) -> io::Result<()> {
        writeln!(out, "房间 {} 的可用模式", self.name)?;
        for mode in &self.modes {
            writeln!(out, "  {}  {}", mode.id, mode.title)?;
        }
        Ok(())
    }

    fn lookup(
        &self,
        out: &mut impl Write,
        command: &str,
        id: &str,
        term: Option<&str>,
    ) -> io::Result<()> {
        let Some(mode) = self.modes.iter().find(|mode| mode.id == id) else {
            return writeln!(out, "房间 {} 未提供模式「{id}」", self.name);
        };
        let mut found = false;
        for symbol in &mode.symbols {
            let matches = match term {
                None => true,
                Some(prefix) if command == "hint" => symbol.text.starts_with(prefix),
                Some(name) => symbol.text == name,
            };
            if matches {
                found = true;
                if command == "hint" {
                    writeln!(out, "  {}  {}", symbol.text, symbol.usage)?;
                } else {
                    writeln!(out, "  {}  {}", symbol.usage, symbol.description)?;
                }
            }
        }
        if !found {
            writeln!(out, "没有匹配的记法")?;
        }
        Ok(())
    }
}

fn show(
    out: &mut impl Write,
    current: &mut Option<Joined>,
    reply: Reply,
    all: bool,
) -> io::Result<()> {
    match reply {
        Reply::Rooms { rooms } => writeln!(out, "可加入房间  {}", rooms.join("  ")),
        Reply::Joined { room, modes } => {
            let joined = Joined { name: room, modes };
            joined.list(out)?;
            *current = Some(joined);
            Ok(())
        }
        Reply::Rejected { reason } => writeln!(out, "拒绝  {reason}"),
        Reply::Preview { events, stop, .. } => {
            writeln!(out, "预览  {} 条事件  {stop}", events.len())
        }
        Reply::Shot {
            room,
            id,
            mode,
            events,
            effects,
            stop,
            ..
        } => {
            let count = events
                .iter()
                .filter(|e| matches!(e, Event::Point { .. }))
                .count();
            writeln!(out, "轨迹 {room}#{id}  {mode}  {count} 点  {stop}")?;
            for (index, segment) in events.split(|e| matches!(e, Event::Break)).enumerate() {
                if index != 0 {
                    writeln!(out, "  ── 断点 ──")?;
                }
                let last = segment.len().saturating_sub(1);
                let stride = if all { 1 } else { last.div_ceil(4).max(1) };
                for (i, event) in segment.iter().enumerate() {
                    if i % stride != 0 && i != last {
                        continue;
                    }
                    if let Event::Point { t, x, y } = event {
                        writeln!(out, "  t={t}  ({x}, {y})")?;
                    }
                }
            }
            for effect in effects {
                match effect {
                    Effect::TargetHit { t, x, y, .. } => {
                        writeln!(out, "  命中目标  t={t}  ({x}, {y})")?
                    }
                    Effect::Crater { t, x, y, radius } => {
                        writeln!(out, "  炸出弹坑  t={t}  ({x}, {y})  r={radius}")?
                    }
                }
            }
            Ok(())
        }
    }
}
