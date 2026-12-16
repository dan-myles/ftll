//! Only the Construct has the GitHub stand-in's token and a Git route to the
//! upstream. The app and two linked satellites run in a second process with
//! network Git disabled. Their HTTP proxy flags even a connection without a body.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ftll_client::{Client, ClientConfig, Outbox, Update};
use ftll_protocol::{
    Command, Reply, git::GitAction, issues, machine, placement, pulls, repo, repos::RepoKey,
};
use ftll_satellite::uplink::Target;
use ftll_testkit::Daemon;
use tokio::net::TcpListener;
use tokio::time::timeout;

use super::{commander, fake_github, fetches, git, upstream};
use crate::routing::{HEARTBEAT, prepared, until};

/// Drive the same outbox as the desktop. Each command waits for its reply.
struct App {
    client: Client,
    updates: tokio::sync::mpsc::UnboundedReceiver<Update>,
}

impl App {
    async fn command(&mut self, cmd: Command) -> Result<Reply, ftll_protocol::RpcError> {
        let id = self.client.send(cmd);
        loop {
            match self.updates.recv().await.expect("the app stays linked") {
                Update::Replied { request, reply } if request == id => return Ok(reply),
                Update::Failed { request, error, .. } if request == id => return Err(error),
                _ => {}
            }
        }
    }
}

const URL: &str = "https://github.com/org/app.git";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_construct_contacts_github() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let (c, addr, _serve) = commander(&root.join("commander"), Some("studio")).await;
    let (base, seen) = fake_github().await;
    c.repos()
        .github
        .point_at(&base, Arc::new(|| Some("construct-only".into())));
    let (bare, _, count, script) = upstream(root);
    let key = RepoKey::remote(URL).unwrap();
    let mirrors = &c.repos().mirrors;
    mirrors.set_upload_pack(Some(script));
    // An empty mirror with a local-only URL rewrite. No other Git invocation
    // knows where to find this repository.
    let mirror = mirrors.path(&key);
    std::fs::create_dir_all(&mirror).unwrap();
    git(&mirror, &["init", "--bare", "-q", "-b", "main"]);
    git(&mirror, &["config", "protocol.allow", "never"]);
    git(&mirror, &["config", "protocol.file.allow", "always"]);
    git(
        &mirror,
        &["config", &format!("url.file://{}.insteadOf", bare.display()), URL],
    );
    git(
        &mirror,
        &["config", "remote.origin.fetch", "+refs/heads/*:refs/heads/*"],
    );

    let trap = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = format!("http://{}", trap.local_addr().unwrap());
    let mut child = tokio::process::Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", "repos::fleet::clients", "--ignored", "--nocapture"])
        .env("FTLL_FLEET_TEST", addr.to_string())
        .env("FTLL_DATA_DIR", root)
        .env("FTLL_KEYCHAIN", "file")
        .env("HOME", root)
        .env("GIT_CONFIG_GLOBAL", root.join("empty"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .env("NO_PROXY", "")
        .env("no_proxy", "")
        .kill_on_drop(true);
    for var in [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        child.env(var, &proxy);
    }
    tokio::select! {
        result = timeout(Duration::from_secs(60), child.status()) => assert!(result.unwrap().unwrap().success()),
        _ = trap.accept() => panic!("the app or a satellite opened an HTTP connection"),
    }
    assert_eq!(fetches(&count), 2, "one shared clone and one explicit pull");
    let fix = git(&bare, &["rev-parse", "refs/heads/fix"]);
    assert_eq!(
        git(&mirror, &["rev-parse", "refs/ftll/machines/studio/heads/fix"]),
        fix
    );
    let seen = seen.lock().unwrap();
    assert_eq!(seen.edits.len(), 2, "one issue comment and one review comment");
    assert!(seen.requests.iter().any(|(path, _, _)| path == "/user/repos"));
    assert_eq!(seen.connections, seen.requests.len());
    assert_eq!(seen.requests.len() as u64, c.repos().github.sent());
    assert!(
        seen.requests
            .iter()
            .all(|(_, token, _)| token.as_deref() == Some("Bearer construct-only"))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "entry point for only_the_construct_contacts_github"]
async fn clients() {
    let Ok(addr) = std::env::var("FTLL_FLEET_TEST") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("FTLL_DATA_DIR").unwrap());
    let token =
        ftll_link::pairing::read_local_token(&root.join("commander").join(ftll_link::pairing::LOCAL_TOKEN))
            .unwrap()
            .unwrap();
    let auth = Some(machine::Credential::Local(token).to_auth());
    let target = Target {
        addr: addr.clone(),
        pin: None,
        auth: auth.clone(),
        iroh: None,
    };
    let (tx, updates) = tokio::sync::mpsc::unbounded_channel();
    let client = Client::start(
        ClientConfig {
            addr: addr.parse().unwrap(),
            auth,
            launch: None,
            remote: None,
            name: "fleet".into(),
            handshake_timeout: Duration::from_secs(60),
        },
        move |update| {
            let _ = tx.send(update);
        },
    )
    .unwrap();
    let mut app = App { client, updates };
    while !matches!(app.updates.recv().await.unwrap(), Update::Connected { .. }) {}
    let mut sats = Vec::new();
    let mut project = None;
    let mut dirs = Vec::new();
    for name in ["studio", "laptop"] {
        let mut sat = Daemon::start(&prepared(&root, name)).await;
        sat.orchestrator.git.configure_forge(
            Arc::new(ftll_satellite::git::forge::Gh::new(root.join("no-gh"))),
            Default::default(),
        );
        sat.dial_commander(name, target.clone(), HEARTBEAT);
        sats.push(sat);
        until("machine online", async || {
            let Reply::Machines { machines } = app
                .command(Command::Machine(machine::Command::List))
                .await
                .unwrap()
            else {
                panic!()
            };
            machines
                .into_iter()
                .find(|m| m.id.as_str() == name && m.status == machine::MachineStatus::Online)
        })
        .await;
        let parent = Some(root.join(name).join("projects").to_string_lossy().into_owned());
        let machine = Some(name.into());
        let command = if name == "studio" {
            Command::Placement(placement::Command::RepoAdd {
                url: URL.into(),
                machine,
                destination: Some(placement::CloneDestination { parent, folder: None }),
            })
        } else {
            Command::Repo(repo::Command::CloneStart {
                url: URL.into(),
                parent,
                machine,
            })
        };
        let Reply::Repo(repo::Reply::Clone { job }) = app.command(command).await.unwrap() else {
            panic!()
        };
        let done = until("checkout", async || {
            let list = Command::Repo(repo::Command::CloneList {
                machine: Some(name.into()),
            });
            let Reply::Repo(repo::Reply::Clones { jobs }) = app.command(list).await.unwrap() else {
                panic!()
            };
            jobs.into_iter().find(|j| j.id == job.id && j.state.ended())
        })
        .await;
        assert_eq!(done.state, repo::CloneState::Done, "{done:?}");
        let id = done.project.unwrap();
        assert_eq!(project.get_or_insert(id.clone()), &id);
        dirs.push(PathBuf::from(done.path));
    }
    let project = project.unwrap();
    let list = Command::Repo(repo::Command::CloneRepos {
        machine: Some("laptop".into()),
        query: Some("app".into()),
    });
    assert!(
        matches!(app.command(list).await.unwrap(), Reply::Repo(repo::Reply::HostRepos { repos, why: None }) if repos.len() == 1 && repos[0].url == URL)
    );
    let issue = Command::Issues(issues::Command::View {
        project: project.clone(),
        number: 7,
    });
    assert!(
        matches!(app.command(issue).await.unwrap(), Reply::Issues(issues::Reply::View { view }) if view.comments.len() == 2)
    );
    let page = Command::Pulls(pulls::Command::View {
        project: project.clone(),
        number: 17,
    });
    let Reply::Pulls(pulls::Reply::View { view }) = app.command(page).await.unwrap() else {
        panic!()
    };
    assert_eq!(view.files.len(), 2);
    let comment = Command::Issues(issues::Command::Act {
        project: project.clone(),
        number: 7,
        act: issues::Act::Comment { body: "Fixed".into() },
    });
    assert_eq!(app.command(comment).await, Ok(Reply::Accepted));
    let line = Command::Pulls(pulls::Command::Act {
        project: project.clone(),
        number: 17,
        act: pulls::Act::LineComment {
            head: view.head_oid,
            path: "a.txt".into(),
            side: pulls::Side::Right,
            line: 5,
            start: None,
            body: "Fix".into(),
        },
    });
    assert_eq!(app.command(line).await, Ok(Reply::Accepted));
    let resolve = Command::GitPrResolve {
        project: project.clone(),
        pr: "42".into(),
    };
    assert!(matches!(app.command(resolve).await.unwrap(), Reply::PullRequest { pr } if pr.number == 42));
    let make = |machine: &str| {
        Command::Placement(placement::Command::ThreadCreate {
            project: project.clone(),
            title: None,
            model: None,
            workspace: Default::default(),
            on: placement::Place::Machine {
                machine: machine.into(),
            },
        })
    };
    let Reply::Thread { thread } = app.command(make("studio")).await.unwrap() else {
        panic!()
    };
    let link = Command::Issues(issues::Command::Link {
        thread: thread.id.clone(),
        number: Some(7),
    });
    assert_eq!(app.command(link).await, Ok(Reply::Accepted));
    let dir = &dirs[0];
    git(dir, &["checkout", "-qb", "fix"]);
    git(dir, &["commit", "--allow-empty", "-qm", "fix"]);
    let push = Command::GitAction {
        paths: None,
        reviewed: None,
        thread: thread.id,
        action: GitAction::Push,
        commit: None,
        pr: None,
        approved_hooks: None,
    };
    git(
        dir,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            "git@github.com:elsewhere/app.git",
        ],
    );
    let err = app.command(push.clone()).await.unwrap_err();
    assert!(err.message.contains("fetch and push"), "{err:?}");
    git(dir, &["config", "--unset", "remote.origin.pushurl"]);
    assert!(
        matches!(app.command(push).await.unwrap(), Reply::GitActionDone { done } if done.pushed.as_deref() == Some("origin/fix"))
    );
    let Reply::Thread { thread } = app.command(make("laptop")).await.unwrap() else {
        panic!()
    };
    let pull = Command::Repo(repo::Command::GitPull { thread: thread.id });
    assert!(matches!(
        app.command(pull).await.unwrap(),
        Reply::Repo(repo::Reply::Pulled { .. })
    ));
    assert_eq!(
        git(&dirs[1], &["rev-parse", "origin/fix"]),
        git(dir, &["rev-parse", "HEAD"])
    );
}
