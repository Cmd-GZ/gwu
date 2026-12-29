//! 文本与图形端共用的本地消息。管道中每行一个 JSON 值，收发双方不交换可执行代码。

use std::io::{self, BufRead, Write};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Rooms,
    Join { room: String },
    Reset,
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

/// 本地绘图实验。坐标以世界单位计，颜色、字号和屏幕布局由客户端决定。
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Plot {
    pub notation: String,
    /// 初始取景范围 [x_min, x_max, y_min, y_max]，窗口可以在此基础上缩放。
    pub bounds: [f64; 4],
    /// 有限地图的实际边界，顺序同上。省略时只有取景范围。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<[f64; 4]>,
    pub examples: Vec<String>,
    pub discs: Vec<Disc>,
    /// 是否允许恢复本房间的初始地形与目标。镜头复位不需要发请求。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_reset: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Disc {
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    pub label: String,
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

/// 房间已结算的场景变化，按 t 排序。客户端只同步播放，不重新判碰。
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Effect {
    /// 移除当前 discs 列表中给定下标的目标。坐标是接触点而非圆心。
    TargetHit {
        t: f64,
        x: f64,
        y: f64,
        target: usize,
    },
    /// 在接触点扣掉一个圆，追加到场景的洞列表。
    Crater { t: f64, x: f64, y: f64, radius: f64 },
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
    /// 可在本地练习时预览几何路径。预览不结算、不占发射编号。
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
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        effects: Vec<Effect>,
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
            effects: vec![
                Effect::TargetHit {
                    t: 0.2,
                    x: 1.,
                    y: 0.,
                    target: 1,
                },
                Effect::Crater {
                    t: 0.8,
                    x: 4.,
                    y: -1.,
                    radius: 1.25,
                },
            ],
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
    fn submissions_cannot_supply_module_or_origin() {
        for extra in ["origin", "parser", "evaluator"] {
            let text = format!(r#"{{"type":"submit","mode":"m","expression":"x","{extra}":0}}"#);
            assert!(receive::<Request>(&mut text.as_bytes()).is_err());
        }
    }
}
