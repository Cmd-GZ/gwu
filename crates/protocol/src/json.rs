//! 具名记录的 JSON 读法，供消息和其他声明共用。Serde 还允许用数组按字段顺序填充结构体，
//! 因此对具名记录显式要求对象。直接转交原始 MapAccess，重复字段仍能报错。
//! 记录内的状态、元数据和载荷不受这个限制。
use std::{fmt, marker::PhantomData};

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
    let record = serde_json::from_slice::<Record<T>>(bytes)?;
    check_numbers(bytes)?;
    Ok(record.0)
}

// 先由 serde_json 验证完整文法，再从原文检查两种 Value 中已经无法识别的损失：
// 超出 64 位整数范围后回退到浮点，以及非零小数下溢到零。跳过字符串和转义，
// 表达式、标识等文本中的数字由对应模块解释。
fn check_numbers(bytes: &[u8]) -> serde_json::Result<()> {
    let mut quoted = false;
    let mut offset = 0;
    while let Some(&byte) = bytes.get(offset) {
        match byte {
            b'"' => quoted = !quoted,
            b'\\' if quoted => offset += 1,
            b'-' | b'0'..=b'9' if !quoted => {
                let start = offset;
                while matches!(
                    bytes.get(offset),
                    Some(b'0'..=b'9' | b'.' | b'-' | b'+' | b'e' | b'E')
                ) {
                    offset += 1;
                }
                let token = &bytes[start..offset];
                let mantissa = token.split(|&c| matches!(c, b'e' | b'E')).next().unwrap();
                let integer = mantissa.len() == token.len() && !mantissa.contains(&b'.');
                if integer && token.len() >= 19 {
                    let n = serde_json::from_slice::<serde_json::Number>(token)?;
                    if !n.is_i64() && !n.is_u64() {
                        return Err(serde::de::Error::custom(format!(
                            "第 {} 字节的整数超出 i64/u64 范围",
                            start + 1
                        )));
                    }
                } else if !integer
                    && (token.len() >= 324 || mantissa.len() != token.len())
                    && mantissa.iter().any(|c| matches!(c, b'1'..=b'9'))
                    && serde_json::from_slice::<f64>(token)? == 0.0
                {
                    return Err(serde::de::Error::custom(format!(
                        "第 {} 字节的非零数下溢为零",
                        start + 1
                    )));
                }
                continue;
            }
            _ => {}
        }
        offset += 1;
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
