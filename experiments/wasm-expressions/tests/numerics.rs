use gwu_expressions::{EvalError, Ruleset};
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;
use std::path::Path;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
type Result = std::result::Result<(), Box<dyn std::error::Error>>;

#[test]
fn extended_operations_preserve_sign_and_magnitude_until_rounding() -> Result {
    let lab = Lab::load(Path::new(ROOT), None, &mut Cache::new())?;
    let point = Point {
        x: f64::from_bits(1),
        y: f64::MAX,
    };
    let pipelines = lab.bind(&Ruleset::only(&["lab"]), point)?;
    for (text, expected) in [
        ("⌊-exp(-1000)⌋", -1.),
        ("exp(1000)<exp(2000)", 1.),
        ("-exp(2000)<-exp(1000)", 1.),
        ("exp(-2000)<exp(-1000)", 1.),
        ("-exp(-1000)<0", 1.),
        ("avg(x,-x)", 0.),
        ("avg(y,y)", point.y),
        ("blend(3,3,.3)", 3.),
        ("blend(y,-y,.5)", 0.),
        ("blend(exp(1000),2,1)", 2.),
        ("blend(1,exp(1000),exp(-1000))", 2.),
        ("blend(exp(1000),exp(1000),.5)/exp(1000)", 1.),
    ] {
        assert_eq!(pipelines.evaluate("lab", text)?.value, expected, "{text}");
    }
    for text in [
        "blend(1/0,2,1)",
        "avg(exp(1000),-exp(1000))",
        "exp(exp(1000))<exp(exp(2000))",
    ] {
        assert!(
            matches!(
                pipelines.evaluate("lab", text),
                Err(EvalError::Evaluation(_))
            ),
            "{text}"
        );
    }
    Ok(())
}

#[test]
fn evaluator_checks_decimal_literals_points_and_stack_independently() -> Result {
    let bytes = std::fs::read(Path::new(ROOT).join("target/guests/real.wasm"))?;
    let guest = Cache::new().bind(&bytes, "gwu_eval_postfix_v1")?;
    assert_eq!(guest.call("-2e-1 0 #.5 #2. @product/2", 1)?, "1");
    for request in [
        "0 0 #0x10",
        "0 0 #-1",
        "0 0 #1e3",
        "0 0 #\t1",
        "0 0 #1.2.3",
        "0x10 0 #1",
        "NaN 0 #1",
        "1e999 0 #1",
        "0 0 #1 @sum/2",
        "0 0 #1 #2",
    ] {
        assert!(guest.call(request, 1).is_err(), "{request}");
    }
    let overfull = format!("0 0{}", " #1".repeat(513));
    assert_eq!(
        guest.call(&overfull, 1).unwrap_err().to_string(),
        "stack full"
    );
    Ok(())
}
