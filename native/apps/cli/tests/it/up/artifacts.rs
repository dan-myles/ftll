//! Run scripts/e2e/macos.sh up::artifacts::review_and_share_a_revision.
//! The desktop reads the service's immutable revisions on a throwaway listener.

use ftll_protocol::{Command, Reply, hub::artifact};
use ftll_testkit::Client;
use serde_json::{Value, json};
use tokio::time::timeout;

use super::WAIT;
use super::construct::{capture, fleet, open_desktop};
use super::swarm_ui::start_lead;
use crate::e2e_captain::project;
use crate::e2e_composer::PIXEL;

async fn publish(app: &mut Client, project: &ftll_protocol::ProjectId, spec: Value) {
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: project.clone(),
            title: Some(spec["title"].as_str().unwrap().to_string()),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("worker")
    };
    app.command(Command::MessageSend {
        thread: thread.id,
        text: format!("tool project_artifact {spec}"),
        attachments: vec![],
        delivery: Default::default(),
    })
    .await
    .unwrap();
    timeout(WAIT, async {
        loop {
            let Reply::Artifact(artifact::Reply::Listing { artifacts, .. }) = app
                .command(Command::Artifact(artifact::Command::List {
                    project: project.clone(),
                    archived: false,
                }))
                .await
                .unwrap()
            else {
                panic!("artifact listing")
            };
            if artifacts.iter().any(|a| spec["slug"] == a.slug) {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("agent did not publish {}", spec["slug"]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop and ftll-desktop next to ftll"]
async fn review_and_share_a_revision() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (_commander, _sat, mut app, addr) = fleet(&root).await;
    let folder = root.join("garden");
    let garden = project(&mut app, &folder).await;
    std::fs::write(folder.join("pixel.png"), PIXEL).unwrap();
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: garden.id.clone(),
            title: Some("Prepare a release".into()),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("release worker")
    };
    start_lead(&mut app, &thread).await;
    for spec in [
        json!({"action":"publish","slug":"report","title":"Overview report","kind":"html","content":"<h1>Benchmarks by target</h1>"}),
        json!({"action":"publish","slug":"shot","title":"Lighthouse","kind":"image","path":"pixel.png"}),
        json!({"action":"publish","slug":"bench","title":"Benchmarks","kind":"json","content":"{\"build\":{\"count\":3}}"}),
        json!({"action":"publish","slug":"plan","title":"Release plan","kind":"markdown","content":"# First pass\n\nVerify the release profile."}),
    ] {
        publish(&mut app, &garden.id, spec).await;
    }
    app.command(Command::Artifact(artifact::Command::Comment {
        project: garden.id.clone(),
        slug: "plan".into(),
        version: 1,
        anchor: artifact::Anchor::Document,
        text: "Should we include a narrow window too?".into(),
        parent: None,
    }))
    .await
    .unwrap();
    let mut desktop = open_desktop(&root, addr).await;
    desktop
        .click("main", &format!("orchestrator-{}", garden.id))
        .await;
    desktop.click("main", "panel-tab-swarm-artifacts").await;
    desktop.click("main", "artifact-row-plan").await;
    capture(&mut desktop, "artifact-text", "review").await;
    desktop.click("main", "artifact-share").await;
    capture(&mut desktop, "share-comments", "share").await;
    desktop.click("main", "share-comments").await;
    desktop.click("main", "share-create").await;
    capture(&mut desktop, "share-revoke", "shared").await;
    let check = || {
        Command::Artifact(artifact::Command::Share {
            project: garden.id.clone(),
            slug: "plan".into(),
            version: 1,
            share: artifact::Share::Check,
        })
    };
    let Reply::Artifact(artifact::Reply::Share {
        link: Some(link),
        comments: 1,
        ..
    }) = app.command(check()).await.unwrap()
    else {
        panic!("expected exactly one reviewed comment");
    };
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(!tree.to_string().contains(&link));
    let mut url = reqwest::Url::parse(&link).unwrap();
    assert_eq!(url.port_or_known_default(), Some(addr.port()));
    url.set_host(Some("127.0.0.1")).unwrap();
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(WAIT)
        .build()
        .unwrap();
    let body = http.get(url.clone()).send().await.unwrap().text().await.unwrap();
    assert!(
        body.contains("Verify the release profile.")
            && body.contains("Should we include a narrow window too?")
    );
    desktop.click("main", "share-revoke").await;
    desktop.wait("main", "share-create").await;
    desktop.click("main", "share-cancel").await;
    assert!(matches!(
        app.command(check()).await,
        Ok(Reply::Artifact(artifact::Reply::Share { link: None, .. }))
    ));
    assert_eq!(
        http.get(url).send().await.unwrap().status(),
        reqwest::StatusCode::NOT_FOUND
    );
    desktop.click("main", "artifact-expand").await;
    capture(&mut desktop, "artifact-picker", "expanded").await;
    desktop.click("main", "artifact-picker").await;
    capture(&mut desktop, "artifact-picker-list", "picker").await;
    desktop.click("main", "artifact-row-bench").await;
    capture(&mut desktop, "artifact-json-$.build.count", "json").await;
    desktop.click("main", "artifact-json-expand").await;
    desktop.wait("main", "artifact-json-copy").await;
    desktop.click("main", "artifact-expand").await;
    for (slug, name) in [("shot", "image"), ("report", "html")] {
        desktop.click("main", &format!("artifact-row-{slug}")).await;
        desktop.wait("main", &format!("artifact-document-{slug}-1")).await;
        capture(&mut desktop, "artifact-picture", name).await;
        if slug == "shot" {
            desktop.wait("main", "artifact-download").await;
            let tree = desktop.call("tree", json!({"window":"main"})).await;
            assert!(
                !tree["tree"]["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["key"] == "artifact-share" && e["exiting"] != true)
            );
        }
    }
    println!("Shared one reviewed comment, revoked the link and opened JSON, an image and an HTML report.");
    desktop.quit().await;
}
