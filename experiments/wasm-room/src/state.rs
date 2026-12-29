//! 模块只处理绑定到自己的值。房间仍以整份状态为单位提交或丢弃候选变化。
use gwu_protocol::json;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum State {
    Shared {
        format: String,
        initial: Value,
    },
    Split {
        #[serde(deserialize_with = "json::objects")]
        fields: Vec<Field>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Field {
    id: String,
    format: String,
    initial: Value,
}

impl State {
    pub fn initial(&self) -> Result<Value, String> {
        match self {
            Self::Shared { format, initial } if !format.trim().is_empty() => Ok(initial.clone()),
            Self::Split { fields } if !fields.is_empty() => {
                let mut values = Map::new();
                for field in fields {
                    if field.id.trim().is_empty() || field.format.trim().is_empty() {
                        return Err("状态字段需要名称与格式".into());
                    }
                    if values
                        .insert(field.id.clone(), field.initial.clone())
                        .is_some()
                    {
                        return Err(format!("状态字段「{}」重复", field.id));
                    }
                }
                Ok(Value::Object(values))
            }
            _ => Err("房间需要状态格式与初值，或非空的状态字段列表".into()),
        }
    }

    // 分字段后不再提供读取整个房间的隐式回退。
    pub fn format(&self, field: Option<&str>) -> Result<&str, String> {
        match (self, field) {
            (Self::Shared { format, .. }, None) => Ok(format),
            (Self::Split { fields }, Some(id)) => fields
                .iter()
                .find(|f| f.id == id)
                .map(|f| f.format.as_str())
                .ok_or_else(|| format!("未声明状态字段「{id}」")),
            (Self::Shared { .. }, Some(id)) => Err(format!("共享状态没有字段「{id}」")),
            (Self::Split { .. }, None) => Err("该绑定需要指定状态字段 field".into()),
        }
    }
}

pub(super) fn read<'a>(state: &'a Value, field: Option<&str>) -> Result<&'a Value, String> {
    match field {
        None => Ok(state),
        Some(id) => state.get(id).ok_or_else(|| format!("缺少状态字段「{id}」")),
    }
}

pub(super) fn replace(state: &Value, field: Option<&str>, next: Value) -> Result<Value, String> {
    let Some(id) = field else { return Ok(next) };
    let mut updated = state.clone();
    *updated
        .get_mut(id)
        .ok_or_else(|| format!("缺少状态字段「{id}」"))? = next;
    Ok(updated)
}
