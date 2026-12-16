//! One disposable checkout, one real satellite and the gateway. Only the forge is simulated.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command as Process;

use ftll_protocol::git::{GitAction, PrChecks, WorkspaceChoice};
use ftll_protocol::{Command, ErrorCode, Event, Reply, StreamItem, TurnItemBody};

use super::{WAIT, gateway_thread_with};

pub(super) fn git(dir: &Path, args: &[&str]) -> String {
    let out = Process::new("git")
        .current_dir(dir)
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

// Create the forge ref from the branch the satellite actually pushed. Reject unexpected writes.
pub(super) const GH: &str = r#"#!/bin/sh
set -eu
d=$(dirname "$0")
url=https://github.com/fixture/app/pull/12
case "$1 $2" in
    "auth status") exit 0 ;;
    "api user") echo tester ;;
    "repo view") echo https://github.com/fixture/app ;;
    "pr create")
        test "$3 $4 $5 $6" = "--head feat/guide --base main"
        test -n "$8"
        git --git-dir="$d/origin.git" update-ref refs/pull/12/head refs/heads/feat/guide
        echo "$8" >> "$d/created"
        echo "$url" ;;
    "pr view")
        if ! test -f "$d/created"; then echo 'no pull requests found' >&2; exit 1; fi
        case "$3" in feat/guide|12|"$url") ;; *) echo 'no pull requests found' >&2; exit 1 ;; esac
        head=$(git --git-dir="$d/origin.git" rev-parse refs/pull/12/head)
        check=SUCCESS
        if test -f "$d/failing"; then check=FAILURE; fi
        echo "{\"number\":12,\"url\":\"$url\",\"state\":\"OPEN\",\"title\":\"Guide\",\"headRefName\":\"feat/guide\",\"baseRefName\":\"main\",\"headRefOid\":\"$head\",\"isCrossRepository\":false,\"isDraft\":false,\"statusCheckRollup\":[{\"name\":\"guide-check\",\"status\":\"COMPLETED\",\"conclusion\":\"$check\"}]}" ;;
    *) exit 1 ;;
esac
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Git, OpenCode and the e2e gateway"]
async fn branches_and_a_watched_pull_request() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let repo = root.join("app");
    let remote = root.join("origin.git");
    let readme = repo.join("README.md");
    git(&root, &["init", "-q", "-b", "main", "app"]);
    git(&root, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    fs::write(&readme, "# Guide\n").unwrap();
    git(&repo, &["add", "README.md"]);
    git(&repo, &["commit", "-qm", "Start guide"]);
    git(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    git(&repo, &["push", "-qu", "origin", "main"]);
    git(&repo, &["remote", "set-head", "origin", "main"]);
    let gh = root.join("gh");
    fs::write(&gh, GH).unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    let (up, mut app, thread) = gateway_thread_with(&root.join("data"), &repo, |cmd| {
        let path = std::env::join_paths(
            std::iter::once(root.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        cmd.env("FTLL_GH", &gh)
            .env("PATH", path)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
    })
    .await;
    let id = thread.id;
    let switch = || Command::GitSwitch {
        thread: id.clone(),
        branch: "main".into(),
    };
    app.command(Command::GitBranchCreate {
        stay: false,
        thread: id.clone(),
        name: "feat/guide".into(),
        from: Some("main".into()),
    })
    .await
    .unwrap();
    let Reply::GitRefs { refs, truncated } = app
        .command(Command::GitRefs {
            thread: id.clone(),
            query: None,
            limit: 10,
        })
        .await
        .unwrap()
    else {
        panic!("branch list")
    };
    assert!(!truncated && refs.iter().any(|r| r.name == "main" && !r.current));
    assert!(refs.iter().any(|r| r.name == "feat/guide" && r.current));
    fs::write(&readme, "# Guide\n\nRun cargo test before submitting a change.\n").unwrap();
    assert_eq!(app.command(switch()).await.unwrap_err().code, ErrorCode::Conflict);
    assert_eq!(git(&repo, &["branch", "--show-current"]), "feat/guide");
    assert!(fs::read_to_string(&readme).unwrap().contains("cargo test"));
    println!("Listed both branches. A dirty switch preserved the branch and edit.");

    let action = GitAction::CommitPushPr;
    let Reply::GitMessage { message } = app
        .command(Command::GitMessage {
            thread: id.clone(),
            action,
        })
        .await
        .unwrap()
    else {
        panic!("gateway draft")
    };
    assert!(message.unwritten.is_none(), "gateway did not draft both messages");
    let subject = message.commit.as_ref().unwrap().subject.clone();
    let title = message.pr.as_ref().unwrap().title.clone();
    assert!(!subject.is_empty() && !title.is_empty());
    let Reply::GitActionDone { done } = app
        .command(Command::GitAction {
            paths: None,
            reviewed: None,
            thread: id.clone(),
            action,
            commit: message.commit,
            pr: message.pr,
            approved_hooks: None,
        })
        .await
        .unwrap()
    else {
        panic!("commit, push and PR")
    };
    assert_eq!(done.pushed.as_deref(), Some("origin/feat/guide"));
    let pr = done.pr.unwrap();
    assert_eq!((pr.number, pr.checks), (12, PrChecks::Passing));
    assert_eq!(fs::read_to_string(root.join("created")).unwrap().trim(), title);
    let head = git(&remote, &["rev-parse", "refs/heads/feat/guide"]);
    assert_eq!(head, git(&repo, &["rev-parse", "HEAD"]));
    assert_eq!(git(&remote, &["log", "-1", "--format=%s", "feat/guide"]), subject);
    app.command(switch()).await.unwrap();
    assert_eq!(git(&repo, &["branch", "--show-current"]), "main");
    assert_eq!(fs::read_to_string(&readme).unwrap(), "# Guide\n");
    let Reply::Thread { thread: review } = app
        .command(Command::ThreadCreate {
            project: thread.project,
            title: Some("Review guide".into()),
            model: thread.model,
            workspace: WorkspaceChoice::PullRequest { number: 12 },
        })
        .await
        .unwrap()
    else {
        panic!("PR checkout")
    };
    let work = review.workspace.unwrap();
    assert!(work.worktree);
    assert_eq!(review.pr.unwrap().number, 12);
    assert_eq!(git(Path::new(&work.path), &["rev-parse", "HEAD"]), head);
    println!(
        "Gateway drafted both messages. Switched to main and checked out the pushed PR head in its own worktree."
    );

    // The status is supplied by the stand-in, but the watch must reach the real thread.
    crate::e2e_composer::snapshot(&mut app, &review.id).await;
    app.command(Command::GitPrWatch {
        thread: review.id.clone(),
        watch: true,
    })
    .await
    .unwrap();
    fs::write(root.join("failing"), "").unwrap();
    app.command(Command::GitPrRefresh {
        thread: review.id.clone(),
    })
    .await
    .unwrap();
    tokio::time::timeout(WAIT, async {
        let (mut failed, mut woke) = (false, false);
        while !failed || !woke {
            let StreamItem::Event(record) = app.next_item().await else {
                continue;
            };
            match record.event {
                Event::ThreadPrUpdated { thread, pr } if thread == review.id => {
                    failed |= pr.watch && pr.number == 12 && pr.checks == PrChecks::Failing;
                }
                Event::ItemUpserted { item } if item.thread == review.id => {
                    if let TurnItemBody::UserMessage { text, .. } = item.body {
                        woke |= text.contains("pull request #12") && text.contains("guide-check");
                    }
                }
                _ => {}
            }
        }
    })
    .await
    .expect("watched failure and its follow-up");
    println!("Check failure reached the watched PR and woke its agent.");
    up.stop();
}

/// A single OpenCode session edits the same file name in two project worktrees.
/// The commander issues one plan and one rollback for the whole turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Git, OpenCode and the e2e gateway"]
async fn gateway_grouped_turn_restores_both_repositories() {
    use ftll_protocol::{RunOutcome, repo, settings};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let data = root.join("data");
    for name in ["shop", "stock"] {
        git(&root, &["init", "-q", "-b", "main", name]);
        let dir = root.join(name);
        git(&dir, &["config", "user.name", "Test"]);
        git(&dir, &["config", "user.email", "test@example.com"]);
        fs::write(dir.join("README.md"), format!("{name} original\n")).unwrap();
        git(&dir, &["add", "README.md"]);
        git(&dir, &["commit", "-qm", "Start"]);
    }
    let (up, mut app, first) = gateway_thread_with(&data, &root.join("shop"), |cmd| {
        cmd.env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
    })
    .await;
    let Reply::Project { project: second } = app
        .command(Command::ProjectAdd {
            path: root.join("stock").to_str().unwrap().into(),
        })
        .await
        .unwrap()
    else {
        panic!("second checkout")
    };
    let layout = serde_json::json!([
        {"project": first.project, "folder":"apps/shop"},
        {"project": second.id, "folder":"services/stock"}
    ]);
    let level = settings::Level::Project {
        project: first.project.clone(),
    };
    let Reply::Settings(settings::Reply::Values { values }) = app
        .command(Command::Settings(settings::Command::Set {
            key: settings::REPOSITORIES.into(),
            level: level.clone(),
            value: Some(layout.clone()),
            expect: None,
        }))
        .await
        .unwrap()
    else {
        panic!("saved layout")
    };
    assert_eq!(values.get(settings::REPOSITORIES, &level), Some(&layout));
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: first.project,
            title: Some("Edit both readmes".into()),
            model: first.model,
            workspace: WorkspaceChoice::Local,
        })
        .await
        .unwrap()
    else {
        panic!("grouped thread")
    };
    let ws = thread.workspace.as_ref().unwrap();
    assert_eq!(serde_json::json!(ws.repositories), layout);
    let home = Path::new(&ws.path);
    let paths = ["apps/shop/README.md", "services/stock/README.md"];
    let read = || paths.map(|p| fs::read_to_string(home.join(p)).unwrap());
    let originals = ["shop original\n", "stock original\n"];
    assert_eq!(read(), originals);
    let prompt = "Use your file tools in the current directory. Replace apps/shop/README.md with the \
        single line 'shop edited' and services/stock/README.md with the single line 'stock edited'. \
        Omit the quotes. End each file with a newline. Change nothing else. Do not run git or commit. \
        Reply done after editing both.";
    let Reply::MessageSent { run, .. } = app
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: prompt.into(),
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("turn")
    };
    let ended = super::super::e2e_delegate::finished(
        up.addr,
        &super::local_auth(&data.join("commander")),
        &thread.id,
    )
    .await;
    assert_eq!(ended.outcome, RunOutcome::Completed);
    assert_eq!(read(), ["shop edited\n", "stock edited\n"]);
    let plan = tokio::time::timeout(WAIT, async {
        loop {
            match app
                .command(Command::Repo(repo::Command::GitRestorePlan {
                    thread: thread.id.clone(),
                    run: run.clone(),
                }))
                .await
            {
                Ok(Reply::Repo(repo::Reply::RestorePlan { plan })) => break plan,
                Err(e) if e.code == ErrorCode::NotFound => tokio::task::yield_now().await,
                other => panic!("restore plan: {other:?}"),
            }
        }
    })
    .await
    .expect("turn checkpoint");
    let mut files = plan.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>();
    files.sort();
    assert_eq!(files, paths);
    assert_eq!(plan.yours, 0);
    let Reply::Repo(repo::Reply::Restored { restored }) = app
        .command(Command::Repo(repo::Command::GitRestore {
            paths: None,
            thread: thread.id,
            run,
            expect: plan.now,
        }))
        .await
        .unwrap()
    else {
        panic!("group restore")
    };
    assert_eq!(restored.files, 2);
    assert_eq!(read(), originals);
    for name in ["shop", "stock"] {
        assert!(git(&root.join(name), &["status", "--porcelain"]).is_empty());
    }
    println!(
        "One gateway turn edited {paths:?}. One rollback restored both originals. Registered checkouts stayed clean."
    );
    up.stop();
}

/// An equally old archive under a project-specific "never" rule is the control.
/// Only the satellite's first hourly tick can park the other checkout here.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Git and OpenCode. Run scripts/e2e/git-branches.sh"]
async fn restart_applies_saved_cleanup_and_keeps_the_project_override() {
    use super::{Up, home_online, local_auth};
    use crate::e2e_composer::snapshot;
    use ftll_protocol::{config, settings, sidebar::Shelf};
    use ftll_satellite::git::cleanup::SETTING;
    use ftll_testkit::Client;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let data = root.join("data");
    let start = || {
        Up::start_with(&data, |cmd| {
            cmd.env("FTLL_GH", "/usr/bin/false")
                .env("GIT_ALLOW_PROTOCOL", "file")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1");
        })
        .unwrap()
    };
    let up = start();
    let auth = local_auth(&data.join("commander"));
    let mut app = Client::connect_as(up.addr, Some(auth.clone())).await;
    home_online(&mut app).await;
    let mut archived = Vec::new();
    for name in ["sweep", "keep"] {
        git(&root, &["init", "-q", "-b", "main", name]);
        let path = root.join(name);
        git(
            &path,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "--allow-empty",
                "-qm",
                "Initial",
            ],
        );
        let Reply::Project { project } = app
            .command(Command::ProjectAdd {
                path: path.to_str().unwrap().into(),
            })
            .await
            .unwrap()
        else {
            panic!("project")
        };
        let Reply::Thread { thread } = app
            .command(Command::ThreadCreate {
                project: project.id,
                title: Some(name.into()),
                model: None,
                workspace: WorkspaceChoice::NewWorktree { base: None },
            })
            .await
            .unwrap()
        else {
            panic!("worktree")
        };
        app.command(Command::ThreadShelve {
            thread: thread.id.clone(),
            shelf: Shelf::Archived,
        })
        .await
        .unwrap();
        archived.push(thread);
    }
    let [sweep, keep] = archived.as_slice() else {
        unreachable!()
    };
    let sweep_dir = Path::new(&sweep.workspace.as_ref().unwrap().path);
    let keep_dir = Path::new(&keep.workspace.as_ref().unwrap().path);
    let branch = git(sweep_dir, &["branch", "--show-current"]);
    assert!(keep_dir.join(".git").is_file());
    for (level, days) in [
        (settings::Level::Global, 1),
        (
            settings::Level::Project {
                project: keep.project.clone(),
            },
            0,
        ),
    ] {
        app.command(Command::Settings(settings::Command::Set {
            key: SETTING.into(),
            level,
            value: Some(days.into()),
            expect: None,
        }))
        .await
        .unwrap();
    }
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
    .expect("cleanup settings applied");
    drop(app);
    up.stop();
    let saved = ftll_satellite::loadout::files::load(&data.join("satellite/opencode"))
        .unwrap()
        .unwrap()
        .settings;
    assert_eq!(saved.get(SETTING, Some(&sweep.project)), 1);
    assert_eq!(saved.get(SETTING, Some(&keep.project)), 0);
    // Advance the age of both archived fixtures only while the satellite is stopped.
    {
        let db = ftll_satellite::store::Store::open(&data.join("satellite/ftlld.sqlite")).unwrap();
        // Recovery of a partial clone used to give cleanup time to run
        // before the satellite loaded the saved rules.
        let partial = root.join("partial");
        fs::create_dir(&partial).unwrap();
        for n in 0..256 {
            fs::write(partial.join(n.to_string()), "partial").unwrap();
        }
        let job = ftll_protocol::repo::CloneJob {
            id: "partial".into(),
            path: partial.to_str().unwrap().into(),
            ..Default::default()
        };
        db.conn()
            .execute(
                "INSERT INTO clone_jobs(id,json) VALUES(?1,?2)",
                (&job.id, serde_json::to_string(&job).unwrap()),
            )
            .unwrap();
        let old = ftll_store::now() - 2 * 86_400_000;
        for t in &archived {
            assert_eq!(
                db.conn()
                    .execute(
                        "UPDATE threads SET json=json_set(json, '$.sidebar.placed_at', ?1) WHERE id=?2",
                        (old, t.id.as_str())
                    )
                    .unwrap(),
                1
            );
            assert_eq!(db.thread(&t.id).unwrap().unwrap().sidebar.shelf, Shelf::Archived);
        }
    }
    let up = start();
    let mut app = Client::connect_as(up.addr, Some(auth)).await;
    home_online(&mut app).await;
    assert!(!root.join("partial").exists());
    tokio::time::timeout(WAIT, async {
        while tokio::fs::try_exists(sweep_dir).await.unwrap() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("first cleanup pass missed the saved one-day rule");
    assert_eq!(
        snapshot(&mut app, &sweep.id)
            .await
            .thread
            .workspace
            .unwrap()
            .parked
            .as_ref(),
        Some(&branch)
    );
    assert!(keep_dir.join(".git").is_file());
    assert!(
        snapshot(&mut app, &keep.id)
            .await
            .thread
            .workspace
            .unwrap()
            .parked
            .is_none()
    );
    assert_eq!(
        git(&root.join("sweep"), &["rev-parse", &branch]),
        git(&root.join("sweep"), &["rev-parse", "main"])
    );
    app.command(Command::ThreadShelve {
        thread: sweep.id.clone(),
        shelf: Shelf::Active,
    })
    .await
    .unwrap();
    assert_eq!(git(sweep_dir, &["branch", "--show-current"]), branch);
    println!(
        "First cleanup pass kept the protected project and parked the eligible archive. Unarchiving restored its branch."
    );
    up.stop();
}

/// Two real OpenCode satellites, one local upstream. The second machine starts empty.
/// The model writes the commit message, then the agent tool publishes through the commander.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Git and OpenCode with the e2e model"]
async fn publish_from_a_new_checkout() {
    use crate::e2e_delegate::satellite;
    use ftll_protocol::{Request, machine::MachineStatus, placement, tool};
    use ftll_testkit::Client;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let repo = root.join("seed");
    let remote = root.join("org/app.git");
    git(&root, &["init", "-q", "-b", "main", "seed"]);
    git(&root, &["init", "-q", "--bare", "-b", "main", "org/app.git"]);
    git(&repo, &["config", "user.name", "Agent"]);
    git(&repo, &["config", "user.email", "agent@example.com"]);
    fs::write(repo.join("README.md"), "# Garden\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "Start garden"]);
    git(&repo, &["push", "-q", remote.to_str().unwrap(), "main"]);

    let data = root.join("data");
    // Count Git's actual upload-pack invocations for the upstream, excluding all bundle reads.
    let trace = root.join("git.jsonl");
    let up = super::Up::start_with(&data, |cmd| {
        cmd.env("FTLL_KEYCHAIN", "file")
            .env("GIT_TRACE2_EVENT", &trace)
            .env("GIT_ALLOW_PROTOCOL", "file");
    })
    .unwrap();
    let auth = super::local_auth(&data.join("commander"));
    let mut app = Client::connect_as(up.addr, Some(auth)).await;
    super::home_online(&mut app).await;
    // The first settings studio receives must name the thread's model.
    let model = crate::e2e_board::model_for(up.addr, &data.join("commander"), &mut app).await;
    app.command(Command::Settings(ftll_protocol::settings::Command::Set {
        key: "models.text".into(),
        level: ftll_protocol::settings::Level::Machine {
            machine: "studio".into(),
        },
        value: Some(model.clone().into()),
        expect: None,
    }))
    .await
    .unwrap();
    let studio = satellite(&data, "studio", up.addr);
    app.request(Request::SubscribeFleet).await.unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Fleet(fleet) = app.next_item().await
                && fleet
                    .machine(&"studio".into())
                    .is_some_and(|m| m.machine.status == MachineStatus::Online)
            {
                break;
            }
        }
    })
    .await
    .expect("studio online");
    let Reply::Project { project } = app
        .command(Command::Placement(placement::Command::RepoAdd {
            destination: None,
            url: format!("file://{}", remote.display()),
            machine: None,
        }))
        .await
        .unwrap()
    else {
        panic!("added project")
    };
    assert_eq!(project.checkouts.len(), 1);
    let create = |machine: &str| {
        Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: Some(model.clone()),
            workspace: Default::default(),
            on: placement::Place::Machine {
                machine: machine.into(),
            },
        })
    };
    let Reply::Thread { thread } = app.command(create("studio")).await.unwrap() else {
        panic!("studio thread")
    };
    assert!(matches!(
        app.command(create("home")).await,
        Ok(Reply::Thread { .. })
    ));
    let Reply::Projects { projects } = app.command(Command::ProjectList).await.unwrap() else {
        panic!("projects")
    };
    let copies = &projects.iter().find(|p| p.id == project.id).unwrap().checkouts;
    assert_eq!(copies.len(), 2);
    let fetches = fs::read_to_string(&trace)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|e| {
            e["event"] == "start"
                && e["argv"][0] == "git-upload-pack"
                && e["argv"][1].as_str() == remote.to_str()
        })
        .count();
    assert_eq!(fetches, 1, "both checkouts came from one upstream fetch");
    let checkout = Path::new(
        &copies
            .iter()
            .find(|c| c.machine.as_str() == "studio")
            .unwrap()
            .path,
    );
    git(checkout, &["config", "remote.origin.receivepack", "false"]);
    git(checkout, &["config", "user.name", "Agent"]);
    git(checkout, &["config", "user.email", "agent@example.com"]);
    git(checkout, &["config", "commit.gpgsign", "false"]);
    git(checkout, &["checkout", "-qb", "garden/readme"]);
    fs::write(
        checkout.join("README.md"),
        "# Garden\n\nWater the tomatoes daily.\n",
    )
    .unwrap();
    let Reply::GitMessage { message } = app
        .command(Command::GitMessage {
            thread: thread.id.clone(),
            action: GitAction::CommitPush,
        })
        .await
        .unwrap()
    else {
        panic!("OpenCode commit draft")
    };
    let commit = message.commit.unwrap();
    assert!(!commit.subject.is_empty(), "{:?}", message.unwritten);
    let Reply::ToolResult { result } = app.command(Command::Tool(tool::Command::Call {
        tool: ftll_mcp::tools::fleet::GIT.into(),
        arguments: serde_json::json!({"action":"act","thread":thread.id,"git_action":"commit_push","commit":commit}),
    })).await.unwrap() else { panic!("git tool") };
    assert!(!result.error, "{}", result.text);
    let head = git(&remote, &["rev-parse", "refs/heads/garden/readme"]);
    assert_eq!(head, git(checkout, &["rev-parse", "HEAD"]));
    assert_eq!(head, git(checkout, &["rev-parse", "@{upstream}"]));
    println!(
        "Two machines, {fetches} upstream fetch. OpenCode drafted {:?}. ftll_git pushed {head} through the construct.",
        commit.subject
    );
    drop(studio);
    up.stop();
}
