/// A restart between moving the session and receiving its next permission must
/// not let Full Access or an old wildcard grant authorize the candidate's tools.
#[test]
fn an_autopilot_guard_outlives_a_restart_and_never_lends_the_turn_a_grant() {
    use ftll_backend::SessionId;
    use ftll_protocol::{Event, ItemStatus, PermissionGrant, RuntimeMode, TurnItem, TurnItemBody};
    use ftll_satellite::{
        approvals::{Allowed, Arrival, arrived},
        projects,
        store::{Batch, Store, prs::Row},
        threads,
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("satellite.db");
    let mut store = Store::open(&path).unwrap();
    let project = projects::new_project("/src/demo".into(), 1);
    let mut thread = threads::new_thread(project.id.clone(), "opencode", None, None, 1);
    thread.runtime_mode = RuntimeMode::FullAccess;
    thread.grants.push(PermissionGrant {
        action: "*".into(),
        pattern: "*".into(),
    });
    let id = thread.id.clone();
    store
        .append(Batch {
            events: vec![Event::ProjectAdded { project }, Event::ThreadCreated { thread }],
            prs: vec![Row::Mark {
                thread: id.clone(),
                key: "candidate/interrupted".into(),
                at: 2,
            }],
            ..Batch::default()
        })
        .unwrap();
    drop(store);
    let mut store = Store::open(&path).unwrap();
    let allowed = |store: &Store, action: &str| {
        let item = TurnItem {
            id: "pending".into(),
            thread: id.clone(),
            ordinal: 0,
            run: None,
            parent: None,
            started_at: None,
            ended_at: None,
            status: ItemStatus::Running,
            body: TurnItemBody::ApprovalRequest {
                approval: "ap".into(),
                action: action.into(),
                resources: vec!["main.rs".into()],
                decision: None,
                kind: Default::default(),
                always: vec![],
                diff: None,
                reason: None,
                subagent: None,
            },
        };
        matches!(
            arrived(
                store,
                &mut Allowed::default(),
                (&id, &SessionId("session".into())),
                "request",
                &item,
                false
            ),
            Arrival::Skip
        )
    };
    assert!(allowed(&store, "edit"));
    for action in ["shell", "external_directory", "subagent", "ftll_git"] {
        assert!(!allowed(&store, action), "{action}");
    }
    store
        .append(Batch {
            events: vec![Event::ThreadRuntimeModeSet {
                thread: id.clone(),
                mode: RuntimeMode::ApprovalRequired,
            }],
            ..Batch::default()
        })
        .unwrap();
    assert!(!allowed(&store, "edit"));
    store
        .append(Batch {
            prs: vec![Row::Unmark {
                thread: id.clone(),
                prefix: "candidate/".into(),
            }],
            ..Batch::default()
        })
        .unwrap();
    assert!(
        allowed(&store, "edit"),
        "the original grant still belongs to ordinary work"
    );
}
