//! Repositories, not folders (G1, docs/REPOS.md), the commander's half: no test talks to GitHub.

mod fleet;
mod issues;
mod review;

use std::convert::Infallible;
use std::path::Path;
use std::sync::{Arc, Mutex};

use http_body_util::Full;
use hyper::body::Bytes;

use crate::routing::commander;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// An upstream with one commit on `main`, a working copy that pushes to it, and an `upload-pack`
/// that writes a line to `count` each time the upstream serves a fetch.
fn upstream(root: &Path) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf, String) {
    let bare = root.join("upstream.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    git(&work, &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("a.txt"), "one\n").unwrap();
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "-qm", "one"]);
    git(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git(&work, &["push", "-q", "origin", "main"]);
    let count = root.join("fetches");
    let script = root.join("upload-pack.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho fetch >> '{}'\nexec git-upload-pack \"$@\"\n",
            count.display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    (bare, work, count, script.display().to_string())
}

fn fetches(count: &Path) -> usize {
    std::fs::read_to_string(count).map_or(0, |text| text.lines().count())
}

/// What the fake GitHub saw.
#[derive(Default)]
struct Seen {
    connections: usize,
    publication: Option<std::path::PathBuf>,
    requests: Vec<(String, Option<String>, Option<String>)>,
    created: bool,
    branch_tip: Option<String>,
    edits: Vec<serde_json::Value>,
}

async fn fake_github() -> (String, Arc<Mutex<Seen>>) {
    const REPOS: &str = r#"[{
        "full_name": "org/app",
        "clone_url": "https://github.com/org/app.git",
        "default_branch": "trunk",
        "updated_at": "2025-01-01T00:00:00Z",
        "private": true
    }]"#;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let serving = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let seen = serving.clone();
            seen.lock().unwrap().connections += 1;
            tokio::spawn(async move {
                let service = hyper::service::service_fn(
                    move |request: hyper::Request<hyper::body::Incoming>| {
                        let seen = seen.clone();
                        async move {
                            let header = |name: &str| {
                                request
                                    .headers()
                                    .get(name)
                                    .and_then(|v| v.to_str().ok())
                                    .map(str::to_owned)
                            };
                            let path = request.uri().path().to_owned();
                            seen.lock().unwrap().requests.push((
                                path.clone(),
                                header("authorization"),
                                header("if-none-match"),
                            ));
                            let reply = hyper::Response::builder()
                                .header("connection", "close")
                                .header("x-ratelimit-limit", "5000")
                                .header("x-ratelimit-remaining", "4999")
                                .header("x-ratelimit-reset", "4102444800");
                            let reply = match path.as_str() {
                                "/user/repos" if header("if-none-match").as_deref() == Some("\"v1\"") => {
                                    reply.status(304).body(Full::new(Bytes::new()))
                                }
                                "/user/repos" => reply
                                    .status(200)
                                    .header("etag", "\"v1\"")
                                    .body(Full::new(Bytes::from(REPOS))),
                                "/repos/org/app/stacks" => reply.body(Full::new(Bytes::from(r#"[{"number":3}]"#))),
                                "/repos/org/app/stacks/3" => reply.body(Full::new(Bytes::from(r#"{"number":3,"base":{"ref":"main"},"pull_requests":[{"number":17,"head":{"ref":"fix/docs"},"state":"open"}]}"#))),
                                "/repos/org/app/pulls/17/comments" if request.method()=="GET" => reply.body(Full::new(Bytes::from(r#"[{"id":97,"body":"Fix","path":"a.txt","line":5}]"#))),
                                "/repos/org/app/pulls/17/comments" => {
                                    use http_body_util::BodyExt;
                                    assert_eq!(request.method(),"POST");
                                    let body=request.into_body().collect().await.unwrap().to_bytes();
                                    seen.lock().unwrap().edits.push(serde_json::from_slice(&body).unwrap());
                                    reply.status(201).body(Full::new(Bytes::from("{}")))
                                }
                                "/repos/org/app/pulls/17" => {
                                    assert_eq!(header("accept").as_deref(),Some("application/vnd.github.diff"));
                                    reply.body(Full::new(Bytes::from("diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-old\n+fixed\n")))
                                }
                                "/orgs/org/repos" | "/repos/org/new" => {
                                    use http_body_util::BodyExt;
                                    let dir = seen.lock().unwrap().publication.clone().unwrap();
                                    let created = path == "/orgs/org/repos";
                                    if created {
                                        assert!(tokio::fs::try_exists(dir.join("approved")).await.unwrap());
                                        assert_eq!(request.method(), "POST");
                                        let body = request.into_body().collect().await.unwrap().to_bytes();
                                        assert_eq!(
                                            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
                                            serde_json::json!({"name": "new", "private": true})
                                        );
                                    } else {
                                        assert_eq!(request.method(), "GET");
                                    }
                                    let id = if tokio::fs::try_exists(dir.join("replaced")).await.unwrap() { 99 } else { 51 };
                                    let private = created || !tokio::fs::try_exists(dir.join("public")).await.unwrap();
                                    let data = serde_json::json!({"id": id, "full_name": "org/new", "private": private});
                                    reply.status(if created { 201 } else { 200 })
                                        .body(Full::new(Bytes::from(data.to_string())))
                                }
                                "/graphql" => {
                                    use http_body_util::BodyExt;
                                    use serde_json::json;
                                    let body = request.into_body().collect().await.unwrap().to_bytes();
                                    let query: serde_json::Value = serde_json::from_slice(&body).unwrap();
                                    let mut state = seen.lock().unwrap();
                                    let mut pr = json!({"number": 42, "url": "https://github.com/org/app/pull/42", "title": "Fix", "isDraft": true,
                                        "headRefName": "agent/fix", "baseRefName": "main", "isCrossRepository": false});
                                    let data = if query["query"].as_str().is_some_and(|q| q.starts_with("query PublishOwners")) {
                                        json!({"viewer":{"login":"sam","organizations":{"nodes":[{"login":"org"}]}}})
                                    } else if let Some(data)=review::answer(&query,&mut state) {
                                        data
                                    } else if query["query"].as_str().is_some_and(|q| {
                                        q.split_whitespace()
                                            .nth(1)
                                            .is_some_and(|name| name.contains("Issue"))
                                    }) {
                                        issues::answer(&query, &mut state)
                                    } else if let Some(input) = query.pointer("/variables/input") {
                                        assert!(!state.created, "a retry must find the first PR");
                                        assert_eq!(input["draft"], true);
                                        assert_eq!(input["repositoryId"], "repo-id");
                                        state.created = true;
                                        json!({"createPullRequest":{"pullRequest":pr}})
                                    } else if query["variables"]["number"] == 42 {
                                        pr["reviewRequests"] = json!({"nodes":[
                                            {"requestedReviewer":{"login":"sam"}},
                                            {"requestedReviewer":null},
                                            {"requestedReviewer":{"slug":"release"}}
                                        ]});
                                        pr["commits"] = json!({"nodes":[{"commit":{"statusCheckRollup":{"contexts":{"nodes":[
                                            {"name":"tests","status":"COMPLETED","conclusion":"FAILURE"}
                                        ]}}}}]});
                                        pr["comments"] = json!({"nodes":[{"id":"c1","body":"Please fix"}]});
                                        json!({"repository":{"pullRequest":pr},"viewer":{"login":"sam"}})
                                    } else {
                                        assert_eq!(query["variables"]["ref"], "refs/heads/agent/fix");
                                        let nodes = if state.created { vec![pr] } else { Vec::new() };
                                        json!({"repository":{"id":"repo-id","ref":{"target":{"oid":"head"}},"pullRequests":{"nodes":nodes}}})
                                    };
                                    let response = if data.get("errors").is_some() { data } else { json!({"data":data}) };
                                    reply.status(200).body(Full::new(Bytes::from(response.to_string())))
                                }
                                _ => reply
                                    .status(429)
                                    .header("retry-after", "120")
                                    .body(Full::new(Bytes::from(r#"{"message":"slow down"}"#))),
                            };
                            Ok::<_, Infallible>(reply.unwrap())
                        }
                    },
                );
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    (format!("http://{addr}"), seen)
}
