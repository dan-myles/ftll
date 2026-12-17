//! Repositories, not folders (G1, docs/REPOS.md), the commander's half: no test talks to GitHub.
//!
//! - The mirror: a burst of threads asking for one repository is one fetch from the host, a
//!   Refresh is one more, and a host that can't be reached isn't asked again until its backoff ends.
//! - The GitHub client: a repeated GET is conditional and its 304 answers from what was kept; a 429
//!   with `retry-after` stops every call until then, without sending any.

mod fleet;
mod issues;
mod review;

use std::convert::Infallible;
use std::path::Path;
use std::sync::{Arc, Mutex};

use ftll_commander::repos::github::Error;
use ftll_commander::repos::mirror::Fetched;
use ftll_protocol::repos::RepoKey;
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_burst_of_asks_is_one_fetch_from_the_host_and_a_refresh_one_more() {
    let root = tempfile::tempdir().unwrap();
    let (commander, _addr, _serve) = commander(&root.path().join("commander"), None).await;
    let (bare, work, count, script) = upstream(root.path());
    let mirrors = &commander.repos().mirrors;
    mirrors.set_upload_pack(Some(script));
    let key = RepoKey::parse("github.com/org/app").unwrap();
    let url = bare.to_str().unwrap().to_owned();
    git(&bare, &["update-ref", "refs/pull/42/head", "main"]);
    git(&bare, &["update-ref", "refs/pull/42/merge", "main"]);

    // Six threads start on the repository at once: one fetch, the rest join it.
    let asks = (0..6).map(|_| mirrors.fetch(&key, &url));
    let answers = futures_util::future::join_all(asks).await;
    let fetched = answers.iter().filter(|a| **a == Ok(Fetched::Fetched)).count();
    let joined = answers.iter().filter(|a| **a == Ok(Fetched::Joined)).count();
    assert_eq!((fetched, joined), (1, 5), "{answers:?}");
    assert_eq!(fetches(&count), 1, "the host saw one fetch");
    let head = git(&work, &["rev-parse", "HEAD"]);
    let refs = mirrors.refs(&key).await.unwrap();
    assert_eq!(refs, [("refs/heads/main".to_owned(), head.clone())]);
    let mirror = mirrors.path(&key);
    let pr = "refs/remotes/origin/pr/42";
    assert_eq!(git(&mirror, &["rev-parse", pr]), head);
    assert_eq!(
        git(&mirror, &["for-each-ref", "--format=%(refname)"]),
        format!("refs/heads/main\n{pr}")
    );

    // Asked again soon after: answered by the fetch that just ran.
    assert_eq!(mirrors.fetch(&key, &url).await, Ok(Fetched::Joined));
    assert_eq!(fetches(&count), 1);

    // A new commit upstream and a Refresh: one more fetch, and the mirror has it.
    std::fs::write(work.join("a.txt"), "two\n").unwrap();
    git(&work, &["commit", "-qam", "two"]);
    git(&work, &["push", "-q", "origin", "main"]);
    // Simulate a mirror created before the PR refspec was added.
    git(
        &mirror,
        &["config", "--unset-all", "remote.origin.fetch", "refs/pull/"],
    );
    git(&bare, &["update-ref", "refs/pull/42/head", "main"]);
    let presses = (0..3).map(|_| mirrors.refresh(&key, &url));
    let answers = futures_util::future::join_all(presses).await;
    assert_eq!(
        answers.iter().filter(|a| **a == Ok(Fetched::Fetched)).count(),
        1,
        "{answers:?}"
    );
    assert_eq!(fetches(&count), 2);
    let head = git(&work, &["rev-parse", "HEAD"]);
    assert_eq!(git(&mirror, &["rev-parse", pr]), head);
    assert!(
        mirrors
            .refs(&key)
            .await
            .unwrap()
            .contains(&("refs/heads/main".to_owned(), head))
    );

    // A host that can't be reached: an error that says so, then no more asks until the backoff ends.
    let gone = RepoKey::parse("example.com/org/gone").unwrap();
    let missing = root.path().join("nowhere.git").display().to_string();
    let asked = mirrors.asked();
    assert!(mirrors.fetch(&gone, &missing).await.is_err());
    assert!(mirrors.fetch(&gone, &missing).await.is_err());
    assert_eq!(
        mirrors.asked(),
        asked + 1,
        "the second ask waited out the backoff"
    );
}

/// What the fake GitHub saw.
#[derive(Default)]
struct Seen {
    connections: usize,
    publication: Option<std::path::PathBuf>,
    requests: Vec<(String, Option<String>, Option<String>)>,
    created: bool,
    branch_tip: Option<String>,
    push_on_merge: Option<String>,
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
                                "/repos/org/app/pulls/17/comments" | "/repos/org/app/pulls/17/reviews" => {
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_github_client_asks_conditionally_and_waits_out_a_limit_without_asking() {
    use ftll_protocol::{Command, Reply, placement, repos};
    use ftll_testkit::Client;

    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), None).await;
    let mut app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    let (base, seen) = fake_github().await;
    let github = &commander.repos().github;
    github.point_at(&base, Arc::new(|| Some("t0k".to_owned())));

    let read = Command::Placement(placement::Command::GitHubBudget);
    assert_eq!(
        app.command(read.clone()).await.unwrap(),
        Reply::Repos(repos::Reply::Budget {
            budget: Default::default()
        })
    );
    assert_eq!(github.sent(), 0);
    let list = Command::Placement(placement::Command::GitHubRepos);
    let first = app.command(list.clone()).await.unwrap();
    let again = app.command(list.clone()).await.unwrap();
    assert_eq!(first, again, "the 304 answered from what was kept");
    let Reply::Repos(repos::Reply::GitHub { repos, budget, why }) = first else {
        panic!("expected a repository list");
    };
    assert_eq!(why, None);
    assert_eq!(repos.len(), 1);
    assert_eq!(repos[0].name, "org/app");
    assert_eq!(repos[0].url, "https://github.com/org/app.git");
    assert!(repos[0].private);
    assert_eq!(repos[0].default_branch.as_deref(), Some("trunk"));
    assert_eq!(repos[0].updated_at, Some(1_735_689_600_000));
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.requests.len(), 2);
        assert_eq!(seen.requests[0].1.as_deref(), Some("Bearer t0k"));
        assert_eq!(
            seen.requests[1].2.as_deref(),
            Some("\"v1\""),
            "the second GET was conditional"
        );
    }
    assert_eq!((budget.remaining, budget.limit), (Some(4999), Some(5000)));
    assert!(budget.authenticated);

    let key = RepoKey::parse("github.com/org/app").unwrap();
    let text = ftll_protocol::git::PrText {
        base: None,
        title: "Fix".into(),
        body: "Changes".into(),
        draft: true,
    };
    for _ in 0..2 {
        let pr =
            ftll_commander::repos::publish::pull_request(github, &key, "agent/fix", "main", "head", &text)
                .await
                .unwrap();
        assert_eq!(pr.number, 42);
        assert_eq!(pr.state, ftll_protocol::git::PrState::Draft);
    }
    assert_eq!(github.sent(), 5, "two lists, two lookups, one create");
    let selector = repos::PullSelector::Number(42);
    for fresh in [false, false, true] {
        let read = ftll_commander::repos::pulls::read(github, &key, &selector, fresh)
            .await
            .unwrap();
        let repos::PullRead::Found { login, view } = read else {
            panic!("missing thread PR")
        };
        let detail = ftll_satellite::git::forge::detail(&view).unwrap();
        assert_eq!(login.as_deref(), Some("sam"));
        assert_eq!(detail.remarks[0].id, "c1");
        assert_eq!(detail.requested, ["sam", "release"]);
        assert_eq!(
            detail.checks[0].outcome,
            ftll_satellite::git::forge::Outcome::Failed
        );
    }
    assert_eq!(
        github.sent(),
        7,
        "one shared background read and one manual refresh"
    );
    let picked = ftll_protocol::git::PrText {
        base: Some("release/v2".into()),
        ..text
    };
    let conflict = ftll_commander::repos::publish::pull_request(
        github,
        &key,
        "agent/fix",
        "release/v2",
        "head",
        &picked,
    )
    .await
    .unwrap_err();
    assert_eq!(conflict.code, ftll_protocol::ErrorCode::Conflict);
    assert_eq!(github.sent(), 8, "a different base must not create a second PR");
    // A 429 with retry-after: FTLL waits that long, and asks nothing meanwhile.
    let before = ftll_store::now();
    let Err(Error::Limited { until }) = github.get("/search/code?q=x").await else {
        panic!("a 429 is a limit");
    };
    assert!(
        (before + 119_000..=ftll_store::now() + 121_000).contains(&until),
        "waits retry-after: {until} from {before}"
    );
    let sent = github.sent();
    let limited = app.command(list).await.unwrap();
    let Reply::Repos(repos::Reply::GitHub { repos, budget, why }) = limited else {
        panic!("expected a rate limit in the picker");
    };
    assert!(repos.is_empty());
    assert_eq!(budget.waiting_until, Some(until));
    assert!(why.unwrap().contains("Paste the address"));
    assert_eq!(
        app.command(read).await.unwrap(),
        Reply::Repos(repos::Reply::Budget { budget })
    );
    assert_eq!(
        ftll_commander::repos::pulls::read(github, &key, &selector, true)
            .await
            .unwrap(),
        repos::PullRead::Limited
    );
    let legacy = Command::Repo(ftll_protocol::repo::Command::CloneRepos {
        machine: Some("offline".into()),
        query: None,
    });
    let Reply::Repo(ftll_protocol::repo::Reply::HostRepos { repos, why }) =
        app.command(legacy).await.unwrap()
    else {
        panic!("expected a rate limit from the shared GitHub client");
    };
    assert!(repos.is_empty());
    assert!(why.unwrap().contains("Paste the address"));
    assert_eq!(github.sent(), sent, "and nothing was sent");
    assert_eq!(github.budget().waiting_until, Some(until));
}

/// Satellites get their copy from the commander's mirror and push back through it: the first
/// satellite's copy costs the host one fetch, the second's none, and a branch committed on a
/// satellite lands upstream through the commander (which alone could reach the host).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn satellites_clone_from_the_mirror_and_push_through_the_commander() {
    use ftll_commander::repos::carry;
    use ftll_testkit::Daemon;

    use crate::routing::{HEARTBEAT, local, online, prepared};

    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), None).await;
    let mut sats = Vec::new();
    for name in ["sat-1", "sat-2"] {
        let mut daemon = Daemon::start(&prepared(root.path(), name)).await;
        daemon.dial_commander(name, local(&commander, addr), HEARTBEAT);
        online(&commander, name).await;
        sats.push(daemon);
    }
    let (bare, work, count, script) = upstream(root.path());
    commander.repos().mirrors.set_upload_pack(Some(script));
    let key = RepoKey::parse("example.com/org/app").unwrap();
    let url = bare.to_str().unwrap().to_owned();
    let head = git(&work, &["rev-parse", "HEAD"]);

    // An interrupted first copy must not leave a .git folder that makes its retry skip checkout.
    let incomplete = ftll_protocol::Command::Repos(ftll_protocol::repos::Command::Receive {
        repo: key.clone(),
        url: url.clone(),
        bundle: None,
        default_branch: Some("main".into()),
    });
    let failed = ftll_commander::server::router::forward(
        &commander,
        &"sat-1".into(),
        "missing-bundle".into(),
        incomplete,
        ftll_protocol::Delivery::Now,
    )
    .await
    .unwrap_err();
    assert_eq!(failed.code, ftll_protocol::ErrorCode::Conflict);
    assert!(!sats[0].data.join("repos/example.com/org/app").exists());

    let one = carry::ensure(&commander, &"sat-1".into(), &key, &url)
        .await
        .unwrap();
    let one = std::path::PathBuf::from(one);
    assert_eq!(
        git(&one, &["rev-parse", "HEAD"]),
        head,
        "the copy is checked out on main"
    );
    assert_eq!(
        git(&one, &["remote", "get-url", "origin"]),
        url,
        "origin names the upstream"
    );
    assert_eq!(fetches(&count), 1, "the host saw one fetch");
    // The second satellite, soon after: from the mirror, no fetch from the host.
    let two = carry::ensure(&commander, &"sat-2".into(), &key, &url)
        .await
        .unwrap();
    assert_eq!(git(Path::new(&two), &["rev-parse", "HEAD"]), head);
    assert_eq!(fetches(&count), 1, "the second copy cost the host nothing");
    // Asked again with nothing new: no bundle, the copy is kept.
    carry::ensure(&commander, &"sat-1".into(), &key, &url)
        .await
        .unwrap();

    // An agent's branch on sat-1 goes upstream through the commander.
    git(&one, &["checkout", "-q", "-b", "agent/fix"]);
    std::fs::write(one.join("b.txt"), "fixed\n").unwrap();
    git(&one, &["add", "-A"]);
    git(&one, &["commit", "-qm", "fix"]);
    let fix = git(&one, &["rev-parse", "HEAD"]);
    let pushed = carry::push(&commander, &"sat-1".into(), &key, &url, "agent/fix")
        .await
        .unwrap();
    assert_eq!(pushed, fix);
    assert_eq!(git(&bare, &["rev-parse", "refs/heads/agent/fix"]), fix);
    // A second commit on the branch pushes on top, leased against the first.
    std::fs::write(one.join("b.txt"), "fixed again\n").unwrap();
    git(&one, &["commit", "-qam", "again"]);
    let again = git(&one, &["rev-parse", "HEAD"]);
    carry::push(&commander, &"sat-1".into(), &key, &url, "agent/fix")
        .await
        .unwrap();
    assert_eq!(git(&bare, &["rev-parse", "refs/heads/agent/fix"]), again);
    drop(sats);
}

/// Both add commands share one mirror. A checkout outside the managed tree remains
/// the target for later fetch and push operations.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_background_checkout_uses_the_mirror_and_keeps_the_chosen_folder() {
    use crate::routing::{HEARTBEAT, local, online, prepared, until};
    use ftll_commander::repos::carry;
    use ftll_protocol::{Command, Reply, placement, repo};
    use ftll_testkit::{Client, Daemon};

    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), Some("sat-1")).await;
    let mut sats = Vec::new();
    for name in ["sat-1", "sat-2"] {
        let mut daemon = Daemon::start(&prepared(root.path(), name)).await;
        daemon.dial_commander(name, local(&commander, addr), HEARTBEAT);
        online(&commander, name).await;
        sats.push(daemon);
    }
    let mut app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    // Cancel while the Construct waits for the upstream. The reserved folder must
    // disappear without waiting for this connection to answer.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let blocked = Command::Placement(placement::Command::RepoAdd {
        destination: Some(placement::CloneDestination {
            folder: None,
            parent: Some(root.path().join("pending").to_string_lossy().into_owned()),
        }),
        machine: None,
        url: format!("git://{}/org/pending.git", listener.local_addr().unwrap()),
    });
    let Reply::Repo(repo::Reply::Clone { job }) = app.command(blocked).await.unwrap() else {
        panic!("expected a reservation");
    };
    let (waiting, _) = tokio::time::timeout(std::time::Duration::from_secs(60), listener.accept())
        .await
        .unwrap()
        .unwrap();
    assert!(Path::new(&job.path).is_dir());
    let cancel = Command::Repo(repo::Command::CloneCancel {
        job: job.id,
        machine: job.machine,
    });
    let Reply::Repo(repo::Reply::Clone { job: cancelled }) = app.command(cancel).await.unwrap() else {
        panic!("expected a cancellation");
    };
    assert_eq!(cancelled.state, repo::CloneState::Cancelled);
    assert!(!Path::new(&job.path).exists());
    drop(waiting);
    drop(listener);
    let hosts = root.path().join("org");
    std::fs::create_dir_all(&hosts).unwrap();
    let (bare, _, count, script) = upstream(&hosts);
    commander.repos().mirrors.set_upload_pack(Some(script));
    let url = format!("file://{}", bare.display());
    let key = RepoKey::remote(&url).unwrap();
    let mut project = None;
    for name in ["sat-1", "sat-2"] {
        let into = root.path().join(name).join("My repos");
        let parent = Some(into.to_string_lossy().into_owned());
        let command = if name == "sat-1" {
            Command::Placement(placement::Command::RepoAdd {
                url: url.clone(),
                destination: Some(placement::CloneDestination {
                    parent,
                    folder: Some("local name".into()),
                }),
                machine: None,
            })
        } else {
            std::fs::rename(&bare, hosts.join("offline")).unwrap();
            Command::Repo(repo::Command::CloneStart {
                url: url.clone(),
                parent,
                machine: Some(name.into()),
            })
        };
        let reply = app.command(command).await.unwrap();
        let Reply::Repo(repo::Reply::Clone { job }) = reply else {
            panic!("expected a job, got {reply:?}");
        };
        assert_eq!(job.machine, Some(name.into()));
        assert_eq!(job.state, repo::CloneState::Running);
        let done = until("the mirror checkout", async || {
            let list = Command::Repo(repo::Command::CloneList {
                machine: Some(name.into()),
            });
            let Reply::Repo(repo::Reply::Clones { jobs }) = app.command(list).await.unwrap() else {
                panic!("expected a list");
            };
            jobs.into_iter().find(|j| j.id == job.id && j.state.ended())
        })
        .await;
        assert_eq!(done.state, repo::CloneState::Done, "{done:?}");
        let id = done.project.unwrap();
        assert_eq!(project.get_or_insert(id.clone()), &id);
        let folder =
            into.canonicalize()
                .unwrap()
                .join(if name == "sat-1" { "local name" } else { "upstream" });
        assert_eq!(Path::new(&job.path), folder);
        assert_eq!(git(&folder, &["remote", "get-url", "origin"]), url);
        assert_eq!(
            git(&folder, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]),
            "origin/main"
        );
        assert_eq!(std::fs::read_to_string(folder.join("a.txt")).unwrap(), "one\n");
    }
    assert_eq!(fetches(&count), 1);
    std::fs::rename(hosts.join("offline"), &bare).unwrap();
    let one = root
        .path()
        .join("sat-1/My repos/local name")
        .canonicalize()
        .unwrap();
    git(&one, &["checkout", "-qb", "from-custom"]);
    std::fs::write(one.join("b.txt"), "new\n").unwrap();
    git(&one, &["add", "-A"]);
    git(&one, &["commit", "-qm", "new"]);
    let pushed = carry::push(&commander, &"sat-1".into(), &key, &url, "from-custom")
        .await
        .unwrap();
    assert_eq!(git(&bare, &["rev-parse", "refs/heads/from-custom"]), pushed);
    let two = carry::ensure(&commander, &"sat-2".into(), &key, &url)
        .await
        .unwrap();
    assert_eq!(
        Path::new(&two),
        root.path()
            .join("sat-2/My repos/upstream")
            .canonicalize()
            .unwrap()
    );
    assert_eq!(git(Path::new(&two), &["rev-parse", "origin/from-custom"]), pushed);
}

/// Projects are repositories: one is added by its address and cloned wherever its threads go, and
/// a folder from before that isn't a repository takes no new thread until it is made one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_repo_is_added_by_its_address_and_cloned_wherever_its_threads_go() {
    use ftll_protocol::placement::{self, Place};
    use ftll_protocol::{Command, Reply, repo};
    use ftll_testkit::{Client, Daemon};

    use crate::routing::{HEARTBEAT, local, online, prepared};

    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), Some("sat-1")).await;
    let mut sats = Vec::new();
    for name in ["sat-1", "sat-2"] {
        let mut daemon = Daemon::start(&prepared(root.path(), name)).await;
        daemon.dial_commander(name, local(&commander, addr), HEARTBEAT);
        online(&commander, name).await;
        sats.push(daemon);
    }
    let mut app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    // An upstream at <root>/hosts/org/app.git, named local/org/app.
    let hosts = root.path().join("hosts").join("org");
    std::fs::create_dir_all(&hosts).unwrap();
    let (bare, work, count, script) = upstream(&hosts);
    let named = hosts.join("app.git");
    std::fs::rename(&bare, &named).unwrap();
    commander.repos().mirrors.set_upload_pack(Some(script));
    let url = format!("file://{}", named.display());

    // Added by its address: cloned onto the home satellite, from one fetch.
    let mut second = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    let add = Command::Placement(placement::Command::RepoAdd {
        destination: None,
        url: url.clone(),
        machine: None,
    });
    let (added, concurrent) = tokio::join!(app.command(add.clone()), second.command(add));
    let Ok(Reply::Project { project }) = added else {
        panic!("{added:?}");
    };
    assert!(matches!(concurrent, Ok(Reply::Project { project: p }) if p.id == project.id));
    assert_eq!(project.repo.as_ref().map(|k| k.as_str()), Some("local/org/app"));
    assert_eq!(project.git, Some(true));
    assert_eq!(fetches(&count), 1);
    // A thread on sat-2, which has no copy: cloned there first, from the mirror.
    let created = app
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: None,
            workspace: Default::default(),
            on: Place::Machine {
                machine: "sat-2".into(),
            },
        }))
        .await;
    let Ok(Reply::Thread { thread }) = created else {
        panic!("{created:?}");
    };
    assert_eq!(thread.machine.as_ref().map(|m| m.as_str()), Some("sat-2"));
    let id = project.id.clone();
    let held = commander
        .read(move |core| core.project(&id))
        .await
        .unwrap()
        .unwrap();
    let machines: Vec<&str> = held.checkouts.iter().map(|c| c.machine.as_str()).collect();
    assert_eq!(machines, ["sat-1", "sat-2"]);
    assert_eq!(fetches(&count), 1, "sat-2's copy came from the mirror");
    // The other satellite starts a thread on its existing copy. Neither needs a host credential.
    let first = app
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: None,
            workspace: Default::default(),
            on: Place::Machine {
                machine: "sat-1".into(),
            },
        }))
        .await
        .unwrap();
    let Reply::Thread { thread: other } = first else {
        panic!("{first:?}")
    };
    assert_eq!(fetches(&count), 1, "both threads used the same fetch");
    let checkout = |machine: &str| {
        Path::new(
            &held
                .checkouts
                .iter()
                .find(|c| c.machine.as_str() == machine)
                .unwrap()
                .path,
        )
    };
    let one = checkout("sat-1");
    let two = checkout("sat-2");
    for dir in [one, two] {
        git(dir, &["checkout", "-qb", "agent/fix"]);
        git(dir, &["config", "user.name", "Agent"]);
        git(dir, &["config", "user.email", "agent@example.com"]);
        git(dir, &["config", "commit.gpgsign", "false"]);
        // A direct satellite push cannot succeed, even to this local upstream.
        git(dir, &["config", "remote.origin.receivepack", "false"]);
    }
    let act = |thread| Command::GitAction {
        paths: None,
        reviewed: None,
        thread,
        action: ftll_protocol::git::GitAction::CommitPush,
        commit: Some(ftll_protocol::git::CommitMessage {
            subject: "Fix".into(),
            body: String::new(),
        }),
        pr: None,
        approved_hooks: None,
    };
    std::fs::write(two.join("b.txt"), "agent fix").unwrap();
    let mut action = act(thread.id.clone());
    #[cfg(unix)]
    {
        use ftll_protocol::git::{HookApproval, HookChoice};
        use std::os::unix::fs::PermissionsExt;
        git(two, &["config", "core.hooksPath", ".git/hooks"]);
        let hook = two.join(".git/hooks/pre-push");
        std::fs::write(&hook, "#!/bin/sh\ncat > .git/reviewed-push\n").unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        let before = git(two, &["rev-parse", "HEAD"]);
        let Ok(Reply::PushHooks { hooks }) = app.command(action.clone()).await else {
            panic!("the hook must be approved before the commit");
        };
        assert_eq!(git(two, &["rev-parse", "HEAD"]), before);
        if let Command::GitAction { approved_hooks, .. } = &mut action {
            *approved_hooks = Some(HookApproval {
                digest: hooks.digest,
                choice: HookChoice::Once,
            });
        }
    }
    let result = app
        .command_with("push-fix".into(), action.clone(), ftll_protocol::Delivery::Now)
        .await
        .unwrap();
    assert!(
        matches!(&result, Reply::GitActionDone { done } if done.pushed.as_deref() == Some("origin/agent/fix") && done.commit.is_some()),
        "{result:?}"
    );
    let fix = git(two, &["rev-parse", "HEAD"]);
    #[cfg(unix)]
    assert!(
        std::fs::read_to_string(two.join(".git/reviewed-push"))
            .unwrap()
            .contains(&fix)
    );
    assert_eq!(git(&named, &["rev-parse", "refs/heads/agent/fix"]), fix);
    assert_eq!(git(two, &["rev-parse", "@{upstream}"]), fix);
    let mirror = commander.repos().mirrors.path(project.repo.as_ref().unwrap());
    assert_eq!(
        git(
            &mirror,
            &["rev-parse", "refs/ftll/machines/sat-2/heads/agent/fix"]
        ),
        fix
    );
    assert_eq!(
        app.command_with("push-fix".into(), action, ftll_protocol::Delivery::Now)
            .await,
        Ok(result)
    );
    std::fs::write(one.join("other.txt"), "someone else's work").unwrap();
    let refused = app.command(act(other.id)).await.unwrap_err();
    assert_eq!(refused.code, ftll_protocol::ErrorCode::Conflict, "{refused:?}");
    assert_eq!(git(&named, &["rev-parse", "refs/heads/agent/fix"]), fix);
    // Pull follows the same route. The satellite cannot fetch from its configured origin.
    git(two, &["config", "remote.origin.uploadpack", "false"]);
    git(&work, &["remote", "set-url", "origin", &url]);
    git(&work, &["fetch", "-q", "origin"]);
    git(&work, &["checkout", "-qb", "agent/fix", "origin/agent/fix"]);
    std::fs::write(work.join("b.txt"), "fixed twice").unwrap();
    git(&work, &["commit", "-qam", "follow-up"]);
    git(&work, &["push", "-q", "origin", "agent/fix"]);
    let after = git(&work, &["rev-parse", "HEAD"]);
    let pulled = app
        .command(Command::Repo(repo::Command::GitPull { thread: thread.id }))
        .await
        .unwrap();
    assert!(
        matches!(pulled, Reply::Repo(repo::Reply::Pulled { pulled }) if pulled.before == fix && pulled.after == after)
    );
    assert_eq!(git(two, &["rev-parse", "HEAD"]), after);

    // Adding it again is the same project.
    let again = app
        .command(Command::Placement(placement::Command::RepoAdd {
            destination: None,
            url: url.clone(),
            machine: Some("sat-2".into()),
        }))
        .await;
    assert!(
        matches!(&again, Ok(Reply::Project { project: p }) if p.id == project.id),
        "{again:?}"
    );

    // A folder from before repos that isn't one: marked by the one-time look, no new thread.
    let plain = prepared(root.path(), "plain").canonicalize().unwrap();
    let folder = match app
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: plain.to_str().unwrap().into(),
            machine: Some("sat-1".into()),
            project: None,
        }))
        .await
    {
        Ok(Reply::Project { project }) => project,
        other => panic!("{other:?}"),
    };
    ftll_satellite::repos::migrate(&sats[0].orchestrator).await;
    let thread_in = |project: &ftll_protocol::Project| {
        Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: None,
            workspace: Default::default(),
            on: Place::Auto,
        })
    };
    let refused = crate::routing::until("the folder refused for new threads", async || {
        match app.command(thread_in(&folder)).await {
            Err(error) if error.message.contains("isn't a git repo") => Some(error.message),
            _ => None,
        }
    })
    .await;
    assert!(refused.contains("Make it a repo"), "{refused}");
    // Made a repository with a remote: it is that repository, and takes threads again.
    let made = app
        .command(Command::Repo(repo::Command::GitInit {
            project: folder.id.clone(),
            remote: Some("https://github.com/org/plain.git".into()),
        }))
        .await;
    assert_eq!(made, Ok(Reply::Accepted));
    let made = crate::routing::until("the folder made a repository", async || {
        let id = folder.id.clone();
        commander
            .read(move |core| core.project(&id))
            .await
            .ok()
            .flatten()
            .filter(|p| p.git == Some(true))
    })
    .await;
    assert_eq!(
        made.repo.as_ref().map(|k| k.as_str()),
        Some("github.com/org/plain")
    );
    assert!(app.command(thread_in(&folder)).await.is_ok());
    drop(sats);
}
