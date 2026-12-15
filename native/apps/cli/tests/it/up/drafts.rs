//! The stash and character limit on the desktop, with a real gateway turn.

use ftll_protocol::composer::MAX_PROMPT_CHARS;
use ftll_protocol::{RunOutcome, TurnItemBody};
use serde_json::{Value, json};

use super::{gateway_thread, local_auth};
use crate::e2e_composer::{run_desktop, snapshot};
use crate::e2e_delegate::finished;

fn draft(tree: &[Value]) -> &str {
    let input = tree
        .iter()
        .find(|e| e["key"] == "composer-input" && e["inert"] != true)
        .expect("active composer");
    input["text"].as_str().unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/drafts.sh"]
async fn stash_and_restore_around_a_refused_prompt() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, thread) = gateway_thread(data.path(), folder.path()).await;
    let id = thread.id;
    let prompt = "Reply with just the word Marigold.";
    // Large pastes turn into attachments. Paste in chunks and finish with
    // a two-byte character to distinguish characters from bytes.
    let limit = MAX_PROMPT_CHARS;
    let chunk = "abc ".repeat(limit / 16);
    assert_eq!(chunk.len() * 4, limit);
    let script = json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"type":"move","key":"transcript-empty","wait_s":60},
        {"t":0.3,"focus_key":"composer-input","wait_s":60},
        {"t":0.4,"paste":prompt},
        {"t":0.5,"type":"key","cmd":true,"name":"s"},
        {"t":0.6,"type":"mark","name":"before"},
        {"t":0.7,"paste":chunk},
        {"t":0.8,"paste":chunk},
        {"t":0.9,"paste":chunk},
        {"t":1.0,"paste":chunk},
        {"t":1.1,"type":"move","key":"composer-length","wait_s":60},
        {"t":1.2,"type":"ime","commit":"é"},
        {"t":1.3,"type":"key","name":"Enter"},
        {"t":1.5,"type":"mark","name":"after"}
    ]);
    let (empty, refused) = run_desktop(data.path(), up.addr, script).await;
    assert!(draft(&empty).is_empty());
    assert_eq!(draft(&refused).chars().count(), limit + 1);
    assert!(
        refused
            .iter()
            .any(|e| e["key"] == "composer-length" && e["text"] == format!("{} / {limit}", limit + 1))
    );
    assert!(refused.iter().any(|e| {
        e["text"]
            .as_str()
            .is_some_and(|text| text.contains(&format!("over {limit} characters")))
    }));
    assert!(snapshot(&mut app, &id).await.runs.is_empty());
    println!("An oversized draft stayed in the composer after Return. No run started.");

    let script = json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"type":"move","key":"transcript-empty","wait_s":60},
        {"t":0.3,"focus_key":"composer-input","wait_s":60},
        {"t":0.4,"type":"key","cmd":true,"name":"a"},
        {"t":0.5,"type":"key","name":"Backspace"},
        {"t":0.6,"type":"key","cmd":true,"name":"s"},
        {"t":0.7,"type":"mark","name":"before"},
        {"t":0.8,"type":"key","name":"Enter"},
        {"t":0.9,"type":"move","key":"transcript-items","wait_s":60},
        {"t":1.0,"type":"mark","name":"after"}
    ]);
    let (restored, sent) = run_desktop(data.path(), up.addr, script).await;
    assert_eq!(draft(&restored), prompt);
    assert!(draft(&sent).is_empty());
    let answer = finished(up.addr, &local_auth(&data.path().join("commander")), &id).await;
    assert_eq!(answer.outcome, RunOutcome::Completed);
    assert_eq!(answer.said.trim(), "Marigold");
    let state = snapshot(&mut app, &id).await;
    assert_eq!(state.runs.len(), 1);
    assert!(state.items.iter().any(|i| {
        matches!(&i.body, TurnItemBody::UserMessage { text, attachments }
            if text == prompt && attachments.is_empty())
    }));
    println!("Cmd+S restored the original prompt after reopening. Only that prompt reached the gateway.");
    up.stop();
}
