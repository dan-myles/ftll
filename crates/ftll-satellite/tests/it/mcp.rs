//! The satellite's `ftll` MCP server: who is calling, from the session OpenCode names.
//!
//! A thread's own session, and a subagent's child session in its transcript, are that thread; any
//! other session is no thread's and is refused before anything is sent. With no commander linked,
//! a resolved call says the commander is unreachable.

use std::time::Duration;

use ftll_backend::SessionId;
use ftll_protocol::{Command, Reply, TurnItemBody};
use ftll_testkit::{Client, Daemon, mcp_call};
use serde_json::json;

async fn thread(daemon: &Daemon, root: &std::path::Path) -> ftll_protocol::Thread {
    let mut client = Client::connect(daemon.addr).await;
    let folder = root.join("app");
    std::fs::create_dir_all(&folder).unwrap();
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.canonicalize().unwrap().to_str().unwrap().into(),
        })
        .await
    else {
        panic!("a project")
    };
    let Ok(Reply::Thread { thread }) = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    else {
        panic!("a thread")
    };
    let Ok(Reply::MessageSent { .. }) = client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "subagent".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
    else {
        panic!("sent")
    };
    thread
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_is_the_thread_of_its_session_or_of_its_subagent() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let daemon = Daemon::start(&data).await;
    let thread = thread(&daemon, root.path()).await;
    let session = daemon
        .orchestrator
        .read({
            let id = thread.id.clone();
            move |store| store.session(&id)
        })
        .await
        .unwrap()
        .unwrap();
    // The subagent's card, naming its child session, is in the thread's transcript.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let child = loop {
        let id = thread.id.clone();
        let items = daemon
            .orchestrator
            .read(move |store| store.thread_snapshot(&id))
            .await
            .unwrap()
            .unwrap()
            .items;
        if let Some(child) = items.iter().find_map(|item| match &item.body {
            TurnItemBody::Subagent { session, .. } => Some(SessionId(session.clone())),
            _ => None,
        }) {
            break child;
        }
        assert!(std::time::Instant::now() < deadline, "no subagent card");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };

    let host =
        ftll_satellite::mcp::Host::new(daemon.orchestrator.clone(), "test".into(), daemon.uplink.clone());
    assert_eq!(host.caller(&session.0).await, Some(thread.id.clone()));
    assert_eq!(host.caller(&child.0).await, Some(thread.id.clone()));
    assert_eq!(host.caller("ses_stranger").await, None);

    // Over MCP: both reach the uplink, which is down; the stranger is refused first.
    for session in [&session, &child] {
        let (text, error) = mcp_call(&daemon.tools, session, "machines", &json!({})).await;
        assert!(error);
        assert_eq!(text, ftll_satellite::mcp::UNREACHABLE);
    }
    let (text, error) = mcp_call(
        &daemon.tools,
        &SessionId("ses_stranger".into()),
        "machines",
        &json!({}),
    )
    .await;
    assert!(error && text.contains("only in FTLL threads"), "{text}");
}
