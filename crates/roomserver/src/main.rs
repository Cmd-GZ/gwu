use std::{env, fs, io, path::Path, process::ExitCode};

use gwu_roomserver::serve;

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => {
            println!(
                "Graphwar Universe | RoomServer v{}",
                env!("CARGO_PKG_VERSION")
            );
            Ok(())
        }
        [command] if command == "stdio" => serve(io::stdin().lock(), io::stdout().lock(), "[]"),
        [command, flag, path] if command == "stdio" && flag == "--pack" => {
            let pack = fs::read_to_string(path)
                .map_err(|e| format!("无法读取函数包「{}」，{e}", Path::new(path).display()))?;
            serve(io::stdin().lock(), io::stdout().lock(), &pack)
        }
        _ => Err("用法为 gwu-roomserver [stdio [--pack 文件]]".into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
