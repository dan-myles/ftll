//! The eighth review's probes of sparse tool updates: after the backend's cache of settled items
//! has moved on, a generic update for a known item keeps what the daemon stored.

use ftll_backend::{BackendEventKind as K, SessionId};
use ftll_opencode::mapper::{Mapper, Recovered};
use ftll_protocol::{ItemStatus, TurnItemBody};
use serde_json::{Value, json};

/// What a read-back of session `s` showed of `key`, as the mapper keeps it.
fn hydrate(mapper: &mut Mapper, key: &str, status: ItemStatus, body: &TurnItemBody) {
    let recovered = Recovered {
        items: vec![K::Item {
            key: key.into(),
            status,
            body: body.clone(),
            parent: None,
        }],
        ..Recovered::default()
    };
    mapper.recovered(&SessionId("s".into()), &recovered);
}

#[test]
fn file_change_identity_survives_settled_cache_eviction() {
    let mut mapper = Mapper::default();
    let before = TurnItemBody::FileChange {
        path: "/project/src/main.rs".into(),
        diffs: Vec::new(),
    };
    hydrate(&mut mapper, "tool:edit_A", ItemStatus::Completed, &before);
    for i in 0..512 {
        hydrate(
            &mut mapper,
            &format!("tool:later_{i}"),
            ItemStatus::Completed,
            &TurnItemBody::Tool {
                name: "tool".into(),
                input: Value::Null,
                output: None,
                images: Vec::new(),
                metadata: Value::Null,
            },
        );
    }
    let mapped = mapper.map(&json!({"type":"session.tool.success","data":{"sessionID":"s","assistantMessageID":"m","id":"edit_A","content":[{"type":"text","text":"updated file"}]}}));
    let K::Item { body, .. } = mapped[0].kind.clone() else {
        panic!("item expected")
    };
    let merged = ftll_satellite::threads::merge_body(before.clone(), body);
    assert_eq!(
        merged, before,
        "sparse terminal erased the durable file path after cache eviction"
    );
}

#[test]
fn command_details_survive_sparse_terminal_after_cache_eviction() {
    let mut mapper = Mapper::default();
    let before = TurnItemBody::CommandExecution {
        command: "echo hi".into(),
        output: Some("hi".into()),
        exit_code: Some(0),
    };
    hydrate(&mut mapper, "tool:shell_A", ItemStatus::Completed, &before);
    for i in 0..512 {
        hydrate(
            &mut mapper,
            &format!("tool:later_{i}"),
            ItemStatus::Completed,
            &TurnItemBody::Tool {
                name: "tool".into(),
                input: Value::Null,
                output: None,
                images: Vec::new(),
                metadata: Value::Null,
            },
        );
    }
    let mapped = mapper.map(&json!({"type":"session.tool.success","data":{"sessionID":"s","assistantMessageID":"m","id":"shell_A","content":[]}}));
    let K::Item { body, .. } = mapped[0].kind.clone() else {
        panic!("item expected")
    };
    assert_eq!(ftll_satellite::threads::merge_body(before.clone(), body), before);
}
