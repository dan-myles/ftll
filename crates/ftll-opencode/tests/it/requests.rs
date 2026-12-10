//! Questions and subagent approvals against a real OpenCode 2.4.6 stream on `opencode/big-pickle`:
//! the agent asked two questions with the question tool (answered "green" and "apple, plum"), then a
//! `general` subagent asked to write `c.txt` (approved once).

use ftll_backend::{BackendEvent, BackendEventKind, SessionId};
use ftll_opencode::mapper::Mapper;
use ftll_opencode::sse::SseDecoder;
use ftll_protocol::{Answers, ApprovalDecision, ApprovalKind, ItemStatus, TurnItemBody};

const ROOT: &str = "ses_da6caa22effeLLMXCA1MFxZsSt";

fn replay() -> Vec<BackendEvent> {
    let raw = include_bytes!("../fixtures/question-and-subagent-approval.sse");
    let mut decoder = SseDecoder::default();
    let mut mapper = Mapper::default();
    let mut out = Vec::new();
    for line in raw.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        for data in decoder.push(&[line, b"\n\n"].concat()).unwrap() {
            out.extend(mapper.map(&serde_json::from_str(&data).expect("fixture lines are JSON")));
        }
    }
    out
}

fn items(
    events: &[BackendEvent],
    pick: impl Fn(&TurnItemBody) -> bool,
) -> Vec<(SessionId, ItemStatus, TurnItemBody)> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            BackendEventKind::Item { status, body, .. } if pick(body) => {
                Some((e.session.clone(), *status, body.clone()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_question_tool_becomes_a_question_card_then_its_answers() {
    let events = replay();
    let found = items(&events, |b| matches!(b, TurnItemBody::UserInputRequest { .. }));
    let [(session, asked_status, asked), (_, answered_status, answered)] =
        found.try_into().expect("asked then answered");
    assert_eq!(session, SessionId(ROOT.into()));
    assert_eq!(
        (asked_status, answered_status),
        (ItemStatus::Running, ItemStatus::Completed)
    );
    let TurnItemBody::UserInputRequest {
        questions,
        answers: None,
        subagent: None,
        ..
    } = asked
    else {
        panic!("a pending question from the thread's own agent, got {asked:?}");
    };
    let [color, fruits] = questions.try_into().expect("two questions");
    assert_eq!(
        (color.header.as_str(), color.multiple, color.custom),
        ("Color", false, true)
    );
    assert_eq!(color.question, "Which color do you prefer?");
    assert_eq!(
        color.options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>(),
        ["Red", "Green", "Blue"]
    );
    assert!(fruits.multiple, "the fruit question allows several answers");
    let TurnItemBody::UserInputRequest {
        answers: Some(answers),
        ..
    } = answered
    else {
        panic!("answered, got {answered:?}");
    };
    assert_eq!(
        answers,
        Answers::from([
            ("q0".to_owned(), vec!["green".to_owned()]),
            ("q1".to_owned(), vec!["apple".to_owned(), "plum".to_owned()]),
        ])
    );
}

#[test]
fn a_subagent_permission_shows_on_the_parent_session_with_its_diff() {
    let events = replay();
    let found = items(&events, |b| matches!(b, TurnItemBody::ApprovalRequest { .. }));
    let [(session, _, asked), (replied_on, status, replied)] = found.try_into().expect("asked then replied");
    assert_eq!(
        session,
        SessionId(ROOT.into()),
        "the child's request reports on the root session"
    );
    assert_eq!(replied_on, session);
    let TurnItemBody::ApprovalRequest {
        kind,
        resources,
        always,
        diff,
        subagent,
        ..
    } = asked
    else {
        unreachable!()
    };
    assert_eq!(kind, ApprovalKind::FileEdit);
    assert_eq!(resources, ["c.txt"]);
    assert_eq!(always, ["*"], "OpenCode offers to allow every edit from now on");
    assert_eq!(subagent.as_deref(), Some("general"));
    assert!(
        diff.is_some_and(|d| d.contains("+gamma")),
        "the edit's diff is previewed"
    );
    assert_eq!(status, ItemStatus::Completed);
    assert!(matches!(
        replied,
        TurnItemBody::ApprovalRequest {
            decision: Some(ApprovalDecision::Once),
            ..
        }
    ));
}
