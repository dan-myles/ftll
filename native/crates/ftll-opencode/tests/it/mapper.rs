//! The mapper against a real OpenCode 2.4.6 stream: a session whose shell call asked permission,
//! then a second prompt that was interrupted mid-reasoning.

use ftll_backend::{BackendEvent, BackendEventKind};
use ftll_opencode::coalesce::Coalescer;
use ftll_opencode::mapper::Mapper;
use ftll_opencode::sse::SseDecoder;
use ftll_protocol::{ApprovalDecision, ApprovalKind, ItemStatus, RunOutcome, TurnItemBody};

fn replay() -> Vec<BackendEvent> {
    let raw = include_bytes!("../fixtures/permission-then-interrupt.sse");
    let mut decoder = SseDecoder::default();
    let mut mapper = Mapper::default();
    let mut coalescer = Coalescer::default();
    let mut out = Vec::new();
    let mut periods = 0;
    // Blank lines between events were dropped from the fixture; restore the SSE framing.
    for line in raw.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        for data in decoder.push(&[line, b"\n\n"].concat()).unwrap() {
            let event: serde_json::Value = serde_json::from_str(&data).expect("fixture lines are JSON");
            // As the session task tells it: which period is going, and the messages it writes,
            // so a tool's ask is that period's.
            match event["type"].as_str() {
                Some("session.execution.started") => {
                    periods += 1;
                    mapper.requests().period_opened(periods);
                }
                Some("session.step.started") => {
                    if let Some(message) = event.pointer("/data/assistantMessageID").and_then(|m| m.as_str())
                    {
                        mapper.requests().period_message(message);
                    }
                }
                _ => {}
            }
            for mapped in mapper.map(&event) {
                out.extend(coalescer.push(mapped));
            }
        }
    }
    out.extend(coalescer.flush());
    out
}

fn last_item(events: &[BackendEvent], pick: impl Fn(&TurnItemBody) -> bool) -> (ItemStatus, TurnItemBody) {
    events
        .iter()
        .rev()
        .find_map(|e| match &e.kind {
            BackendEventKind::Item { status, body, .. } if pick(body) => Some((*status, body.clone())),
            _ => None,
        })
        .expect("the stream has such an item")
}

#[test]
fn a_permission_ask_becomes_an_approval_request_then_its_decision() {
    let events = replay();
    let asked = events.iter().find_map(|e| match &e.kind {
        BackendEventKind::Item {
            status: ItemStatus::Running,
            body: TurnItemBody::ApprovalRequest {
                action, resources, ..
            },
            ..
        } => Some((action.clone(), resources.clone())),
        _ => None,
    });
    assert_eq!(asked, Some(("shell".into(), vec!["echo probe".into()])));
    let (_, first) = events
        .iter()
        .find_map(|e| match &e.kind {
            BackendEventKind::Item {
                status,
                body: body @ TurnItemBody::ApprovalRequest { .. },
                ..
            } => Some((*status, body.clone())),
            _ => None,
        })
        .unwrap();
    assert!(
        matches!(&first, TurnItemBody::ApprovalRequest { kind: ApprovalKind::Command, always, .. } if always == &["echo *"]),
        "a shell request offers to allow the command's pattern, got {first:?}"
    );
    let (status, body) = last_item(&events, |b| matches!(b, TurnItemBody::ApprovalRequest { .. }));
    assert_eq!(status, ItemStatus::Completed);
    assert!(
        matches!(
            body,
            TurnItemBody::ApprovalRequest {
                decision: Some(ApprovalDecision::Once),
                ..
            }
        ),
        "got {body:?}"
    );
}

#[test]
fn the_shell_call_carries_its_command_output_and_exit_code() {
    let events = replay();
    let (status, body) = last_item(&events, |b| matches!(b, TurnItemBody::CommandExecution { .. }));
    assert_eq!(status, ItemStatus::Completed);
    assert_eq!(
        body,
        TurnItemBody::CommandExecution {
            command: "echo probe".into(),
            output: Some("probe\n".into()),
            exit_code: Some(0),
        }
    );
}

#[test]
fn streamed_text_ends_as_the_full_message() {
    let events = replay();
    let (status, body) = last_item(&events, |b| matches!(b, TurnItemBody::AssistantMessage { .. }));
    assert_eq!(status, ItemStatus::Completed);
    assert_eq!(
        body,
        TurnItemBody::AssistantMessage {
            text: "`probe`".into(),
            streaming: false
        }
    );
}

#[test]
fn reasoning_deltas_are_coalesced() {
    let events = replay();
    let deltas = events
        .iter()
        .filter(
            |e| matches!(&e.kind, BackendEventKind::TextDelta { key, .. } if key.starts_with("reasoning:")),
        )
        .count();
    assert!(deltas > 0, "reasoning streamed");
    assert!(deltas < 61, "61 raw reasoning deltas joined into {deltas}");
}

#[test]
fn runs_end_completed_then_interrupted_and_the_session_is_renamed() {
    let events = replay();
    let outcomes: Vec<_> = events
        .iter()
        .filter_map(|e| match &e.kind {
            BackendEventKind::RunFinished { outcome } => Some(outcome.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            RunOutcome::Completed,
            RunOutcome::Interrupted {
                reason: "user".into()
            }
        ]
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(&e.kind, BackendEventKind::Renamed { .. }))
    );
    assert!(
        !events.iter().any(|e| matches!(
            &e.kind,
            BackendEventKind::Item {
                body: TurnItemBody::Error { .. },
                ..
            }
        )),
        "an interrupted step is not an error"
    );
}

fn ev(kind: &str, data: serde_json::Value) -> serde_json::Value {
    serde_json::json!({ "type": kind, "data": data })
}

fn card(events: &[BackendEvent]) -> Option<(ItemStatus, TurnItemBody)> {
    events.iter().rev().find_map(|e| match &e.kind {
        BackendEventKind::Item {
            key, status, body, ..
        } if key == "tool:call_1" => Some((*status, body.clone())),
        _ => None,
    })
}

/// A read found the child idle with the call's prompt in its inbox, so the next period to start
/// takes it. A period that starts and is stopped before it takes anything (a Stop's subagent
/// sweep) leaves the prompt waiting: the card stays open for the period that does take it.
#[test]
fn a_child_period_stopped_before_it_took_the_prompt_leaves_the_card_to_the_next() {
    use serde_json::json;
    let mut mapper = Mapper::default();
    let mut out = Vec::new();
    for (kind, data) in [
        ("session.execution.started", json!({"sessionID": "s"})),
        (
            "session.tool.input.started",
            json!({"sessionID": "s", "id": "call_1", "name": "subagent"}),
        ),
        (
            "session.tool.called",
            json!({"sessionID": "s", "id": "call_1", "input": {"agent": "explore", "description": "look around", "prompt": "look"}}),
        ),
        (
            "session.created",
            json!({"sessionID": "child", "parentID": "s", "title": "look around"}),
        ),
        (
            "session.tool.progress",
            json!({"sessionID": "s", "id": "call_1", "metadata": {"sessionID": "child"}}),
        ),
        (
            "session.inbox.enqueued",
            json!({"sessionID": "child", "inboxID": "in_1"}),
        ),
    ] {
        out.extend(mapper.map(&ev(kind, data)));
    }
    let read = ftll_opencode::mapper::ReadOf {
        active: false,
        pending: true,
        asked: mapper.card_clock(),
    };
    out.extend(
        mapper
            .child_read("child", read, None, &[], true)
            .into_iter()
            .map(|kind| BackendEvent {
                session: ftll_backend::SessionId("s".into()),
                run: None,
                kind,
            }),
    );
    for (kind, data) in [
        ("session.execution.started", json!({"sessionID": "child"})),
        (
            "session.execution.interrupted",
            json!({"sessionID": "child", "reason": "user"}),
        ),
    ] {
        out.extend(mapper.map(&ev(kind, data)));
    }
    assert!(
        card(&out).is_none_or(|(status, _)| status == ItemStatus::Running),
        "the stopped period took nothing: {:?}",
        card(&out)
    );
    for (kind, data) in [
        ("session.execution.started", json!({"sessionID": "child"})),
        (
            "session.inbox.delivered",
            json!({"sessionID": "child", "inboxID": "in_1"}),
        ),
        (
            "session.text.ended",
            json!({"sessionID": "child", "assistantMessageID": "m", "ordinal": 0, "text": "found it"}),
        ),
        ("session.execution.succeeded", json!({"sessionID": "child"})),
    ] {
        out.extend(mapper.map(&ev(kind, data)));
    }
    let (status, body) = card(&out).expect("the card shows");
    assert_eq!(status, ItemStatus::Completed, "{body:?}");
    assert!(
        matches!(&body, TurnItemBody::Subagent { result: Some(r), .. } if r == "found it"),
        "{body:?}"
    );
}
