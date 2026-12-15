//! New and publish (N1), against real git and a fake `gh`: a project made from nothing, a
//! retry that finishes a half-made one, a folder that isn't ours refused; a publish that makes
//! the repository and pushes, one that died before its push finished by the next, and a second
//! publish refused.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ftll_protocol::repo;
use ftll_protocol::{Command, ErrorCode, Project, Reply, RequestId, RpcError};
use ftll_satellite::git::Config;
use ftll_satellite::git::forge::Gh;
use ftll_satellite::git::pr::Timing;
use ftll_testkit::{Client, Daemon};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A fake `gh`, never GitHub: logs each call to `calls`; is signed in as `you`, a member of
/// `acme`; `repo create NAME …` adds the bare repository `remote.git` beside it as `origin` and
/// prints the new repository's address.
const GH: &str = r#"#!/bin/sh
d="$(cd "$(dirname "$0")" && pwd)"
echo "$*" >> "$d/calls"
case "$1 $2" in
  "auth status") echo "Logged in"; exit 0 ;;
  "api user") echo "you"; exit 0 ;;
  "api user/orgs") echo "acme"; exit 0 ;;
  "repo create")
    git remote add origin "$d/remote.git" || exit 1
    echo "https://github.com/o/$3"
    exit 0 ;;
esac
echo "unknown command $*" >&2
exit 1
"#;

async fn daemon(data: &Path, gh: &Path) -> Daemon {
    let daemon = Daemon::start(data).await;
    daemon.orchestrator.git.configure(Config {
        worktrees: Some(data.join("worktrees")),
        prefix: "ftll/".into(),
        blobs: Some(data.join(ftll_satellite::config::BLOBS)),
        ..Config::default()
    });
    let timing = Timing {
        open: Duration::from_secs(3600),
        idle: Duration::from_secs(3600),
        backoff_max: Duration::from_secs(6 * 3600),
        rate_pause: Duration::from_secs(3600),
        ..Timing::default()
    };
    daemon
        .orchestrator
        .git
        .configure_forge(Arc::new(Gh::new(gh)), timing);
    daemon
}

async fn send(client: &mut Client, id: &str, command: repo::Command) -> Result<repo::Reply, RpcError> {
    client
        .request_as(
            RequestId(id.into()),
            ftll_protocol::Request::Command(Command::Repo(command)),
        )
        .await
        .map(|reply| match reply {
            Reply::Repo(reply) => reply,
            other => panic!("expected a repo reply, got {other:?}"),
        })
}

fn create(name: &str, parent: &Path) -> repo::Command {
    repo::Command::ProjectCreate {
        name: name.into(),
        parent: Some(parent.to_str().unwrap().into()),
        machine: None,
    }
}

fn created(reply: Result<repo::Reply, RpcError>) -> (Project, Option<String>) {
    match reply {
        Ok(repo::Reply::Created { project, note }) => (project, note),
        other => panic!("expected a new project, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_project_is_a_repository_with_a_readme_and_publish_makes_and_pushes_it_once() {
    let held = tempfile::tempdir().unwrap();
    let root = held.path().canonicalize().unwrap();
    let tools = root.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let gh: PathBuf = tools.join("gh");
    std::fs::write(&gh, GH).unwrap();
    std::fs::set_permissions(&gh, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    git(
        &root,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            tools.join("remote.git").to_str().unwrap(),
        ],
    );
    let parent = root.join("Developer");
    std::fs::create_dir_all(root.join("data")).unwrap();
    let daemon = daemon(&root.join("data"), &gh).await;
    let mut client = Client::connect(daemon.addr).await;

    // A try that died after making the folder and starting the repository is finished by the
    // next one, a different request: the same folder, one project.
    let folder = parent.join("my-app");
    std::fs::create_dir_all(&folder).unwrap();
    git(&folder, &["init", "-q", "-b", "main"]);
    let (project, note) = created(send(&mut client, "c1", create("My App", &parent)).await);
    assert_eq!(project.path, folder.to_str().unwrap());
    assert_eq!(
        std::fs::read_to_string(folder.join("README.md")).unwrap(),
        "# My App\n"
    );
    match &note {
        // This machine's git has an author: the README is the first commit.
        None => assert_eq!(git(&folder, &["log", "--format=%s"]), "Initial commit"),
        // It has none: it says so, and the test makes the commit the person would.
        Some(note) => {
            assert!(note.contains("user.name"), "{note}");
            git(&folder, &["add", "README.md"]);
            git(&folder, &["commit", "-q", "-m", "Initial commit"]);
        }
    }
    let (again, _) = created(send(&mut client, "c2", create("My App", &parent)).await);
    assert_eq!(again.id, project.id, "the same folder is the same project");

    // A folder with someone's work in it is never written into.
    let theirs = parent.join("theirs");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join("notes.txt"), "mine").unwrap();
    let refused = send(&mut client, "c3", create("Theirs", &parent))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert!(!theirs.join(".git").exists());

    // Before publishing, the sheet learns whose accounts it can land under.
    let owners = send(
        &mut client,
        "o1",
        repo::Command::GitPublishOwners {
            project: project.id.clone(),
        },
    )
    .await;
    assert_eq!(
        owners,
        Ok(repo::Reply::PublishOwners {
            login: Some("you".into()),
            orgs: vec!["acme".into()],
            why: None,
        })
    );

    // Publish makes the repository on GitHub, adds origin and pushes the branch.
    let publish = || repo::Command::GitPublish {
        project: project.id.clone(),
        name: None,
        private: true,
        approved_hooks: None,
    };
    // A pending approval must precede even the fake forge's create call.
    let hook = folder.join(".git/hooks/pre-push");
    git(&folder, &["config", "core.hooksPath", ".git/hooks"]);
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let Ok(Reply::PushHooks { hooks }) = client.command(Command::Repo(publish())).await else {
        panic!("expected an approval before publishing")
    };
    assert!(git(&folder, &["remote"]).is_empty());
    assert!(
        !std::fs::read_to_string(tools.join("calls"))
            .unwrap()
            .contains("repo create")
    );
    let mut approved = publish();
    let repo::Command::GitPublish { approved_hooks, .. } = &mut approved else {
        unreachable!()
    };
    *approved_hooks = Some(ftll_protocol::git::HookApproval {
        digest: hooks.digest,
        choice: ftll_protocol::git::HookChoice::Skip,
    });
    let url = send(&mut client, "p1", approved).await;
    std::fs::remove_file(hook).unwrap();
    assert_eq!(
        url,
        Ok(repo::Reply::Published {
            url: "https://github.com/o/my-app".into()
        })
    );
    let remote = tools.join("remote.git");
    assert_eq!(
        git(&remote, &["rev-parse", "main"]),
        git(&folder, &["rev-parse", "HEAD"]),
        "the branch is on the new repository"
    );
    assert_eq!(
        git(&folder, &["rev-parse", "--abbrev-ref", "@{upstream}"]),
        "origin/main"
    );

    // A publish that made the repository and died before its push: the next one pushes and
    // asks GitHub for nothing more.
    git(&folder, &["branch", "--unset-upstream"]);
    std::fs::write(folder.join("README.md"), "# My App\n\nMore.\n").unwrap();
    git(&folder, &["commit", "-q", "-am", "More"]);
    assert!(matches!(
        send(&mut client, "p2", publish()).await,
        Ok(repo::Reply::Published { .. })
    ));
    assert_eq!(
        git(&remote, &["rev-parse", "main"]),
        git(&folder, &["rev-parse", "HEAD"])
    );
    let calls = std::fs::read_to_string(tools.join("calls")).unwrap();
    assert_eq!(calls.matches("repo create").count(), 1, "{calls}");
    assert!(
        calls.contains("repo create my-app --private --source . --remote origin"),
        "{calls}"
    );

    // Published is published.
    let refused = send(&mut client, "p3", publish()).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert!(
        refused.message.contains("already published"),
        "{}",
        refused.message
    );
}
