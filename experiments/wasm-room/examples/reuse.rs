//! 比较代码缓存、整份绑定与实际调用。测量不作为正确性阈值。
use std::path::Path;
use std::time::Instant;

use gwu_framework::Ruleset;
use gwu_protocol::{Reply, Request};
use gwu_wasm_host::Cache;
use gwu_wasm_room::Bundle;
use serde_json::json;

#[path = "../support/demo.rs"]
mod demo;
#[path = "../support/shift.rs"]
mod shift;
use demo::{Directory, ROOT};

const N: usize = 11;
const LABELS: [&str; 16] = [
    "冷装配并开房",
    "同代码重新装配并开房",
    "复用绑定直接开房",
    "只更新权限",
    "更换一份任务代码并开房",
    "提交向量（C）",
    "提交命令（Haskell → C）",
    "推进一拍（C）",
    "回收旧任务",
    "回收余下代码",
    "冷装配带私有依赖的房间",
    "从导出目录冷装配同一房间",
    "复用私有绑定直接开房",
    "平移两轴均为零（1 次客体调用）",
    "平移一轴（3 次客体调用）",
    "平移两轴（5 次客体调用）",
];

fn main() -> Result<(), String> {
    let original = Path::new(ROOT);
    let other = Directory::copy();
    let mut catalog = other.read("catalog.json");
    demo::select_default(&mut catalog, "motion", "back");
    other.write("catalog.json", &catalog);

    let branch = shift::sample();
    let portable = branch.0.join("portable");
    let lock = portable.join("room.lock.json");
    let mut setup = Cache::new();
    Bundle::load(&branch.0, None, &mut setup)?.export(&branch.0, &portable, &mut setup)?;
    drop(setup);

    let mut times = LABELS.map(|_| Vec::with_capacity(N));
    let mut sizes = [(0, 0); LABELS.len()];
    for _ in 0..N {
        let mut cache = Cache::new();
        let mut take = |case: usize, started: Instant, cache: &Cache| {
            times[case].push(started.elapsed());
            sizes[case] = (cache.len(), cache.source_bytes());
        };
        let start = Instant::now();
        let bundle = Bundle::load(original, None, &mut cache)?;
        let cold = bundle.open("first")?;
        take(0, start, &cache);

        let start = Instant::now();
        let reloaded = Bundle::load(original, None, &mut cache)?;
        let warm = reloaded.open("second")?;
        take(1, start, &cache);
        assert_eq!(bundle.snapshot(), reloaded.snapshot());

        let start = Instant::now();
        let mut session = bundle.open("third")?;
        take(2, start, &cache);
        assert_eq!((cold.room().clock(), warm.room().clock()), (0, 0));

        let rules = Ruleset::only(&["set"]);
        let start = Instant::now();
        session.set_rules(&rules)?;
        take(3, start, &cache);
        session.set_rules(&Ruleset::only(&["set", "run"]))?;
        assert_eq!(cache.len(), 3);

        let start = Instant::now();
        let changed = Bundle::load(&other.0, None, &mut cache)?;
        let swapped = changed.open("fourth")?;
        take(4, start, &cache);
        assert_eq!(cache.len(), 4);
        assert_eq!(swapped.room().state(), session.room().state());

        session.handle(Request::Join {
            room: "third".into(),
        })?;
        for (index, id, action, input, output) in [
            (5, 1, "set", json!([2, 3]), json!([2, 3])),
            (6, 2, "run", json!("/swap"), json!([3, 2])),
        ] {
            let request = Request::Submit {
                action: action.into(),
                payload: input,
            };
            let start = Instant::now();
            let receipt = session.handle(request)?;
            take(index, start, &cache);
            assert_eq!(
                receipt,
                Reply::Accepted {
                    id,
                    action: action.into(),
                    room: "third".into(),
                    payload: output
                }
            );
        }
        let start = Instant::now();
        let updates = session.tick()?;
        take(7, start, &cache);
        assert_eq!(updates.len(), 1);
        assert_eq!(session.room().state(), &json!([-2, 3]));

        drop((cold, warm, session, bundle, reloaded));
        let start = Instant::now();
        assert_eq!(cache.discard_unused(), 1);
        take(8, start, &cache);
        drop((swapped, changed));
        let start = Instant::now();
        assert_eq!(cache.discard_unused(), 3);
        take(9, start, &cache);

        let start = Instant::now();
        let branch_bundle = Bundle::load(&branch.0, None, &mut cache)?;
        let branch_room = branch_bundle.open("branch")?;
        take(10, start, &cache);
        let mut offline = Cache::new();
        let start = Instant::now();
        let restored = Bundle::load(&portable, Some(&lock), &mut offline)?;
        let cold_room = restored.open("branch")?;
        take(11, start, &offline);
        assert_eq!(branch_room.room().offers(), cold_room.room().offers());
        assert_eq!(cache.source_bytes(), offline.source_bytes());

        let start = Instant::now();
        let mut session = restored.open("branch")?;
        take(12, start, &offline);
        session.handle(Request::Join {
            room: "branch".into(),
        })?;
        for (index, x, y, expected) in
            [(13, 0, 0, [0, 0]), (14, 2, 0, [2, 0]), (15, 3, -4, [5, -4])]
        {
            let request = Request::Submit {
                action: "move".into(),
                payload: json!({"x":x, "y":y}),
            };
            let start = Instant::now();
            let reply = session.handle(request)?;
            take(index, start, &offline);
            assert!(matches!(reply,Reply::Accepted{payload,..} if payload==json!(expected)));
        }
    }
    println!("各阶段各测 {N} 次，报告中位数。每轮从空引擎代码缓存开始。");
    println!("阶段\t中位耗时\t缓存条目\t缓存原始字节");
    for ((label, mut samples), (count, bytes)) in LABELS.into_iter().zip(times).zip(sizes) {
        samples.sort_unstable();
        println!("{label}\t{:?}\t{count}\t{bytes}", samples[N / 2]);
    }
    Ok(())
}
