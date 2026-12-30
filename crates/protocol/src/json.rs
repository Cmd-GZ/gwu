//! 具名记录的 JSON 读法，供消息和其他声明共用。Serde 还允许用数组按字段顺序填充结构体，
//! 因此对具名记录显式要求对象。直接转交原始 MapAccess，重复字段仍能报错。
//! 记录内的状态、元数据和载荷不受这个限制。
use std::{borrow::Cow, collections::BTreeSet, fmt, marker::PhantomData};

use serde::{
    Deserialize, Deserializer,
    de::{DeserializeOwned, MapAccess, Visitor, value::MapAccessDeserializer},
};

struct Record<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Record<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Fields<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Fields<T> {
            type Value = Record<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("JSON 对象")
            }

            fn visit_map<A: MapAccess<'de>>(self, fields: A) -> Result<Self::Value, A::Error> {
                T::deserialize(MapAccessDeserializer::new(fields)).map(Record)
            }
        }
        d.deserialize_map(Fields(PhantomData))
    }
}

/// 读取一个顶层为对象的 JSON 文档，保留对重复字段的检查。
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> serde_json::Result<T> {
    let input = integer_zero(bytes);
    let record = serde_json::from_slice::<Record<T>>(&input)?;
    check_literals(&input)?;
    Ok(record.0)
}

// serde_json 将整数写法 -0 读成 -0.0，导致整数接口拒收。只替换完整整数的
// 负号，保留原字节位置。浮点数、指数部分和引号内的文字都不能变。
fn integer_zero(bytes: &[u8]) -> Cow<'_, [u8]> {
    let mut input = Cow::Borrowed(bytes);
    if !bytes.contains(&b'-') {
        return input;
    }
    let mut quoted = false;
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        match b {
            b'"' => quoted = !quoted,
            b'\\' if quoted => i += 1,
            b'-' if !quoted
                && i > 0
                && b":[, \t\r\n".contains(&bytes[i - 1])
                && bytes.get(i + 1) == Some(&b'0')
                && bytes.get(i + 2).is_some_and(|b| b",]} \t\r\n".contains(b)) =>
            {
                input.to_mut()[i] = b' ';
            }
            _ => {}
        }
        i += 1;
    }
    input
}

// 先由 serde_json 验证完整文法，再从原文检查 Value 中已经无法识别的损失。
// 同一对象的重复键会被覆盖，超大整数会回退到浮点数，非零小数可能下溢到零。
fn check_literals(bytes: &[u8]) -> serde_json::Result<()> {
    let mut objects = Vec::new();
    let mut string = 0..0;
    let mut quoted = false;
    let mut offset = 0;
    while let Some(&byte) = bytes.get(offset) {
        match byte {
            b'"' => {
                if quoted {
                    string.end = offset;
                } else {
                    string.start = offset + 1;
                }
                quoted = !quoted;
            }
            b'\\' if quoted => offset += 1,
            _ if quoted => {}
            b'{' => objects.push(BTreeSet::new()),
            b'}' => {
                objects.pop();
            }
            b':' => {
                // 冒号前的字符串一定是当前对象的键。只有带转义的键需要另行解码。
                let raw = &bytes[string.clone()];
                let key = if raw.contains(&b'\\') {
                    let token = &bytes[string.start - 1..=string.end];
                    Cow::Owned(serde_json::from_slice::<String>(token)?.into_bytes())
                } else {
                    Cow::Borrowed(raw)
                };
                if !objects.last_mut().expect("对象内的字段").insert(key) {
                    return Err(serde::de::Error::custom(format!(
                        "第 {} 字节的对象字段重复",
                        string.start
                    )));
                }
            }
            b'-' | b'0'..=b'9' => {
                let start = offset;
                while matches!(
                    bytes.get(offset),
                    Some(b'0'..=b'9' | b'.' | b'-' | b'+' | b'e' | b'E')
                ) {
                    offset += 1;
                }
                check_number(&bytes[start..offset], start + 1)?;
                continue;
            }
            _ => {}
        }
        offset += 1;
    }
    Ok(())
}

fn check_number(token: &[u8], position: usize) -> serde_json::Result<()> {
    let mantissa = token.split(|&c| matches!(c, b'e' | b'E')).next().unwrap();
    let integer = mantissa.len() == token.len() && !mantissa.contains(&b'.');
    if integer && token.len() >= 19 {
        let n = serde_json::from_slice::<serde_json::Number>(token)?;
        if !n.is_i64() && !n.is_u64() {
            return Err(serde::de::Error::custom(format!(
                "第 {} 字节的整数超出 i64/u64 范围",
                position
            )));
        }
    } else if !integer
        && (token.len() >= 324 || mantissa.len() != token.len())
        && mantissa.iter().any(|c| matches!(c, b'1'..=b'9'))
        && serde_json::from_slice::<f64>(token)? == 0.0
    {
        return Err(serde::de::Error::custom(format!(
            "第 {} 字节的非零数下溢为零",
            position
        )));
    }
    Ok(())
}

/// 用于 `serde(deserialize_with)`，要求这个字段为具名对象。
pub fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Record::deserialize(d).map(|r| r.0)
}

/// 用于 `serde(deserialize_with)`，仅限制列表内每条记录的外形。
pub fn objects<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    Vec::<Record<T>>::deserialize(d).map(|rows| rows.into_iter().map(|r| r.0).collect())
}
