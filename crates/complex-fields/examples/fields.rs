//! 路线图第二步。把同一份表达式分别解释为复平面映射与速度场。

use std::{env, process::ExitCode};

use gwu_complex_fields::{Complex64, STEPS, Stop, Trajectory, displacement, parse, velocity};

fn coordinate(text: &str) -> Result<f64, String> {
    text.parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| format!("发射点坐标必须是有限实数，收到「{text}」"))
}

fn show(mode: &str, trace: &Trajectory) {
    let reason = match trace.stop {
        Stop::ParameterLimit => "到达 t = 1",
        Stop::NonFinite => "遇到非有限值，停止采样",
        Stop::StepMismatch => "整步与两个半步偏差过大，停止采样",
    };
    println!("{mode}   {} 个采样点，{reason}", trace.samples.len());
    for (index, sample) in trace.samples.iter().enumerate() {
        if index % (STEPS / 4) == 0 || index + 1 == trace.samples.len() {
            let z = sample.position;
            println!("  t = {:<9}  ({:?}, {:?})", sample.t, z.re, z.im);
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let (source, origin) = match args {
        [] => ("i", Complex64::ZERO),
        [text] => (text.as_str(), Complex64::ZERO),
        [text, x, y] => (
            text.as_str(),
            Complex64::new(coordinate(x)?, coordinate(y)?),
        ),
        _ => return Err("用法：fields [表达式 [x0 y0]]".into()),
    };

    let field = parse(source)?;
    let mapped = displacement(origin, &field);
    let integrated = velocity(origin, &field);

    println!("输入 {source}   发射点 ({:?}, {:?})", origin.re, origin.im);
    show("位移场 z", &mapped);
    show("速度场 z'", &integrated);
    if mapped.stop != Stop::ParameterLimit || integrated.stop != Stop::ParameterLimit {
        return Err("有轨迹未到达终点，已保留此前通过检查的采样点".into());
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[test]
fn invalid_coordinates_are_rejected() {
    for value in ["NaN", "inf", "-inf", "1e400", "i"] {
        assert!(coordinate(value).is_err());
    }
}
