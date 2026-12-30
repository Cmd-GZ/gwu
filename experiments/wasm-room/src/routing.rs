//! 只有 Core 在这些位置选中的步骤能参与收发。普通动作的 payload 始终是数据。
use std::collections::BTreeMap;

use gwu_framework::Ruleset;
use gwu_protocol::json;
use gwu_roomserver::{Context, Plan, Routing};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::adapter::{Binding, ReadOnly};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Phase {
    Receive,
    Authorize,
    Send,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Self::Receive => "receive",
            Self::Authorize => "authorize",
            Self::Send => "send",
        }
    }
}

/// 装配后的策略只持有已校验的只读绑定。每次调用重新从所属房间取值。
#[derive(Default, Clone)]
pub struct Policies(BTreeMap<Phase, ReadOnly>);

impl Policies {
    pub(super) fn bind(
        &mut self,
        phase: Phase,
        binding: Binding,
        preview: bool,
    ) -> Result<(), String> {
        let (input, output) = match phase {
            Phase::Receive => ("gwu.receive/v1", "gwu.input/v1"),
            Phase::Authorize => ("gwu.authorize/v1", "gwu.decision/v1"),
            Phase::Send => ("gwu.send/v1", "gwu.delivery/v1"),
        };
        self.0
            .insert(phase, binding.read_only(input, output, preview)?);
        Ok(())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

// 身份永远来自连接。玩家输入和普通步骤的结果只能占据各自的一个值。
#[derive(Serialize)]
struct Received<'a> {
    actor: &'a str,
    action: &'a str,
    payload: Value,
}

#[derive(Serialize)]
struct Proposal<'a> {
    actor: &'a str,
    action: &'a str,
    result: &'a Value,
    // 只读步骤的状态段是旧值。候选值另列，且必须使用完全相同的字段范围。
    #[serde(skip_serializing_if = "Option::is_none")]
    candidate: Option<&'a Value>,
}

#[derive(Serialize)]
struct Outgoing<'a> {
    actor: &'a str,
    action: &'a str,
    result: Value,
    members: Vec<&'a str>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    allow: bool,
    // 两项独立。只改参数时不能重新打开已被禁用的动作。
    #[serde(default, deserialize_with = "actions")]
    actions: Option<Vec<String>>,
    #[serde(default, deserialize_with = "parameters")]
    parameters: Option<Parameters>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Parameters {
    format: String,
    value: Value,
}

fn parameters<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Parameters>, D::Error> {
    json::object(d).map(Some)
}

fn actions<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Vec<String>>, D::Error> {
    Vec::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Notification {
    to: String,
    payload: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delivery {
    reply: Value,
    #[serde(default, deserialize_with = "json::objects")]
    notices: Vec<Notification>,
    #[serde(default)]
    require_enqueue: Vec<String>,
}

// Adapter 已对原始字节做过重复键和数值校验。这里再强制具名对象，避免
// serde 把按位置排列的数组也解成授权或投递请求。
fn record<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    if !value.is_object() {
        return Err("策略结果需要具名对象".into());
    }
    serde_json::from_value(value).map_err(|e| format!("策略结果无效，{e}"))
}

impl Routing<Value> for Policies {
    fn receive(&self, ctx: &Context, current: &Value, payload: Value) -> Result<Value, String> {
        let Some(step) = self.0.get(&Phase::Receive) else {
            return Ok(payload);
        };
        step.call(
            current,
            Received {
                actor: ctx.actor,
                action: ctx.action,
                payload,
            },
        )
        .map_err(|e| format!("routing.receive，{e}"))
    }

    fn authorize(
        &self,
        ctx: &Context,
        current: &Value,
        candidate: &Value,
        result: &Value,
    ) -> Result<Option<Ruleset<Value>>, String> {
        let Some(step) = self.0.get(&Phase::Authorize) else {
            return Ok(None);
        };
        let proposal = Proposal {
            actor: ctx.actor,
            action: ctx.action,
            result,
            candidate: step.visible(candidate)?,
        };
        let decision: Decision = step
            .call(current, proposal)
            .and_then(record)
            .map_err(|e| format!("routing.authorize，{e}"))?;
        if !decision.allow {
            return Err("局内策略拒绝了本次操作".into());
        }
        let rules = decision.actions.map(|actions| {
            let ids = actions.iter().map(String::as_str).collect::<Vec<_>>();
            Ruleset::only(&ids)
        });
        Ok(match decision.parameters {
            Some(Parameters { format, value }) => Some(match rules {
                Some(selection) => selection.with_parameters(&format, value),
                None => Ruleset::parameters(&format, value),
            }),
            None => rules,
        })
    }

    fn plan(
        &self,
        ctx: &Context,
        _: &Value,
        candidate: &Value,
        result: Value,
    ) -> Result<Plan, String> {
        if let Some(step) = self.0.get(&Phase::Send) {
            let outgoing = Outgoing {
                actor: ctx.actor,
                action: ctx.action,
                result,
                members: ctx.members().collect(),
            };
            let delivery: Delivery = step
                .call(candidate, outgoing)
                .and_then(record)
                .map_err(|e| format!("routing.send，{e}"))?;
            let mut plan = Plan::reply(delivery.reply);
            plan.notices = delivery
                .notices
                .into_iter()
                .map(|n| (n.to, n.payload))
                .collect();
            plan.require_enqueue = delivery.require_enqueue;
            Ok(plan)
        } else {
            Ok(Plan::reply(result))
        }
    }
}
