use super::*;
use Associativity::{Left, Right};

fn pipelines() -> [Pipeline; 2] {
    [
        bind("乘方", Parser::Ast, Evaluator::Ast).unwrap(),
        bind("乘方", Parser::Prefix, Evaluator::Prefix).unwrap(),
    ]
}

#[test]
fn both_representations_preserve_grouping() {
    let [ast, prefix] = pipelines();
    for (order, group, tokens, value) in [
        (Right, "(2^(3^2))", "pow 2 pow 3 2", 512),
        (Left, "((2^3)^2)", "pow pow 2 3 2", 64),
    ] {
        assert_eq!(ast("2^3^2", order).unwrap(), (group.into(), value));
        assert_eq!(prefix("2^3^2", order).unwrap(), (tokens.into(), value));
    }
}

#[test]
fn parentheses_override_both_defaults() {
    for evaluate in pipelines() {
        for order in [Left, Right] {
            assert_eq!(evaluate(" (2 ^ 3) ^ 2 ", order).unwrap().1, 64);
            assert_eq!(evaluate("2 ^ (3 ^ 2)", order).unwrap().1, 512);
            assert_eq!(evaluate("12^(1^2)", order).unwrap().1, 12);
        }
    }
}

#[test]
fn changing_order_does_not_affect_later_submissions() {
    for evaluate in pipelines() {
        assert_eq!(evaluate("2^2^3", Right).unwrap().1, 256);
        assert_eq!(evaluate("2^2^3", Left).unwrap().1, 64);
        assert_eq!(evaluate("2^2^3", Right).unwrap().1, 256);
    }
}

#[test]
fn incompatible_modules_are_rejected_before_input() {
    for (parser, evaluator) in [
        (Parser::Prefix, Evaluator::Ast),
        (Parser::Ast, Evaluator::Prefix),
    ] {
        let source = format!("Parser::{parser:?}");
        let target = format!("Evaluator::{evaluator:?}");
        let error = bind("测试模式", parser, evaluator).unwrap_err();
        assert!(error.contains("测试模式") && error.contains(&source) && error.contains(&target));
    }
}

#[test]
fn syntax_errors_keep_their_position_and_precede_evaluation() {
    for evaluate in pipelines() {
        for (text, position) in [
            ("", 1),
            ("2^", 3),
            ("(2^3", 5),
            ("2 3", 3),
            ("2^　π", 4),
            ("4294967296", 1),
        ] {
            let error = evaluate(text, Right).unwrap_err();
            assert!(
                error.starts_with(&format!("第 {position} 个字符")),
                "{error}"
            );
        }
        // 先检查完整输入。多余的右括号应先于 2^32 的溢出被报告。
        assert_eq!(
            evaluate("2^32)", Right).unwrap_err(),
            "第 5 个字符处预期为 ^ 或表达式结束"
        );
    }
}

#[test]
fn integer_limits_are_explicit() {
    for evaluate in pipelines() {
        assert_eq!(evaluate("0^0", Left).unwrap().1, 1);
        assert_eq!(evaluate("4294967295", Left).unwrap().1, u32::MAX);
        assert_eq!(evaluate("2^32", Left).unwrap_err(), "2^32 超出 u32 范围");
        assert!(
            evaluate(&"(".repeat(257), Right)
                .unwrap_err()
                .contains("256")
        );
    }
}
