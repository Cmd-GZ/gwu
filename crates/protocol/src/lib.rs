//! 本地房间每行收发一个 JSON 对象。房间分别声明可提交的动作和主动发布的更新流。
//! 载荷与元数据由双方按声明解释。使用 decode 或 receive 读取消息。

pub mod json;
pub use json::decode;

use std::io::{self, BufRead, Write};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

/// 加入时可见的单个动作。客户端使用 id 提交，按 input 和 output 选择编解码方式。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub id: String,
    pub input: String,
    pub output: String,
    pub preview: bool,
    pub meta: Value,
}

/// 由房间主动发布，客户端按 id 辨认来源，按 output 解读载荷。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Stream {
    pub id: String,
    pub output: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    #[serde(deserialize_with = "no_fields")]
    Rooms,
    Join {
        room: String,
    },
    Preview {
        action: String,
        payload: Value,
    },
    Submit {
        action: String,
        payload: Value,
    },
}

// Serde 默认会忽略内部标记的单元变体上的额外字段。Rooms 也必须严格校验。
fn no_fields<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<(), D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Empty {}
    Empty::deserialize(deserializer).map(|_| ())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reply {
    Rooms {
        rooms: Vec<String>,
    },
    Joined {
        room: String,
        #[serde(deserialize_with = "json::objects")]
        actions: Vec<Offer>,
        #[serde(
            default,
            deserialize_with = "json::objects",
            skip_serializing_if = "Vec::is_empty"
        )]
        streams: Vec<Stream>,
    },
    Preview {
        action: String,
        payload: Value,
    },
    Accepted {
        room: String,
        id: u64,
        action: String,
        payload: Value,
    },
    /// 已提交动作的主动通知。与该次提交共用编号，不充当接收者待答请求的回执。
    Notice {
        room: String,
        id: u64,
        action: String,
        payload: Value,
    },
    /// 宿主推进时钟产生的更新，独立于玩家的提交编号。
    Update {
        room: String,
        tick: u64,
        stream: String,
        payload: Value,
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
    let message = decode(line.as_bytes())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(Some(message))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn framing_preserves_text_and_coordinates() {
        let request = Request::Submit {
            action: "move".into(),
            payload: json!([-15.514020735326524_f64, 1e-120]),
        };
        let accepted = Reply::Accepted {
            room: "R".into(),
            id: u64::MAX,
            action: "move".into(),
            payload: json!({"label": "  ↗\n\tπ ", "position": [f64::MAX, f64::MIN_POSITIVE]}),
        };
        let notice = Reply::Notice {
            room: "R".into(),
            id: u64::MAX,
            action: "move".into(),
            payload: Value::Null,
        };
        let update = Reply::Update {
            room: "R".into(),
            tick: 1,
            stream: "position".into(),
            payload: json!([0.1, -1.0]),
        };
        let mut bytes = Vec::new();
        send(&mut bytes, &request).unwrap();
        send(&mut bytes, &accepted).unwrap();
        send(&mut bytes, &notice).unwrap();
        send(&mut bytes, &update).unwrap();
        assert_eq!(bytes.iter().filter(|&&b| b == b'\n').count(), 4);
        let mut stream = bytes.as_slice();
        assert_eq!(receive(&mut stream).unwrap(), Some(request));
        assert_eq!(receive(&mut stream).unwrap(), Some(accepted));
        assert_eq!(receive(&mut stream).unwrap(), Some(notice));
        assert_eq!(receive(&mut stream).unwrap(), Some(update));
        assert_eq!(receive::<Reply>(&mut stream).unwrap(), None);
    }

    #[test]
    fn streams_are_independent_of_actions_and_omitted_when_empty() {
        let joined = |streams| Reply::Joined {
            room: "R".into(),
            actions: vec![],
            streams,
        };
        let mut message = json!({"type": "joined", "room": "R", "actions": []});
        assert_eq!(serde_json::to_value(joined(vec![])).unwrap(), message);
        assert_eq!(
            serde_json::from_value::<Reply>(message.clone()).unwrap(),
            joined(vec![])
        );

        let reply = joined(vec![Stream {
            id: "position".into(),
            output: "vec2/v1".into(),
        }]);
        message["streams"] = json!([{"id":"position", "output":"vec2/v1"}]);
        assert_eq!(serde_json::to_value(&reply).unwrap(), message);
        assert_eq!(
            serde_json::from_value::<Reply>(message.clone()).unwrap(),
            reply
        );
        message["streams"][0]["module"] = json!("private");
        assert!(serde_json::from_value::<Reply>(message).is_err());
        assert!(
            decode::<Reply>(
                br#"{"type":"update","room":"R","tick":1,"action":"move","payload":[3,4]}"#
            )
            .is_err()
        );
    }

    #[test]
    fn envelopes_require_named_fields_and_preserve_payload_types() {
        for line in [
            r#"["rooms"]"#,
            r#"["join","R"]"#,
            r#"["submit","move",[1,2]]"#,
            r#"{"type":"submit","action":"a","action":"b","payload":0}"#,
            r#"{"type":"submit","mode":"a","expression":"x"}"#,
        ] {
            assert!(decode::<Request>(line.as_bytes()).is_err(), "{line}");
            assert!(receive::<Request>(&mut line.as_bytes()).is_err(), "{line}");
        }
        let reply = br#"["accepted","R",1,"move",[1,2]]"#;
        assert!(decode::<Reply>(reply).is_err());
        assert!(receive::<Reply>(&mut reply.as_slice()).is_err());

        for payload in [
            json!(42),
            json!([1, 2]),
            json!("text"),
            json!(true),
            json!(null),
            json!({"type": "x"}),
        ] {
            let line = format!(r#"  {{"type":"submit","action":"a","payload":{payload}}}"#);
            assert_eq!(
                decode::<Request>(line.as_bytes()).unwrap(),
                Request::Submit {
                    action: "a".into(),
                    payload
                }
            );
        }
    }

    #[test]
    fn keys_are_unique_per_object_after_json_escapes_are_decoded() {
        let read = |body: &str| {
            let text = format!(r#"{{"type":"submit","action":"a","payload":{body}}}"#);
            decode::<Request>(text.as_bytes())
        };
        for body in [
            r#"{"":1,"":null}"#,
            r#"[{"x":{"a":2},"x":false}]"#,
            r#"{"a":[{"k":0,"\u006B":1}]}"#,
            r#"{"🚀":false,"\ud83d\ude80":true}"#,
            r#"{"a\"{":1,"a\u0022{":2}"#,
        ] {
            assert!(
                read(body).unwrap_err().to_string().contains("重复"),
                "{body}"
            );
        }
        let valid = r#"{"k":[{"k":1},{"k":2}],"x":"{\"k\":3,\"k\":4}","a:b":"1e-9999"}"#;
        assert!(read(valid).is_ok());
        let invalid =
            br#"{"type":"accepted","room":"r","action":"a","id":1,"payload":{"x":2,"x":3}}"#;
        assert!(decode::<Reply>(invalid).is_err());
    }

    #[test]
    fn integer_zero_does_not_change_signed_floats_exponents_or_text() {
        let text = br#"{"type":"submit","action":"a","payload":{
            "-0":[-0, -0 , -0.0, -0e-0, 1e-0, -0.5, "\"[-0, -0]"], "last":-0}}"#;
        let Request::Submit { payload, .. } = decode(text).unwrap() else {
            unreachable!()
        };
        let numbers = &payload["-0"];
        for value in [&numbers[0], &numbers[1], &payload["last"]] {
            assert_eq!(value.as_i64(), Some(0));
        }
        for value in [&numbers[2], &numbers[3]] {
            assert!(value.is_f64());
            assert_eq!(value.as_f64().unwrap().to_bits(), (-0.0_f64).to_bits());
        }
        assert_eq!(numbers[4], 1.0);
        assert_eq!(numbers[5], -0.5);
        assert_eq!(numbers[6], "\"[-0, -0]");
        assert!(decode::<serde_json::Value>(br#"{"x":-00}"#).is_err());
    }

    #[test]
    fn number_boundaries_do_not_turn_distinct_inputs_into_the_same_value() {
        let read = |n: &str| {
            let msg = format!(r#"{{"type":"submit","action":"a","payload":{{"arg":[{n}]}}}}"#);
            decode::<Request>(msg.as_bytes())
        };
        for invalid in [
            "18446744073709551616",
            "18446744073709551617",
            "-9223372036854775809",
            "1e-500",
            "-9.1E-999",
            "1e500",
        ] {
            assert!(read(invalid).is_err(), "{invalid}");
        }
        assert!(read(&format!("0.{}1", "0".repeat(325))).is_err());
        for valid in [
            "18446744073709551615",
            "-9223372036854775808",
            "0.0e-500",
            "-5e-324",
            "2.2250738585072014e-308",
            "1.7976931348623157e308",
            r#""1e-500 \"18446744073709551616\" \\""#,
            r#"{"1e-500":"18446744073709551617"}"#,
        ] {
            let original = read(valid).unwrap();
            let message = serde_json::to_vec(&original).unwrap();
            assert_eq!(decode::<Request>(&message).unwrap(), original);
        }
        let special = r#"{"$serde_json::private::Number":"3"}"#;
        let Request::Submit { payload, .. } = read(special).unwrap() else {
            unreachable!()
        };
        assert!(payload["arg"][0].is_object());
    }

    #[test]
    fn joined_requires_named_offers_and_streams_but_allows_array_metadata() {
        let mut msg = json!({
            "type":"joined", "room":"lab",
            "actions":[{"id":"a","input":"i","output":"o","preview":true,"meta":[2,3]}],
            "streams":[{"id":"notice","output":"o"}]
        });
        assert!(decode::<Reply>(&serde_json::to_vec(&msg).unwrap()).is_ok());
        for (field, row) in [
            ("actions", json!(["a", "i", "o", true, [2, 3]])),
            ("streams", json!(["notice", "o"])),
        ] {
            let original = std::mem::replace(&mut msg[field][0], row);
            assert!(
                decode::<Reply>(&serde_json::to_vec(&msg).unwrap()).is_err(),
                "{msg}"
            );
            msg[field][0] = original;
        }
    }

    #[test]
    fn the_envelope_is_strict_but_meta_and_payload_are_opaque() {
        let mut joined = json!({
            "type": "joined", "room": "R", "actions": [{
                "id": "a", "input": "in/v1", "output": "out/v1", "preview": true,
                "meta": {"custom": [true, null], "type": "label"}
            }]
        });
        let reply: Reply = serde_json::from_value(joined.clone()).unwrap();
        assert_eq!(serde_json::to_value(reply).unwrap(), joined);
        joined["actions"][0]["module"] = json!("private");
        assert!(serde_json::from_value::<Reply>(joined).is_err());

        for mut message in [
            json!({"type": "rooms"}),
            json!({"type": "join", "room": "R"}),
            json!({"type": "preview", "action": "a", "payload": {"tick": 1}}),
            json!({"type": "submit", "action": "a", "payload": null}),
        ] {
            let request: Request = serde_json::from_value(message.clone()).unwrap();
            assert_eq!(serde_json::to_value(request).unwrap(), message);
            message["tick"] = json!(1);
            assert!(serde_json::from_value::<Request>(message).is_err());
        }
        assert!(
            serde_json::from_value::<Reply>(json!({"type": "rejected", "reason": "bad", "id": 1}))
                .is_err()
        );
    }

    #[test]
    fn invalid_lines_do_not_consume_the_next_message() {
        let mut stream = br#"{
{"type":"tick"}
{"type":"submit","action":"a"}
{"type":"submit","action":"a","payload":0,"module":"other"}
{"type":"rooms"}
"#
        .as_slice();
        for _ in 0..4 {
            let error = receive::<Request>(&mut stream).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        }
        assert_eq!(receive(&mut stream).unwrap(), Some(Request::Rooms));
    }
}
