//! 可选的公式输入与曲线展示格式。加入时读取 Presentation，
//! 预览和提交都发送 Formula，并用 Curve 接收结果。

use serde::{Deserialize, Serialize};

pub const INPUT: &str = "gwu.formula/v1";
pub const OUTPUT: &str = "gwu.curve/v1";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Formula {
    pub expression: String,
}

/// 绘图动作的展示信息。动作标识由外层协议提供。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Presentation {
    pub title: String,
    pub symbols: Vec<Symbol>,
    /// 省略时仍可展示文本和词表。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot: Option<Plot>,
}

/// 绘图参数。坐标以世界单位计，颜色、字号和屏幕布局由客户端决定。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Plot {
    pub notation: String,
    /// 初始取景范围 [x_min, x_max, y_min, y_max]，窗口可以在此基础上缩放。
    pub bounds: [f64; 4],
    /// 有限地图的实际边界，顺序同上。省略时只有取景范围。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<[f64; 4]>,
    pub examples: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Symbol {
    pub text: String,
    pub usage: String,
    pub description: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    pub events: Vec<Event>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub powers: Vec<PowerSpan>,
    pub stop: String,
}

/// 原文中从 ^ 到指数末尾的半开区间，下标是从 0 起算的 Unicode 字符数。
/// 相互包含的区间表示嵌套上标，不改变提交的表达式。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PowerSpan {
    pub caret: usize,
    pub end: usize,
}

/// 顺序属于轨迹的一部分。Break 的前后是两段不相连的路径。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    Point {
        t: f64,
        x: f64,
        y: f64,
    },
    #[serde(deserialize_with = "no_fields")]
    Break,
}

// Serde 默认会忽略内部标记的单元变体上的额外字段。断点不能携带坐标。
fn no_fields<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<(), D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Empty {}
    Empty::deserialize(deserializer).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn formula_preserves_text_and_rejects_authoritative_fields() {
        let expression = "  x + \n\tπ ";
        let mut payload = json!({"expression": expression});
        let formula: Formula = serde_json::from_value(payload.clone()).unwrap();
        assert_eq!(formula.expression, expression);
        assert_eq!(serde_json::to_value(formula).unwrap(), payload);

        for extra in ["origin", "parser", "evaluator"] {
            payload[extra] = json!(0);
            assert!(serde_json::from_value::<Formula>(payload.clone()).is_err());
            payload.as_object_mut().unwrap().remove(extra);
        }
    }

    #[test]
    fn curves_preserve_order_breaks_and_coordinates() {
        let curve = Curve {
            powers: vec![PowerSpan { caret: 1, end: 3 }],
            events: vec![
                Event::Point {
                    t: 0.1,
                    x: -15.514020735326524,
                    y: 1e-120,
                },
                Event::Break,
                Event::Point {
                    t: 1.0,
                    x: f64::MAX,
                    y: f64::MIN_POSITIVE,
                },
            ],
            stop: "done".into(),
        };
        let bytes = serde_json::to_vec(&curve).unwrap();
        assert_eq!(serde_json::from_slice::<Curve>(&bytes).unwrap(), curve);
        assert!(serde_json::from_value::<Event>(json!({"type":"break", "x":1})).is_err());
    }

    #[test]
    fn empty_optional_fields_are_omitted() {
        let meta = json!({"title": "A", "symbols": []});
        let presentation: Presentation = serde_json::from_value(meta.clone()).unwrap();
        assert_eq!(presentation.plot, None);
        assert_eq!(serde_json::to_value(presentation).unwrap(), meta);

        let payload = json!({"events": [], "stop": "done"});
        let curve: Curve = serde_json::from_value(payload.clone()).unwrap();
        assert!(curve.powers.is_empty());
        assert_eq!(serde_json::to_value(curve).unwrap(), payload);
    }

    #[test]
    fn plot_viewport_is_independent_of_world_bounds() {
        let mut description = json!({
            "notation": "y = f(x)",
            "bounds": [-10.0, 10.0, -5.0, 5.0],
            "examples": ["x", "x^2"]
        });
        let mut plot: Plot = serde_json::from_value(description.clone()).unwrap();
        assert_eq!(plot.world, None);
        assert_eq!(serde_json::to_value(&plot).unwrap(), description);

        plot.world = Some([-15.0, 15.0, -6.0, 6.0]);
        description["world"] = json!(plot.world);
        assert_eq!(serde_json::from_value::<Plot>(description).unwrap(), plot);
    }
}
