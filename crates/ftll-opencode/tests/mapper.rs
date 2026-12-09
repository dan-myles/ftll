//! The mapper against a real OpenCode 2.4.6 stream: a session whose shell call asked permission,
//! then a second prompt that was interrupted mid-reasoning.

use ftll_backend::{BackendEvent, BackendEventKind};
use ftll_opencode::coalesce::Coalescer;
use ftll_opencode::mapper::Mapper;
use ftll_opencode::sse::SseDecoder;
use ftll_protocol::{ApprovalDecision, ItemStatus, RunOutcome, TurnItemBody};

fn replay() -> Vec<BackendEvent> {
    let raw = include_bytes!("fixtures/permission-then-interrupt.sse");
    let mut decoder = SseDecoder::default();
    let mut mapper = Mapper::default();
    let mut coalescer = Coalescer::default();
    let mut out = Vec::new();
    // Blank lines between events were dropped from the fixture; restore the SSE framing.
    for line in raw.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        for data in decoder.push(&[line, b"\n\n"].concat()) {
            let event = serde_json::from_str(&data).expect("fixture lines are JSON");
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
