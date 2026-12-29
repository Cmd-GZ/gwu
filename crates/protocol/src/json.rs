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
    serde_json::from_slice::<Record<T>>(bytes).map(|r| r.0)
}

/// 用于 `serde(deserialize_with)`，要求这个字段为具名对象。
pub fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Record::deserialize(d).map(|r| r.0)
}

/// 用于 `serde(deserialize_with)`，仅限制列表内每条记录的外形。
pub fn objects<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    Vec::<Record<T>>::deserialize(d).map(|rows| rows.into_iter().map(|r| r.0).collect())
}
