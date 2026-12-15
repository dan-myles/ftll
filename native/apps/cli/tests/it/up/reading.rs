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

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a macOS window and voice. Run scripts/e2e/macos.sh up::reading::quote_in_a_window"]
async fn quote_in_a_window() {
    use super::{WAIT, gateway_turn, macos::Desktop};
    use ftll_protocol::{Event, RunOutcome, StreamItem};
    use tokio::time::timeout;

    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, thread) = gateway_thread(data.path(), folder.path()).await;
    let id = thread.id;
    gateway_turn(
        &mut app,
        &id,
        "No tools. Reply with exactly this sentence: Ship on Friday.",
    )
    .await;
    let first = snapshot(&mut app, &id).await;
    let read = format!("read-{}", first.runs[0].id);
    let mut ui = Desktop::open(data.path(), &up, &["--size", "1280x760"]).await;
    ui.click("main", &format!("thread-{id}")).await;
    ui.wait("main", &read).await;

    // Waiting for the field drains queued input even if the window is covered.
    async fn tree(ui: &mut Desktop) -> Vec<Value> {
        ui.wait("main", "composer-input").await;
        let mut result = ui.call("tree", json!({"window":"main"})).await;
        serde_json::from_value(result["tree"]["elements"].take()).unwrap()
    }

    ui.click("main", "composer-input").await;
    for (shift, key) in [(true, "transcript-focus"), (false, "composer-input")] {
        ui.call(
            "input",
            json!({"window":"main","type":"key","name":"F6","shift":shift}),
        )
        .await;
        assert_eq!(
            element(&tree(&mut ui).await, key)["focused"],
            true,
            "focus on {key}"
        );
    }
    println!("Shift+F6 focused the transcript and F6 returned to the composer.");

    // The desktop polls the host's isSpeaking() on each frame until the voice finishes.
    // Leave Dictate untouched: starting it would request access to a live microphone.
    ui.click("main", &read).await;
    let speaking = tree(&mut ui).await;
    assert_eq!(element(&speaking, &read)["label"], "Stop reading");
    timeout(WAIT, async {
        loop {
            let current = tree(&mut ui).await;
            if element(&current, &read)["label"] == "Read aloud" {
                break;
            }
        }
    })
    .await
    .expect("system voice finished");
    println!("The macOS voice started and returned to Read aloud at the end of the reply.");

    let reply = tree(&mut ui).await;
    let line = reply
        .iter()
        .find(|e| e["text"] == "Ship on Friday." && e["inert"] != true)
        .expect("reply paragraph");
    let width = line["rect"][2].as_f64().unwrap();
    ui.call(
        "input",
        json!({"window":"main","type":"drag","key":line["key"],"dx":-width/2.0}),
    )
    .await;
    ui.click("main", "quote-selection").await;
    ui.wait("main", "context-1").await;
    let draft = tree(&mut ui).await;
    assert_eq!(element(&draft, "context-1")["label"], "Quote, Ship on Friday.");
    assert_eq!(element(&draft, "composer-input")["focused"], true);
    assert_eq!(snapshot(&mut app, &id).await.runs.len(), 1);
    println!("Quote focused the composer with one chip and did not send.");

    let prompt = "Reply only with the quoted weekday.";
    ui.call("input", json!({"window":"main","type":"type","text":prompt}))
        .await;
    assert_eq!(element(&tree(&mut ui).await, "composer-input")["text"], prompt);
    ui.call("input", json!({"window":"main","type":"key","name":"Enter"}))
        .await;
    let sent = tree(&mut ui).await;
    assert!(!sent.iter().any(|e| e["key"] == "context-1" && e["inert"] != true));
    let outcome = timeout(WAIT, async {
        loop {
            if let StreamItem::Event(record) = app.next_item_within(WAIT).await
                && let Event::RunFinished { thread, outcome, .. } = record.event
                && thread == id
            {
                break outcome;
            }
        }
    })
    .await
    .expect("the quoted turn finished");
    assert_eq!(outcome, RunOutcome::Completed);
    let state = snapshot(&mut app, &id).await;
    assert_eq!(state.runs.len(), 2);
    let second = &state.runs[1].id;
    let messages: Vec<_> = state
        .items
        .iter()
        .filter(|item| item.run.as_ref() == Some(second))
        .filter_map(|item| match &item.body {
            TurnItemBody::UserMessage { text, .. } | TurnItemBody::AssistantMessage { text, .. } => {
                Some(text.trim())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        messages,
        [format!("> Ship on Friday.\n\n{prompt}"), "Friday".into()]
    );
    println!("The chip cleared on send. OpenCode received the block quote and answered Friday.");
    ui.quit().await;
    up.stop();
}
