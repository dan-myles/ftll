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
        {"t":0.4,"key":"diff-kind-Uncommitted","wait_s":60},
        {"t":0.5,"type":"move","key":"plus","wait_s":60},
        {"t":0.6,"key":"plus","wait_s":60},
        {"t":0.7,"focus_key":"review-draft","wait_s":60},
        {"t":0.8,"type":"type","text":"Name the release","every":0.003},
        {"t":1.0,"key":"review-add","wait_s":60},
        {"t":1.1,"type":"move","key":"review-chip","wait_s":60},
        {"t":1.2,"type":"mark","name":"before"},
        {"t":1.4,"key":"panel-close","wait_s":60},
        {"t":1.8,"key":"composer-input","wait_s":60},
        {"t":1.9,"type":"type","text":"Reply only OK. Do not use tools.","every":0.003},
        {"t":2.2,"key":"send","wait_s":60},
        {"t":2.6,"type":"mark","name":"after"}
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

/// Exercise both sheets against one real local checkout. The stand-in only
/// accepts the exact private publish requested here and can only add a file remote.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, Git, OpenCode and the e2e gateway"]
async fn create_and_publish_from_the_desktop() {
    use crate::e2e_composer::run_desktop;
    use ftll_protocol::{Request, StreamItem};
    use serde_json::json;
    use std::{fs, os::unix::fs::PermissionsExt};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let data = root.join("data");
    let parent = root.join("projects");
    let seed = root.join("seed");
    fs::create_dir(&seed).unwrap();
    fs::create_dir(&parent).unwrap();
    // The template installs a real hook in the new checkout. Its marker
    // records how many times the desktop authorized this push.
    let template = root.join("template");
    fs::create_dir_all(template.join("hooks")).unwrap();
    let hook = template.join("hooks/pre-push");
    fs::write(&hook, "#!/bin/sh\necho approved >> .git/publish-check\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o700)).unwrap();
    let gh = root.join("gh");
    fs::write(
        &gh,
        r#"#!/bin/sh
set -eu
d=$(dirname "$0")
case "$1 $2" in
    "auth status") exit 0 ;;
    "api user") echo tester ;;
    "api user/orgs") echo garden ;;
    "repo create")
        test "$*" = "repo create garden/weather-station --private --source . --remote origin"
        git init -q --bare -b main "$d/origin.git"
        git remote add origin "$d/origin.git"
        echo "https://github.com/garden/weather-station" ;;
    *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    let (up, mut app, seed) = super::gateway_thread_with(&data, &seed, |cmd| {
        let path = std::env::join_paths(
            std::iter::once(root.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        cmd.env("FTLL_GH", &gh)
            .env("GIT_TEMPLATE_DIR", &template)
            .env("PATH", path)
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
        {"t":2.3,"key":"publish-owner-garden","wait_s":60},
        {"t":2.5,"type":"mark","name":"before"},
        {"t":2.6,"key":"publish-go","wait_s":60},
        {"t":2.8,"key":"git-hook-0","wait_s":60},
        {"t":3.0,"type":"move","key":"git-hook-preview","wait_s":60},
        {"t":3.2,"key":"git-hook-allow","wait_s":60},
        {"t":3.4,"type":"move","key":"publish-url","wait_s":60},
        {"t":3.6,"type":"mark","name":"after"}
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
        fs::read_to_string(repo.join(".git/publish-check")).unwrap(),
        "approved\n"
    );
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
        "The desktop created a repository, inspected its hook and ran it once to publish the README to the bare remote. The first thread completed a gateway turn."
    );
    up.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/projects.sh"]
async fn review_a_session_from_a_chosen_folder() {
    use crate::e2e_composer::run_desktop;
    use ftll_protocol::{Request, StreamItem, TurnItemBody};
    use serde_json::json;
    use std::fs;

    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let repo = root.path().join("repo");
    let folder = root.path().join("exports");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("session.jsonl"), concat!(
        r#"{"type":"user","message":{"role":"user","content":"Review the juniper diff"}}"#, "\n",
        r#"{"type":"assistant","message":{"role":"assistant","content":"Only the label changed."}}"#, "\n",
        r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","text":"hidden metadata"}]}}"#
    )).unwrap();
    fs::write(
        folder.join("other.jsonl"),
        r#"{"type":"user","message":{"role":"user","content":"Check the relay"}}"#,
    )
    .unwrap();
    git(root.path(), &["init", "-q", "-b", "main", "repo"]);
    let (up, mut app, seed) = super::gateway_thread(&data, &repo).await;
    let script = json!([
        {"t":0.1,"key":format!("thread-{}",seed.id),"wait_s":60},
        {"t":0.2,"key":format!("project-menu-{}",seed.project),"wait_s":60},
        {"t":0.3,"key":"menu-project-import","wait_s":60},
        {"t":0.4,"key":"sessions-folder","wait_s":60},
        {"t":0.5,"type":"file-dialog","path":folder},
        {"t":0.6,"focus_key":"sessions-search","wait_s":60},
        {"t":0.7,"type":"type","text":"juniper","every":0.005},
        {"t":0.9,"type":"mark","name":"before"},
        {"t":1.0,"key":"sessions-review","wait_s":60},
        {"t":1.1,"type":"move","key":"session-preview","wait_s":60},
        {"t":1.3,"type":"mark","name":"after"}
    ]);
    let (results, review) = run_desktop(&data, up.addr, script.clone()).await;
    let listed = results
        .iter()
        .filter(|e| e["key"].as_str().is_some_and(|k| k.starts_with("session-")) && e["exiting"] != true)
        .count();
    assert_eq!(listed, 1);
    assert!(review.iter().any(|e| {
        e["text"]
            .as_str()
            .is_some_and(|t| t.contains("Only the label changed."))
    }));
    assert!(
        !review
            .iter()
            .any(|e| e["text"].as_str().is_some_and(|t| t.contains("hidden metadata")))
    );
    let shell = async || {
        let mut watch = Client::connect_as(up.addr, Some(local_auth(&data.join("commander")))).await;
        watch
            .request(Request::SubscribeShell { after: None })
            .await
            .unwrap();
        let StreamItem::Shell(shell) = watch.next_item_within(WAIT).await else {
            panic!("shell")
        };
        shell
    };
    let before = shell().await;
    assert!(
        !before
            .threads
            .iter()
            .any(|t| t.title == "Review the juniper diff")
    );
    let mut confirmed = script;
    let steps = confirmed.as_array_mut().unwrap();
    steps.pop();
    steps.extend([
        json!({"t":1.2,"key":"import-save","wait_s":60}),
        json!({"t":1.3,"type":"move","key":"transcript-items","wait_s":60}),
        json!({"t":1.5,"type":"mark","name":"after"}),
    ]);
    run_desktop(&data, up.addr, confirmed).await;
    let after = shell().await;
    assert_eq!(after.threads.len(), before.threads.len() + 1);
    let imported = after
        .threads
        .iter()
        .find(|t| t.title == "Review the juniper diff")
        .unwrap();
    assert_eq!(imported.project, seed.project);
    let saved = snapshot(&mut app, &imported.id).await;
    assert_eq!(saved.items.len(), 3);
    assert!(
        matches!(&saved.items[1].body, TurnItemBody::AssistantMessage { text, .. } if text == "Only the label changed.")
    );
    assert!(saved.runs.is_empty());
    println!(
        "The desktop searched two exports, reviewed just the chosen messages and imported them into one fresh thread with no agent turn."
    );
    up.stop();
}
