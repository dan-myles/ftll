use super::construct::{capture, fleet, open_desktop};
use super::git::git;
use super::macos::Desktop;
use crate::e2e_captain::project;
use ftll_protocol::{Command, Reply};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::{io::AsyncWriteExt, net::TcpListener};

const PATCH: &str = "diff --git a/read.rs b/read.rs
--- a/read.rs
+++ b/read.rs
@@ -1 +1 @@
-history()
+totals()
diff --git a/write.rs b/write.rs
--- a/write.rs
+++ b/write.rs
@@ -1 +1 @@
-append()
+update_totals()
";
const NOTE: &str = "Does a rolled-back write leave the previous total intact?";

#[derive(Default)]
struct GitHub {
    revoked: bool,
    push_on_submit: Option<String>,
    writes: String,
    rechecked: bool,
    mutations: usize,
    head: String,
    reviews: Vec<Value>,
    searches: Vec<String>,
}

impl GitHub {
    fn answer(&mut self, method: &str, path: &str, body: &[u8]) -> String {
        if path == "/repos/garden/weather-station/pulls/96/reviews" {
            assert_eq!(method, "POST");
            self.mutations += 1;
            self.reviews.push(serde_json::from_slice(body).unwrap());
            return r#"{"id":14}"#.into();
        }
        if let Some(path) = path.strip_prefix("/repos/garden/weather-station/") {
            assert_eq!(method, "GET");
            return match path {
                "pulls/96" => PATCH.into(),
                "stacks/8" => json!({"number":8,"base":{"ref":"main"},"pull_requests":[
                    {"number":95,"title":"Track writes","head":{"ref":"writes"},"base":{"ref":"main"},"state":"open"},
                    {"number":96,"title":"Read totals","head":{"ref":"totals"},"base":{"ref":"writes"},"state":"open"}
                ]}).to_string(),
                _ if path.starts_with("stacks?pull_request=") => r#"[{"number":8}]"#.into(),
                _ if path.contains("/comments?") => "[]".into(),
                _ => panic!("unexpected GitHub path {path}"),
            };
        }
        assert_eq!(path, "/graphql");
        let request: Value = serde_json::from_slice(body).unwrap();
        let query = request["query"].as_str().unwrap();
        if query.starts_with("mutation") {
            self.mutations += 1;
        }
        if query.starts_with("query Head(") {
            return json!({"data":{"repository":{"pullRequests":{"nodes":[]}}}}).to_string();
        }
        let list = query.starts_with("query ReviewList");
        let number = if list {
            96
        } else {
            request["variables"]["number"].as_u64().unwrap()
        };
        assert!(matches!(number, 95 | 96));
        if number == 95 && self.revoked && query.starts_with("query ReviewPage") {
            self.rechecked = true;
        }
        let approved = number == 95 && !self.revoked;
        let (title, head, base) = if number == 95 {
            ("Track writes", "writes", "main")
        } else {
            ("Read totals", "totals", "writes")
        };
        let review = if approved { "APPROVED" } else { "CHANGES_REQUESTED" };
        let oid = if number == 96 {
            &mut self.head
        } else {
            &mut self.writes
        };
        if query.starts_with("query ReviewedHead(")
            && let Some(next) = self.push_on_submit.take()
        {
            *oid = next;
        }
        let pr = json!({
            "isCrossRepository":false,"additions":2,"deletions":2,"changedFiles":2,
            "number":number,"title":title,"id":format!("PR{number}"),"author":{"login":"ana"},
            "repository":{"nameWithOwner":"garden/weather-station"},"state":"OPEN","isDraft":false,
            "url":format!("https://github.com/garden/weather-station/pull/{number}"),
            "headRefName":head,"baseRefName":base,"headRefOid":oid,
            "labels":{"nodes":[]},"mergeable":"MERGEABLE","mergeStateStatus":"CLEAN","reviewDecision":review,
            "reviews":{"nodes":[{"id":"r1","author":{"login":"cy"},"body":"Check the rollback path.","state":review}]},
            "reviewRequests":{"nodes":[]},"comments":{"nodes":[]},
            "commits":{"nodes":[{"commit":{"statusCheckRollup":{"state":"SUCCESS","contexts":{"nodes":[
                {"name":"Unit tests","status":"COMPLETED","conclusion":"SUCCESS"}
            ]}}}}]},
            "files":{"nodes":[{"path":"read.rs","additions":1,"deletions":1},{"path":"write.rs","additions":1,"deletions":1}],
                "pageInfo":{"hasNextPage":false}}
        });
        if list {
            self.searches.push(
                request["variables"]["query"]
                    .as_str()
                    .unwrap()
                    .trim_end()
                    .to_owned(),
            );
            let mut other = pr.clone();
            other["number"] = json!(95);
            other["title"] = json!("Track writes");
            other["headRefName"] = json!("writes");
            other["baseRefName"] = json!("main");
            json!({"data":{"viewer":{"login":"tester"},"search":{"nodes":[pr, other]}}})
        } else {
            json!({"data":{"viewer":{"login":"tester"},"repository":{"pullRequest":pr}}})
        }
        .to_string()
    }
}

async fn open_list(desktop: &mut Desktop) {
    desktop
        .call(
            "input",
            json!({"window":"main","type":"key","cmd":true,"name":"k"}),
        )
        .await;
    desktop.wait("main", "palette-query").await;
    desktop
        .call(
            "input",
            json!({"window":"main","type":"type","text":"Pull requests"}),
        )
        .await;
    desktop.click("main", "palette-action-pulls.show").await;
}

async fn check(desktop: &mut Desktop, words: &str, merge: bool) {
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    let visible = tree["tree"]["elements"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["exiting"] != true);
    assert!(visible.clone().any(|e| e["text"] == words), "expected {words}");
    assert_eq!(
        visible
            .clone()
            .any(|e| e["key"] == "pulls-merge" && e["focusable"] == true),
        merge
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the native desktop. Run scripts/e2e/macos.sh up::github::review_detail"]
async fn review_detail() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (commander, sat, mut app, addr) = fleet(&root).await;
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    commander.repos().github.point_at(
        &format!("http://{}", listener.local_addr().unwrap()),
        Arc::new(|| Some("fixture".into())),
    );
    let seen = Arc::new(Mutex::new(GitHub::default()));
    let server = tokio::spawn({
        let github = seen.clone();
        async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let Some((method, path, body)) = crate::e2e_delegate::read_http_request(&mut stream).await
                else {
                    continue;
                };
                let response = github.lock().unwrap().answer(&method, &path, &body);
                let message = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                    response.len()
                );
                stream.write_all(message.as_bytes()).await.unwrap();
            }
        }
    });
    let repo = root.join("weather-station");
    git(&root, &["init", "-q", "-b", "main", "weather-station"]);
    git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/garden/weather-station.git",
        ],
    );
    sat.orchestrator.git.configure(ftll_satellite::git::Config {
        worktrees: Some(root.join("satellite/worktrees")),
        ..sat.orchestrator.git.config()
    });
    let head = prepare_mirror(&root, &repo);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    seen.lock().unwrap().head = base.clone();
    seen.lock().unwrap().writes = base;
    let project = project(&mut app, &repo).await;
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: project.id,
            title: Some("Review totals".into()),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("review thread")
    };
    sat.backend
        .texts
        .lock()
        .unwrap()
        .push_back(json!([{"file":2,"title":"Check the write","note":NOTE}]).to_string());
    let mut desktop = open_desktop(&root, addr).await;
    desktop.click("main", &format!("thread-{}", thread.id)).await;
    open_list(&mut desktop).await;
    capture(&mut desktop, "pulls-browser", "browser").await;
    desktop.click("main", "pull-96").await;
    capture(&mut desktop, "pulls-review", "changes").await;
    check(&mut desktop, "Changes requested", false).await;
    desktop.click("main", "pulls-tab-Guide").await;
    capture(&mut desktop, "pulls-guide-next", "tour").await;
    check(&mut desktop, "1 of 2 / read.rs", false).await;
    desktop.click("main", "pulls-guide-next").await;
    capture(&mut desktop, "pulls-guide-back", "next-file").await;
    check(&mut desktop, "2 of 2 / write.rs", false).await;
    desktop.click("main", "pulls-guide-back").await;
    desktop.wait("main", "pulls-guide-forward").await;
    desktop.click("main", "pulls-guide-write").await;
    capture(&mut desktop, "pulls-guide-note", "written-guide").await;
    check(&mut desktop, NOTE, false).await;
    check(&mut desktop, "1 of 2 / write.rs", false).await;
    desktop.click("main", "pulls-tab-Stack").await;
    capture(&mut desktop, "pulls-layer-95", "stack").await;
    check(&mut desktop, "#95 Track writes", false).await;
    desktop.click("main", "pulls-layer-95").await;
    capture(&mut desktop, "pulls-merge", "approved").await;
    check(&mut desktop, "Ready to merge", true).await;
    desktop.click("main", "pulls-merge").await;
    desktop.wait("main", "pulls-merge-go").await;
    seen.lock().unwrap().push_on_submit = Some(head.clone());
    desktop.click("main", "pulls-merge-go").await;
    desktop.wait("main", "pulls-merge").await;
    check(
        &mut desktop,
        "New commits since you reviewed. Review again.",
        true,
    )
    .await;
    {
        let github = seen.lock().unwrap();
        assert_eq!(github.writes, head);
        assert_eq!(github.mutations, 0);
    }
    println!("The head moved after merge confirmation. No merge was written.");
    desktop.click("main", "pulls-merge").await;
    desktop.wait("main", "pulls-merge-go").await;
    seen.lock().unwrap().revoked = true;
    desktop.click("main", "pulls-merge-go").await;
    desktop.wait("main", "pulls-review").await;
    capture(&mut desktop, "pulls-said", "revoked").await;
    check(&mut desktop, "Changes requested", false).await;
    {
        let github = seen.lock().unwrap();
        assert!(github.rechecked);
        assert_eq!(github.mutations, 0);
    }
    println!("The Construct read the revoked approval again. No GitHub mutation was sent.");
    desktop.click("main", "pulls-back").await;
    desktop.click("main", "pull-96").await;
    capture(&mut desktop, "pulls-review", "reopened").await;
    desktop.click("main", "pulls-tab-Files").await;
    capture(&mut desktop, "pulls-files", "loading-files").await;
    desktop.click("main", "pulls-files-pick").await;
    capture(&mut desktop, "pulls-files-menu", "file-picker").await;
    desktop.click("main", "pulls-file-1").await;
    dismissed(&mut desktop, "pulls-files-menu").await;
    desktop.click("main", "pulls-mode-Split").await;
    desktop.click("main", "pulls-mark-viewed").await;
    capture(&mut desktop, "pulls-mark-unviewed", "files").await;
    check(&mut desktop, "Mark unviewed", false).await;
    check(&mut desktop, "1 of 2 viewed · write.rs", false).await;
    desktop.click("main", "pulls-review").await;
    desktop.click("main", "pulls-request-changes").await;
    desktop.click("main", "pulls-submit-review").await;
    desktop.wait("main", "pulls-review-error").await;
    write(&mut desktop, "pulls-review-body", "Do not send.").await;
    desktop.click("main", "pulls-review-cancel").await;
    dismissed(&mut desktop, "pulls-review-sheet").await;
    desktop.click("main", "pulls-tab-Conversation").await;
    capture(&mut desktop, "pulls-decision", "before-work").await;
    desktop.click("main", "pulls-work").await;
    capture(&mut desktop, "work-on-pr", "resolving").await;
    desktop.wait("main", "work-linked-pr").await;
    desktop.click("main", "work-on-pr-cancel").await;
    dismissed(&mut desktop, "work-on-pr").await;
    assert_eq!(seen.lock().unwrap().mutations, 0);
    assert_eq!(sat.orchestrator.read(|s| s.threads()).await.unwrap().len(), 1);
    assert!(sat.backend.sent.lock().unwrap().is_empty());
    desktop.click("main", "pulls-tab-Files").await;
    capture(&mut desktop, "pulls-mark-unviewed", "reviewed-files").await;
    desktop.click("main", "pulls-review").await;
    capture(&mut desktop, "pulls-review-sheet", "before-race").await;
    desktop.click("main", "pulls-approve").await;
    seen.lock().unwrap().push_on_submit = Some(head.clone());
    desktop.click("main", "pulls-submit-review").await;
    dismissed(&mut desktop, "pulls-review-sheet").await;
    {
        let github = seen.lock().unwrap();
        assert_eq!(github.head, head);
        assert_eq!(
            github.mutations, 0,
            "approved an unseen commit: {:?}",
            github.reviews
        );
    }
    capture(&mut desktop, "pulls-said", "moved").await;
    check(
        &mut desktop,
        "New commits since you reviewed. Review again.",
        false,
    )
    .await;
    println!("The head moved after the desktop recheck. No review was written.");
    let mut expected = Vec::new();
    for (key, event, body) in [
        ("pulls-review-comment", "COMMENT", "Is the total cached?"),
        (
            "pulls-request-changes",
            "REQUEST_CHANGES",
            "Please cover rollbacks.",
        ),
        ("pulls-approve", "APPROVE", ""),
    ] {
        desktop.click("main", "pulls-review").await;
        desktop.click("main", key).await;
        let mut payload = json!({"event":event,"commit_id":head});
        if !body.is_empty() {
            write(&mut desktop, "pulls-review-body", body).await;
            payload["body"] = json!(body);
        }
        expected.push(payload);
        capture(&mut desktop, "pulls-submit-review", event).await;
        desktop.click("main", "pulls-submit-review").await;
        dismissed(&mut desktop, "pulls-review-sheet").await;
        // The footer comes back only when both the write and the page refresh have returned.
        desktop.wait("main", "pulls-review").await;
        let github = seen.lock().unwrap();
        assert_eq!(github.reviews, expected);
        assert_eq!(github.mutations, expected.len());
        println!(
            "POST /repos/garden/weather-station/pulls/96/reviews {}",
            github.reviews.last().unwrap()
        );
    }
    desktop.click("main", "pulls-tab-Conversation").await;
    capture(&mut desktop, "pulls-decision", "before-work").await;
    desktop.click("main", "pulls-work").await;
    capture(&mut desktop, "work-on-pr", "resolving").await;
    desktop.wait("main", "work-linked-pr").await;
    desktop.click("main", "work-choose-tree").await;
    desktop.click("main", "work-new-tree").await;
    dismissed(&mut desktop, "work-trees").await;
    const FIRST: &str = "Check how the totals handle rollbacks.";
    write(&mut desktop, "work-on-pr-field", FIRST).await;
    capture(&mut desktop, "work-on-pr-make", "work").await;
    desktop.click("main", "work-on-pr-make").await;
    tokio::time::timeout(super::WAIT, async {
        while sat.backend.sent.lock().unwrap().is_empty() {
            desktop
                .call("input", json!({"window":"main","type":"key","name":"F15"}))
                .await;
            let tree = desktop.call("tree", json!({"window":"main"})).await;
            if let Some(error) = tree["tree"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["key"] == "work-error" && e["exiting"] != true)
            {
                panic!("Starting work: {}", error["text"]);
            }
        }
    })
    .await
    .expect("first message");
    let threads = sat.orchestrator.read(|s| s.threads()).await.unwrap();
    assert_eq!(threads.len(), 2);
    let created = threads.iter().find(|t| t.id != thread.id).unwrap();
    let pr = created.pr.as_ref().unwrap();
    assert_eq!(pr.number, 96);
    assert_eq!(pr.url, "https://github.com/garden/weather-station/pull/96");
    let workspace = created.workspace.as_ref().unwrap();
    assert!(workspace.worktree);
    assert_eq!(
        git(std::path::Path::new(&workspace.path), &["rev-parse", "HEAD"]),
        head
    );
    capture(&mut desktop, &format!("thread-{}", created.id), "linked").await;
    app.command(Command::Captain(ftll_protocol::captain::Command::Promote {
        captain: "deps".into(),
        thread: created.id.clone(),
        name: "Rust upgrades".into(),
        settings: Default::default(),
        runs_on: Default::default(),
    }))
    .await
    .unwrap();
    desktop.click("main", &format!("thread-{}", thread.id)).await;
    open_list(&mut desktop).await;
    desktop.wait("main", "pull-95").await;
    desktop.wait("main", "pulls-swarm").await;
    write(&mut desktop, "pulls-search", "swarm:rust-upgrades author:ana").await;
    desktop
        .call("input", json!({"window":"main","type":"key","name":"Enter"}))
        .await;
    capture(&mut desktop, "pull-96", "swarm-results").await;
    dismissed(&mut desktop, "pull-95").await;
    desktop.click("main", "pulls-views").await;
    write(&mut desktop, "pulls-view-name", "Rust reviews").await;
    desktop.click("main", "pulls-view-save").await;
    desktop.wait("main", "pulls-view-0").await;
    desktop.click("main", "pulls-views").await;
    desktop.click("main", "pulls-search-clear").await;
    desktop.wait("main", "pull-95").await;
    desktop.click("main", "pulls-filter-Saved").await;
    capture(&mut desktop, "pull-96", "saved-results").await;
    dismissed(&mut desktop, "pull-95").await;
    {
        let github = seen.lock().unwrap();
        let prefix = "repo:garden/weather-station is:pr is:open sort:updated-desc";
        assert!(
            github.searches.ends_with(&[
                format!("{prefix} author:ana"),
                prefix.into(),
                format!("{prefix} author:ana")
            ]),
            "{:?}",
            github.searches
        );
    }
    println!("Saved restored Rust upgrades and #96, excluded #95 and sent only author:ana to GitHub.");
    desktop.quit().await;
    assert_eq!(*sat.backend.sent.lock().unwrap(), [FIRST]);
    assert_eq!(seen.lock().unwrap().mutations, 3);
    assert!(!server.is_finished());
    server.abort();
    println!("Cancel sent nothing. The new worktree is at {head}, linked to #96, with one first message.");
}

// Controls under a modal are still in the inspector tree. Wait for dismissal
// before clicking one, even on a covered window that has not presented yet.
async fn dismissed(desktop: &mut Desktop, key: &str) {
    tokio::time::timeout(super::WAIT, async {
        loop {
            desktop
                .call("input", json!({"window":"main","type":"key","name":"F15"}))
                .await;
            let tree = desktop.call("tree", json!({"window":"main"})).await;
            let elements = tree["tree"]["elements"].as_array().unwrap();
            if let Some(error) = elements.iter().find(|e| {
                e["key"] == "pulls-review-error"
                    && e["exiting"] != true
                    && key == "pulls-review-sheet"
                    && e["text"] != "Write a review before submitting."
            }) {
                panic!("Review rejected: {}", error["text"]);
            }
            if !elements.iter().any(|e| e["key"] == key && e["exiting"] != true) {
                return;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{key} still open"));
}

async fn write(desktop: &mut Desktop, key: &str, body: &str) {
    desktop.click("main", key).await;
    desktop
        .call("input", json!({"window":"main","type":"type","text":body}))
        .await;
}

/// Git allows only file transport in this scenario. Only the Construct has a rewrite to the fixture.
fn prepare_mirror(root: &std::path::Path, repo: &std::path::Path) -> String {
    assert_eq!(std::env::var("GIT_ALLOW_PROTOCOL").as_deref(), Ok("file"));
    let origin = root.join("origin.git");
    let mirror = root.join("commander/repos/github.com/garden/weather-station.git");
    for path in [&origin, &mirror] {
        std::fs::create_dir_all(path).unwrap();
        git(path, &["init", "-q", "--bare", "-b", "main"]);
    }
    git(
        &mirror,
        &["config", "remote.origin.fetch", "+refs/heads/*:refs/heads/*"],
    );
    git(
        &mirror,
        &[
            "config",
            &format!("url.file://{}.insteadOf", origin.display()),
            "https://github.com/garden/weather-station.git",
        ],
    );
    git(
        repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-qm",
            "base",
        ],
    );
    git(
        repo,
        &["push", "-q", origin.to_str().unwrap(), "main", "main:writes"],
    );
    git(root, &["clone", "-q", "origin.git", "author"]);
    let author = root.join("author");
    git(
        &author,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-qm",
            "Read totals",
        ],
    );
    git(&author, &["push", "-q", "origin", "HEAD:totals"]);
    git(&origin, &["rev-parse", "totals"])
}
