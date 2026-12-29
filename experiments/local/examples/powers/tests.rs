use super::*;
use gwu_expressions::EvalError;

fn pipelines(modules: &Modules) -> [Pipelines<'_, (), ResultPair, ()>; 2] {
    ["ast", "prefix"].map(|id| bind(modules, id, id).unwrap())
}

#[test]
fn both_representations_preserve_grouping() {
    let modules = modules().unwrap();
    let [ast, prefix] = pipelines(&modules);
    for (order, group, tokens, value) in [
        ("右结合", "(2^(3^2))", "pow 2 pow 3 2", 512),
        ("左结合", "((2^3)^2)", "pow pow 2 3 2", 64),
    ] {
        assert_eq!(ast.evaluate(order, "2^3^2").unwrap(), (group.into(), value));
        assert_eq!(
            prefix.evaluate(order, "2^3^2").unwrap(),
            (tokens.into(), value)
        );
    }
}

#[test]
fn parentheses_override_both_defaults() {
    let modules = modules().unwrap();
    for pipeline in pipelines(&modules) {
        for (order, _) in ORDERS {
            assert_eq!(pipeline.evaluate(order, " (2 ^ 3) ^ 2 ").unwrap().1, 64);
            assert_eq!(pipeline.evaluate(order, "2 ^ (3 ^ 2)").unwrap().1, 512);
            assert_eq!(pipeline.evaluate(order, "12^(1^2)").unwrap().1, 12);
        }
    }
}

#[test]
fn changing_order_does_not_affect_later_evaluations() {
    let modules = modules().unwrap();
    for pipeline in pipelines(&modules) {
        assert_eq!(pipeline.evaluate("右结合", "2^2^3").unwrap().1, 256);
        assert_eq!(pipeline.evaluate("左结合", "2^2^3").unwrap().1, 64);
        assert_eq!(pipeline.evaluate("右结合", "2^2^3").unwrap().1, 256);
    }
}

#[test]
fn incompatible_modules_are_rejected_before_input() {
    let modules = modules().unwrap();
    for (parser, evaluator) in [("prefix", "ast"), ("ast", "prefix")] {
        let Err(error) = bind(&modules, parser, evaluator) else {
            panic!("不兼容的中间表示通过绑定")
        };
        assert!(error.contains("乘方") && error.contains("接口不匹配"));
        assert!(error.contains(parser) && error.contains(evaluator));
    }
}

#[test]
fn syntax_errors_keep_their_position_and_precede_evaluation() {
    let modules = modules().unwrap();
    for pipeline in pipelines(&modules) {
        for (text, position) in [
            ("", 1),
            ("2^", 3),
            ("(2^3", 5),
            ("2 3", 3),
            ("2^　π", 4),
            ("4294967296", 1),
        ] {
            let error = pipeline.evaluate("右结合", text).unwrap_err();
            assert!(
                matches!(&error, EvalError::Parse(message) if message.starts_with(&format!("第 {position} 个字符"))),
                "{error}"
            );
        }
        // 先检查完整输入。多余的右括号应先于 2^32 的溢出被报告。
        assert_eq!(
            pipeline.evaluate("右结合", "2^32)").unwrap_err(),
            EvalError::Parse("第 5 个字符处预期为 ^ 或表达式结束".into())
        );
    }
}

#[test]
fn integer_limits_are_explicit() {
    let modules = modules().unwrap();
    for pipeline in pipelines(&modules) {
        assert_eq!(pipeline.evaluate("左结合", "0^0").unwrap().1, 1);
        assert_eq!(
            pipeline.evaluate("左结合", "4294967295").unwrap().1,
            u32::MAX
        );
        assert_eq!(
            pipeline.evaluate("左结合", "2^32").unwrap_err(),
            EvalError::Evaluation("2^32 超出 u32 范围".into())
        );
        assert!(matches!(
            pipeline.evaluate("右结合", &"(".repeat(257)),
            Err(EvalError::Parse(error)) if error.contains("256")
        ));
    }
}
