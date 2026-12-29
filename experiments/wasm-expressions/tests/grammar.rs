use gwu_expressions::{EvalError, Position, Ruleset};
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;
use std::path::Path;

const POINT: Point = Point { x: 2., y: 3. };
type Result = std::result::Result<(), Box<dyn std::error::Error>>;

#[test]
fn restrictions_can_distinguish_notations_with_the_same_spelling() -> Result {
    let lab = load();
    let mut rules = Ruleset::only(&["lab"]);
    let mut pipelines = lab.bind(&rules, POINT)?;
    for (position, accepted, rejected) in [
        (Position::Prefix, "abs(-x)", "abs -x"),
        (Position::Call, "abs -x", "abs(-x)"),
    ] {
        rules.modes[0].disabled_forms = vec![("abs".into(), position)];
        pipelines.configure(&rules)?;
        assert_eq!(pipelines.evaluate("lab", accepted)?.value, 2.);
        assert_eq!(pipelines.evaluate("lab", "|-x|")?.value, 2.);
        assert!(matches!(
            pipelines.evaluate("lab", rejected),
            Err(EvalError::Parse(_))
        ));
        let forms: Vec<_> = pipelines
            .modes()
            .next()
            .unwrap()
            .symbols
            .iter()
            .filter(|s| s.text == "abs")
            .collect();
        assert_eq!(forms.len(), 1);
        assert_ne!(forms[0].fixity.as_ref().unwrap().position(), position);
    }
    rules.modes[0].disabled_forms = vec![("-".into(), Position::Infix)];
    pipelines.configure(&rules)?;
    assert!(pipelines.evaluate("lab", "x-y").is_err());
    assert_eq!(pipelines.evaluate("lab", "-x")?.value, -2.);
    rules.modes[0].disabled_forms = vec![("-".into(), Position::Postfix)];
    assert!(pipelines.configure(&rules).is_err());
    assert!(pipelines.evaluate("lab", "x-y").is_err());
    Ok(())
}

fn load() -> Lab {
    Lab::load(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        None,
        &mut Cache::new(),
    )
    .expect("请运行 ./build-guests.sh，不能跳过真实模块")
}

#[test]
fn one_parser_handles_different_groups_and_a_new_three_argument_function() -> Result {
    let lab = load();
    let pipelines = lab.bind(&lab.all_modes(), POINT)?;
    let right = pipelines.evaluate("normal", "2^3^2")?;
    assert_eq!(right.postfix, "#2 #3 #2 @real.pow/2 @real.pow/2");
    assert_eq!(right.value, 512.);
    let left = pipelines.evaluate("left", "2^3^2")?;
    assert_eq!(left.postfix, "#2 #3 @real.pow/2 #2 @real.pow/2");
    assert_eq!(left.value, 64.);
    assert!(matches!(
        pipelines.evaluate("normal", "blend(2,6,.25)"),
        Err(EvalError::Parse(_))
    ));
    let signed = pipelines.evaluate("lab", "-x-y")?;
    assert_eq!(signed.postfix, "@real.x/0 @real.neg/1 @lab.y/0 @real.sub/2");
    assert_eq!(signed.value, -5.);
    for (input, expected) in [
        ("blend(2,6,.25)", 3.),
        ("lerp(x,y,1)", 3.),
        ("1⊕5", 3.),
        ("avg(2,6)", 4.),
        ("1+2⊕4*2", 6.),
        ("-x²", -4.),
        ("x²²", 16.),
        ("2**3**2", 512.),
        ("pow(2,3^2)", 512.),
        ("abs(-2)", 2.),
        ("abs -2", 2.),
        ("|-3|", 3.),
        ("||-2||", 2.),
        ("⌊-2.3⌋", -3.),
        ("⌊|-2.3|⌋", 2.),
        ("x<y", 1.),
        ("(1<2)<3", 1.),
        ("-2^2", -4.),
        ("2^-2^2", 0.0625),
        ("10-3-2", 5.),
        ("6/2x", 6.),
        ("2(x+1)(x-1)", 6.),
        ("2sin(pi/2)cos(0)", 2.),
    ] {
        assert_eq!(pipelines.evaluate("lab", input)?.value, expected, "{input}");
    }
    Ok(())
}

#[test]
fn effective_grammar_controls_hints_parsing_and_evaluation_for_each_binding() -> Result {
    let lab = load();
    let unrestricted = Ruleset::only(&["lab"]);
    let mut a = lab.bind(&unrestricted, POINT)?;
    let b = lab.bind(&unrestricted, POINT)?;
    let mut limited = unrestricted.clone();
    limited.modes[0].disabled_symbols = ["lerp", "^", "*"].map(String::from).into();
    a.configure(&limited)?;
    let symbols = a.modes().next().unwrap().symbols;
    for (name, allowed) in [
        ("lerp", false),
        ("blend", true),
        ("^", false),
        ("**", true),
        ("*", false),
    ] {
        assert_eq!(symbols.iter().any(|s| s.text == name), allowed, "{name}");
    }
    for source in ["lerp(2,6,.25)", "2^3", "2*x", "2x"] {
        assert!(
            matches!(a.evaluate("lab", source), Err(EvalError::Parse(_))),
            "{source}"
        );
        assert!(b.evaluate("lab", source).is_ok());
    }
    assert_eq!(a.evaluate("lab", "blend(2,6,.25)")?.value, 3.);
    assert_eq!(a.evaluate("lab", "2**3")?.value, 8.);
    limited.modes[0].disabled_functions = ["lab.blend", "real.pow", "real.sub", "lab.abs"]
        .map(String::from)
        .into();
    a.configure(&limited)?;
    for source in [
        "blend(2,6,.25)",
        "lerp(2,6,.25)",
        "2^3",
        "2**3",
        "pow(2,3)",
        "x-y",
        "abs(x)",
        "abs x",
        "|x|",
    ] {
        assert!(
            matches!(a.evaluate("lab", source), Err(EvalError::Parse(_))),
            "{source}"
        );
    }
    assert_eq!(a.evaluate("lab", "-x")?.value, -2.);
    assert_eq!(
        a.modes()
            .next()
            .unwrap()
            .symbols
            .iter()
            .filter(|s| s.text == "-")
            .count(),
        1
    );
    limited.modes[0].disabled_symbols.push("bad".into());
    assert!(a.configure(&limited).is_err());
    assert!(a.evaluate("lab", "pow(2,3)").is_err());
    assert_eq!(b.evaluate("lab", "pow(2,3)")?.value, 8.);
    a.configure(&unrestricted)?;
    assert_eq!(a.evaluate("lab", "pow(2,3)")?.value, 8.);
    Ok(())
}

#[test]
fn errors_preserve_the_stage_and_character_offsets() -> Result {
    let lab = load();
    let pipelines = lab.bind(&Ruleset::only(&["lab"]), POINT)?;
    for (text, position) in [
        ("", 1),
        ("x^", 3),
        ("1 2", 3),
        ("1..2", 3),
        ("sin2x", 1),
        ("⌊x", 3),
        ("|x||y|", 4),
        ("1<2<3", 4),
        ("x^(2^)", 6),
        ("blend(2,3)", 10),
        ("blend(2,,4)", 9),
        ("⌊x⌋+　@", 6),
        ("2(x+1)　@", 8),
        ("x+\n\t@", 5),
    ] {
        let error = pipelines.evaluate("lab", text).unwrap_err();
        assert!(
            matches!(error,EvalError::Parse(ref message) if message.starts_with(&format!("第 {position} 个字符处"))),
            "{text:?} {error}"
        );
    }
    for text in [
        "1/0",
        "1/(1/0)",
        "0^-1",
        "(-1)^.5",
        "(0^-1)^0",
        "10^400",
        "(exp(999)-exp(999))^-1",
    ] {
        assert!(
            matches!(
                pipelines.evaluate("lab", text),
                Err(EvalError::Evaluation(_))
            ),
            "{text}"
        );
    }
    let too_long = format!("{}⌊x⌋", " ".repeat(255));
    assert!(
        matches!(pipelines.evaluate("lab",&too_long),Err(EvalError::Parse(message)) if message.starts_with("第 256 个字符"))
    );
    assert_eq!(
        pipelines
            .evaluate("lab", &format!("{}x", "-".repeat(255)))?
            .value,
        -2.
    );
    assert_eq!(
        pipelines
            .evaluate("lab", &format!("{}x{}", "(".repeat(127), ")".repeat(127)))?
            .value,
        2.
    );
    Ok(())
}

#[test]
fn steep_curves_keep_finite_reciprocals_without_special_cases_in_the_parser() -> Result {
    let lab = load();
    for (x, expected) in [(-19., 0.), (1.5, 0.5), (1.51, 0.729087922), (25., 1.)] {
        let pipelines = lab.bind(&Ruleset::only(&["normal"]), Point { x, y: 0. })?;
        for text in [
            "(1+(2.718281828)^(-99(x-1.5)))^(-1)",
            "(1+e^(-99(x-1.5)))^-1",
            "1/(1+exp(-99(x-1.5)))",
        ] {
            let actual = pipelines.evaluate("normal", text)?.value;
            assert!((actual - expected).abs() < 1e-8, "{text}, x={x}, {actual}");
        }
    }
    let pipelines = lab.bind(&lab.all_modes(), POINT)?;
    for (text, expected) in [
        ("(10^400)^(-0.001)", 10f64.powf(-0.4)),
        ("(exp(-1000))^(-0.001)", std::f64::consts::E),
        ("(2^2000)/(2^1999)", 2.),
        ("(-2)^2001 * 2^(-2000)", -2.),
        (
            "(exp(1000)-exp(999))/exp(1000)",
            1. - 1. / std::f64::consts::E,
        ),
        ("0^exp(-1000)", 0.),
        ("exp(-exp(2000))", 0.),
    ] {
        assert!(
            (pipelines.evaluate("normal", text)?.value - expected).abs() < 1e-12,
            "{text}"
        );
    }
    Ok(())
}
