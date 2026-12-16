//! Project creation recovers an interrupted setup and preserves unrelated files.
//! Publication with a real Construct and a local GitHub stand-in lives in repos::fleet.
#![cfg(unix)]

use std::path::Path;

use ftll_protocol::repo;
use ftll_protocol::{Command, ErrorCode, Project, Reply, RequestId, RpcError};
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
async fn a_new_project_recovers_setup_and_needs_the_construct_to_publish() {
    let held = tempfile::tempdir().unwrap();
    let root = held.path().canonicalize().unwrap();
    let parent = root.join("Developer");
    std::fs::create_dir_all(root.join("data")).unwrap();
    let daemon = Daemon::start(&root.join("data")).await;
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

    // Neither endpoint may fall back to a local GitHub CLI when disconnected.
    let owners = repo::Command::GitPublishOwners {
        project: project.id.clone(),
    };
    assert_eq!(
        send(&mut client, "o1", owners).await.unwrap_err().code,
        ErrorCode::BadRequest
    );
    let publish = repo::Command::GitPublish {
        project: project.id,
        name: None,
        private: true,
        approved_hooks: None,
    };
    assert_eq!(
        send(&mut client, "p1", publish).await.unwrap_err().code,
        ErrorCode::Unreachable
    );
    assert!(git(&folder, &["remote"]).is_empty());
}
