//! cargo run --release --locked --example sample
use std::path::Path;
use std::time::{Duration, Instant};

use gwu_framework::Ruleset;
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;

const FORMULA: &str = "1/(1+exp(-x))";
const PROGRAM: &str = "#1 #1 @coord_x/0 @negative/1 @exponential/1 @sum/2 @quotient/2";
const ROUNDS: usize = 5;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut cache = Cache::new();
    let scalar = Lab::load(root, None, &mut cache)?;
    let batch = Lab::load_samples(root, None, &mut cache)?;
    let compiled = cache.len();
    let wasm = std::fs::read(root.join("target/guests/real.wasm"))?;
    let evaluator = cache.bind(&wasm, "gwu_eval_postfix_v1")?;
    assert_eq!(cache.len(), compiled);
    let rules = Ruleset::only(&["normal"]);
    let points: Vec<_> = (-256..=256)
        .map(|i| Point {
            x: f64::from(i) / 32.,
            y: 0.,
        })
        .collect();
    let mut rooms = points
        .iter()
        .map(|&p| scalar.open(&rules, p))
        .collect::<Result<Vec<_>, _>>()?;
    let mut curve = batch.open(&rules, points.clone())?;
    let mut single_times = [Duration::ZERO; ROUNDS];
    let mut direct_times = [Duration::ZERO; ROUNDS];
    let mut batch_times = [Duration::ZERO; ROUNDS];

    for round in 0..ROUNDS {
        let mut answers = Vec::with_capacity(points.len());
        let start = Instant::now();
        for room in &mut rooms {
            answers.push(room.submit("normal", FORMULA)?.result);
        }
        single_times[round] = start.elapsed();

        let mut direct = Vec::with_capacity(points.len());
        let start = Instant::now();
        for p in &points {
            let input = format!("{:e} {:e} {PROGRAM}", p.x, p.y);
            let reply = evaluator.call_with_capacity(&input, 1, 32_768)?;
            direct.push(reply.parse::<f64>()?);
        }
        direct_times[round] = start.elapsed();

        let start = Instant::now();
        let samples = curve.submit("normal", FORMULA)?.result;
        batch_times[round] = start.elapsed();

        assert_eq!(samples.value.len(), points.len());
        for (i, point) in points.iter().enumerate() {
            let value = samples.value[i].expect("此曲线的每个采样点都应有限");
            let expected = 1. / (1. + (-point.x).exp());
            assert_eq!(answers[i].postfix, samples.postfix);
            assert!(
                (value - direct[i]).abs() < 1e-12,
                "固定后缀与批量结果不符，点 {i}"
            );
            assert!(
                (value - answers[i].value).abs() < 1e-12,
                "标量与批量结果不符，点 {i}"
            );
            assert!((value - expected).abs() < 1e-12, "采样值或顺序不符，点 {i}");
        }
    }

    single_times.sort_unstable();
    direct_times.sort_unstable();
    batch_times.sort_unstable();
    let n = points.len();
    println!("normal，{FORMULA}，x 从 -8 到 8，等距 {n} 点，逐点校验通过。");
    println!("整条曲线取 {ROUNDS} 轮耗时中位数，不含装配、开房、模块绑定和结果校验。");
    println!(
        "标量，{n} 个房间各提交一次，逐点解析和求值，{:.3?}",
        single_times[ROUNDS / 2]
    );
    println!(
        "手写固定后缀，逐点格式化坐标、调用 C 单点入口并读取数值，{:.3?}",
        direct_times[ROUNDS / 2]
    );
    println!(
        "批量，一个房间提交一次，解析一次并批量求值，{:.3?}",
        batch_times[ROUNDS / 2]
    );
    Ok(())
}
