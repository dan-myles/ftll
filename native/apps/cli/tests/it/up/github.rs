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
    rechecked: bool,
    mutations: usize,
}

impl GitHub {
    fn answer(&mut self, path: &str, body: &[u8]) -> String {
        if let Some(path) = path.strip_prefix("/repos/garden/weather-station/") {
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
        let pr = json!({
            "number":number,"title":title,"id":format!("PR{number}"),"author":{"login":"ana"},
            "repository":{"nameWithOwner":"garden/weather-station"},"state":"OPEN","isDraft":false,
            "url":format!("https://github.com/garden/weather-station/pull/{number}"),
            "headRefName":head,"baseRefName":base,"headRefOid":format!("{number:040x}"),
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
            json!({"data":{"viewer":{"login":"tester"},"search":{"nodes":[pr]}}})
        } else {
            json!({"data":{"viewer":{"login":"tester"},"repository":{"pullRequest":pr}}})
        }
        .to_string()
    }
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
                let Some((path, body)) = crate::e2e_delegate::read_request(&mut stream).await else {
                    continue;
                };
                let response = github.lock().unwrap().answer(&path, &body);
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
    seen.lock().unwrap().revoked = true;
    desktop.click("main", "pulls-merge-go").await;
    capture(&mut desktop, "pulls-said", "revoked").await;
    check(&mut desktop, "Changes requested", false).await;
    desktop.quit().await;
    server.abort();
    let github = seen.lock().unwrap();
    assert!(github.rechecked);
    assert_eq!(github.mutations, 0);
    println!("The Construct read the revoked approval again. No GitHub mutation was sent.");
}
