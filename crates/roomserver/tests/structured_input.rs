//! 多字段输入的对照。表单格式、内部校验和位置更新均由这个测试提供。
use gwu_framework::{Change, Core, Interface, Module, Registry, Route, Ruleset};
use gwu_protocol::Reply;
use gwu_roomserver::Session;
use serde_json::{Map, Value, json};

type Position = [f64; 2];
const AXES: [&str; 2] = ["x", "y"];

struct Shift;

impl Module<Position, Value> for Shift {
    fn metadata(&self, _: &Position) -> Option<Value> {
        Some(json!({"fields": [
            {"id": "axis", "label": "坐标轴", "type": "choice", "choices": AXES, "default": AXES[0]},
            {"id": "delta", "label": "位移", "type": "number", "unit": "m", "default": 1.0}
        ]}))
    }

    fn apply(
        &self,
        position: &Position,
        payload: Value,
    ) -> Result<Change<Position, Value>, String> {
        let fields = payload.as_object().ok_or("需要一组参数")?;
        if fields.len() != 2 {
            return Err("仅接受 axis 和 delta".into());
        }
        let name = payload["axis"].as_str().ok_or("需要指定坐标轴")?;
        let axis = AXES.iter().position(|&a| a == name).ok_or("未知坐标轴")?;
        let delta = payload["delta"].as_f64().ok_or("需要数值位移")?;
        let mut next = *position;
        next[axis] += delta;
        if !next[axis].is_finite() {
            return Err("坐标溢出".into());
        }
        Ok(Change::replace(next, json!(next)))
    }
}

#[test]
fn one_handler_accepts_the_same_fields_for_preview_and_submit() {
    let mut modules = Registry::default();
    let interface = Interface::new("shift/v1", "vec2/v1").with_preview();
    modules
        .register("offset", interface.clone(), || Ok(Shift))
        .unwrap();
    let core = Core::new("coordinates", vec![Route::new("move", "offset", interface)]);
    let room = modules.open(&core, &Ruleset::all(&core), [2., 3.]).unwrap();
    let mut session = Session::new("lab", room).unwrap();
    let Reply::Joined { actions, .. } = session.exchange(br#"{"type":"join","room":"lab"}"#) else {
        panic!("未收到动作声明")
    };
    // 接收端按声明填充默认值。起点只能由处理器读取房间状态取得。
    let [action] = actions.as_slice() else {
        panic!("只应看到一个动作")
    };
    assert!(action.preview);
    let fields = action.meta["fields"].as_array().unwrap();
    let defaults: Map<_, _> = fields
        .iter()
        .map(|field| {
            (
                field["id"].as_str().unwrap().to_owned(),
                field["default"].clone(),
            )
        })
        .collect();
    let mut payload = Value::Object(defaults);
    assert_eq!(payload, json!({"axis":"x","delta":1.0}));
    let message = |kind: &str, value: &Value| {
        serde_json::to_vec(&json!({"type":kind,"action":action.id,"payload":value})).unwrap()
    };
    let axis = fields.iter().find(|f| f["id"] == "axis").unwrap();
    payload["axis"] = axis["choices"][1].clone();
    assert_eq!(
        session.exchange(&message("preview", &payload)),
        Reply::Preview {
            action: action.id.clone(),
            payload: json!([2.0, 4.0])
        }
    );
    for invalid in [
        json!({"axis":"y"}),
        json!({"axis":"z","delta":1}),
        json!({"axis":"x","delta":"1"}),
        json!({"axis":"y","delta":1,"origin":[0,0]}),
    ] {
        for kind in ["preview", "submit"] {
            assert!(matches!(
                session.exchange(&message(kind, &invalid)),
                Reply::Rejected { .. }
            ));
        }
    }
    assert_eq!(*session.room().state(), [2., 3.]);
    // 同一参数写了两次，处理器无法知道哪个值才是玩家选中的。
    let ambiguous =
        br#"{"type":"submit","action":"move","payload":{"axis":"x","\u0061xis":"y","delta":3}}"#;
    let response = session.exchange(ambiguous);
    assert!(matches!(response, Reply::Rejected { .. }), "{response:?}");
    assert_eq!(*session.room().state(), [2., 3.]);
    for (id, y) in [(1, 4.), (2, 5.)] {
        assert_eq!(
            session.exchange(&message("submit", &payload)),
            Reply::Accepted {
                room: "lab".into(),
                id,
                action: action.id.clone(),
                payload: json!([2.0, y])
            }
        );
    }
}
