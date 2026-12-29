//! cargo run --release --locked --example practice -- '0.25x' '0.25x'
use gwu_complex_fields::{Complex64, Trajectory};
use gwu_framework::Ruleset;
use gwu_roomserver::practice::{Arena, ORIGIN, trace_batched};
use gwu_wasm_expressions::{Lab, Point, Sampler};
use gwu_wasm_host::Cache;
use std::{cell::Cell, path::Path, time::Instant};

// 公式只绑定一次。练习场可以按曲线形状继续要求计算额外的点。
fn trace(origin: Point, f: &Sampler<'_>) -> Result<(Trajectory, usize), String> {
    let batches = Cell::new(0);
    let path = trace_batched(Complex64::new(origin.x, origin.y), |xs| {
        let points: Vec<_> = xs.iter().map(|&x| Point { x, y: origin.y }).collect();
        batches.set(batches.get() + 1);
        f.sample(&points)
    })?;
    Ok((path, batches.get()))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lab = Lab::load_with_sampler(root, None, &mut Cache::new(), trace)?;
    let origin = Point {
        x: ORIGIN.re,
        y: ORIGIN.im,
    };
    let mut room = lab.open(&Ruleset::only(&["normal"]), origin)?;
    let mut arena = Arena::default();
    let mut formulas: Vec<_> = std::env::args().skip(1).collect();
    if formulas.is_empty() {
        formulas = vec![String::from("0.25x"); 7];
        formulas.push(arena.plot().examples[0].clone());
        formulas.push("(1+(2.718281828)^(-99(x-1.5)))^(-1)".into());
    }
    for formula in formulas {
        let start = Instant::now();
        let receipt = room.submit("normal", &formula)?;
        let (mut path, batches) = receipt.result.value;
        let before = path.samples.len();
        let (effects, end) = arena.resolve(&mut path);
        let reason = end
            .map(String::from)
            .unwrap_or_else(|| format!("{:?}", path.stop));
        println!(
            "#{} {formula}　{batches} 次取样请求，{before} → {} 点，{reason}，{:.2?}",
            receipt.id,
            path.samples.len(),
            start.elapsed()
        );
        for effect in effects {
            println!("  {effect:?}");
        }
    }
    Ok(())
}
