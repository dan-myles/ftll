//! Wire shapes of approvals, questions and runtime modes.

use ftll_protocol::{ApprovalKind, Event, RuntimeMode, ShellSnapshot, Thread, TurnItemBody};

#[test]
fn records_written_before_approvals_existed_still_read() {
    let thread: Thread = serde_json::from_str(
        r#"{"id":"t1","project":"p1","title":"x","backend":"opencode","model":null,"status":"idle","created_at":0,"updated_at":0}"#,
    )
    .unwrap();
    assert_eq!(thread.runtime_mode, RuntimeMode::ApprovalRequired);
    assert_eq!(thread.activity, None);
    let legacy = r#"{"event":"thread.status_changed","thread":"t1","status":"running"}"#;
    let status: Event = serde_json::from_str(legacy).unwrap();
    assert!(matches!(
        status,
        Event::ThreadStatusChanged { activity: None, .. }
    ));
    assert_eq!(serde_json::to_string(&status).unwrap(), legacy);
    let shell: ShellSnapshot = serde_json::from_str(r#"{"seq":0,"projects":[],"threads":[]}"#).unwrap();
    assert_eq!(shell.default_runtime_mode, RuntimeMode::ApprovalRequired);
    let body: TurnItemBody = serde_json::from_str(
        r#"{"type":"approval_request","approval":"per_1","action":"shell","resources":["ls"],"decision":null}"#,
    )
    .unwrap();
    assert!(matches!(
        body,
        TurnItemBody::ApprovalRequest { kind: ApprovalKind::Other, ref always, diff: None, .. } if always.is_empty()
    ));
    assert_eq!(body.request(), Some(&"per_1".into()));
}
