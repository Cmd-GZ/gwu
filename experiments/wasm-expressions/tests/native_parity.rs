//! 让原生练习场和实际的 Haskell / C 客体分别处理同一份原文。
use gwu_complex_fields::{Complex64, Stop};
use gwu_framework::{Core, Defaults, Mode, Ruleset, SubmitError};
use gwu_roomserver::{LocalRoom, Modules, modules};
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;
use std::path::Path;

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

fn load() -> Lab {
    Lab::load(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        None,
        &mut Cache::new(),
    )
    .expect("请运行 ./build-guests.sh，不能跳过真实模块")
}

fn practice(modules: &Modules, x: f64) -> LocalRoom<'_> {
    modules
        .open(
            &Core {
                id: "practice".into(),
                modes: vec![Mode::new("normal", "普通实函数", "range")],
            },
            &Defaults {
                parser: Some("practice".into()),
                packs: vec![],
            },
            &Ruleset::only(&["normal"]),
            Complex64::new(x, 0.),
        )
        .unwrap()
}

#[test]
fn wasm_differences_match_unclipped_practice_trajectories() -> Result {
    let modules = modules()?;
    let lab = load();
    let rules = Ruleset::only(&["normal"]);
    let end = lab.open(&rules, Point { x: 25., y: 0. })?;
    let sigmoid = "(1+(2.718281828)^(-99(x-1.5)))^(-1)";
    let cases: &[(f64, &[&str])] = &[
        // x² 从 24.75 起飞时只上升 12.4375，末点不会被上边界裁掉。
        (24.75, &["x^2/1"]),
        (1.5, &[sigmoid]),
        (1.51, &[sigmoid]),
        (
            -19.,
            &[
                sigmoid,
                "2 (x+1)(x-2)/128",
                "2pix/32",
                "ex/16",
                "xexp(0)/8",
                "x(x-2)^2/4096",
                "1/4x",
                ".125x - x/16 - x/32",
                "(x/25)^2^3",
                "((x/25)^2)^3",
                "-x^2/64",
                "(-x)^2/64",
                "2^-2^2x",
                "2sin(pi x/9)cos(x/4) + exp(x/25)/e",
                "0.2*x - 6.2*sin(0.115*(x + 19))",
            ],
        ),
    ];
    for &(x, sources) in cases {
        let native = practice(&modules, x);
        let start = lab.open(&rules, Point { x, y: 0. })?;
        for &source in sources {
            let path = native.evaluate("normal", source)?;
            assert_eq!(path.stop, Stop::ParameterLimit, "{source}, x₀={x}");
            // 裁边同样返回 ParameterLimit，必须核实末点确实到达了右边界。
            let last = path.samples.last().unwrap();
            assert_eq!(last.position.re, 25., "{source}, x₀={x}");
            let dy =
                end.evaluate("normal", source)?.value - start.evaluate("normal", source)?.value;
            let actual = last.position.im;
            assert!(
                (actual - dy).abs() < 1e-12,
                "{source}, x₀={x}, Rust={actual}, Wasm={dy}"
            );
        }
    }
    Ok(())
}

#[test]
fn invalid_launch_values_stop_the_trace_and_fail_point_evaluation() -> Result {
    let modules = modules()?;
    let native = practice(&modules, -19.);
    let lab = load();
    let wasm = lab.open(&Ruleset::only(&["normal"]), Point { x: -19., y: 0. })?;
    for source in ["x^.5", "1/(x+19)", "(x+19)^-2", "exp(-99x)"] {
        let path = native.evaluate("normal", source)?;
        assert_eq!(path.stop, Stop::NonFinite, "{source}");
        assert!(path.samples.is_empty(), "{source}");
        let error = wasm.evaluate("normal", source).unwrap_err();
        assert!(
            matches!(error, SubmitError::Evaluation(_)),
            "{source} {error}"
        );
    }
    Ok(())
}

#[test]
fn both_parsers_mark_the_same_character_in_the_original_input() -> Result {
    let modules = modules()?;
    let native = practice(&modules, -19.);
    let lab = load();
    let wasm = lab.open(&Ruleset::only(&["normal"]), Point { x: -19., y: 0. })?;
    for (source, position) in [
        ("x^-", 4),
        ("x^　)", 4),
        ("(x+3", 5),
        ("cos(x))", 7),
        ("x/ /2", 4),
        ("2sin x", 6),
        ("2exp()", 6),
        ("tan(x)", 1),
        ("0.2.5x", 4),
        ("(x) 2", 5),
        ("　2(x-1)\n　@", 10),
        ("sin(x,2)", 6),
    ] {
        let prefix = format!("第 {position} 个字符处");
        for (parser, error) in [
            ("Rust", native.evaluate("normal", source).unwrap_err()),
            ("Wasm", wasm.evaluate("normal", source).unwrap_err()),
        ] {
            assert!(
                matches!(&error, SubmitError::Parse(msg) if msg.starts_with(&prefix)),
                "{parser} {source:?} 应在{prefix}报错，实际为{error}"
            );
        }
    }
    Ok(())
}
