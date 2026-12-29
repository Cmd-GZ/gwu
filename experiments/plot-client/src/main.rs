use std::env;
use std::io::{self, IsTerminal};
use std::process::{Command, ExitCode};

use gwu_client::{HELP, Options, run};

fn launch() -> io::Result<()> {
    let mut server =
        env::current_exe()?.with_file_name(format!("gwu-local{}", env::consts::EXE_SUFFIX));
    let mut options = Options {
        interactive: io::stdin().is_terminal() && io::stdout().is_terminal(),
        all_points: false,
    };
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--all-points") => options.all_points = true,
            Some("--server") => {
                let path = args
                    .next()
                    .ok_or_else(|| io::Error::other("--server 后需要可执行文件路径"))?;
                // 即使传入单个文件名，也只启动检查过的那个文件。
                server = std::path::absolute(path)?;
            }
            Some("--") => break,
            Some("--help" | "-h") => {
                println!(
                    "gwu-client [--all-points] [--server 路径] [-- 房间端参数…]\n\n默认每段显示至多五个点。--all-points 显示全部采样点。\n\n{HELP}"
                );
                return Ok(());
            }
            _ => {
                return Err(io::Error::other(
                    "未知参数，运行 gwu-client --help 查看用法",
                ));
            }
        }
    }
    if !server.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "找不到房间进程「{}」，请先运行 cargo build --manifest-path experiments/Cargo.toml -p gwu-local 或指定 --server 路径",
                server.display()
            ),
        ));
    }
    run(
        Command::new(server).arg("stdio").args(args),
        io::stdin().lock(),
        io::stdout().lock(),
        options,
    )
}

fn main() -> ExitCode {
    match launch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("客户端退出，{error}");
            ExitCode::FAILURE
        }
    }
}
