use gwu_framework::{Position, Ruleset};
use gwu_protocol::{PowerSpan, Reply, Request};
use gwu_roomserver::{EXAMPLE_PACK, LocalSession, local_modules};
use gwu_wasm_expressions::{Lab, Point};
use gwu_wasm_host::Cache;
use std::path::Path;

#[test]
fn infix_caret_sites_match_native_practice_previews() -> Result<(), Box<dyn std::error::Error>> {
    let modules = local_modules(EXAMPLE_PACK)?;
    let mut session = LocalSession::new(&modules)?;
    let joined = session.handle(Request::Join {
        room: "练习场".into(),
    })?;
    assert!(matches!(joined, Reply::Joined { .. }));

    let lab = Lab::load(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        None,
        &mut Cache::new(),
    )?;
    let room = lab.open(&Ruleset::only(&["normal"]), Point { x: 1.5, y: 0. })?;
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
            mode: "normal".into(),
            expression: source.into(),
        })?;
        let Reply::Preview { powers, .. } = reply else {
            panic!("练习场未返回预览 {source:?}");
        };
        assert_eq!(powers.len(), source.matches('^').count(), "{source:?}");

        let answer = room.evaluate("normal", source)?;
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
