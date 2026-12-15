//! H1: the Artifact Studio end to end. A gateway agent publishes an interactive HTML artifact;
//! the real macOS desktop opens it live in its webview; the page reports its sandbox probes and
//! what it saw through its own store; an agent's write reaches the open page and the page
//! answers; leaving the artifact closes the webview.

use std::time::{Duration, Instant};

use ftll_protocol::hub::artifact;
use ftll_protocol::{Command, ProjectId, Reply, Request, StreamItem};
use ftll_testkit::Client;
use serde_json::{Value, json};

use super::macos::Desktop;
use super::swarm_ui::start_lead;
use super::{gateway_thread, gateway_tool_turn, local_auth};

/// docs/VISUALS.md's example page, with the sandbox probes after it.
const PAGE: &str = concat!(
    include_str!("../../../../../../docs/examples/studio-board.html"),
    include_str!("../../fixtures/studio-probes.html")
);
const SLUG: &str = "launch-board";

async fn store(app: &mut Client, project: &ProjectId) -> Value {
    let read = Command::Artifact(artifact::Command::Kv {
        project: project.clone(),
        slug: SLUG.into(),
        set: None,
    });
    match app.command(read).await {
        Ok(Reply::Artifact(artifact::Reply::Kv { entries, .. })) => json!(entries),
        other => panic!("expected the store, got {other:?}"),
    }
}

/// Waits, on the hub's stream, until the store holds what `done` wants.
async fn store_until(
    app: &mut Client,
    project: &ProjectId,
    what: &str,
    done: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let now = store(app, project).await;
        if done(&now) {
            return now;
        }
        // The page's writes move the hub's artifact summary: wait for the next hub.
        let left = deadline.saturating_duration_since(Instant::now());
        let next = tokio::time::timeout(left, async {
            loop {
                if let StreamItem::Hub(_) = app.next_item_within(left).await {
                    break;
                }
            }
        });
        next.await
            .unwrap_or_else(|_| panic!("the page never reported {what}: {now}"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a macOS desktop, OpenCode and the e2e gateway. Run scripts/e2e/studio.sh"]
async fn an_interactive_artifact_runs_live_in_its_sandbox() {
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().canonicalize().unwrap();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("board.html"), PAGE).unwrap();
    let (up, mut app, thread) = gateway_thread(&data, folder.path()).await;
    let project = thread.project.clone();
    start_lead(&mut app, &thread).await;
    gateway_tool_turn(
        &mut app,
        &thread.id,
        &format!(
            "Call ftll_project_artifact once with action publish, slug {SLUG}, title \"Launch board\", kind html \
             and path board.html (the file is already in your checkout). Do not call any other tool. Then say done."
        ),
        &["ftll_project_artifact"],
    )
    .await;
    assert_eq!(store(&mut app, &project).await, json!({}));
    println!("The agent published an interactive HTML artifact with an empty store.");

    app.request(Request::SubscribeHub).await.unwrap();
    let mut desktop = Desktop::open(&data, &up, &["--size", "1440x900"]).await;
    desktop.click("main", &format!("orchestrator-{project}")).await;
    desktop.click("main", "panel-tab-swarm-artifacts").await;
    desktop.click("main", &format!("artifact-row-{SLUG}")).await;
    desktop.wait("main", "artifact-studio-live").await;
    desktop.log_until("ftll-desktop: studio open").await;
    println!("The reader opened the artifact live in the desktop's webview.");

    // The page loaded, ran, and tried every way out.
    let seen = store_until(&mut app, &project, "its sandbox probes", |s| {
        s["sandbox"].is_object()
    })
    .await;
    let probes = &seen["sandbox"];
    for way in [
        "fetch",
        "file",
        "xhr",
        "websocket",
        "storage",
        "cookie",
        "image",
        "popup",
        "navigate",
    ] {
        assert_eq!(probes[way], "blocked", "{way} got out: {probes}");
    }
    assert_eq!(
        probes["origin"], "null",
        "the page's origin isn't opaque: {probes}"
    );
    println!("Sandbox: {probes}");

    // The live topics it declared arrived: its theme, the swarm, the project's threads.
    let seen = store_until(&mut app, &project, "its topics", |s| {
        s["threads_seen"].as_u64().is_some_and(|n| n >= 1)
            && s["theme_seen"].is_string()
            && s["swarm_seen"].is_string()
    })
    .await;
    println!(
        "Topics: theme {}, swarm {}, {} threads.",
        seen["theme_seen"], seen["swarm_seen"], seen["threads_seen"]
    );

    // An agent writes the store; the open page sees it live and answers through the bridge.
    let mut pm = Client::connect_as(up.addr, Some(local_auth(&data.join("commander")))).await;
    gateway_tool_turn(
        &mut pm,
        &thread.id,
        &format!(
            "Call ftll_project_artifact once with action store_write, slug {SLUG}, key goal and value 12. \
             Do not call any other tool. Then say done."
        ),
        &["ftll_project_artifact"],
    )
    .await;
    let started = Instant::now();
    store_until(&mut app, &project, "the agent's goal", |s| s["goal_seen"] == 12).await;
    println!(
        "The page saw the agent's write and answered in {} ms.",
        started.elapsed().as_millis()
    );

    // Leaving the artifact for a thread closes the webview.
    desktop.click("main", &format!("thread-{}", thread.id)).await;
    desktop.log_until("ftll-desktop: studio closed").await;
    println!("Leaving the artifact closed its webview.");
    desktop.quit().await;
    up.stop();
}
