use gwu_expressions::{EvalError, Ruleset};
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;
use std::path::Path;

const POINT: Point = Point { x: 2., y: 3. };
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
fn prefix_call_and_postfix_bind_at_different_levels() -> Result {
    let lab = load();
    let pipelines = lab.bind(&Ruleset::only(&["lab", "left"]), POINT)?;
    // 这三种分组都得到 64，必须核对实际的函数应用顺序。
    for (source, expected) in [
        (
            "abs x²^y",
            "@real.x/0 @lab.square/1 @lab.abs/1 @lab.y/0 @real.pow/2",
        ),
        (
            "abs -x²^y",
            "@real.x/0 @lab.square/1 @lab.y/0 @real.pow/2 @real.neg/1 @lab.abs/1",
        ),
        (
            "abs (-x)²^y",
            "@real.x/0 @real.neg/1 @lab.abs/1 @lab.square/1 @lab.y/0 @real.pow/2",
        ),
    ] {
        let answer = pipelines.evaluate("lab", source)?;
        assert_eq!(answer.postfix, expected, "{source}");
        assert_eq!(answer.value, 64., "{source}");
    }
    for (source, expected) in [
        ("x--y**2", 11.),
        ("x<(y<x)", 0.),
        ("blend(x<y,y<x,.25)+⌊|.5-y|⌋", 2.75),
        ("\u{0085}.5x\u{2028}+\u{2029}1.\u{3000}", 2.),
    ] {
        assert_eq!(
            pipelines.evaluate("lab", source)?.value,
            expected,
            "{source:?}"
        );
    }
    assert_eq!(pipelines.evaluate("left", "2**3^2")?.value, 64.);
    assert_eq!(pipelines.evaluate("lab", "2**3^2")?.value, 512.);
    Ok(())
}

#[test]
fn invalid_operands_arguments_and_delimiters_report_the_offending_character() -> Result {
    let lab = load();
    let pipelines = lab.bind(&Ruleset::only(&["lab"]), POINT)?;
    for (source, position) in [
        ("2sin_2(x)", 2),
        ("x𝒙", 1),
        ("x.5", 2),
        ("3***x", 4),
        ("x<y²+1<x", 7),
        ("abs(1,2)", 6),
        ("pow(2,avg(x),y)", 12),
        ("lerp(x,y,.5,2)", 12),
        ("⌊|x⌋|", 4),
        ("|⌊x|⌋", 4),
    ] {
        let error = pipelines.evaluate("lab", source).unwrap_err();
        assert!(
            matches!(&error, EvalError::Parse(msg) if msg.starts_with(&format!("第 {position} 个字符处"))),
            "{source:?} {error}"
        );
    }
    Ok(())
}

// 解释执行的调试构建较慢，在 release 下穷举扩展词表中的两两组合。
#[cfg(not(debug_assertions))]
#[test]
fn every_pair_of_infix_spellings_groups_by_precedence_then_associativity() -> Result {
    let lab = load();
    let pipelines = lab.bind(&Ruleset::only(&["lab"]), POINT)?;
    let operators = [
        ("<", 10, "@lab.lt/2"),
        ("+", 20, "@real.add/2"),
        ("-", 20, "@real.sub/2"),
        ("⊕", 30, "@lab.mean/2"),
        ("*", 40, "@real.mul/2"),
        ("/", 40, "@real.div/2"),
        ("", 40, "@real.mul/2"),
        ("^", 80, "@real.pow/2"),
        ("**", 80, "@real.pow/2"),
    ];
    for (a, p, first) in operators {
        for (b, q, second) in operators {
            if a == "<" && b == "<" {
                continue;
            }
            let source = format!("4{a}(2){b}(3)");
            let expected = if p > q || (p == q && p != 80) {
                format!("#4 #2 {first} #3 {second}")
            } else {
                format!("#4 #2 #3 {second} {first}")
            };
            let answer = pipelines
                .evaluate("lab", &source)
                .unwrap_or_else(|e| panic!("{source}: {e}"));
            assert_eq!(answer.postfix, expected, "{source}");
        }
    }
    Ok(())
}
