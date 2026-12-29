use std::{collections::BTreeMap, rc::Rc};

use gwu_complex_fields::{Complex64, Unary, parse, parse_with, valid_function_name};

#[test]
fn declarations_match_callable_identifiers() {
    for name in ["_", "i2", "z_", "_F9", "I", "Z", &"a".repeat(253)] {
        assert!(valid_function_name(name), "{name}");
        let identity: Unary = Rc::new(|z| z);
        let functions = BTreeMap::from([(name.to_owned(), identity)]);
        let field = parse_with(&format!("{name}(z)"), &functions).unwrap();
        assert_eq!(field(Complex64::I), Complex64::I);
    }
    for name in [
        "",
        "z",
        "i",
        "2f",
        "é",
        "fπ",
        "a b",
        " f",
        "f ",
        "a-b",
        &"f".repeat(254),
    ] {
        assert!(!valid_function_name(name), "{name}");
    }
}

#[test]
fn nested_calls_take_whole_expressions_and_respect_case() {
    let mut functions = BTreeMap::<String, Unary>::new();
    functions.insert("i2".into(), Rc::new(|w| w * 2.0));
    functions.insert("I2".into(), Rc::new(|w| w.conj()));
    functions.insert("z_".into(), Rc::new(|w| w + 1.0));
    let field = parse_with(" -i2 ( z_(z - i) + 2 * I2( z ) ) + i ", &functions).unwrap();
    assert_eq!(field(Complex64::new(2.0, 3.0)), Complex64::new(-14.0, 9.0));
}

#[test]
fn each_call_binds_only_its_own_callback_at_parse_time() {
    let triple: Unary = Rc::new(|z| z * 3.0);
    let unused: Unary = Rc::new(|_| panic!("未使用的函数"));
    let mut functions = BTreeMap::from([
        ("f".into(), triple.clone()),
        ("other".into(), unused.clone()),
    ]);
    let field = parse_with("f(f(z))", &functions).unwrap();
    functions.clear();
    assert_eq!(Rc::strong_count(&triple), 3);
    assert_eq!(Rc::strong_count(&unused), 1);
    assert_eq!(field(Complex64::I), Complex64::new(0.0, 9.0));
    assert_eq!(field(Complex64::ONE), Complex64::from(9.0));
    assert!(parse_with("f(z)", &functions).is_err());
    assert!(parse("f(z)").is_err());
}

#[test]
fn reject_bad_calls_and_report_character_positions() {
    let mut functions = BTreeMap::<String, Unary>::new();
    for name in ["f", "i", "z"] {
        functions.insert(name.into(), Rc::new(|_| panic!("只解析，不求值")));
    }
    for text in [
        "f", "f z", "f()", "f(z, i)", "f(z", "f((z)", "f(z))", "i(z)", "z(i)", "2f(z)", "z f(z)",
        "f(z)i", "f(z)(i)", "f(z)f(i)", "F(z)", "ff(z)",
    ] {
        assert!(parse_with(text, &functions).is_err(), "{text}");
    }
    assert_eq!(
        parse_with("i+　iz_2(z)", &functions).err().unwrap(),
        "第 4 个字符处未知函数「iz_2」"
    );
    assert_eq!(
        parse_with("f(　z, i)", &functions).err().unwrap(),
        "第 5 个字符处括号内只允许一个表达式"
    );
}

#[test]
fn nesting_is_bounded_by_the_same_byte_limit() {
    let identity: Unary = Rc::new(|z| z);
    let functions = BTreeMap::from([("f".into(), identity)]);
    let source = format!("{}z{}", "f(".repeat(85), ")".repeat(85));
    assert_eq!(source.len(), 256);
    let field = parse_with(&source, &functions).unwrap();
    assert_eq!(field(Complex64::I), Complex64::I);
    assert!(parse_with(&format!(" {source}"), &functions).is_err());
    for token in ["(", "-", "f("] {
        assert!(parse_with(&token.repeat(256 / token.len()), &functions).is_err());
    }
}
