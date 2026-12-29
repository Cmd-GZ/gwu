use std::{env, process::ExitCode};

use gwu_complex_fields::Complex64;
use gwu_framework::{Ruleset, SubmitError};
use gwu_roomserver::{LocalRoom, both_fields, complex_core, complex_defaults, modules};

fn modes(room: &LocalRoom<'_>) -> String {
    room.modes()
        .map(|mode| mode.id)
        .collect::<Vec<_>>()
        .join(", ")
}

fn rules_demo() -> Result<(), String> {
    let registry = modules()?;
    let core = complex_core();
    let defaults = complex_defaults();
    let both = both_fields();
    let mut first = registry.open(&core, &defaults, &both, Complex64::ZERO)?;
    let mut second = registry.open(&core, &defaults, &both, Complex64::ZERO)?;
    println!("首局   甲 [{}]   乙 [{}]", modes(&first), modes(&second));
    first.start_round(&Ruleset::only(&["map"]))?;
    println!("换局   甲 [{}]   乙 [{}]", modes(&first), modes(&second));

    match first.submit("velocity", "i") {
        Err(reason @ SubmitError::Unavailable(_)) => println!("甲 velocity i   拒绝，{reason}"),
        Err(other) => return Err(other.to_string()),
        Ok(_) => return Err("甲房间错误地接受了已禁用的速度场".into()),
    }
    for (name, room, mode) in [("甲", &mut first, "map"), ("乙", &mut second, "velocity")] {
        let shot = room.submit(mode, "i").map_err(|e| e.to_string())?;
        let end = shot.result.samples.last().ok_or("未返回采样点")?;
        println!(
            "{name} {mode} i   #{}   t={}   ({}, {})   {:?}",
            shot.id, end.t, end.position.re, end.position.im, shot.result.stop,
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let result = match args.as_slice() {
        [] => {
            println!(
                "Graphwar Universe | RoomServer v{}",
                env!("CARGO_PKG_VERSION")
            );
            Ok(())
        }
        [command] if command == "rules" => rules_demo(),
        _ => Err("用法为 gwu-roomserver [rules]".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
