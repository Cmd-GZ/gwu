//! 对照原生实函数与 Wasm 模块对同一份原文的数值和诊断。
use gwu_framework::{Ruleset, SubmitError};
use gwu_roomserver::parse_real;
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

#[test]
fn scalar_values_match_the_native_real_function() -> Result {
    let lab = load();
    let rules = Ruleset::only(&["normal"]);
    // 同时覆盖 sigmoid 的两端、拐点及其邻域。
    for x in [-8., 1.5, 1.51, 8.] {
        let wasm = lab.open(&rules, Point { x, y: 0. })?;
        for source in [
            "x^2/1",
            "(1+(2.718281828)^(-99(x-1.5)))^(-1)",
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
        ] {
            let expected = parse_real(source)?(x)
                .unwrap_or_else(|| panic!("Rust {source} 在 x={x} 应有有限值"));
            let actual = wasm.evaluate("normal", source)?.value;
            assert!(
                (actual - expected).abs() < 1e-12,
                "{source}, x={x}, Rust={expected}, Wasm={actual}"
            );
        }
    }
    Ok(())
}

#[test]
fn undefined_or_nonfinite_values_fail_during_evaluation() -> Result {
    let x = -8.;
    let lab = load();
    let wasm = lab.open(&Ruleset::only(&["normal"]), Point { x, y: 0. })?;
    for source in ["x^.5", "1/(x+8)", "(x+8)^-2", "exp(-99x)"] {
        assert_eq!(parse_real(source)?(x), None, "{source}");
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
    let lab = load();
    let wasm = lab.open(&Ruleset::only(&["normal"]), Point { x: 0., y: 0. })?;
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
        let native = parse_real(source)
            .err()
            .unwrap_or_else(|| panic!("Rust 意外接受 {source:?}"));
        let error = wasm.evaluate("normal", source).unwrap_err();
        let SubmitError::Parse(message) = error else {
            panic!("Wasm 应在解析阶段拒绝 {source:?}，实际为{error}");
        };
        for (parser, error) in [("Rust", native), ("Wasm", message)] {
            assert!(
                error.starts_with(&prefix),
                "{parser} {source:?} 应在{prefix}报错，实际为{error}"
            );
        }
    }
    Ok(())
}
