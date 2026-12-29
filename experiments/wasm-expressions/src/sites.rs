//! sites/v1 的记录按后缀应用顺序排列。位置以 Unicode 字符计，右端不含。
use gwu_expressions::{Fixity, Position, Spelling};
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub function: String,
    pub position: Position,
    pub token: Range<usize>,
    pub scope_end: usize,
}

pub(crate) fn decode(
    reply: &[u8],
    source: &str,
    active: &[Spelling],
    implicit: Option<&str>,
) -> Result<(String, Vec<Site>), String> {
    // 记录本身也可能包含 LF。仅第一行是文本。
    let lf = reply
        .iter()
        .position(|&b| b == b'\n')
        .ok_or("sites/v1 缺少分隔符")?;
    let postfix = std::str::from_utf8(&reply[..lf]).map_err(|_| "后缀程序不是 UTF-8")?;
    let (records, trailing) = reply[lf + 1..].as_chunks::<7>();
    if !trailing.is_empty() || postfix.contains(char::is_control) {
        return Err("sites/v1 数据格式无效".into());
    }
    let offsets: Vec<_> = source
        .char_indices()
        .map(|(i, _)| i)
        .chain([source.len()])
        .collect();
    let mut sites: Vec<Site> = Vec::new();
    for instruction in postfix.split(' ') {
        if instruction.starts_with('#') {
            continue;
        }
        let (id, _) = instruction
            .strip_prefix('@')
            .and_then(|s| s.split_once('/'))
            .ok_or("非法后缀指令")?;
        let record = records.get(sites.len()).ok_or("缺少记法位置记录")?;
        let position = match record[0] {
            0 => Position::Atom,
            1 => Position::Call,
            2 => Position::Prefix,
            3 => Position::Infix,
            4 => Position::Postfix,
            5 => Position::Circumfix,
            _ => return Err("未知记法位置".into()),
        };
        let read = |i: usize| usize::from(u16::from_le_bytes([record[i], record[i + 1]]));
        let (start, end, scope_end) = (read(1), read(3), read(5));
        if start > end || end > scope_end || scope_end >= offsets.len() {
            return Err("记法区间越界或顺序错误".into());
        }
        let rest = &source[offsets[end]..offsets[scope_end]];
        let text = if start == end {
            // 右因子的应用记录已经出现。纯括号分组没有自己的记录。
            let factor = rest.starts_with('(')
                || sites.iter().any(|s| {
                    s.token.start == start && !s.token.is_empty() && s.scope_end <= scope_end
                });
            if position != Position::Infix || !factor {
                return Err("无效的零宽记法".into());
            }
            implicit.ok_or("未启用隐式运算")?
        } else {
            &source[offsets[start]..offsets[end]]
        };
        let symbol = active
            .iter()
            .find(|s| s.function == id && s.text == text && s.fixity.position() == position)
            .ok_or_else(|| format!("记法与本局函数「{id}」不匹配"))?;
        let valid = match &symbol.fixity {
            Fixity::Atom | Fixity::Postfix(_) => rest.is_empty(),
            Fixity::Prefix(_) | Fixity::Infix(..) => {
                !rest.is_empty() && !rest.ends_with(char::is_whitespace)
            }
            Fixity::Call => rest.trim_start().starts_with('(') && rest.ends_with(')'),
            Fixity::Circumfix(close) => rest
                .strip_suffix(close.as_str())
                .is_some_and(|body| !body.trim().is_empty()),
        };
        if !valid
            || (matches!(position, Position::Infix | Position::Postfix)
                && source[..offsets[start]].trim().is_empty())
        {
            return Err(format!("函数「{id}」的应用区间无效"));
        }
        sites.push(Site {
            function: id.into(),
            position,
            token: start..end,
            scope_end,
        });
    }
    if sites.len() != records.len() {
        return Err("多余的记法位置记录".into());
    }
    Ok((postfix.into(), sites))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gwu_expressions::Associativity::Left;

    #[test]
    fn unicode_sites_follow_applications_including_implicit_products() {
        use Fixity::*;
        let active = [
            ("pi", "π", 0, Atom),
            ("sq", "²", 1, Postfix(90)),
            ("neg", "-", 1, Prefix(60)),
            ("floor", "⌊", 1, Circumfix("⌋".into())),
            ("f", "f", 1, Call),
            ("mul", "*", 2, Infix(40, Left)),
        ]
        .map(|(id, text, arity, fixity)| Spelling {
            function: id.into(),
            text: text.into(),
            arity,
            fixity,
        });
        let program = "#2 @pi/0 @sq/1 @neg/1 @floor/1 @f/1 @mul/2";
        let mut bytes = format!("{program}\n").into_bytes();
        for [role, a, b, end] in [
            [0, 6, 7, 7],
            [4, 7, 8, 8],
            [2, 5, 6, 8],
            [5, 4, 5, 9],
            [1, 2, 3, 10],
            [3, 2, 2, 10],
        ] {
            bytes.extend([role, a, 0, b, 0, end, 0]);
        }
        let source = "2　f(⌊-π²⌋)";
        let (actual, sites) = decode(&bytes, source, &active, Some("*")).unwrap();
        assert_eq!(actual, program);
        assert_eq!(sites[0].token, 6..7);
        assert_eq!(sites[5].token, 2..2);
        assert_eq!(sites[5].scope_end, 10);
        assert!(decode(&bytes, source, &active, None).is_err());
        assert!(decode(&bytes, source, &active[..5], Some("*")).is_err());
        assert!(decode(&bytes, "2　f(⌊-π²|)", &active, Some("*")).is_err());
        let explicit = b"#2 #3 @mul/2\n\x03\x01\0\x02\0\x03\0";
        assert!(decode(explicit, "2*3", &active, None).is_ok());
        let mut bad = *explicit;
        bad[explicit.len() - 4] = 1;
        assert!(decode(&bad, "2*3", &active, Some("*")).is_err());
    }

    #[test]
    fn rejects_malformed_records_and_mismatched_source() {
        let active = [Spelling {
            function: "x".into(),
            text: "x".into(),
            arity: 0,
            fixity: Fixity::Atom,
        }];
        let valid = b"@x/0\n\0\0\0\x01\0\x01\0";
        let read = |bytes: &[u8]| decode(bytes, "xy", &active, None);
        assert!(read(valid).is_ok());
        for len in 0..valid.len() {
            assert!(read(&valid[..len]).is_err());
        }
        for (i, b) in [
            (0, 255),
            (1, b'y'),
            (5, 6),
            (5, 2),
            (6, 2),
            (7, 1),
            (8, 0),
            (10, 0),
            (10, 2),
            (11, 1),
        ] {
            let mut bad = *valid;
            bad[i] = b;
            assert!(read(&bad).is_err());
        }
        assert!(read(&[&valid[..], &[0; 7]].concat()).is_err());
        assert_eq!(read(b"#2\n").unwrap().1, []);
    }
}
