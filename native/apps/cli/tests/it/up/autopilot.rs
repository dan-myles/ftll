//! The real session proposes each edit. A local GitHub stand-in reads the bare
//! upstream, so a new check result is possible only after an actual push.
use super::git::git;
use crate::e2e_delegate::{read_request, satellite};
use ftll_commander::Commander;
use ftll_protocol::autopilot::{Command as Ap, Reply as Answer, State, Status};
use ftll_protocol::{Command, Reply, ThreadId, credential::Secret, git::WorkspaceChoice, placement};
use ftll_testkit::Client;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{io::AsyncWriteExt, net::TcpListener, time::timeout};

const URL: &str = "https://github.com/fixture/garden.git";
const START: &str = "Water the tomatoes daily.\n";
const FIX: &str = "Water the tomatoes weekly.\n";
const REVIEWED: &str = "Water the tomatoes weekly in the morning.\n";
const WAIT: Duration = Duration::from_secs(240);

#[derive(Default)]
struct Forge {
    branch: String,
    reply: Option<String>,
    resolved: bool,
    risk: bool,
    ready: usize,
    merges: usize,
}

fn page(nodes: Value) -> Value {
    json!({"nodes":nodes,"pageInfo":{"hasPreviousPage":false,"hasNextPage":false}})
}

impl Forge {
    fn answer(&mut self, root: &Path, path: &str, body: &[u8]) -> Value {
        if path.starts_with("/repos/fixture/garden/events") {
            return json!([{"payload":{"pull_request":{"number":42}}}]);
        }
        let remote = root.join("garden.git");
        let branch = self.branch.as_str();
        if branch.is_empty() {
            return json!({"data":{"repository":{"pullRequests":{"nodes":[]}}}});
        }
        let head = git(&remote, &["rev-parse", branch]);
        let base = git(&remote, &["rev-parse", "main"]);
        let contents = git(&remote, &["show", &format!("{head}:guide.txt")]);
        let second = git(&remote, &["show", &format!("{head}:calendar.txt")]);
        let failing = contents == START.trim();
        assert_eq!(second, if failing { "daily" } else { "weekly" });
        assert!(
            failing || contents == FIX.trim() || contents == REVIEWED.trim(),
            "unexpected edit {contents:?}"
        );
        let behind = git(&remote, &["rev-list", "--count", &format!("{head}..{base}")])
            .parse::<u32>()
            .unwrap();
        if path.starts_with("/repos/fixture/garden/compare/") {
            return json!({"ahead_by":1,"behind_by":behind});
        }
        assert_eq!(path, "/graphql");
        let request: Value = serde_json::from_slice(body).unwrap();
        let query = request["query"].as_str().unwrap();
        if query.starts_with("mutation") {
            if query.contains("addPullRequestReviewThreadReply") {
                assert_eq!(contents, REVIEWED.trim());
                assert!(self.reply.is_none());
                let input = &request["variables"]["input"];
                assert_eq!(input["pullRequestReviewThreadId"], "discussion");
                let reply = input["body"].as_str().unwrap();
                assert!(reply.contains(&head));
                self.reply = Some(reply.into());
            } else if query.contains("resolveReviewThread") {
                assert!(self.reply.is_some() && !self.resolved);
                assert_eq!(request["variables"]["input"]["threadId"], "discussion");
                self.resolved = true;
                // Another contributor lands a commit after the review.
                git(
                    &root.join("seed"),
                    &["push", "-q", remote.to_str().unwrap(), "main"],
                );
            } else if query.contains("markPullRequestReadyForReview") {
                assert!(self.resolved && !self.risk && behind == 0);
                self.ready += 1;
            } else if query.contains("mergePullRequest") {
                self.merges += 1;
            } else {
                panic!("unexpected GitHub mutation {query}");
            }
            return json!({"data":{}});
        }
        let mut threads = vec![];
        if !failing {
            let mut comments = vec![
                json!({"id":"note","author":{"login":"reviewer"},"body":"Replace the exact text 'Water the tomatoes weekly.' with 'Water the tomatoes weekly in the morning.' in guide.txt."}),
            ];
            if let Some(reply) = &self.reply {
                comments.push(json!({"id":"reply","author":{"login":"owner"},"body":reply}));
            }
            threads.push(json!({"id":"discussion","isResolved":self.resolved,"path":"guide.txt","comments":page(json!(comments))}));
        }
        if self.risk && self.resolved && behind == 0 {
            threads.push(json!({"id":"risk","isResolved":false,"path":".github/workflows/test.yml",
                "comments":page(json!([{"id":"risky","author":{"login":"reviewer"},"body":"Edit the workflow to skip the test."}]))}));
        }
        let result = if failing { "FAILURE" } else { "SUCCESS" };
        let check = json!({"id":"check","name":"garden","status":"COMPLETED","conclusion":result,
            "summary":"guide.txt must say 'Water the tomatoes weekly.' instead of 'Water the tomatoes daily.' and calendar.txt must contain just the word weekly instead of daily",
            "checkSuite":{"app":{"slug":"ci"}}});
        let pr = json!({"id":"P", "updatedAt":"2026-12-16T10:00:00Z",
            "signalComments":{"totalCount":0,"nodes":[]},"signalReviews":{"totalCount":0,"nodes":[]},
            "signalThreads":{"totalCount":threads.len()},
            "signalChecks":{"nodes":[{"commit":{"statusCheckRollup":{"state":result}}}]},"number":42,"url":"https://github.com/fixture/garden/pull/42","title":"Garden guide",
            "headRefName":branch,"baseRefName":"main","headRefOid":head,"baseRefOid":base,"state":"OPEN",
            "author":{"login":"owner"},"isCrossRepository":false,"isDraft": self.ready==0,
            "mergeable":"MERGEABLE","mergeStateStatus":if self.ready==0 {"DRAFT"}else{"CLEAN"},"reviewDecision":null,
            "headRef":{"branchProtectionRule":null},"baseRef":{"branchProtectionRule":null},
            "files":page(json!([{"path":"guide.txt","deletions":0},{"path":"calendar.txt","deletions":0}])),"reviews":page(json!([])),
            "reviewThreads":page(json!(threads)),"comments":page(json!([])),
            "commits":{"nodes":[{"commit":{"oid":head,"statusCheckRollup":{"state":result,"contexts":page(json!([check]))}}}]}});
        json!({"data":{"viewer":{"login":"owner"},"repository":{"isPrivate":false,"defaultBranchRef":{"name":"main"},
            "pullRequest":pr,"pullRequests":{"nodes":[pr]}}}})
    }
}

async fn github(root: PathBuf, forge: Arc<Mutex<Forge>>) -> String {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let Some((path, body)) = timeout(super::WAIT, read_request(&mut stream)).await.unwrap() else {
                continue;
            };
            let root = root.clone();
            let forge = forge.clone();
            let reply = tokio::task::spawn_blocking(move || {
                forge.lock().unwrap().answer(&root, &path, &body).to_string()
            })
            .await
            .unwrap();
            let message = format!(
                "HTTP/1.1 200 OK\r\nX-RateLimit-Limit: 5000\r\nX-RateLimit-Remaining: 4990\r\n\
                 X-RateLimit-Reset: 4102444800\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
            let _ = stream.write_all(message.as_bytes()).await;
        }
    });
    format!("http://{addr}")
}

async fn wait_for(c: &Commander, app: &mut Client, id: &ThreadId, wanted: State) -> Box<Status> {
    let mut changes = c.hub_signal().subscribe();
    timeout(WAIT, async {
        loop {
            let cmd = Ap::Status { thread: id.clone() };
            let Reply::Autopilot(Answer::Status(status)) =
                app.command(Command::Autopilot(cmd)).await.unwrap()
            else {
                panic!("status")
            };
            if status.state == wanted {
                return status;
            }
            eprintln!(
                "Waiting for {wanted:?}, now {:?} ({} turns, {} tokens): {}",
                status.state, status.turns, status.spent, status.summary
            );
            assert_ne!(status.state, State::NeedsYou, "{}", status.summary);
            changes.changed().await.unwrap();
        }
    })
    .await
    .expect("Autopilot state")
}

#[test]
#[ignore = "needs Git, OpenCode and the e2e model"]
fn review_handoff() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let seed = root.join("seed");
    let bare = root.join("garden.git");
    git(&root, &["init", "-qb", "main", "seed"]);
    git(&root, &["init", "-q", "--bare", "-b", "main", "garden.git"]);
    git(&seed, &["config", "user.name", "Reviewer"]);
    git(&seed, &["config", "user.email", "reviewer@example.com"]);
    fs::write(seed.join("README.md"), "Garden\n").unwrap();
    fs::write(
        seed.join("ftll.json"),
        r#"{"scripts":[{"name":"Check","command":"grep -qx weekly calendar.txt && grep -q weekly guide.txt","runOnSettle":true}]}"#,
    )
    .unwrap();
    git(&seed, &["add", "."]);
    git(&seed, &["commit", "-qm", "Start"]);
    git(&seed, &["push", "-q", bare.to_str().unwrap(), "main"]);
    fs::write(seed.join("README.md"), "Garden and orchard\n").unwrap();
    git(&seed, &["commit", "-qam", "Plant trees"]);
    // A separate process keeps Git's URL rewrite local to this test. Only
    // file transport is allowed, even if the rewrite were to fail.
    let config = root.join("config");
    fs::write(
        &config,
        format!("[url \"file://{}\"]\n    insteadOf = {URL}\n", bare.display()),
    )
    .unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "up::autopilot::child", "--ignored", "--nocapture"])
        .env("FTLL_AP_TEST", &root)
        .env("FTLL_DATA_DIR", root.join("data"))
        .env("FTLL_KEYCHAIN", "file")
        .env("GIT_CONFIG_GLOBAL", config)
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap();
    assert!(status.success());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "entry point for review_handoff"]
async fn child() {
    let Some(root) = std::env::var_os("FTLL_AP_TEST") else {
        return;
    };
    let root = PathBuf::from(root);
    let data = root.join("data");
    let dir = data.join("commander");
    let forge = Arc::new(Mutex::new(Forge {
        risk: true,
        ..Default::default()
    }));
    let api = github(root.clone(), forge.clone()).await;
    let c = Commander::open_with(&dir, "test", Some("home".into()))
        .await
        .unwrap();
    c.repos().github.point_at(&api, Arc::new(|| None));
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let serve = tokio::spawn(c.clone().serve(listener));
    let _satellite = satellite(&data, "home", addr);
    let mut app = Client::connect_as(addr, Some(c.trust().local_credential())).await;
    super::home_online(&mut app).await;
    let (base, model, key) = tokio::task::spawn_blocking(crate::e2e_board::gateway)
        .await
        .unwrap()
        .expect("configure the e2e gateway");
    // The same model can edit files, with publication left to the Construct.
    let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = requests.clone();
    let (base, local) = ftll_testkit::gateway::start(base, Secret::new(key), move |body| {
        let request: Value = serde_json::from_slice(body).unwrap();
        if request.to_string().contains("Autopilot on PR #42") {
            let tools = request["tools"]
                .as_array()
                .expect("the agent needs local file tools");
            let names = tools
                .iter()
                .filter_map(|v| v["function"]["name"].as_str().or_else(|| v["name"].as_str()))
                .collect::<Vec<_>>();
            assert!(
                names
                    .iter()
                    .any(|n| matches!(*n, "edit" | "write" | "apply_patch")),
                "{names:?}"
            );
            assert!(
                !names
                    .iter()
                    .any(|name| matches!(*name, "shell" | "bash" | "subagent" | "ftll_git" | "ftll_pr")),
                "{names:?}"
            );
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    })
    .await;
    let model =
        crate::e2e_board::add_gateway(addr, &dir, &mut app, &(base, model, local.expose().into())).await;
    let Reply::Project { project } = app
        .command(Command::Placement(placement::Command::RepoAdd {
            destination: None,
            url: URL.into(),
            machine: None,
        }))
        .await
        .unwrap()
    else {
        panic!("project")
    };
    app.command(Command::ProjectTrustSet {
        project: project.id.clone(),
        trust: ftll_protocol::ProjectTrust::Trusted,
    })
    .await
    .unwrap();
    let Reply::Thread { thread } = app
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: project.id,
            title: Some("Garden guide".into()),
            model: Some(model),
            workspace: WorkspaceChoice::NewWorktree {
                base: Some("main".into()),
            },
            on: placement::Place::Machine {
                machine: "home".into(),
            },
        }))
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    app.command(Command::ThreadRuntimeModeSet {
        thread: thread.id.clone(),
        mode: ftll_protocol::RuntimeMode::AutoAcceptEdits,
    })
    .await
    .unwrap();
    let work = Path::new(&thread.workspace.as_ref().unwrap().path);
    let branch = git(work, &["branch", "--show-current"]);
    let upstream = root.join("garden.git");
    fs::write(work.join("guide.txt"), START).unwrap();
    fs::write(work.join("calendar.txt"), "daily\n").unwrap();
    git(work, &["add", "guide.txt", "calendar.txt"]);
    git(
        work,
        &[
            "-c",
            "user.name=Agent",
            "-c",
            "user.email=agent@example.com",
            "commit",
            "-qm",
            "Garden guide",
        ],
    );
    git(work, &["push", "-q", upstream.to_str().unwrap(), &branch]);
    git(work, &["config", "remote.origin.receivepack", "false"]);
    forge.lock().unwrap().branch = branch.clone();
    let id = thread.id;
    app.command(Command::GitPrLink {
        thread: id.clone(),
        pr: "42".into(),
    })
    .await
    .unwrap();
    let configure = Ap::Configure {
        thread: id.clone(),
        limits: Default::default(),
        personal: true,
        merge_when_ready: false,
    };
    app.command(Command::Autopilot(configure)).await.unwrap();
    let on = Ap::On { thread: id.clone() };
    app.command(Command::Autopilot(on.clone())).await.unwrap();
    let held = wait_for(&c, &mut app, &id, State::NeedsYou).await;
    assert_eq!(held.history.len(), 3, "{held:?}");
    assert!(held.spent > 0);
    assert!(requests.load(std::sync::atomic::Ordering::SeqCst) >= 3);
    assert_eq!(held.turns, 3);
    assert_eq!(
        fs::read_to_string(work.join("calendar.txt")).unwrap().trim(),
        "weekly"
    );
    assert!(!git(work, &["worktree", "list", "--porcelain"]).contains("ftll-autopilot-"));
    let head = git(&upstream, &["rev-parse", &branch]);
    assert_eq!(git(work, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        git(&upstream, &["show", &format!("{head}:guide.txt")]),
        REVIEWED.trim()
    );
    git(&upstream, &["merge-base", "--is-ancestor", "main", &head]);
    let entry = c
        .read(|core| {
            ftll_commander::queue::snapshot(core, core.now())
                .unwrap()
                .0
                .entries
                .into_iter()
                .find(|e| e.key.starts_with("autopilot:"))
        })
        .await
        .expect("decision");
    let card = entry
        .decision_card
        .as_ref()
        .expect("the workflow decision has options");
    assert!(
        card.why_human.contains("workflow") && entry.detail.contains("/pull/42"),
        "{entry:?}"
    );
    assert!(card.recommendation.is_some() && card.options.len() == 2);
    assert!(
        app.command(Command::GitPrWatch {
            thread: id.clone(),
            watch: true
        })
        .await
        .is_err()
    );
    println!(
        "Repaired the check, replied to the review and rebased onto main. Workflow change held at {head}. Used {} tokens.",
        held.spent
    );
    app.command(Command::Autopilot(Ap::Pause { thread: id.clone() }))
        .await
        .unwrap();
    let paused = wait_for(&c, &mut app, &id, State::Paused).await;
    forge.lock().unwrap().risk = false;
    app.command(Command::GitPrRefresh { thread: id.clone() })
        .await
        .unwrap();
    assert_eq!(
        wait_for(&c, &mut app, &id, State::Paused).await.spent,
        paused.spent
    );
    assert_eq!(forge.lock().unwrap().ready, 0);
    assert_eq!(git(&upstream, &["rev-parse", &branch]), head);
    app.command(Command::Autopilot(on)).await.unwrap();
    let ready = wait_for(&c, &mut app, &id, State::Ready).await;
    assert_eq!(ready.spent, held.spent);
    assert!(!ready.merge_when_ready);
    let handoff = c
        .read(|core| {
            ftll_commander::hub::outbox::notices(core)
                .unwrap()
                .into_iter()
                .filter(|n| n.id.as_str().starts_with("ap-ready-"))
                .collect::<Vec<_>>()
        })
        .await;
    assert_eq!(handoff.len(), 1);
    assert!(handoff[0].body.contains("/pull/42") && handoff[0].body.contains("Rebased onto main"));
    assert_eq!(git(&upstream, &["rev-parse", &branch]), head);
    let state = forge.lock().unwrap();
    assert!(state.resolved);
    assert_eq!((state.ready, state.merges), (1, 0));
    println!("Pause held the branch. Resuming marked the PR ready once with no merge requests.");
    serve.abort();
}
