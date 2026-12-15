//! Approvals: how long a request lives in its session's task, against a server that always
//! answers and still holds every request.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ftll_backend::{BackendEvent, BackendEventKind, SessionId};
use ftll_opencode::api::{Api, Call};
use ftll_opencode::requests::Pending;
use ftll_opencode::session::{Input, Options, Shared};
use ftll_protocol::{ApprovalDecision, ApprovalId, ItemStatus};
use serde_json::{Value, json};
use tokio::sync::mpsc;

fn live(event: &str, data: Value) -> Input {
    Input::Live(json!({ "type": event, "data": data }))
}

fn shared(evict_after: Duration, pending: Pending) -> (Arc<Shared>, mpsc::UnboundedReceiver<BackendEvent>) {
    let (shared, events, _) = server(evict_after, pending);
    (shared, events)
}

/// As [`shared`], with the server's waiting requests and working subagents, to change as they end.
fn server(
    evict_after: Duration,
    pending: Pending,
) -> (
    Arc<Shared>,
    mpsc::UnboundedReceiver<BackendEvent>,
    Arc<Mutex<Pending>>,
) {
    let (sink, events) = mpsc::unbounded_channel();
    let options = Options {
        wait_limit: Duration::from_secs(10),
        evict_after,
        inbox: 1024,
    };
    let pending = Arc::new(Mutex::new(pending));
    let holds = Holds {
        pending: pending.clone(),
    };
    (
        Arc::new(Shared::with_api(Arc::new(holds), sink, options)),
        events,
        pending,
    )
}

/// Whether request `key` ended among what came so far.
fn ended(events: &mut mpsc::UnboundedReceiver<BackendEvent>, key: &str) -> bool {
    let mut ended = false;
    while let Ok(event) = events.try_recv() {
        if let BackendEventKind::Item { key: k, status, .. } = event.kind
            && k == key
            && status != ItemStatus::Running
        {
            ended = true;
        }
    }
    ended
}

// Review 6 F5: OpenCode's `Permission.ask` waits on no busy period, so the end of a period that
// came later doesn't end it. FTLL checks it instead, and the server still holds it.
#[tokio::test]
async fn a_standalone_ask_outlives_a_later_period() {
    let ask =
        json!({ "id": "per_standalone", "sessionID": "ses_1", "action": "shell", "resources": ["pwd"] });
    let pending = Pending {
        permissions: vec![ask],
        ..Pending::default()
    };
    let (shared, mut events) = shared(Duration::from_secs(300), pending);
    let inbox = shared.session(&SessionId("ses_1".into()));
    let ask =
        json!({ "id": "per_standalone", "sessionID": "ses_1", "action": "shell", "resources": ["pwd"] });
    inbox.send(live("permission.asked", ask)).await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.run, None, "a card of its own");
    inbox
        .send(live("session.execution.started", json!({ "sessionID": "ses_1" })))
        .await
        .unwrap();
    inbox
        .send(live(
            "session.execution.succeeded",
            json!({ "sessionID": "ses_1" }),
        ))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !ended(&mut events, "approval:per_standalone"),
        "it still waits after the unrelated period"
    );
}

// Review 6 F5: a tool's request is asked in the period running the tool, and ends with it.
#[tokio::test]
async fn a_tools_ask_ends_with_its_period() {
    let (shared, mut events) = shared(Duration::from_secs(300), Pending::default());
    let inbox = shared.session(&SessionId("ses_1".into()));
    inbox
        .send(live("session.execution.started", json!({ "sessionID": "ses_1" })))
        .await
        .unwrap();
    inbox
        .send(live(
            "session.step.started",
            json!({ "sessionID": "ses_1", "assistantMessageID": "msg_1" }),
        ))
        .await
        .unwrap();
    let ask = json!({
        "id": "per_tool", "sessionID": "ses_1", "action": "shell", "resources": ["pwd"],
        "source": { "type": "tool", "messageID": "msg_1", "id": "call_1" }
    });
    inbox.send(live("permission.asked", ask)).await.unwrap();
    inbox
        .send(live(
            "session.execution.succeeded",
            json!({ "sessionID": "ses_1" }),
        ))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(ended(&mut events, "approval:per_tool"), "it went with its period");
}

// Review 6 F6: a session's task that keeps a request waiting on the user, or a subagent working,
// isn't let go when idle: the card would never end.
#[tokio::test]
async fn a_task_with_a_card_waiting_is_kept_until_the_card_ends() {
    // The subagent works, and its request waits, for as long as the server is asked.
    let pending = Pending {
        children: vec![("child".into(), "ses_1".into(), "general".into())],
        permissions: vec![json!({
            "id": "per_child", "sessionID": "child", "action": "shell", "resources": ["pwd"],
            "source": { "type": "tool", "messageID": "msg_1", "id": "call_1" }
        })],
        busy: true,
        working: vec!["child".into()],
        ..Pending::default()
    };
    let (shared, mut events, server) = server(Duration::from_millis(100), pending);
    let root = SessionId("ses_1".into());
    let inbox = shared.session(&root);
    inbox.send(Input::Connected).await.unwrap();
    // The root's call starts the subagent, and its card claims the child's session.
    for (kind, data) in [
        ("session.execution.started", json!({ "sessionID": "ses_1" })),
        (
            "session.tool.input.started",
            json!({ "sessionID": "ses_1", "id": "call_1", "name": "subagent" }),
        ),
        (
            "session.tool.called",
            json!({ "sessionID": "ses_1", "id": "call_1", "input": { "agent": "general", "description": "look", "prompt": "look" } }),
        ),
        (
            "session.created",
            json!({ "sessionID": "child", "parentID": "ses_1", "agent": "general" }),
        ),
        (
            "session.tool.progress",
            json!({ "sessionID": "ses_1", "id": "call_1", "metadata": { "sessionID": "child" } }),
        ),
        ("session.execution.started", json!({ "sessionID": "child" })),
    ] {
        inbox.send(live(kind, data)).await.unwrap();
    }
    let ask = json!({
        "id": "per_child", "sessionID": "child", "action": "shell", "resources": ["pwd"],
        "source": { "type": "tool", "messageID": "msg_1", "id": "call_1" }
    });
    inbox.send(live("permission.asked", ask)).await.unwrap();
    // The root's own turn ends while its subagent works on in the background.
    inbox
        .send(live(
            "session.execution.succeeded",
            json!({ "sessionID": "ses_1" }),
        ))
        .await
        .unwrap();
    let shown = async {
        while let Some(event) = events.recv().await {
            if let BackendEventKind::Item { key, status, .. } = &event.kind
                && key == "child/approval:per_child"
            {
                return *status;
            }
        }
        ItemStatus::Failed
    };
    let shown = tokio::time::timeout(Duration::from_secs(2), shown).await.unwrap();
    assert_eq!(
        shown,
        ItemStatus::Running,
        "the subagent's request shows, waiting"
    );
    drop(inbox);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(shared.task_ids(), vec![root.clone()], "the task is kept");
    // The subagent ends: the server no longer lists it working, nor its request.
    *server.lock().unwrap() = Pending::default();
    shared
        .session(&root)
        .send(live(
            "session.execution.succeeded",
            json!({ "sessionID": "child" }),
        ))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        ended(&mut events, "child/approval:per_child"),
        "the card ends with its subagent"
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(shared.task_ids().is_empty(), "then the task goes");
}

/// A server that answers everything and holds every request: `pending` are those a read-back
/// finds.
struct Holds {
    pending: Arc<Mutex<Pending>>,
}

impl Api for Holds {
    fn create_session(&self, _: String, _: Option<String>) -> Call<SessionId> {
        Box::pin(async { Ok(SessionId("ses_1".into())) })
    }
    fn prompt(&self, _: SessionId, _: String, _: ftll_backend::Prompt) -> Call<()> {
        Box::pin(async { Ok(()) })
    }
    fn interrupt(&self, _: SessionId) -> Call<bool> {
        Box::pin(async { Ok(false) })
    }
    fn cancel_prompt(&self, _: SessionId, _: String) -> Call<()> {
        Box::pin(async { Ok(()) })
    }
    fn reply_permission(&self, _: SessionId, _: ApprovalId, _: ApprovalDecision) -> Call<()> {
        Box::pin(async { Ok(()) })
    }
    fn active_sessions(&self) -> Call<HashSet<SessionId>> {
        Box::pin(async { Ok(HashSet::new()) })
    }
    fn session_seq(&self, _: SessionId) -> Call<Option<u64>> {
        Box::pin(async { Ok(None) })
    }
    fn messages_back_to(&self, _: SessionId, _: Option<String>) -> Call<Vec<Value>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn pending_permissions(&self, _: SessionId) -> Call<Vec<Value>> {
        let pending = self.pending.lock().unwrap().permissions.clone();
        Box::pin(async move { Ok(pending) })
    }
    fn pending_requests(&self, _: SessionId) -> Call<Pending> {
        let pending = self.pending.lock().unwrap().clone();
        Box::pin(async move { Ok(pending) })
    }
    fn pending_prompts(&self, _: SessionId) -> Call<Vec<String>> {
        Box::pin(async { Ok(vec![]) })
    }
    fn session_title(&self, _: SessionId) -> Call<Option<String>> {
        Box::pin(async { Ok(None) })
    }
    fn session_parent(&self, session: String) -> Call<ftll_opencode::routes::Lookup> {
        Box::pin(async move {
            Ok(if session == "child" {
                ftll_opencode::routes::Lookup::Child("ses_1".into())
            } else {
                ftll_opencode::routes::Lookup::Root
            })
        })
    }
    fn messages_all(&self, _: SessionId) -> Call<Option<(Vec<Value>, bool)>> {
        Box::pin(async { Ok(None) })
    }
    fn shell_output(&self, _: String, _: Option<String>, _: u64) -> Call<(String, u64)> {
        Box::pin(async { Ok((String::new(), 0)) })
    }
    fn set_title(&self, _: SessionId, _: String) -> Call<()> {
        Box::pin(async { Ok(()) })
    }
    fn request_waits(&self, _: SessionId, _: &'static str, _: ApprovalId) -> Call<bool> {
        Box::pin(async { Ok(true) })
    }
}
