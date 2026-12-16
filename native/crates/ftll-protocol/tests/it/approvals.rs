//! Wire shapes of approvals, questions and runtime modes.

use ftll_protocol::{
    Answers, ApprovalKind, Command, Event, RuntimeMode, ShellSnapshot, Thread, ThreadStatus, TurnItemBody,
    decode, encode,
};

#[test]
fn a_question_answer_names_each_question_by_key() {
    let answers = Answers::from([
        ("q0".to_owned(), vec!["Green".to_owned()]),
        ("q1".to_owned(), vec!["Apple".to_owned(), "a kiwi".to_owned()]),
    ]);
    let command = Command::QuestionRespond {
        thread: "t1".into(),
        request: "frm_1".into(),
        answers: Some(answers),
        files: Default::default(),
    };
    let line = encode(&command).unwrap();
    assert_eq!(
        line,
        "{\"command\":\"question.respond\",\"thread\":\"t1\",\"request\":\"frm_1\",\"answers\":{\"q0\":[\"Green\"],\"q1\":[\"Apple\",\"a kiwi\"]}}\n"
    );
    assert_eq!(decode::<Command>(&line).unwrap(), command);
}

#[test]
fn runtime_modes_travel_in_snake_case() {
    let line = encode(&Command::ThreadRuntimeModeSet {
        thread: "t1".into(),
        mode: RuntimeMode::AutoAcceptEdits,
    })
    .unwrap();
    assert_eq!(
        line,
        "{\"command\":\"thread.runtime_mode.set\",\"thread\":\"t1\",\"mode\":\"auto_accept_edits\"}\n"
    );
    let event = Event::ThreadStatusChanged {
        activity: None,
        thread: "t1".into(),
        status: ThreadStatus::NeedsApproval,
    };
    assert!(event.in_shell(), "the sidebar shows who needs approval");
    assert_eq!(event.thread(), Some(&"t1".into()));
}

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

#[test]
fn only_an_idle_thread_has_no_run() {
    assert!(!ThreadStatus::Idle.is_running());
    for status in [
        ThreadStatus::Running,
        ThreadStatus::NeedsApproval,
        ThreadStatus::NeedsInput,
    ] {
        assert!(status.is_running());
    }
}
