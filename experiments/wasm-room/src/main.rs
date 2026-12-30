//! 独立本地进程。目录、房间名和时钟由启动者选择，标准输入只承载客户端消息。
use std::{
    env,
    ffi::OsStr,
    io::{self, Write},
    path::Path,
    process::ExitCode,
    sync::mpsc,
    thread,
    time::Duration,
};

use gwu_protocol::send;
use gwu_roomserver::Incoming;
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;

const USAGE: &str = "用法为 gwu-wasm-room [--locked 文件] (check 目录 | lock 目录 [--output 文件] | export 目录 新目录 | stdio 目录 房间名 [每拍毫秒数])";

fn serve(bundle: &Bundle, room: &OsStr, interval: Option<&OsStr>) -> Result<(), String> {
    let mut session = bundle.open(room.to_str().ok_or("房间名需要 UTF-8")?)?;
    let mut output = io::stdout().lock();
    let Some(interval) = interval else {
        if session.room().has_tasks() {
            return Err("该房间有定时任务，请在房间名后提供正整数毫秒数".into());
        }
        return session
            .serve(io::stdin().lock(), output)
            .map_err(|e| e.to_string());
    };
    let ms = interval
        .to_str()
        .and_then(|n| n.parse::<u64>().ok())
        .filter(|n| *n > 0)
        .ok_or("每拍毫秒数需要正整数")?;
    // 只把阻塞读取移到辅助线程。房间、Wasm 及输出都留在同一线程。
    let (sender, requests) = mpsc::sync_channel(1);
    let reader = thread::Builder::new()
        .spawn(move || -> io::Result<()> {
            let mut input = io::stdin().lock();
            while let Some(request) = Incoming::read(&mut input)? {
                if sender.send(request).is_err() {
                    break;
                }
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    session.drive(Duration::from_millis(ms), &requests, |reply| {
        send(&mut output, &reply).map_err(|e| e.to_string())
    })?;
    reader
        .join()
        .map_err(|_| "读取线程异常退出")?
        .map_err(|e| e.to_string())
}

fn output(text: &str) -> Result<(), String> {
    let mut out = io::stdout().lock();
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|e| format!("写入标准输出失败，{e}"))
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let (lock, args) = match args.as_slice() {
        [flag, path, rest @ ..] if flag == "--locked" => (Some(Path::new(path)), rest),
        rest => (None, rest),
    };
    let [mode, root, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    let mut cache = Cache::new();
    let mut load = || Bundle::load(Path::new(root), lock, &mut cache);
    match (mode.to_str(), rest) {
        (Some("check"), []) => {
            load()?;
            output(&format!(
                "已校验整个房间，编译了 {} 份不同的 Wasm 代码\n",
                cache.len()
            ))?;
        }
        (Some("lock"), []) => output(load()?.snapshot())?,
        (Some("lock"), [flag, destination]) if flag == "--output" => {
            let target = Path::new(destination);
            let bundle = load()?;
            if let Some(input) = lock
                && let Ok(path) = target.canonicalize()
                && input.canonicalize().is_ok_and(|source| source == path)
            {
                return Err(format!("不能覆盖 --locked 输入文件 {}", target.display()));
            }
            bundle.save_lock(Path::new(root), target, &mut cache)?;
        }
        (Some("export"), [destination]) => {
            let target = Path::new(destination);
            load()?.export(Path::new(root), target, &mut cache)?;
            output(&format!(
                "已复核离线装配 {}\n",
                target.join("room.lock.json").display()
            ))?;
        }
        (Some("stdio"), [name]) => serve(&load()?, name, None)?,
        (Some("stdio"), [name, period]) => serve(&load()?, name, Some(period))?,
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "{error}");
            ExitCode::FAILURE
        }
    }
}
