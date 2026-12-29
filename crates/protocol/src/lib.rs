//! 本地文本实验用的进程间消息。每行一个 JSON 值，收发双方不交换可执行代码。

use std::io::{self, BufRead, Write};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Rooms,
    Join { room: String },
    Submit { mode: String, expression: String },
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Mode {
    pub id: String,
    pub title: String,
    pub symbols: Vec<Symbol>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Symbol {
    pub text: String,
    pub usage: String,
    pub description: String,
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
    Shot {
        room: String,
        id: u64,
        mode: String,
        events: Vec<Event>,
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
