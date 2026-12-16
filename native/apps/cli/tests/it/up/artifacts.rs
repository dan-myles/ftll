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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop and ftll-desktop next to ftll"]
async fn review_studio_and_open_source() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (_commander, _sat, mut app, addr) = fleet(&root).await;
    let folder = root.join("garden");
    let garden = project(&mut app, &folder).await;
    std::fs::write(folder.join("demo.rs"), "fn demo() {}").unwrap();
    std::fs::write(folder.join("notes.md"), "Local notes").unwrap();
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: garden.id.clone(),
            title: Some("Prepare a report".into()),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("report worker")
    };
    start_lead(&mut app, &thread).await;
    let mut desktop = open_desktop(&root, addr).await;
    desktop
        .click("main", &format!("orchestrator-{}", garden.id))
        .await;
    desktop.click("main", "panel-tab-swarm-artifacts").await;
    capture(&mut desktop, "artifacts-to-chat", "empty").await;
    desktop.click("main", "artifacts-to-chat").await;
    desktop.wait("main", "composer-input").await;
    for spec in [
        json!({"action":"publish","slug":"notes","title":"Notes","kind":"file_ref","ref_path":"notes.md"}),
        json!({"action":"publish","slug":"source","title":"Demo","kind":"code_ref","ref_path":"demo.rs","line":1,"end_line":1,"content":"fn demo() {}"}),
        json!({"action":"publish","slug":"monitor","title":"Build monitor","kind":"html","content":"<meta name='ftll-data' content='swarm threads'><h1>Build monitor</h1>"}),
    ] {
        publish(&mut app, &garden.id, spec).await;
    }
    desktop.click("main", "panel-tab-swarm-artifacts").await;
    desktop.click("main", "artifact-row-monitor").await;
    capture(&mut desktop, "artifact-studio-live", "studio").await;
    desktop.log_until("ftll-desktop: studio open").await;
    desktop.click("main", "artifact-expand").await;
    capture(&mut desktop, "artifact-studio-full", "studio-full").await;
    desktop.click("main", "artifact-studio-sources").await;
    capture(&mut desktop, "artifact-studio-topics", "studio-sources").await;
    desktop
        .call("input", json!({"window":"main","type":"key","name":"Escape"}))
        .await;
    for slug in ["notes", "source"] {
        desktop.click("main", &format!("artifact-row-{slug}")).await;
        desktop.wait("main", &format!("artifact-document-{slug}-1")).await;
        desktop.wait("main", "artifact-open-file").await;
        let tree = desktop.call("tree", json!({"window":"main"})).await;
        assert!(
            !tree["tree"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["key"] == "artifact-share" && e["exiting"] != true)
        );
    }
    desktop.log_until("ftll-desktop: studio closed").await;
    capture(&mut desktop, "artifact-ref-source", "code").await;
    desktop.click("main", "artifact-open-file").await;
    desktop.wait("main", "files-viewer-bar").await;
    println!(
        "The empty reader returned to chat. Studio listed its sources and Escape restored the reader. Files opened the referenced checkout."
    );
    desktop.quit().await;

    // A system webview failure is not reproducible on demand. Start a
    // second native window with that initial state and the same controls.
    retry_unavailable_studio().await;
}

async fn retry_unavailable_studio() {
    use super::macos::Inspector;
    use std::path::Path;
    use tokio::io::BufReader;
    use tokio::net::UnixStream;

    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let bin = Path::new(env!("CARGO_BIN_EXE_ftll")).with_file_name("ftll-desktop");
    let mut child = tokio::process::Command::new(bin)
        .current_dir(dir.path())
        .args([
            "--scene",
            "hub-artifacts-studio-failed",
            "--inspect-socket",
            "app.sock",
            "--size",
            "1440x900",
            "--theme",
            "dark",
        ])
        .env("FTLL_DATA_DIR", dir.path())
        .env("FTLL_CONFIG_DIR", dir.path())
        .env("FTLL_KEYCHAIN", "file")
        .env("FTLL_PORT", "0")
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut ui = timeout(WAIT, async {
        loop {
            assert!(child.try_wait().unwrap().is_none(), "desktop exited");
            if let Ok(socket) = UnixStream::connect(dir.path().join("app.sock")).await {
                break Inspector(BufReader::new(socket));
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("offline Studio window");
    timeout(WAIT, async {
        while ui.call("windows", json!({})).await["defaultWindow"].is_null() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("main window");
    ui.call("input", json!({"window":"main","prefer":{"reduce_motion":true}}))
        .await;
    ui.wait("main", "artifact-studio-failed").await;
    ui.wait("main", "artifact-picture").await;
    ui.click("main", "artifact-studio-retry").await;
    ui.wait("main", "artifact-studio-live").await;
    println!(
        "The offline Studio fixture kept the preview visible and Try again restored the live view controls."
    );
    child.kill().await.unwrap();
}

/// Run scripts/e2e/macos.sh up::artifacts::review_thread_visuals.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop and ftll-desktop next to ftll"]
async fn review_thread_visuals() {
    use ftll_protocol::{ItemStatus, TurnItemBody, visual};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (commander, _sat, mut app, addr) = fleet(&root).await;
    let garden = project(&mut app, &root.join("garden")).await;
    let mut examples = Vec::new();
    let cases = [
        (
            "counts",
            json!({"action":"chart","title":"Test totals","spec":{
                "kind":"bar","stacked":true,"x":{"categories":["Mon","Tue","Wed"],"label":"Three days"},
                "y":{"label":"Runs"},"series":[{"name":"Passed","values":[4,5,6]},{"name":"Failed","values":[0,2,1]}]
            }}),
        ),
        (
            "table",
            json!({"action":"html","title":"Targets","html":"<table><tr><th>Target</th><th>Runs</th></tr><tr><td>macOS</td><td>18</td></tr></table>"}),
        ),
        (
            "diagram",
            json!({"action":"html","title":"Data flow","html":"<div class=\"flow\"><div class=\"node\">Device</div> → <div class=\"node\">Construct</div></div>"}),
        ),
        (
            "retry",
            json!({"action":"html","title":"Retry preview","html":"<p>Recovered preview</p>"}),
        ),
        (
            "failed",
            json!({"action":"chart","title":"Incomplete chart","spec":{"kind":"bar","series":[]}}),
        ),
    ];
    for (case, spec) in cases {
        let Reply::Thread { thread } = app
            .command(Command::ThreadCreate {
                project: garden.id.clone(),
                title: Some(spec["title"].as_str().unwrap().into()),
                model: None,
                workspace: Default::default(),
            })
            .await
            .unwrap()
        else {
            panic!("visual thread")
        };
        app.command(Command::MessageSend {
            thread: thread.id.clone(),
            text: format!("tool visual {spec}"),
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap();
        let item = timeout(WAIT, async {
            loop {
                let id = thread.id.clone();
                let found = commander
                    .read(move |core| {
                        let store = core.mirror_store(core.thread_log(&id)?)?;
                        let snapshot = store.thread_snapshot(&id).unwrap()?;
                        snapshot.items.into_iter().find(|item| {
                            item.status != ItemStatus::Running
                                && matches!(&item.body, TurnItemBody::Tool { name, .. } if name == visual::TOOL)
                        })
                    })
                    .await;
                if let Some(item) = found {
                    break item;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("no mirrored visual for {case}"));
        assert_eq!(
            item.status,
            if case == "failed" {
                ItemStatus::Failed
            } else {
                ItemStatus::Completed
            }
        );
        examples.push((case, thread.id, item.id));
    }
    let mut desktop = open_desktop(&root, addr).await;
    let staging = root.join("commander/blobs/tmp");
    let saved = root.join("saved-staging");
    for (case, thread, item) in examples {
        if case == "retry" {
            // Posting warmed the tool width. Block storage for the desktop's wider PNG.
            std::fs::rename(&staging, &saved).unwrap();
            std::fs::write(&staging, b"staging unavailable").unwrap();
        }
        desktop.click("main", &format!("thread-{thread}")).await;
        desktop.wait("main", &format!("title-of-{thread}")).await;
        let target = match case {
            "counts" => "visual-totals",
            "failed" | "retry" => "visual-failed",
            _ => "visual-picture",
        };
        capture(&mut desktop, &format!("{target}-{item}"), case).await;
        match case {
            "counts" => {
                let tree = desktop.call("tree", json!({"window":"main"})).await;
                for number in ["18", "15", "3"] {
                    assert!(
                        tree["tree"]["elements"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|e| e["text"] == number),
                        "missing total {number}"
                    );
                }
            }
            "table" => desktop.wait("main", &format!("visual-open-{item}")).await,
            "diagram" => {
                desktop.click("main", &format!("visual-source-{item}")).await;
                desktop.wait("main", &format!("visual-code-{item}")).await;
                desktop.click("main", &format!("visual-source-{item}")).await;
                desktop.click("main", &format!("visual-expand-{item}")).await;
                capture(&mut desktop, "visual-wide-picture", "expanded-visual").await;
                desktop.wait("main", "visual-copy-image").await;
                desktop.click("main", "visual-wide-source").await;
                desktop.wait("main", "visual-wide-code").await;
                desktop.click("main", "visual-close").await;
                // The next click belongs to the sidebar once the modal releases it.
                timeout(WAIT, async {
                    loop {
                        desktop.wait("main", &format!("title-of-{thread}")).await;
                        let tree = desktop.call("tree", json!({"window":"main"})).await;
                        if !tree["tree"]["elements"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|e| e["key"] == "visual-expanded" && e["exiting"] != true)
                        {
                            break;
                        }
                    }
                })
                .await
                .expect("close the expanded visual");
            }
            "retry" => {
                let tree = desktop.call("tree", json!({"window":"main"})).await;
                assert!(
                    tree["tree"]["elements"].as_array().unwrap().iter().any(|e| {
                        e["exiting"] != true && e["text"].as_str().is_some_and(|t| t.contains("storing it"))
                    }),
                    "expected the real PNG storage failure"
                );
                std::fs::remove_file(&staging).unwrap();
                std::fs::rename(&saved, &staging).unwrap();
                desktop.click("main", &format!("visual-source-{item}")).await;
                let retry = format!("visual-retry-{item}");
                // The button enters the tree while the growing transcript row still clips it.
                timeout(WAIT, async {
                    loop {
                        desktop.wait("main", &retry).await;
                        let tree = desktop.call("tree", json!({"window":"main"})).await;
                        let elements = tree["tree"]["elements"].as_array().unwrap();
                        let button = elements
                            .iter()
                            .find(|e| e["key"] == retry && e["exiting"] != true);
                        if let Some(path) = button.and_then(|e| e["path"].as_str())
                            && !elements.iter().any(|e| {
                                e["moving"] == true && e["path"].as_str().is_some_and(|p| path.starts_with(p))
                            })
                        {
                            break;
                        }
                    }
                })
                .await
                .expect("the retry button and its transcript row settle");
                capture(&mut desktop, &retry, "retry-source").await;
                desktop.click("main", &retry).await;
                capture(&mut desktop, &format!("visual-picture-{item}"), "retry-recovered").await;
                desktop.wait("main", &format!("visual-expand-{item}")).await;
            }
            "failed" => {
                desktop.click("main", &format!("visual-source-{item}")).await;
                desktop.wait("main", &format!("visual-code-{item}")).await;
                let tree = desktop.call("tree", json!({"window":"main"})).await;
                assert!(
                    !tree["tree"]["elements"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|e| e["key"] == format!("visual-expand-{item}") && e["exiting"] != true)
                );
            }
            _ => unreachable!(),
        }
    }
    desktop.quit().await;
}
