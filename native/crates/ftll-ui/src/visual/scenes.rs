//! Agents' visuals (V1) as snapshot scenes: a chart drawn natively, a table with stat tiles and a
//! diagram as the commander renders them (the app never links Blitz, so these show PNGs
//! `cargo run -p ftll-visual --example fixtures` rendered from `ftll-visual/samples`), the
//! expanded view, and a render that failed.

use ftll_protocol::visual::TOOL;
use ftll_protocol::{ItemStatus, RunStatus, TurnItemBody, TurnItemId};
use serde_json::{Value, json};

use crate::app::State;
use crate::thread::scenes::{Script, reply, user};

pub const TABLE_HTML: &str = include_str!("../../../ftll-visual/samples/2-table.html");
pub const FLOW_HTML: &str = include_str!("../../../ftll-visual/samples/4-flow.html");
const TABLE_DARK: &[u8] = include_bytes!("../../assets/visual/table-dark.png");
const TABLE_LIGHT: &[u8] = include_bytes!("../../assets/visual/table-light.png");
const FLOW_DARK: &[u8] = include_bytes!("../../assets/visual/flow-dark.png");
const FLOW_LIGHT: &[u8] = include_bytes!("../../assets/visual/flow-light.png");

/// An `ftll_visual` call that finished, as a transcript item.
pub fn visual(input: Value) -> TurnItemBody {
    TurnItemBody::Tool {
        name: TOOL.into(),
        input,
        output: Some("Posted to this thread.".into()),
        images: vec![],
        metadata: Value::Null,
    }
}

pub fn bar_chart() -> Value {
    json!({ "action": "chart", "title": "Clean build time by crate", "spec": {
        "kind": "bar",
        "x": { "categories": ["stylo", "ftll-ui", "rune", "iroh", "sqlite", "serde"] },
        "y": { "label": "Seconds", "unit": "s" },
        "series": [
            { "name": "Before", "values": [54, 36, 27, 14, 8, 5] },
            { "name": "After", "values": [41, 30, 27, 12, 8, 4] }
        ]
    }})
}

fn line_chart() -> Value {
    json!({ "action": "chart", "title": "Frame time while streaming", "spec": {
        "kind": "line",
        "height": 180,
        "x": { "categories": ["0 s", "10 s", "20 s", "30 s", "40 s", "50 s", "60 s"] },
        "y": { "unit": "ms", "min": 0 },
        "series": [
            { "name": "p99", "values": [3.1, 3.4, 2.9, 3.8, 3.3, 3.0, 3.2] },
            { "name": "p50", "values": [1.2, 1.3, 1.1, 1.4, 1.2, 1.2, 1.3] }
        ]
    }})
}

/// Shows `bytes` for the item in the theme, as if the commander had rendered it, decoded now.
fn preload(s: &mut State, item: &str, dark: bool, bytes: &[u8]) {
    let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    s.visuals.preload(&cache, &TurnItemId::from(item), dark, bytes);
}

pub fn totals(s: &mut State) {
    let mut script = Script::default();
    let days = (1..=15).map(|day| format!("Dec {day}")).collect::<Vec<_>>();
    let chart = json!({"action":"chart","title":"Completed runs","spec":{
        "kind":"bar","stacked":true,
        "x":{"categories":days,"label":"Last 15 days"},"y":{"label":"Runs"},
        "series":[{"name":"Passed","values":[3,7,5,8,6,10,7,9,8,11,8,10,9,11,12]},
                  {"name":"Failed","values":[0,1,0,0,1,0,0,1,0,0,0,0,0,0,1]}]
    }});
    script
        .run("r1", RunStatus::Completed)
        .item("u1", ItemStatus::Completed, user("Show me the run totals."))
        .item("v1", ItemStatus::Completed, visual(chart));
    script.apply(s, "Run totals");
}

/// Two native charts, under the question that asked for them.
pub fn chart(s: &mut State) {
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item(
            "u1",
            ItemStatus::Completed,
            user("How did the build change? Chart it."),
        )
        .item("v1", ItemStatus::Completed, visual(bar_chart()))
        .item("v2", ItemStatus::Completed, visual(line_chart()))
        .item(
            "a1",
            ItemStatus::Completed,
            reply("Stylo got 13 s faster; the rest held."),
        );
    script.apply(s, "Build time");
}

/// A table with stat tiles, rendered by the commander.
pub fn html(s: &mut State) {
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item("u1", ItemStatus::Completed, user("Summarise the release checks."))
        .item(
            "v1",
            ItemStatus::Completed,
            visual(json!({ "action": "html", "title": "Release checks", "html": TABLE_HTML })),
        )
        .item(
            "a1",
            ItemStatus::Completed,
            reply("One crate failed: ftll-visual."),
        );
    script.apply(s, "Release checks");
    preload(s, "v1", true, TABLE_DARK);
    preload(s, "v1", false, TABLE_LIGHT);
}

/// A flow diagram, rendered by the commander.
pub fn diagram(s: &mut State) {
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item("u1", ItemStatus::Completed, user("Draw how a visual gets here."))
        .item(
            "v1",
            ItemStatus::Completed,
            visual(json!({ "action": "html", "title": "Data flow", "html": FLOW_HTML })),
        );
    script.apply(s, "Visual flow");
    preload(s, "v1", true, FLOW_DARK);
    preload(s, "v1", false, FLOW_LIGHT);
}

/// The diagram open full size.
pub fn expanded(s: &mut State) {
    diagram(s);
    s.expand_visual(Some("v1".into()));
}

/// A render the commander refused: the reason, and the source.
pub fn failed_source(s: &mut State) {
    failed(s);
    s.toggle("visual-source-v1");
}

pub fn failed(s: &mut State) {
    let diagram = r#"<div class="flow">
  <div class="node">Client</div> → <div class="node">Construct</div>
</div>"#;
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item("u1", ItemStatus::Completed, user("Show the dependency graph."))
        .item(
            "v1",
            ItemStatus::Completed,
            visual(json!({ "action": "html", "title": "Dependency graph", "html": diagram })),
        );
    script.apply(s, "Dependency graph");
    let reason = "The render took more than 10 seconds.";
    s.visuals.fail(&TurnItemId::from("v1"), true, reason);
    s.visuals.fail(&TurnItemId::from("v1"), false, reason);
}

/// The call an agent on the user's gateway (claude-haiku-5-5) made in the real e2e run
/// (`apps/cli/tests/it/e2e_visual.rs`), as it posted it.
pub fn e2e(s: &mut State) {
    let call: Value = serde_json::from_str(include_str!("e2e.json")).unwrap_or(Value::Null);
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item(
            "u1",
            ItemStatus::Completed,
            user(
                "Use the ftll_visual tool (action \"chart\") to show me a bar chart of how long these crates \
                 take to build: stylo 54 s, ftll-ui 36 s, rune 27 s, iroh 14 s. Then reply with one short sentence.",
            ),
        )
        .item("v1", ItemStatus::Completed, visual(call));
    script.apply(s, "Crate build times");
}
