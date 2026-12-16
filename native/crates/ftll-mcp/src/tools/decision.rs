//! Shared contract for Construct approvals and agent-authored decisions.

use ftll_protocol::queue::{Decision, Diagram};
use serde_json::{Value, json};

use crate::ToolResult;

pub const USAGE: &str = "Supply decision_card with context, links (use {kind:'source',label:'…'} for this thread), why_human and options with a label and consequence each. Include a diagram when it explains the choice, especially for architecture.";

pub fn schema() -> Value {
    json!({
        "type":"object", "description":USAGE,
        "required":["context","why_human","links","options"],
        "properties":{
            "question":{"type":"string","description":"Required for Construct approvals. Omit when the title or question already names the decision."},
            "context":{"type":"string"}, "why_human":{"type":"string"},
            "recommendation":{"type":"string"},
            "links":{"type":"array","minItems":1,"maxItems":8,"items":{
                "type":"object","required":["kind","label"],
                "properties":{"kind":{"enum":["source","thread","web"]},"label":{"type":"string","description":"Name the evidence and relevant numbers."},
                    "thread":{"type":"string"},"url":{"type":"string","description":"HTTPS link to a PR, issue or measurement."}}
            }},
            "options":{"type":"array","items":{
                "type":"object","required":["label","consequence"],
                "properties":{"label":{"type":"string","description":"Same order and spelling as the offered answers. For Construct approvals use Approve, Decline."},
                    "consequence":{"type":"string"},
                    "diagram":{"type":"object","required":["action"],"properties":{
                        "action":{"enum":["mermaid","chart"]},"source":{"type":"string","description":"Mermaid flowchart."},
                        "title":{"type":"string"},"spec":{"type":"object","description":"An ftll_visual chart spec."}
                    }}
                }
            }}
        }
    })
}

pub fn check(card: &mut Decision, title: Option<&str>, labels: &[String]) -> Result<(), ToolResult> {
    card.check(title, labels).map_err(ToolResult::error)?;
    for diagram in card.options.iter().filter_map(|o| o.diagram.as_ref()) {
        match diagram {
            Diagram::Chart { .. } => {
                super::visual::parse(&json!(diagram))?;
            }
            Diagram::Mermaid { source } => {
                if source.contains("```")
                    || source.lines().count() > 24
                    || !matches!(source.split_whitespace().next(), Some("flowchart" | "graph"))
                    || !source.contains("-->")
                {
                    return Err(ToolResult::error(
                        "Use a Mermaid flowchart of at most 24 lines, without code fences.",
                    ));
                }
            }
        }
    }
    Ok(())
}
