use std::rc::Rc;

use gwu_complex_fields::{Unary, parse};
use gwu_framework::{Function, Symbol};
use serde::Deserialize;

// 只接受具名字段的对象，避免普通结构体也接受按字段顺序排列的数组。
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Entry {
    Function {
        id: String,
        names: Vec<String>,
        expression: String,
        description: String,
    },
}

pub(crate) fn load(json: &str) -> Result<Vec<Function<Unary>>, String> {
    let entries: Vec<Entry> = serde_json::from_str(json).map_err(|e| {
        let reason = if e.is_data() {
            "应为对象数组，每项只含字符串 id、expression、description 和字符串列表 names"
        } else {
            "语法错误"
        };
        format!(
            "函数包 JSON 第 {} 行第 {} 列，{reason}",
            e.line(),
            e.column()
        )
    })?;
    let mut functions = Vec::with_capacity(entries.len());
    for (index, entry) in entries.into_iter().enumerate() {
        let Entry::Function {
            id,
            names,
            expression,
            description,
        } = entry;
        let context = || format!("函数包第 {} 项「{}」", index + 1, id.escape_debug());
        if [&id, &description]
            .into_iter()
            .chain(&names)
            .any(|s| s.contains(char::is_control))
        {
            return Err(format!("{}的 ID、名称和描述不能包含控制字符", context()));
        }
        // 装载时用空词表解析一次，函数体不能递归或调用其他函数。
        let body = parse(&expression).map_err(|e| format!("{}的表达式无效，{e}", context()))?;
        let symbols = names
            .iter()
            .map(|name| Symbol::new(name, &format!("{name}(z)"), &description))
            .collect();
        let apply: Unary = Rc::new(body);
        functions.push(Function {
            id,
            arity: 1,
            symbols,
            apply,
        });
    }
    Ok(functions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gwu_complex_fields::Complex64;

    const EXAMPLE: &str = include_str!("../../../examples/double.json");

    #[test]
    fn aliases_share_the_declared_body_and_description() {
        assert!(load("[]").unwrap().is_empty());
        let functions = load(EXAMPLE).unwrap();
        let f = &functions[0];
        assert_eq!(f.id, "lab.double");
        assert_eq!(
            f.symbols,
            [
                Symbol::new("twice", "twice(z)", "将复数乘以 2"),
                Symbol::new("double", "double(z)", "将复数乘以 2"),
            ]
        );
        assert_eq!((f.apply)(Complex64::I), Complex64::new(0.0, 2.0));

        let json = r#"[
            {"id":"lab.square","names":["sq"],"expression":"z*z+i","description":"平方后加 i"}
        ]"#;
        let custom = load(json).unwrap();
        assert_eq!(
            (custom[0].apply)(Complex64::new(1.0, 2.0)),
            Complex64::new(-3.0, 5.0)
        );
    }

    #[test]
    fn bodies_reject_invalid_syntax_and_calls_at_load_time() {
        for body in ["z+", "z*twice(z)"] {
            let error = load(&EXAMPLE.replace("2*z", body)).err().unwrap();
            assert!(
                error.contains("lab.double") && error.contains("第 3 个字符"),
                "{error}"
            );
        }
        let json = r#"[
            {"id":"first","names":["f"],"expression":"z","description":"原值"},
            {"id":"second","names":["g"],"expression":"f(z)","description":"调用 f"}
        ]"#;
        let error = load(json).err().unwrap();
        assert!(
            error.contains("second") && error.contains("未知函数「f」"),
            "{error}"
        );
    }

    #[test]
    fn malformed_metadata_never_reaches_the_terminal() {
        for json in [
            r#"[["f", ["f"], "z", "说明"]]"#.into(),
            r#"[{"id":"f"}]"#.into(),
            EXAMPLE.replace("\"twice\"", "1"),
            EXAMPLE.replace("\"description\"", "\"extra\":0,\"description\""),
            EXAMPLE.replace("lab.double", r"lab.\u001bdouble"),
            EXAMPLE.replace("将复数", r"将\n复数"),
        ] {
            let error = load(&json).err().unwrap();
            assert!(!error.contains(char::is_control), "{error:?}");
        }
    }
}
