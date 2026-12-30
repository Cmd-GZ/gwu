//! 模块只处理绑定到自己的值。房间仍以整份状态为单位提交或丢弃候选变化。
use gwu_protocol::json;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Default, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum State {
    #[default]
    #[serde(skip)]
    Empty,
    Shared {
        format: String,
        initial: Value,
    },
    Split {
        #[serde(deserialize_with = "json::objects")]
        fields: Vec<Field>,
    },
}

/// 缺省沿用整份共享状态。显式 field: null 从接口探测起就切断状态访问。
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Scope {
    #[default]
    #[serde(skip)]
    Shared,
    Field(String),
    Stateless,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Field {
    id: String,
    format: String,
    initial: Value,
}

impl State {
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    pub fn initial(&self) -> Result<Value, String> {
        match self {
            Self::Empty => Ok(Value::Null),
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
    pub fn format(&self, scope: &Scope) -> Result<Option<&str>, String> {
        match (self, scope) {
            (_, Scope::Stateless) => Ok(None),
            (Self::Shared { format, .. }, Scope::Shared) => Ok(Some(format)),
            (Self::Split { fields }, Scope::Field(id)) => fields
                .iter()
                .find(|f| &f.id == id)
                .map(|f| Some(f.format.as_str()))
                .ok_or_else(|| format!("未声明状态字段「{id}」")),
            (Self::Shared { .. }, Scope::Field(id)) => Err(format!("共享状态没有字段「{id}」")),
            (Self::Split { .. }, Scope::Shared) => Err("该绑定需要指定状态字段 field".into()),
            (Self::Empty, _) => Err("房间未声明状态".into()),
        }
    }
}

pub(super) fn encode_state(state: &Value) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec(state).map_err(|e| e.to_string())?;
    if bytes.len() > 8 * 1024 {
        return Err("房间状态超过 8 KiB".into());
    }
    Ok(bytes)
}

impl Scope {
    pub fn is_shared(&self) -> bool {
        matches!(self, Self::Shared)
    }

    pub fn visible<'a>(&self, state: &'a Value) -> Result<Option<&'a Value>, String> {
        let value = match self {
            Self::Stateless => return Ok(None),
            Self::Shared => state,
            Self::Field(id) => state
                .get(id)
                .ok_or_else(|| format!("缺少状态字段「{id}」"))?,
        };
        Ok(Some(value))
    }

    pub fn encode(&self, state: &Value) -> Result<Vec<u8>, String> {
        match self.visible(state)? {
            Some(value) => encode_state(value),
            None => Ok(Vec::new()),
        }
    }

    pub fn replace(&self, state: &Value, next: Value) -> Result<Value, String> {
        match self {
            Self::Stateless => Err("无状态组件不能返回 next".into()),
            Self::Shared => Ok(next),
            Self::Field(id) => {
                let mut updated = state.clone();
                *updated
                    .get_mut(id)
                    .ok_or_else(|| format!("缺少状态字段「{id}」"))? = next;
                Ok(updated)
            }
        }
    }
}
