//! Promote a scratch project, pull from a local upstream and review a change in the desktop.

use std::path::Path;

use ftll_protocol::git::WorkspaceChoice;
use ftll_protocol::{Command, ErrorCode, Project, ProjectId, Reply, Thread, config, repo, settings};
use ftll_testkit::Client;

use super::git::git;
use super::{Up, WAIT, home_online, local_auth};
use crate::e2e_board::{add_gateway, gateway};
use crate::e2e_composer::snapshot;

async fn project(app: &mut Client, id: &ProjectId) -> Project {
    let Reply::Projects { projects } = app.command(Command::ProjectList).await.unwrap() else {
        panic!("project list")
    };
    projects.into_iter().find(|p| &p.id == id).unwrap()
}

async fn promote(app: &mut Client, data: &Path, model: String) -> Thread {
    let Reply::Thread { thread } = app
        .command(Command::ScratchCreate { model: Some(model) })
        .await
        .unwrap()
    else {
        panic!("scratch thread")
    };
    let id = &thread.project;
    let scratch = project(app, id).await;
    assert!(scratch.sidebar.scratch);
    let path = Path::new(&scratch.path);
    assert!(path.is_dir() && path.starts_with(data.join("satellite/scratch")));
    std::fs::write(path.join("notes.txt"), "working notes").unwrap();
    app.command(Command::ProjectPromote { project: id.clone() })
        .await
        .unwrap();
    app.command(Command::ProjectPin {
        project: id.clone(),
        pinned: true,
    })
    .await
    .unwrap();
    for archived in [true, false] {
        app.command(Command::ProjectArchive {
            project: id.clone(),
            archived,
        })
        .await
        .unwrap();
        let current = project(app, id).await;
        assert_eq!(current.path, scratch.path);
        assert!(current.sidebar.pinned && !current.sidebar.scratch);
        assert_eq!(current.sidebar.archived, archived);
    }
    assert_eq!(
        std::fs::read_to_string(path.join("notes.txt")).unwrap(),
        "working notes"
    );
    assert_eq!(snapshot(app, &thread.id).await.thread.project, *id);
    println!("The scratch thread and file stayed with the pinned project through archive and restore.");
    thread
}

async fn fast_forward(app: &mut Client, root: &Path, thread: &Thread) {
    let project = project(app, &thread.project).await;
    let work = Path::new(&project.path);
    assert!(!work.join(".git").exists());
    assert_eq!(
        app.command(Command::Repo(repo::Command::GitInit {
            project: project.id.clone(),
            remote: None,
        }))
        .await,
        Ok(Reply::Accepted)
    );
    assert!(work.join(".git").is_dir());
    git(work, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    let identity = |dir: &Path| {
        git(dir, &["config", "user.name", "Test"]);
        git(dir, &["config", "user.email", "test@example.com"]);
    };
    identity(work);
    git(work, &["add", "notes.txt"]);
    git(work, &["commit", "-qm", "Initial notes"]);
    git(root, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
    git(
        work,
        &[
            "remote",
            "add",
            "origin",
            root.join("origin.git").to_str().unwrap(),
        ],
    );
    git(work, &["push", "-qu", "origin", "main"]);
    git(work, &["remote", "set-head", "origin", "main"]);
    git(root, &["clone", "-q", "origin.git", "peer"]);
    let peer = root.join("peer");
    identity(&peer);
    let push = |message: &str| {
        std::fs::write(peer.join("notes.txt"), message).unwrap();
        git(&peer, &["commit", "-qam", message]);
        git(&peer, &["push", "-q"]);
        git(&peer, &["rev-parse", "HEAD"])
    };
    let pull = || {
        Command::Repo(repo::Command::GitPull {
            thread: thread.id.clone(),
        })
    };
    let first = push("First edit");
    for changed in [true, false] {
        let Reply::Repo(repo::Reply::Pulled { pulled }) = app.command(pull()).await.unwrap() else {
            panic!("pull")
        };
        assert_eq!(pulled.changed(), changed);
        assert_eq!(pulled.after, first);
    }
    app.command(Command::Settings(settings::Command::Set {
        key: "git.auto_pull".into(),
        level: settings::Level::Project {
            project: project.id.clone(),
        },
        value: Some(true.into()),
        expect: None,
    }))
    .await
    .unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            if let Reply::Config(config::Reply::Status { machines, .. }) = app
                .command(Command::Config(config::Command::Status))
                .await
                .unwrap()
                && machines.iter().any(|m| m.machine.as_str() == "home" && m.in_sync)
            {
                break;
            }
        }
    })
    .await
    .expect("auto-pull setting applied");
    let second = push("Second edit");
    assert_eq!(git(work, &["rev-parse", "HEAD"]), first);
    let Reply::Thread { thread: other } = app
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: WorkspaceChoice::NewWorktree { base: None },
        })
        .await
        .unwrap()
    else {
        panic!("worktree")
    };
    let checkout = other.workspace.unwrap();
    assert!(checkout.worktree);
    assert_eq!(git(Path::new(&checkout.path), &["rev-parse", "HEAD"]), second);
    assert_eq!(git(work, &["rev-parse", "HEAD"]), second);
    push("Remote change");
    git(work, &["commit", "--allow-empty", "-qm", "Local change"]);
    let before = git(work, &["rev-parse", "HEAD"]);
    assert_eq!(app.command(pull()).await.unwrap_err().code, ErrorCode::Conflict);
    assert_eq!(git(work, &["rev-parse", "HEAD"]), before);
    println!(
        "Git initialized the project, pulled once, updated main before branching and refused divergence."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, Git, OpenCode and the e2e gateway"]
async fn review_changes_in_a_promoted_scratch_project() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let source = root.join("source");
    let commander = source.join("commander");
    let up = Up::start_with(&source, |cmd| {
        cmd.env("FTLL_KEYCHAIN", "file")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
    })
    .unwrap();
    let mut app = Client::connect_as(up.addr, Some(local_auth(&commander))).await;
    home_online(&mut app).await;
    let model = add_gateway(up.addr, &commander, &mut app, &gateway().expect("gateway")).await;
    let thread = promote(&mut app, &source, model).await;
    fast_forward(&mut app, &root, &thread).await;
    review(&up, &source, &mut app, &thread).await;
    up.stop();
}

async fn review(up: &Up, data: &Path, app: &mut Client, thread: &Thread) {
    use crate::e2e_composer::run_desktop;
    use ftll_protocol::{Event, RunOutcome, StreamItem, TurnItemBody};
    use serde_json::json;

    let project = project(app, &thread.project).await;
    let notes = Path::new(&project.path).join("notes.txt");
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "Second edit");
    std::fs::write(notes, "Review this heading\nSecond edit").unwrap();
    let script = json!([
        {"t":0.1,"key":format!("thread-{}",thread.id),"wait_s":60},
        {"t":0.2,"type":"move","key":"transcript-empty","wait_s":60},
        {"t":0.3,"key":"panel-toggle","wait_s":60},
        {"t":1.0,"key":"diff-turn","wait_s":60},
        {"t":1.05,"key":"diff-kind-Uncommitted","wait_s":60},
        {"t":1.15,"type":"move","key":"plus","wait_s":60},
        {"t":1.25,"key":"plus","wait_s":60},
        {"t":1.35,"focus_key":"review-draft","wait_s":60},
        {"t":1.45,"type":"type","text":"Name the release","every":0.003},
        {"t":1.65,"key":"review-add","wait_s":60},
        {"t":1.75,"type":"move","key":"review-chip","wait_s":60},
        {"t":1.85,"type":"mark","name":"before"},
        {"t":2.05,"key":"panel-close","wait_s":60},
        {"t":2.45,"key":"composer-input","wait_s":60},
        {"t":2.55,"type":"type","text":"Reply only OK. Do not use tools.","every":0.003},
        {"t":2.85,"key":"send","wait_s":60},
        {"t":3.25,"type":"mark","name":"after"}
    ]);
    let (before, after) = run_desktop(data, up.addr, script).await;
    for key in ["review-comment-1", "review-chip"] {
        assert!(before.iter().any(|e| e["key"] == key), "missing {key}");
        assert!(
            !after.iter().any(|e| e["key"] == key && e["exiting"] != true),
            "still showing {key}"
        );
    }
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(180), async {
        loop {
            if let StreamItem::Event(record) = app.next_item().await
                && let Event::RunFinished {
                    thread: id, outcome, ..
                } = record.event
                && id == thread.id
            {
                break outcome;
            }
        }
    })
    .await
    .expect("review turn");
    assert_eq!(outcome, RunOutcome::Completed);
    let log = snapshot(app, &thread.id).await;
    let users: Vec<_> = log
        .items
        .iter()
        .filter_map(|item| match &item.body {
            TurnItemBody::UserMessage { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(users.len(), 1);
    let text = users[0];
    assert!(text.starts_with("Reply only OK. Do not use tools.\n\nReview comments on the diff:"));
    assert_eq!(text.matches("notes.txt (line 1): Name the release").count(), 1);
    assert!(text.contains("Review this heading"));
    println!("The desktop sent the inline comment and line excerpt once in the original scratch thread.");
}

/// GitHub answers on loopback. Only the Construct's mirror maps its URL to the bare fixture.
async fn github_fixture(root: &Path, data: &Path) -> (u16, tokio::task::JoinHandle<()>) {
    use serde_json::json;
    use std::fs;
    use tokio::io::AsyncWriteExt;

    let bare = root.join("origin.git");
    let mirror = data.join("commander/repos/github.com/garden/weather-station.git");
    for dir in [&bare, &mirror] {
        fs::create_dir_all(dir).unwrap();
        git(dir, &["init", "-q", "--bare", "-b", "main"]);
    }
    git(
        &mirror,
        &["config", "remote.origin.fetch", "+refs/heads/*:refs/heads/*"],
    );
    git(
        &mirror,
        &[
            "config",
            &format!("url.file://{}.insteadOf", bare.display()),
            "https://github.com/garden/weather-station.git",
        ],
    );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let github = tokio::spawn(async move {
        let mut created = false;
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let Some((path, body)) =
                tokio::time::timeout(WAIT, crate::e2e_delegate::read_request(&mut stream))
                    .await
                    .unwrap()
            else {
                continue;
            };
            let response = match path.as_str() {
                "/graphql" => json!({"data":{"viewer":{"login":"tester","organizations":{"nodes":[{"login":"garden"}]}}}}),
                "/orgs/garden/repos" | "/repos/garden/weather-station" => {
                    if path == "/orgs/garden/repos" {
                        assert!(!created);
                        assert_eq!(
                            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
                            json!({"name": "weather-station", "private": true})
                        );
                        created = true;
                    }
                    assert!(created);
                    json!({"id":9,"full_name":"garden/weather-station","private":true})
                }
                _ => panic!("unexpected GitHub request {path}"),
            }.to_string();
            let message = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            );
            stream.write_all(message.as_bytes()).await.unwrap();
        }
    });
    (port, github)
}

/// Exercise both sheets against one real local checkout. The stand-in only
/// accepts the exact private publish requested here. Only the mirror can reach the bare repo.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, Git, OpenCode and the e2e gateway"]
async fn create_and_publish_from_the_desktop() {
    use crate::e2e_composer::run_desktop;
    use ftll_protocol::{Request, StreamItem};
    use serde_json::json;
    use std::fs;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let data = root.join("data");
    let parent = root.join("projects");
    let seed = root.join("seed");
    fs::create_dir(&seed).unwrap();
    fs::create_dir(&parent).unwrap();
    let (port, github) = github_fixture(&root, &data).await;
    let (up, mut app, seed) = super::gateway_thread_with(&data, &seed, |cmd| {
        cmd.env("FTLL_TEST_GITHUB_PORT", port.to_string())
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com");
    })
    .await;
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",seed.project),"wait_s":60},
        {"t":0.2,"type":"key","cmd":true,"name":"k"},
        {"t":0.3,"focus_key":"palette-query","wait_s":60},
        {"t":0.4,"type":"type","text":"New project","every":0.003},
        {"t":0.6,"key":"palette-action-project.new","wait_s":60},
        {"t":0.7,"focus_key":"new-project-name","wait_s":60},
        {"t":0.8,"type":"type","text":"Weather station","every":0.003},
        {"t":1.0,"focus_key":"new-project-folder","wait_s":60},
        {"t":1.1,"type":"type","text":parent,"every":0.001},
        {"t":1.5,"key":"new-project-go","wait_s":60},
        {"t":1.6,"type":"move","key":"transcript-empty","wait_s":60},
        {"t":1.8,"type":"key","cmd":true,"name":"k"},
        {"t":1.9,"focus_key":"palette-query","wait_s":60},
        {"t":2.0,"type":"type","text":"Publish this project","every":0.003},
        {"t":2.2,"key":"palette-action-project.publish","wait_s":60},
        {"t":2.25,"key":"publish-owner-toggle","wait_s":60},
        {"t":2.3,"key":"publish-owner-garden","wait_s":60},
        {"t":2.5,"type":"mark","name":"before"},
        {"t":2.6,"key":"publish-go","wait_s":60},
        {"t":2.8,"type":"move","key":"publish-url","wait_s":60},
        {"t":3.0,"type":"mark","name":"after"}
    ]);
    let (form, done) = run_desktop(&data, up.addr, script).await;
    assert!(
        form.iter()
            .any(|e| e["key"] == "publish-name" && e["text"] == "weather-station")
    );
    assert!(
        done.iter()
            .any(|e| e["key"] == "publish-url" && e["text"] == "https://github.com/garden/weather-station")
    );
    let repo = parent.join("weather-station");
    assert_eq!(
        fs::read_to_string(repo.join("README.md")).unwrap(),
        "# Weather station\n"
    );
    assert_eq!(git(&repo, &["log", "--format=%s"]), "Initial commit");
    assert_eq!(
        git(&repo, &["rev-parse", "--abbrev-ref", "@{upstream}"]),
        "origin/main"
    );
    assert_eq!(
        git(&repo, &["rev-parse", "HEAD"]),
        git(&root.join("origin.git"), &["rev-parse", "main"])
    );
    let mut watch = Client::connect_as(up.addr, Some(local_auth(&data.join("commander")))).await;
    watch
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let StreamItem::Shell(shell) = watch.next_item_within(WAIT).await else {
        panic!("shell")
    };
    let made = shell
        .projects
        .iter()
        .find(|p| Path::new(&p.path) == repo)
        .unwrap();
    let threads: Vec<_> = shell.threads.iter().filter(|t| t.project == made.id).collect();
    assert_eq!(threads.len(), 1);
    let id = &threads[0].id;
    app.command(Command::ThreadConfigure {
        thread: id.clone(),
        model: seed.model.clone(),
        variant: None,
    })
    .await
    .unwrap();
    assert_eq!(snapshot(&mut app, id).await.thread.model, seed.model);
    super::gateway_turn(&mut app, id, "Reply only with Juniper. Do not use tools.").await;
    println!(
        "The desktop created and published the initial README commit to the bare remote. The first thread completed a gateway turn."
    );
    up.stop();
    github.abort();
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a macOS desktop and Git. Run scripts/e2e/macos.sh up::projects::run_and_stop_a_project_script_from_the_desktop"]
async fn run_and_stop_a_project_script_from_the_desktop() {
    use super::construct::{capture, fleet, open_desktop};
    use serde_json::json;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let checkout = root.join("project");
    git(&root, &["init", "-q", "-b", "main", "project"]);
    git(&checkout, &["config", "user.name", "Test"]);
    git(&checkout, &["config", "user.email", "test@example.com"]);
    let command = "printf 'Starting\\nListening\\nJuniper %s\\n' ready; read -r answer";
    let config = json!({"scripts":[{"name":"Run desktop", "command":command}]});
    std::fs::write(checkout.join("ftll.json"), config.to_string()).unwrap();
    git(&checkout, &["add", "ftll.json"]);
    git(&checkout, &["commit", "-qm", "Start project"]);
    let (_commander, _sat, mut app, addr) = fleet(&root).await;
    let project = crate::e2e_captain::project(&mut app, &checkout).await;
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: project.id,
            title: Some("Try the desktop".into()),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("script thread")
    };
    app.command(Command::ProjectTrustSet {
        project: thread.project.clone(),
        trust: ftll_protocol::ProjectTrust::Trusted,
    })
    .await
    .unwrap();
    let mut desktop = open_desktop(&root, addr).await;
    desktop.click("main", &format!("thread-{}", thread.id)).await;
    desktop.wait("main", "scripts-control").await;
    desktop
        .click("main", &format!("project-menu-{}", thread.project))
        .await;
    desktop.click("main", "menu-project-scripts").await;
    capture(&mut desktop, "script-run-run-desktop", "scripts-menu").await;
    desktop.click("main", "script-run-run-desktop").await;
    capture(&mut desktop, "script-line-2", "script-running").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(
        tree["tree"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["key"] == "script-line-2" && e["text"] == "Juniper ready"),
        "the PTY output reached the composer"
    );
    desktop.click("main", "script-output").await;
    desktop.wait("main", "terminal").await;
    desktop.click("main", "script-running-stop").await;
    desktop.click("main", "scripts-control").await;
    desktop.wait("main", "script-run-run-desktop").await;
    desktop.click("main", "scripts-edit").await;
    capture(&mut desktop, "files-editor", "script-editor").await;
    let Reply::Repo(repo::Reply::Scripts { scripts }) = app
        .command(Command::Repo(repo::Command::ScriptsList { thread: thread.id }))
        .await
        .unwrap()
    else {
        panic!("expected the thread's scripts")
    };
    assert!(scripts.runs.is_empty(), "Stop ended the script");
    desktop.quit().await;
    println!(
        "Ran Run desktop, saw Juniper ready from the PTY, opened its terminal, stopped it and opened ftll.json for editing."
    );
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a macOS desktop and Git. Run scripts/e2e/macos.sh up::projects::publish_with_hook_from_the_desktop"]
async fn publish_with_hook_from_the_desktop() {
    use super::construct::{capture, open_desktop};
    use serde_json::json;
    use std::{fs, os::unix::fs::PermissionsExt};

    async fn wait_for_text(desktop: &mut super::macos::Desktop, key: &str, expected: &str) {
        tokio::time::timeout(WAIT, async {
            loop {
                desktop.wait("main", key).await;
                let tree = desktop.call("tree", json!({"window":"main"})).await;
                if tree["tree"]["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["key"] == key && e["text"].as_str().is_some_and(|t| t.contains(expected)))
                {
                    break;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{key} should contain {expected}"));
    }

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let data = root.join("data");
    let repo = root.join("weather-station");
    git(&root, &["init", "-q", "-b", "garden-check", "weather-station"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-qm",
            "First reading",
        ],
    );
    let hook = repo.join(".git/hooks/pre-push");
    fs::write(&hook, "#!/bin/sh\necho reviewed >> .git/hook-runs\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o700)).unwrap();
    let marker = repo.join(".git/hook-runs");
    let (port, github) = github_fixture(&root, &data).await;
    let up = Up::start_with(&data, |cmd| {
        cmd.arg("--no-opencode")
            .env("FTLL_TEST_GITHUB_PORT", port.to_string())
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
    })
    .unwrap();
    let mut app = Client::connect_as(up.addr, Some(local_auth(&data.join("commander")))).await;
    home_online(&mut app).await;
    let Reply::Project { project } = app
        .command(Command::ProjectAdd {
            path: repo.to_str().unwrap().into(),
        })
        .await
        .unwrap()
    else {
        panic!("disposable checkout")
    };

    let mut desktop = open_desktop(&data, up.addr).await;
    desktop
        .click("main", &format!("project-menu-{}", project.id))
        .await;
    desktop.click("main", "menu-project-publish").await;
    desktop.click("main", "publish-owner-toggle").await;
    desktop.click("main", "publish-owner-garden").await;
    wait_for_text(
        &mut desktop,
        "publish-summary",
        "Create garden/weather-station on GitHub and push garden-check",
    )
    .await;
    capture(&mut desktop, "publish-go", "publish").await;
    desktop.click("main", "publish-go").await;
    capture(&mut desktop, "git-hook-allow", "publish-hooks").await;
    wait_for_text(
        &mut desktop,
        "publish-route",
        "garden-check   →   origin/garden-check",
    )
    .await;
    desktop.click("main", "git-hook-0").await;
    wait_for_text(&mut desktop, "git-hook-preview", "echo reviewed").await;
    assert!(!marker.exists(), "inspection must not run the hook");
    assert!(git(&repo, &["remote"]).is_empty());
    desktop.click("main", "git-hook-allow").await;
    capture(&mut desktop, "publish-url", "published").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    let elements = tree["tree"]["elements"].as_array().unwrap();
    for (key, value) in [
        ("publish-url", "https://github.com/garden/weather-station"),
        ("publish-detail", "Private repository · garden-check"),
    ] {
        assert!(
            elements.iter().any(|e| e["key"] == key && e["text"] == value),
            "{key} should show {value}"
        );
    }
    assert_eq!(fs::read_to_string(marker).unwrap(), "reviewed\n");
    assert_eq!(
        git(&repo, &["rev-parse", "--abbrev-ref", "@{upstream}"]),
        "origin/garden-check"
    );
    assert_eq!(
        git(&repo, &["rev-parse", "HEAD"]),
        git(&root.join("origin.git"), &["rev-parse", "garden-check"])
    );
    desktop.click("main", "publish-close").await;
    desktop.quit().await;
    up.stop();
    github.abort();
    println!(
        "Reviewed the hook before execution. Ran it once, verified the private URL, branch, upstream and bare commit."
    );
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the native desktop. Run scripts/e2e/macos.sh up::projects::github_lists"]
async fn github_lists() {
    use super::construct::{capture, open_desktop};
    use serde_json::{Value, json};
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    async fn empty(github: &TcpListener, kind: &str, filter: &str, query: &str) {
        let (mut stream, _) = tokio::time::timeout(WAIT, github.accept())
            .await
            .unwrap()
            .unwrap();
        let (path, body) = tokio::time::timeout(WAIT, crate::e2e_delegate::read_request(&mut stream))
            .await
            .unwrap()
            .expect("GitHub request");
        assert_eq!(path, "/graphql");
        let request: Value = serde_json::from_slice(&body).unwrap();
        let expected = format!("repo:garden/weather-station is:{kind} is:{filter} sort:updated-desc {query}");
        assert_eq!(
            request["variables"]["query"].as_str().unwrap().trim_end(),
            expected.trim_end()
        );
        let response = json!({"data":{"viewer":{"login":"tester"},"search":{"nodes":[]}}}).to_string();
        let message = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
            response.len()
        );
        stream.write_all(message.as_bytes()).await.unwrap();
    }

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let data = root.join("data");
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
    let github = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let up = Up::start_with(&data, |cmd| {
        cmd.arg("--no-opencode")
            .env(
                "FTLL_TEST_GITHUB_PORT",
                github.local_addr().unwrap().port().to_string(),
            )
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
    })
    .unwrap();
    let mut app = Client::connect_as(up.addr, Some(local_auth(&data.join("commander")))).await;
    home_online(&mut app).await;
    let Reply::Project { project } = app
        .command(Command::ProjectAdd {
            path: repo.to_str().unwrap().into(),
        })
        .await
        .unwrap()
    else {
        panic!("disposable checkout")
    };
    let mut desktop = open_desktop(&data, up.addr).await;
    desktop
        .wait("main", &format!("project-header-{}", project.id))
        .await;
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
    capture(&mut desktop, "pulls-list-loading", "pulls-loading").await;
    for (prefix, kind, name) in [
        ("pulls", "pr", "pull requests"),
        ("issues", "issue", "GitHub issues"),
    ] {
        if kind == "issue" {
            desktop.click("main", "pulls-kind-Issues").await;
        }
        empty(&github, kind, "open", "").await;
        let closed = format!("{prefix}-view-closed");
        capture(&mut desktop, &closed, &format!("{prefix}-empty")).await;
        let tree = desktop.call("tree", json!({"window":"main"})).await;
        let detail = format!("garden/weather-station has no open {name}.");
        assert!(
            tree["tree"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["exiting"] != true
                    && e["key"] == format!("{prefix}-empty-repo")
                    && e["text"] == detail),
            "expected {detail}"
        );
        desktop.click("main", &closed).await;
        empty(&github, kind, "closed", "").await;
        desktop.wait("main", &format!("{prefix}-filter-Closed")).await;
        let query = "author:lee label:desktop";
        desktop
            .call(
                "input",
                json!({"window":"main","type":"key","cmd":true,"name":"f"}),
            )
            .await;
        desktop
            .call("input", json!({"window":"main","type":"type","text":query}))
            .await;
        desktop
            .call("input", json!({"window":"main","type":"key","name":"Enter"}))
            .await;
        empty(&github, kind, "closed", query).await;
        capture(
            &mut desktop,
            &format!("{prefix}-no-matches"),
            &format!("{prefix}-filtered"),
        )
        .await;
        desktop.click("main", &format!("{prefix}-clear-filters")).await;
        empty(&github, kind, "open", "").await;
        desktop.wait("main", &closed).await;
    }
    desktop.quit().await;
    up.stop();
}
