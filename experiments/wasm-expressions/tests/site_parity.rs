use gwu_expressions::{Position, Ruleset};
use gwu_local::{local_modules, local_session};
use gwu_plot_protocol::{Curve, Formula, INPUT, OUTPUT, PowerSpan};
use gwu_protocol::{Reply, Request};
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;
use std::path::Path;

#[test]
fn infix_caret_sites_match_local_room_previews() -> Result<(), Box<dyn std::error::Error>> {
    let modules = local_modules(None)?;
    let mut session = local_session(&modules)?;
    let joined = session.handle(Request::Join {
        room: "Local Room".into(),
    })?;
    let Reply::Joined { actions, .. } = joined else {
        panic!("无法加入 Local Room");
    };
    let normal = actions.iter().find(|offer| offer.id == "normal").unwrap();
    assert_eq!(normal.input, INPUT);
    assert_eq!(normal.output, OUTPUT);
    assert!(normal.preview);

    let lab = Lab::load(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        None,
        &mut Cache::new(),
    )?;
    let pipelines = lab.bind(&Ruleset::only(&["normal"]), Point { x: 1.5, y: 0. })?;
    for source in [
        "2sin(pi/2) x",
        "x^2/1",
        // 这三式都等于 16，分组和上标范围却不同。
        "2^2^2",
        "2^(2^2)",
        "(2^2)^2",
        "2^-2^2",
        "　2^3^2  x",
        "( x ^　2\t) ^ \n-2   \n",
        "2 ^ - (3\t^ 2  )  \n x",
        "2 ^ sin( (x^2) )　+ 1",
        "(1+(2.718281828)^(-99(x-1.5)))^(-1)",
    ] {
        let reply = session.handle(Request::Preview {
            action: normal.id.clone(),
            payload: serde_json::to_value(Formula {
                expression: source.into(),
            })?,
        })?;
        let Reply::Preview { action, payload } = reply else {
            panic!("Local Room 未返回预览 {source:?}");
        };
        assert_eq!(action, normal.id);
        let Curve { powers, .. } = serde_json::from_value(payload)?;
        assert_eq!(powers.len(), source.matches('^').count(), "{source:?}");

        let answer = pipelines.evaluate("normal", source)?;
        let sites = answer.sites.expect("默认解析器应返回 sites/v1");
        let chars: Vec<_> = source.chars().collect();
        // 保留后缀顺序，右结合时内层上标应先于外层出现。
        let actual: Vec<_> = sites
            .into_iter()
            .filter(|s| s.position == Position::Infix && chars[s.token.clone()] == ['^'])
            .map(|s| PowerSpan {
                caret: s.token.start,
                end: s.scope_end,
            })
            .collect();
        assert_eq!(actual, powers, "{source:?}");
    }
    Ok(())
}
