//! 运行真正的本地进程。写入一次向量，保持输入管道开放，检查主动更新。
use std::io::{BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use gwu_protocol::{Reply, Request, receive, send};
use serde_json::json;

fn program() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gwu-wasm-room"));
    cmd.current_dir(env!("CARGO_MANIFEST_DIR"));
    cmd
}

#[test]
fn a_timed_program_needs_a_clock_even_before_the_first_request() {
    let output = program().args(["stdio", ".", "lab"]).output().unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let reason = String::from_utf8_lossy(&output.stderr);
    assert!(reason.contains("定时任务") && reason.contains("毫秒数"));
}

#[test]
fn a_closed_lock_sink_is_a_reported_io_error() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = program()
        .args(["lock", "."])
        .stdout(writer)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("写入标准输出失败"));
}

#[test]
fn the_process_sends_updates_without_polling_and_exits_on_eof() {
    let mut child = program()
        .args(["stdio", ".", "lab", "20"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = mpsc::channel();
    let reader = thread::spawn(move || {
        while let Some(message) = receive::<Reply>(&mut output).unwrap() {
            if tx.send(message).is_err() {
                break;
            }
        }
    });

    let deadline = Instant::now() + Duration::from_secs(15);
    let next = || {
        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("房间未按时发送消息")
    };
    send(&mut input, &Request::Join { room: "lab".into() }).unwrap();
    assert!(matches!(next(), Reply::Joined {room, ..} if room=="lab"));
    // 读线程正在丢弃超长输入，暂不发送换行。房间仍须独立推进。
    input
        .write_all(&vec![b' '; gwu_roomserver::MAX_REQUEST_BYTES + 1024])
        .unwrap();
    assert!(matches!(next(), Reply::Update { .. }));
    input.write_all(b"\n").unwrap();
    loop {
        match next() {
            Reply::Update { .. } => continue,
            Reply::Rejected { reason } if reason.contains("超过") => break,
            other => panic!("超长输入未正确拒绝 {other:?}"),
        }
    }
    send(
        &mut input,
        &Request::Submit {
            action: "set".into(),
            payload: json!([2, 3]),
        },
    )
    .unwrap();
    loop {
        match next() {
            Reply::Accepted { id: 1, .. } => break,
            Reply::Update { .. } => continue,
            other => panic!("意外回复 {other:?}"),
        }
    }
    let mut last_tick = None;
    for expected in [[-3, 2], [-2, -3], [3, -2]] {
        let Reply::Update {
            stream,
            tick,
            payload,
            ..
        } = next()
        else {
            panic!("缺少主动更新")
        };
        if let Some(previous) = last_tick {
            assert_eq!(tick, previous + 1);
        }
        last_tick = Some(tick);
        assert_eq!(stream, "position");
        assert_eq!(payload, json!(expected));
    }
    drop(input);
    // 允许管道中已有额外一拍，关闭输入后不能继续无限推进。
    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("读取 EOF 后宿主没有退出");
        };
        if matches!(
            rx.recv_timeout(remaining),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ) {
            break;
        }
    }
    reader.join().unwrap();
    assert!(child.wait().unwrap().success());
}
