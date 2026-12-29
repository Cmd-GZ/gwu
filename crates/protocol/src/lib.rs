//! 文本与图形端共用的本地消息。管道中每行一个 JSON 值，收发双方不交换可执行代码。

use std::io::{self, BufRead, Write};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Rooms,
    Join { room: String },
    Preview { mode: String, expression: String },
    Submit { mode: String, expression: String },
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Mode {
    pub id: String,
    pub title: String,
    pub symbols: Vec<Symbol>,
    /// 缺省时仍可按原来的文本协议使用。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot: Option<Plot>,
}

/// 绘图参数。坐标以世界单位计，颜色、字号和屏幕布局由客户端决定。
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Plot {
    pub notation: String,
    /// 初始取景范围 [x_min, x_max, y_min, y_max]，窗口可以在此基础上缩放。
    pub bounds: [f64; 4],
    /// 有限地图的实际边界，顺序同上。省略时只有取景范围。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<[f64; 4]>,
    pub examples: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Symbol {
    pub text: String,
    pub usage: String,
    pub description: String,
}

/// 原文中从 ^ 到指数末尾的半开区间，下标是从 0 起算的 Unicode 字符数。
/// 相互包含的区间表示嵌套上标，不改变提交的表达式。
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct PowerSpan {
    pub caret: usize,
    pub end: usize,
}

/// 顺序属于轨迹的一部分。Break 的前后是两段不相连的路径。
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Point { t: f64, x: f64, y: f64 },
    Break,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    Rooms {
        rooms: Vec<String>,
    },
    Joined {
        room: String,
        modes: Vec<Mode>,
    },
    /// 预览几何路径，不占发射编号。
    Preview {
        events: Vec<Event>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        powers: Vec<PowerSpan>,
        stop: String,
    },
    Shot {
        room: String,
        id: u64,
        mode: String,
        events: Vec<Event>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        powers: Vec<PowerSpan>,
        stop: String,
    },
    Rejected {
        reason: String,
    },
}

pub fn send(writer: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, message)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

/// 干净的 EOF 表示对方已关闭本地会话。
pub fn receive<T: DeserializeOwned>(reader: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let message = serde_json::from_str(&line)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(Some(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framing_preserves_text_and_coordinates() {
        let request = Request::Submit {
            mode: "m".into(),
            expression: "  x + \n\tπ ".into(),
        };
        let response = Reply::Shot {
            room: "R".into(),
            id: 42,
            mode: "m".into(),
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
        let mut bytes = Vec::new();
        send(&mut bytes, &request).unwrap();
        send(&mut bytes, &response).unwrap();
        let mut stream = bytes.as_slice();
        assert_eq!(receive(&mut stream).unwrap(), Some(request));
        assert_eq!(receive(&mut stream).unwrap(), Some(response));
        assert_eq!(receive::<Request>(&mut stream).unwrap(), None);
    }

    #[test]
    fn plot_viewport_is_independent_of_world_bounds() {
        let mut description = serde_json::json!({
            "notation": "y = f(x)",
            "bounds": [-10.0, 10.0, -5.0, 5.0],
            "examples": ["x", "x^2"]
        });
        let mut plot: Plot = serde_json::from_value(description.clone()).unwrap();
        assert_eq!(plot.world, None);
        assert_eq!(serde_json::to_value(&plot).unwrap(), description);

        plot.world = Some([-15.0, 15.0, -6.0, 6.0]);
        description["world"] = serde_json::json!(plot.world);
        assert_eq!(serde_json::from_value::<Plot>(description).unwrap(), plot);
    }

    #[test]
    fn submissions_cannot_supply_module_or_origin() {
        for extra in ["origin", "parser", "evaluator"] {
            let text = format!(r#"{{"type":"submit","mode":"m","expression":"x","{extra}":0}}"#);
            assert!(receive::<Request>(&mut text.as_bytes()).is_err());
        }
    }
}
