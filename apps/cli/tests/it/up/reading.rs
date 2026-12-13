//! Check the desktop render of a gateway reply and its inline HTML visual.

use ftll_protocol::{ItemStatus, TurnItemBody, visual::Source};
use serde_json::{Value, json};

use super::{gateway_thread, gateway_tool_turn};
use crate::e2e_composer::{run_desktop_at_size, snapshot};

const PROMPT: &str = r#"Call ftll_visual once with action "html", title "Packing list" and html "<p>Two boxes ready</p>". Use no other tools. Then reply with exactly this Markdown, preserving the blank lines:

```mermaid
flowchart LR
A[Pack boxes] --> B[Print labels]
```

$$
\frac{12}{2} = 6
$$

Ship on Friday."#;

fn element<'a>(tree: &'a [Value], key: &str) -> &'a Value {
    tree.iter()
        .find(|e| e["inert"] != true && e["key"] == key)
        .unwrap_or_else(|| panic!("missing {key}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/reading.sh"]
async fn render_a_gateway_reply() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, thread) = gateway_thread(data.path(), folder.path()).await;
    let id = thread.id;
    gateway_tool_turn(&mut app, &id, PROMPT, &["ftll_visual"]).await;
    let state = snapshot(&mut app, &id).await;
    let visual = state.items.iter().find(|item| {
        let TurnItemBody::Tool { name, input, .. } = &item.body else { return false };
        item.status == ItemStatus::Completed
            && matches!(Source::of_tool(name, input), Some(Source::Html { html, .. }) if html.contains("Two boxes ready"))
    }).expect("completed HTML visual");
    let row = format!("thread-{id}");
    let picture = format!("visual-picture-{}", visual.id);
    let script = json!([
        {"t":0.1,"key":row,"wait_s":60},
        {"t":0.2,"type":"move","key":picture,"wait_s":60},
        {"t":0.3,"type":"move","key":"math","wait_s":60},
        {"t":0.4,"type":"mark","name":"before"},
        {"t":0.5,"key":format!("visual-expand-{}",visual.id),"wait_s":60},
        {"t":0.6,"type":"move","key":"visual-expanded-body","wait_s":60},
        {"t":0.8,"type":"mark","name":"after"}
    ]);
    let (reply, expanded) = run_desktop_at_size(data.path(), up.addr, script, "1180x1120").await;
    for key in [&picture[..], "math"] {
        assert!(element(&reply, key)["rect"][3].as_f64().unwrap() > 0.0);
    }
    let formula = element(&reply, "math");
    assert_eq!(formula["role"], "img");
    assert_eq!(formula["label"], r"\frac{12}{2} = 6");
    for label in ["Pack boxes", "Print labels"] {
        assert!(reply.iter().any(|e| e["text"] == label), "missing node {label}");
    }
    element(&expanded, "visual-expanded");
    println!(
        "The desktop rendered both Mermaid nodes, the formula and the inline HTML picture, then expanded the picture."
    );
    up.stop();
}
