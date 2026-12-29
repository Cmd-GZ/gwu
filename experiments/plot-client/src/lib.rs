//! GWU 同步文本绘图客户端。只为声明了公式输入和曲线输出的动作提供命令。
//! 每个请求只读一条应答，不能接收房间主动推送的更新。

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use gwu_plot_protocol::{Curve, Event, Formula, INPUT, OUTPUT, Presentation};
use gwu_protocol::{Offer, Reply, Request, receive, send};

pub const HELP: &str = "\
rooms                  列出本地房间
join 房间名            加入房间并查看可用模式，房间名可含空格
modes                  显示当前房间的模式
hint 模式 [前缀]       按前缀查找可用记法
help 模式 [记法]       查看用法和说明
fire 模式 表达式       提交原文并查看有序轨迹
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
            send(&mut tx, request)?;
            receive(&mut rx)
                .map_err(|error| match error.kind() {
                    io::ErrorKind::InvalidData => invalid("房间应答格式有误"),
                    _ => error,
                })?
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
    mut exchange: impl FnMut(&Request) -> io::Result<Reply>,
) -> io::Result<()> {
    let mut current = None;
    if options.interactive {
        writeln!(out, "GWU · 输入 help 查看命令，输入 join 房间名 开始")?;
    }
    // 启动时先向服务端索取目录，以便及时发现房间初始化错误。
    show(
        &mut out,
        &mut current,
        &Request::Rooms,
        exchange(&Request::Rooms)?,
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
            ("join", [_, ..]) => Request::Join {
                room: rest.trim().into(),
            },
            ("modes", []) | ("help" | "hint", [_] | [_, _]) | ("fire", [_, ..]) => {
                let Some(room) = &current else {
                    writeln!(out, "请先加入房间")?;
                    continue;
                };
                if command == "modes" {
                    room.list(&mut out)?;
                    continue;
                }
                let Some((id, mode)) = room.modes.iter().find(|(id, _)| id == args[0]) else {
                    writeln!(
                        out,
                        "房间 {} 未提供模式「{}」",
                        room.name,
                        args[0].escape_debug()
                    )?;
                    continue;
                };
                if command != "fire" {
                    lookup(&mut out, mode, command, args.get(1).copied())?;
                    continue;
                }
                // 只移除动作标识后的一个分隔符。表达式内的空白也影响错误位置。
                let (_, expression) = word(rest);
                Request::Submit {
                    action: id.clone(),
                    payload: serde_json::to_value(Formula {
                        expression: expression.into(),
                    })?,
                }
            }
            ("help", []) => {
                writeln!(out, "{HELP}")?;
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
            &request,
            exchange(&request)?,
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
    modes: Vec<(String, Presentation)>,
}

impl Joined {
    fn new(name: String, actions: Vec<Offer>) -> io::Result<Self> {
        check_text(&name)?;
        let mut modes = Vec::new();
        let mut ids = HashSet::new();
        for offer in actions {
            if !ids.insert(offer.id.clone()) {
                return Err(invalid("房间声明了重复的动作标识"));
            }
            if offer.input != INPUT || offer.output != OUTPUT {
                continue;
            }
            check_text(&offer.id)?;
            if offer.id.is_empty() || offer.id.contains(char::is_whitespace) {
                return Err(invalid("绘图动作标识为空或含空白字符"));
            }
            // Serde 的结构体默认也接受按字段顺序排列的数组。
            if !offer.meta.is_object() {
                return Err(invalid("绘图动作元数据应为对象"));
            }
            let mode: Presentation = serde_json::from_value(offer.meta)
                .map_err(|_| invalid("绘图动作元数据格式有误"))?;
            check_text(&mode.title)?;
            for symbol in &mode.symbols {
                check_text(&symbol.text)?;
                check_text(&symbol.usage)?;
                check_text(&symbol.description)?;
            }
            modes.push((offer.id, mode));
        }
        Ok(Self { name, modes })
    }

    fn list(&self, out: &mut impl Write) -> io::Result<()> {
        writeln!(out, "房间 {} 的可用模式", self.name)?;
        for (id, mode) in &self.modes {
            writeln!(out, "  {id}  {}", mode.title)?;
        }
        Ok(())
    }
}

fn lookup(
    out: &mut impl Write,
    mode: &Presentation,
    command: &str,
    term: Option<&str>,
) -> io::Result<()> {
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

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn check_text(text: &str) -> io::Result<()> {
    if text.contains(char::is_control) || text.contains(['\u{2028}', '\u{2029}']) {
        return Err(invalid("房间应答文本含控制字符或换行符"));
    }
    Ok(())
}

fn show(
    out: &mut impl Write,
    current: &mut Option<Joined>,
    request: &Request,
    reply: Reply,
    all: bool,
) -> io::Result<()> {
    match (request, reply) {
        (Request::Rooms, Reply::Rooms { rooms }) => {
            for room in &rooms {
                check_text(room)?;
            }
            writeln!(out, "可加入房间  {}", rooms.join("  "))
        }
        (
            Request::Join { room: expected },
            Reply::Joined {
                room,
                actions,
                streams,
            },
        ) if &room == expected => {
            if !streams.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "同步绘图终端不支持房间主动推送的更新流",
                ));
            }
            let joined = Joined::new(room, actions)?;
            joined.list(out)?;
            *current = Some(joined);
            Ok(())
        }
        (_, Reply::Rejected { reason }) => {
            check_text(&reason)?;
            writeln!(out, "拒绝  {reason}")
        }
        (
            Request::Submit {
                action: expected, ..
            },
            Reply::Accepted {
                room,
                id,
                action,
                payload,
            },
        ) if &action == expected && current.as_ref().is_some_and(|r| r.name == room) => {
            if !payload.is_object() {
                return Err(invalid("绘图动作返回的曲线应为对象"));
            }
            let Curve { events, stop, .. } = serde_json::from_value(payload)
                .map_err(|_| invalid("绘图动作返回的曲线格式有误"))?;
            check_text(&stop)?;
            let count = events
                .iter()
                .filter(|e| matches!(e, Event::Point { .. }))
                .count();
            writeln!(out, "轨迹 {room}#{id}  {action}  {count} 点  {stop}")?;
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
            Ok(())
        }
        _ => Err(invalid("房间应答与当前请求不匹配")),
    }
}
