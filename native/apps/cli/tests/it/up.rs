//! `ftll up`: the commander and this machine's satellite in one process, apps linked to the
//! commander only, data in `commander/` and `satellite/`, and an `ftll up` from before the
//! commander moved into that layout on its first start.

use std::path::Path;
use std::process::{Child, Command as Process};
use std::time::{Duration, Instant};

use ftll_protocol::link::Role;
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::{Command, Event, Reply, Request, StreamItem};
use ftll_testkit::Client;
use ftll_testkit::fleet::{UP_LISTENING, spawn};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);

struct Up {
    child: Child,
    addr: std::net::SocketAddr,
}

impl Up {
    fn start(data: &Path) -> std::io::Result<Self> {
        Self::start_with(data, |command| {
            command.arg("--no-opencode");
        })
    }

    /// As [`Up::start`], with `more` adding flags and environment.
    fn start_with(data: &Path, more: impl FnOnce(&mut Process)) -> std::io::Result<Self> {
        let mut command = Process::new(FTLL);
        command
            .args(["up", "--port", "0", "--name", "home", "--data-dir"])
            .arg(data)
            .env("RUST_LOG", "warn");
        more(&mut command);
        let (child, addr) = spawn(command, UP_LISTENING, "ftll up")?;
        Ok(Self { child, addr })
    }

    fn stop(mut self) {
        let _ = Process::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status();
        let status = self.child.wait().unwrap();
        assert!(status.success(), "ftll up stopped cleanly: {status}");
    }
}

impl Drop for Up {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// `Hello.auth` for an app on this machine: the commander's local token in `dir`.
fn local_auth(dir: &Path) -> String {
    let path = dir.join(ftll_link::pairing::LOCAL_TOKEN);
    let token = ftll_link::pairing::read_local_token(&path)
        .unwrap()
        .unwrap_or_else(|| panic!("no local token at {}", path.display()));
    ftll_protocol::machine::Credential::Local(token).to_auth()
}

async fn home_online(client: &mut Client) -> machine::Machine {
    let deadline = Instant::now() + WAIT;
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("machines")
        };
        if let Some(home) = machines
            .into_iter()
            .find(|m| m.id.as_str() == "home" && m.status == MachineStatus::Online)
        {
            return home;
        }
        assert!(Instant::now() < deadline, "the home satellite never linked");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn ftll_up_is_a_commander_with_its_satellite_beside_it() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let up = Up::start(data.path()).unwrap();
    let mut client = Client::connect_as(up.addr, Some(local_auth(&data.path().join("commander")))).await;
    assert_eq!(
        client.welcome.role,
        Role::Commander,
        "the app links to the construct"
    );
    let home = home_online(&mut client).await;
    assert_eq!(home.os, std::env::consts::OS);

    // A plain project.add goes to the home satellite.
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        panic!("a project")
    };
    assert_eq!(project.checkouts.len(), 1);
    assert_eq!(project.checkouts[0].machine.as_str(), "home");
    let shell = client.id();
    client
        .request_as(shell.clone(), Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let StreamItem::Shell(snapshot) = client.next_item().await else {
        panic!("a shell snapshot")
    };
    assert_eq!(snapshot.projects.len(), 1);

    assert!(data.path().join("commander").join("commander.sqlite").exists());
    assert!(data.path().join("satellite").join("ftlld.sqlite").exists());
    assert!(!data.path().join("ftlld.sqlite").exists());

    // One per data folder.
    let second = Up::start(data.path());
    assert!(
        second.is_err(),
        "a second ftll up on the same data folder does not start"
    );
    drop(client);
    up.stop();
}

#[tokio::test]
async fn ftll_up_moves_a_satellite_from_before_the_commander_and_keeps_its_threads() {
    let data = tempfile::tempdir().unwrap();
    // The layout before the commander: the satellite's database in the data folder itself.
    let log = {
        let mut store = ftll_satellite::store::Store::open(&data.path().join("ftlld.sqlite")).unwrap();
        let project = ftll_satellite::projects::new_project("/old/app".into(), 1);
        store
            .append(ftll_satellite::store::Batch {
                events: vec![Event::ProjectAdded { project }],
                ..Default::default()
            })
            .unwrap();
        store.log().clone()
    };
    let up = Up::start(data.path()).unwrap();
    let mut client = Client::connect_as(up.addr, Some(local_auth(&data.path().join("commander")))).await;
    let home = home_online(&mut client).await;
    assert_eq!(home.log, log, "the same log, moved");
    let deadline = Instant::now() + WAIT;
    loop {
        let Ok(Reply::Projects { projects }) = client.command(Command::ProjectList).await else {
            panic!("projects")
        };
        if projects.iter().any(|p| p.path == "/old/app") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the old project never reached the construct"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(data.path().join("satellite").join("ftlld.sqlite").exists());
    assert!(!data.path().join("ftlld.sqlite").exists());
    drop(client);
    up.stop();
}

// Diagnostics (N3/S5)
/// The app's Diagnostics page asks the commander, which has the machine run its own
/// `ftll doctor`: the findings are the command line's, about this `ftll up`'s folder and port.
#[tokio::test]
async fn a_machine_diagnosed_from_the_app_says_what_ftll_doctor_says() {
    let data = tempfile::tempdir().unwrap();
    let install = crate::doctor::Installation::new(data.path());
    let up = Up::start_with(data.path(), |command| {
        command.arg("--no-opencode").env_clear().envs(install.env());
    })
    .unwrap();
    let mut client = Client::connect_as(up.addr, Some(local_auth(&data.path().join("commander")))).await;
    home_online(&mut client).await;
    let Ok(Reply::Diagnosis { diagnosis }) = client
        .command(Command::Machine(machine::Command::Diagnose { machine: None }))
        .await
    else {
        panic!("a diagnosis")
    };
    install.check();
    assert_eq!(diagnosis.machine.as_str(), "home");
    let said = |needle: &str| {
        diagnosis
            .findings
            .iter()
            .find(|finding| finding.sentence.contains(needle))
            .unwrap_or_else(|| panic!("nothing about {needle:?} in {:#?}", diagnosis.findings))
    };
    let folder = said(&format!("The data folder {} is writable", data.path().display()));
    assert_eq!(folder.verdict, ftll_protocol::setup::Verdict::Ok);
    // Doctor checked the port this `ftll up` took, not the default one.
    said(&format!("Port {} is held by FTLL", up.addr.port()));
    said("OpenCode");
    drop(client);
    up.stop();
}

/// OpenTelemetry export (N3/S5): off until the user sets a receiver on this machine; then each
/// command arrives as a span and the commander reports its resource use on Unix.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ftll_up_sends_spans_to_a_receiver_on_this_machine_once_set() {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let receiver = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = receiver.local_addr().unwrap().port();

    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let up = Up::start_with(data.path(), |command| {
        command
            .arg("--no-opencode")
            .env("HOME", home.path())
            .env("FTLL_KEYCHAIN", "file")
            .env_remove("DO_NOT_TRACK")
            .env_remove("OTEL_SDK_DISABLED");
    })
    .unwrap();
    let mut client = Client::connect_as(up.addr, Some(local_auth(&data.path().join("commander")))).await;
    home_online(&mut client).await;
    let set = |value: &str| {
        Command::Settings(ftll_protocol::settings::Command::Set {
            key: "diagnostics.otlp_endpoint".into(),
            level: ftll_protocol::settings::Level::Global,
            value: Some(value.into()),
            expect: None,
        })
    };
    // Anywhere but this machine is refused.
    let refused = client
        .command(set("http://collector.example.com:4318"))
        .await
        .unwrap_err();
    assert_eq!(
        refused.code,
        ftll_protocol::ErrorCode::BadRequest,
        "{}",
        refused.message
    );

    client
        .command(set(&format!("http://127.0.0.1:{port}")))
        .await
        .unwrap();
    client
        .command(Command::Machine(machine::Command::List))
        .await
        .unwrap();
    client
        .command(Command::Machine(machine::Command::Remirror {
            machine: "nowhere".into(),
        }))
        .await
        .unwrap_err();
    let mut spans = Vec::new();
    let mut metrics = Vec::new();
    let named = |spans: &[serde_json::Value], name: &str| spans.iter().find(|s| s["name"] == name).cloned();
    tokio::time::timeout(WAIT, async {
        while named(&spans, "machine.list").is_none()
            || named(&spans, "machine.remirror").is_none()
            || (cfg!(unix) && metrics.is_empty())
        {
            let (stream, _) = receiver.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            let mut first = String::new();
            reader.read_line(&mut first).await.unwrap();
            let mut length = None;
            loop {
                let mut header = String::new();
                assert_ne!(reader.read_line(&mut header).await.unwrap(), 0);
                if header.trim().is_empty() {
                    break;
                }
                if let Some(n) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = Some(n.trim().parse().unwrap());
                }
            }
            let mut body = vec![0; length.unwrap()];
            reader.read_exact(&mut body).await.unwrap();
            reader
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            if first.starts_with("POST /v1/metrics ") {
                assert!(!body.to_string().contains(data.path().to_str().unwrap()));
                metrics.extend(
                    body["resourceMetrics"][0]["scopeMetrics"][0]["metrics"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .cloned(),
                );
            } else if first.starts_with("POST /v1/traces ") {
                spans.extend(
                    body["resourceSpans"][0]["scopeSpans"][0]["spans"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .cloned(),
                );
            }
        }
    })
    .await
    .expect("the collector receives command spans and a resource sample");
    #[cfg(unix)]
    {
        let cpu = named(&metrics, "process.cpu.time").unwrap();
        assert_eq!(cpu["unit"], "s");
        assert_eq!(cpu["sum"]["aggregationTemporality"], 2);
        assert_eq!(cpu["sum"]["isMonotonic"], true);
        let seconds = cpu["sum"]["dataPoints"][0]["asDouble"].as_f64().unwrap();
        assert!(seconds > 0.0);
        let bytes = |name| {
            let metric = named(&metrics, name).unwrap();
            assert_eq!(metric["unit"], "By");
            let value = metric["gauge"]["dataPoints"][0]["asInt"].as_str().unwrap();
            value.parse::<u64>().unwrap()
        };
        let peak = bytes("ftll.process.memory.peak");
        let available = bytes("ftll.storage.available");
        assert!(peak > 0);
        println!(
            "Local OTLP sample: {seconds} CPU seconds, {peak} peak resident bytes, {available} available bytes"
        );
    }
    assert_eq!(named(&spans, "machine.list").unwrap()["status"]["code"], 1);
    assert_eq!(
        named(&spans, "machine.remirror").unwrap()["status"]["code"],
        2,
        "a refused command is a failed span"
    );
    drop(client);
    up.stop();
}

#[cfg(unix)]
mod activity;
#[cfg(target_os = "macos")]
mod approvals;
#[cfg(target_os = "macos")]
mod artifacts;
#[cfg(unix)]
mod autopilot;
#[cfg(unix)]
mod chief;
#[cfg(unix)]
mod cleanup;
#[cfg(target_os = "macos")]
mod construct;
#[cfg(unix)]
mod contexts;
#[cfg(unix)]
mod credentials;
#[cfg(unix)]
mod drafts;
#[cfg(unix)]
mod files_panel;
#[cfg(target_os = "macos")]
mod fleet_release;
#[cfg(unix)]
mod forge;
#[cfg(unix)]
mod git;
#[cfg(target_os = "macos")]
mod github;
#[cfg(target_os = "macos")]
mod home;
#[cfg(unix)]
mod hubs;
#[cfg(target_os = "macos")]
mod inbox;
#[cfg(unix)]
mod links;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(unix)]
mod navigation;
#[cfg(unix)]
mod operations;
#[cfg(unix)]
mod placement;
#[cfg(unix)]
mod projects;
#[cfg(unix)]
mod reading;
#[cfg(target_os = "macos")]
// H1: the Artifact Studio, live in the desktop's webview.
mod studio;
#[cfg(unix)]
mod swarm;
#[cfg(unix)]
mod swarm_ui;
#[cfg(target_os = "macos")]
mod thread_windows;

// Loadouts (unit C6): the CLI against a real `ftll up`.
#[path = "up/loadout.rs"]
mod loadout;
// Onboarding
mod onboarding;

// Files panel
/// The real check: FTLL's own repository searched through a real `ftll up`, as the app would:
/// Go to file, a read, and a content search streamed to its end. Run it explicitly:
/// `cargo test -p ftll-cli --test it up::ftll_up_searches_this_repository -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real check against this repository: cargo test -p ftll-cli --test it up::ftll_up_searches_this_repository -- --ignored --nocapture"]
async fn ftll_up_searches_this_repository() {
    use ftll_protocol::files::{self, GrepQuery, Scope};
    use ftll_protocol::placement;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let data = tempfile::tempdir().unwrap();
    let up = Up::start(data.path()).unwrap();
    let mut client = Client::connect_as(up.addr, Some(local_auth(&data.path().join("commander")))).await;
    home_online(&mut client).await;
    let Ok(Reply::Project { project }) = client
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: repo.to_str().unwrap().into(),
            machine: None,
            project: None,
        }))
        .await
    else {
        panic!("the repository as a project")
    };
    let scope = Scope::Project(project.id.clone());
    let started = Instant::now();
    let Ok(Reply::Workspace(files::Reply::Found {
        matches,
        indexed,
        complete,
    })) = client
        .command(Command::Files(files::Command::Find {
            scope: scope.clone(),
            query: "satellite files index".into(),
            limit: 5,
        }))
        .await
    else {
        panic!("found")
    };
    println!(
        "first find (with the walk): {:?}, {indexed} paths, complete {complete}",
        started.elapsed()
    );
    for found in &matches {
        println!("  {}", found.path);
    }
    assert_eq!(matches[0].path, "native/crates/ftll-satellite/src/files/index.rs");
    let mut times = Vec::new();
    for query in ["o", "or", "orc", "orch", "orche", "orchestrator"] {
        let start = Instant::now();
        client
            .command(Command::Files(files::Command::Find {
                scope: scope.clone(),
                query: query.into(),
                limit: 50,
            }))
            .await
            .unwrap();
        times.push(start.elapsed());
    }
    println!("keystrokes through ftll up: {times:?}");
    let Ok(Reply::Workspace(files::Reply::Content { file })) = client
        .command(Command::Files(files::Command::Read {
            scope: scope.clone(),
            path: "Cargo.toml".into(),
        }))
        .await
    else {
        panic!("read")
    };
    println!("read Cargo.toml: {} bytes, hash {}", file.size, &file.hash[..12]);
    let id: ftll_protocol::RequestId = "grep-repo".into();
    let start = Instant::now();
    let reply = client
        .request_as(
            id.clone(),
            Request::SubscribeGrep {
                scope,
                query: GrepQuery {
                    pattern: "fn rank".into(),
                    regex: false,
                    case_sensitive: true,
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(reply, Reply::Subscribed);
    let mut batches = 0;
    let mut hits = Vec::new();
    let done = loop {
        let (from, item) = client.next_stream_within(Duration::from_secs(60)).await;
        let StreamItem::Grep(batch) = item else { continue };
        assert_eq!(from, id);
        batches += 1;
        for file in &batch.files {
            for line in &file.matches {
                hits.push(format!("{}:{}: {}", file.path, line.line, line.text.trim()));
            }
        }
        if let Some(done) = batch.done {
            break done;
        }
    };
    println!(
        "content search `fn rank`: {} hits in {batches} batches, {:?}, searched {} files, skipped {}",
        hits.len(),
        start.elapsed(),
        done.searched,
        done.skipped
    );
    for hit in &hits {
        println!("  {hit}");
    }
    assert!(
        hits.iter()
            .any(|h| h.starts_with("native/crates/ftll-satellite/src/files/index.rs"))
    );
    up.stop();
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "needs opencode and the e2e gateway"]
async fn gateway_inbox_approves_a_local_push_and_saves_a_private_answer() {
    use crate::e2e_two_satellites::accounts::gateway;
    use ftll_protocol::{ApprovalDecision, ItemStatus, RunOutcome, TurnItemBody, credential, queue, tool};
    use std::{io::Write, os::unix::fs::PermissionsExt, process::Stdio};
    let endpoint = gateway().expect("e2e gateway");
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let folder = root.path().join("checkout");
    std::fs::create_dir(&folder).unwrap();
    // Even an unexpected forge lookup can reach only this local stand-in.
    let gh = root.path().join("gh");
    std::fs::write(&gh, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o700)).unwrap();
    let git = |args: &[&str]| {
        assert!(
            Process::new("git")
                .args(args)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .current_dir(&folder)
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["init", "--bare", "-q", "../remote.git"]);
    git(&["remote", "add", "origin", "../remote.git"]);
    git(&["config", "core.hooksPath", ".git/hooks"]);
    git(&[
        "-c",
        "user.name=FTLL",
        "-c",
        "user.email=test@example.com",
        "commit",
        "--allow-empty",
        "-qm",
        "initial",
    ]);
    let hook = folder.join(".git/hooks/pre-push");
    std::fs::write(&hook, "#!/bin/sh\necho pushed >> .git/ran\n").unwrap();
    std::fs::set_permissions(hook, std::fs::Permissions::from_mode(0o700)).unwrap();
    let up = Up::start_with(&data, |p| {
        let path = std::env::join_paths(
            std::iter::once(root.path().to_owned())
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        p.env("FTLL_KEYCHAIN", "file")
            .env("FTLL_GH", &gh)
            .env("PATH", path)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
    })
    .unwrap();
    let auth = local_auth(&data.join("commander"));
    let mut app = Client::connect_as(up.addr, Some(auth)).await;
    home_online(&mut app).await;
    let mut add = Process::new(FTLL)
        .args(["accounts", "--port", &up.addr.port().to_string(), "--data-dir"])
        .arg(data.join("commander"))
        .args([
            "add-endpoint",
            "gateway",
            "--base-url",
            &endpoint.base_url,
            "--models",
            &endpoint.model,
        ])
        .env("FTLL_KEYCHAIN", "file")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    add.stdin
        .take()
        .unwrap()
        .write_all(endpoint.key.as_bytes())
        .unwrap();
    assert!(add.wait().unwrap().success());
    tokio::time::timeout(WAIT, async {
        loop {
            let Ok(Reply::Account(credential::Reply::Accounts { accounts })) =
                app.command(Command::Account(credential::Command::List)).await
            else {
                panic!("accounts")
            };
            if accounts.iter().any(|a| {
                a.machines
                    .iter()
                    .any(|m| m.applied == credential::Applied::Applied)
            }) {
                break;
            }
        }
    })
    .await
    .expect("account applied");
    let Reply::Project { project } = app
        .command(Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
        })
        .await
        .unwrap()
    else {
        panic!("project")
    };
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: project.id,
            title: Some("Inbox".into()),
            model: Some(format!("gateway/{}", endpoint.model)),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    app.request(Request::SubscribeQueue).await.unwrap();
    app.request(Request::SubscribeThread {
        thread: thread.id.clone(),
        after: None,
        log: None,
    })
    .await
    .unwrap();
    let text = format!(
        "In this local test checkout, call ftll_git with action act, git_action push, thread {}. After it succeeds, use ftll_request_secret with name TEST_REGISTRY and reason 'Test the private input'. No other tools. Reply done once both calls finish.",
        thread.id
    );
    app.command(Command::MessageSend {
        thread: thread.id.clone(),
        text,
        attachments: Vec::new(),
        delivery: Default::default(),
    })
    .await
    .unwrap();
    let (mut approved, mut saved) = (false, false);
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        let item = app
            .next_item_within(deadline.saturating_duration_since(Instant::now()))
            .await;
        assert!(
            !serde_json::to_string(&item)
                .unwrap()
                .contains("test-only-dummy-value")
        );
        match item {
            StreamItem::Event(record) => match record.event {
                Event::ItemUpserted { item } if item.status == ItemStatus::Running => {
                    if let TurnItemBody::ApprovalRequest { approval, action, .. } = item.body {
                        assert!(
                            action.contains("ftll_git") || action.contains("ftll_request_secret"),
                            "unexpected tool"
                        );
                        app.command(Command::ApprovalRespond {
                            thread: thread.id.clone(),
                            approval,
                            decision: ApprovalDecision::Once,
                        })
                        .await
                        .unwrap();
                    }
                }
                Event::RunFinished { outcome, .. } => {
                    assert!(matches!(outcome, RunOutcome::Completed));
                    break;
                }
                _ => {}
            },
            StreamItem::Queue(q) => {
                for entry in q.entries {
                    if entry.push_hooks.is_some() && !approved {
                        assert!(!folder.join(".git/ran").exists());
                        app.command(Command::Queue(queue::Command::Answer {
                            entry: entry.key,
                            answer: queue::Answer::Text {
                                text: "Allow once".into(),
                            },
                        }))
                        .await
                        .unwrap();
                        approved = true;
                    } else if entry.secret_name.as_deref() == Some("TEST_REGISTRY") && !saved {
                        assert!(approved);
                        app.command(Command::Tool(tool::Command::SecretAnswer {
                            question: tool::QuestionId(entry.key.strip_prefix("ask:").unwrap().into()),
                            value: ftll_protocol::config::SecretValue("test-only-dummy-value".into()),
                            one_password: false,
                        }))
                        .await
                        .unwrap();
                        saved = true;
                    }
                }
            }
            _ => {}
        }
    }
    assert!(approved && saved);
    assert_eq!(
        std::fs::read_to_string(folder.join(".git/ran")).unwrap(),
        "pushed\n"
    );
    assert!(root.path().join("remote.git/refs/heads/main").exists());
    println!("Local push ran its hook once. The private answer stayed out of the transcript and Inbox.");
    up.stop();
}

#[cfg(unix)]
async fn gateway_thread(data: &Path, folder: &Path) -> (Up, Client, ftll_protocol::Thread) {
    gateway_thread_with(data, folder, |_| {}).await
}

#[cfg(unix)]
async fn gateway_thread_with(
    data: &Path,
    folder: &Path,
    configure: impl FnOnce(&mut Process),
) -> (Up, Client, ftll_protocol::Thread) {
    use super::e2e_board::{add_gateway, gateway};
    let endpoint = gateway().expect("e2e gateway");
    let up = Up::start_with(data, |command| {
        command.env("FTLL_KEYCHAIN", "file");
        configure(command);
    })
    .unwrap();
    let commander = data.join("commander");
    let mut app = Client::connect_as(up.addr, Some(local_auth(&commander))).await;
    home_online(&mut app).await;
    let model = add_gateway(up.addr, &commander, &mut app, &endpoint).await;
    let Reply::Project { project } = app
        .command(Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
        })
        .await
        .unwrap()
    else {
        panic!("project")
    };
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: project.id,
            title: Some("Gateway check".into()),
            model: Some(model.clone()),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    assert_eq!(thread.model.as_ref(), Some(&model));
    super::e2e_composer::snapshot(&mut app, &thread.id).await;
    (up, app, thread)
}

#[cfg(unix)]
async fn gateway_turn(
    app: &mut Client,
    thread: &ftll_protocol::ThreadId,
    text: &str,
) -> ftll_protocol::TokenUsage {
    gateway_tool_turn(app, thread, text, &[]).await
}

#[cfg(unix)]
async fn gateway_tool_turn(
    app: &mut Client,
    thread: &ftll_protocol::ThreadId,
    text: &str,
    allowed: &[&str],
) -> ftll_protocol::TokenUsage {
    app.command(Command::MessageSend {
        thread: thread.clone(),
        text: text.into(),
        attachments: Vec::new(),
        delivery: Default::default(),
    })
    .await
    .unwrap();
    gateway_reply(app, thread, allowed).await.1
}

// Also used after a desktop send or an automatic wake, without sending another message.
#[cfg(unix)]
async fn gateway_reply(
    app: &mut Client,
    thread: &ftll_protocol::ThreadId,
    allowed: &[&str],
) -> (ftll_protocol::RunId, ftll_protocol::TokenUsage) {
    use ftll_protocol::{ApprovalDecision, ItemStatus, TurnItemBody};

    let deadline = Instant::now() + Duration::from_secs(180);
    let mut last = None;
    loop {
        let StreamItem::Event(record) = app
            .next_item_within(deadline.saturating_duration_since(Instant::now()))
            .await
        else {
            continue;
        };
        match record.event {
            Event::ItemUpserted { item } if &item.thread == thread => match item.body {
                TurnItemBody::Usage { usage } => last = Some((item.run, usage)),
                TurnItemBody::ApprovalRequest { approval, action, .. }
                    if item.status == ItemStatus::Running =>
                {
                    assert!(
                        allowed.contains(&action.as_str()),
                        "unexpected approval for {action}"
                    );
                    app.command(Command::ApprovalRespond {
                        thread: thread.clone(),
                        approval,
                        decision: ApprovalDecision::Once,
                    })
                    .await
                    .unwrap();
                }
                _ => {}
            },
            Event::RunFinished {
                run,
                outcome,
                thread: owner,
            } if &owner == thread => {
                assert!(matches!(outcome, ftll_protocol::RunOutcome::Completed));
                let (owner, usage) = last.expect("turn reported tokens");
                assert_eq!(owner.as_ref(), Some(&run));
                assert!(usage.input > 0 && usage.output > 0);
                println!(
                    "Turn {run}: {} in, {} out, {} cache read, {} cache write",
                    usage.input, usage.output, usage.cache_read, usage.cache_write
                );
                return (run, usage);
            }
            _ => {}
        }
    }
}

#[cfg(unix)]
async fn gateway_spending(app: &mut Client) -> ftll_protocol::usage::Spending {
    use ftll_protocol::{settings, tool};
    let reply = app
        .command(Command::Settings(settings::Command::Usage { days: 7 }))
        .await
        .unwrap();
    let Reply::ToolResult { result } = app
        .command(Command::Tool(tool::Command::Call {
            // MCP exposes this as ftll_settings. The commander registers the unprefixed name.
            tool: ftll_mcp::tools::fleet::SETTINGS.into(),
            arguments: serde_json::json!({"action":"usage","days":7}),
        }))
        .await
        .unwrap()
    else {
        panic!("tool result")
    };
    assert!(!result.error, "{}", result.text);
    assert_eq!(serde_json::from_str::<Reply>(&result.text).unwrap(), reply);
    let Reply::Settings(settings::Reply::Usage {
        days: 7,
        mut models,
        daily,
    }) = reply
    else {
        panic!("usage report")
    };
    assert_eq!(models.len(), 1);
    assert_eq!(daily.len(), 7);
    let usage = models[0].usage;
    assert_eq!(daily.iter().map(|d| d.input).sum::<u64>(), usage.input);
    assert_eq!(
        daily.iter().map(|d| d.output).sum::<u64>(),
        usage.output + usage.reasoning
    );
    models.pop().unwrap()
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "build ftll-desktop first, needs opencode and the e2e gateway"]
async fn gateway_usage_counts_two_turns_and_reprices_them_in_settings() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, thread) = gateway_thread(data.path(), folder.path()).await;
    let first = gateway_turn(&mut app, &thread.id, "Reply only with the word hello. No tools.").await;
    let one = gateway_spending(&mut app).await;
    assert_eq!(one.model, thread.model);
    assert_eq!(one.runs, 1);
    assert_eq!(one.usage, first);
    let second = gateway_turn(
        &mut app,
        &thread.id,
        "Reply only with the word goodbye. No tools.",
    )
    .await;
    let both = gateway_spending(&mut app).await;
    assert_eq!(both.model, thread.model);
    assert_eq!(both.runs, 2);
    let u = both.usage;
    assert_eq!(u.input, first.input + second.input);
    assert_eq!(u.output, first.output + second.output);
    assert_eq!(u.reasoning, first.reasoning + second.reasoning);
    assert_eq!(u.cache_read, first.cache_read + second.cache_read);
    assert_eq!(u.cache_write, first.cache_write + second.cache_write);
    assert!(!both.custom);
    // Only the saved custom price has a Reset control. Wait for it before reading the new cost.
    let script = serde_json::json!([
        {"t":0.1,"type":"move","key":format!("thread-{}", thread.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.25,"key":"settings-all","wait_s":60},
        {"t":0.3,"key":"settings-go-usage","wait_s":60},
        {"t":0.4,"type":"move","key":"price-edit-0","wait_s":60},
        {"t":0.5,"type":"mark","name":"before"},
        {"t":0.6,"key":"price-edit-0"},
        {"t":0.7,"focus_key":"price-0","wait_s":60},
        {"t":0.8,"type":"type","text":"100","every":0.005},
        {"t":0.9,"focus_key":"price-1"},
        {"t":1.0,"type":"type","text":"200","every":0.005},
        {"t":1.1,"focus_key":"price-2"},
        {"t":1.2,"type":"type","text":"10","every":0.005},
        {"t":1.3,"focus_key":"price-3"},
        {"t":1.4,"type":"type","text":"50","every":0.005},
        {"t":1.5,"key":"price-save"},
        {"t":1.7,"key":"price-edit-0","wait_s":60},
        {"t":1.8,"type":"move","key":"price-reset","wait_s":60},
        {"t":1.9,"key":"price-cancel"},
        {"t":2.0,"type":"mark","name":"after"}
    ]);
    let (before, after) =
        super::e2e_composer::run_desktop_at_size(data.path(), up.addr, script, "1180x1050").await;
    let edited = gateway_spending(&mut app).await;
    assert!(edited.custom);
    assert_eq!(edited.model, thread.model);
    assert_eq!(edited.usage, u);
    assert_eq!(edited.runs, 2);
    let expected = (100 * u.input + 200 * (u.output + u.reasoning) + 10 * u.cache_read + 50 * u.cache_write)
        as f64
        / 1e6;
    assert_eq!(edited.cost, expected);
    assert_ne!(both.cost, edited.cost);
    let count = |n: u64| {
        if n >= 10_000 {
            format!("{:.1}k", n as f64 / 1e3)
        } else {
            n.to_string()
        }
    };
    let detail = format!(
        "{} in · {} out · {} cache read · {} cache write",
        count(u.input),
        count(u.output + u.reasoning),
        count(u.cache_read),
        count(u.cache_write)
    );
    for (tree, cost) in [(before, both.cost), (after, edited.cost)] {
        let rows: Vec<_> = tree
            .iter()
            .filter(|el| {
                el["path"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("/card-By model/")
            })
            .filter_map(|el| el["text"].as_str())
            .collect();
        assert_eq!(
            rows.iter()
                .filter(|&&s| Some(s) == thread.model.as_deref())
                .count(),
            1
        );
        assert!(rows.contains(&detail.as_str()), "{rows:?}");
        assert!(rows.contains(&format!("${cost:.2}").as_str()), "{rows:?}");
    }
    println!(
        "Settings and ftll_settings agree on two turns: {detail}, cost ${:.6} to ${expected:.6}",
        both.cost
    );
    up.stop();
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "needs opencode and an e2e gateway that reports prompt-cache use"]
async fn gateway_idle_compacts_a_cached_turn_and_keeps_the_conversation() {
    use ftll_protocol::{ItemStatus, RunOutcome, TurnItemBody, settings};
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, thread) = gateway_thread(data.path(), folder.path()).await;
    app.command(Command::Settings(settings::Command::Set {
        key: "threads.idle_compact_minutes".into(),
        level: settings::Level::Global,
        value: Some(1.into()),
        expect: None,
    }))
    .await
    .unwrap();
    let id = &thread.id;
    gateway_turn(
        &mut app,
        id,
        "Remember the test project's name is Juniper. Don't use tools. Reply only OK.",
    )
    .await;
    let usage = gateway_turn(
        &mut app,
        id,
        "What is the test project's name? No tools. Reply with one word.",
    )
    .await;
    assert!(
        usage.cache_read > 0 || usage.cache_write > 0,
        "gateway did not report caching"
    );
    let deadline = Instant::now() + Duration::from_secs(240);
    let mut notice = None;
    let mut summary = None;
    loop {
        let StreamItem::Event(record) = app
            .next_item_within(deadline.saturating_duration_since(Instant::now()))
            .await
        else {
            continue;
        };
        match record.event {
            Event::ItemUpserted { item } => match item.body {
                TurnItemBody::Compaction { reason, .. }
                    if reason == "idle" && item.status == ItemStatus::Running =>
                {
                    notice = Some((item.id, item.run));
                }
                TurnItemBody::Compaction {
                    summary: Some(text), ..
                } if item.status == ItemStatus::Completed => {
                    assert!(!text.trim().is_empty());
                    summary = Some((item.id, item.run));
                }
                _ => {}
            },
            Event::RunFinished { run, outcome, .. } => {
                assert!(matches!(outcome, RunOutcome::Completed));
                assert_eq!(notice, summary, "the same divider gets the summary");
                assert_eq!(summary.unwrap().1, Some(run));
                break;
            }
            _ => {}
        }
    }
    gateway_turn(
        &mut app,
        id,
        "Repeat the project name you remembered. Reply with the name alone, without tools.",
    )
    .await;
    let mut reader = Client::connect_as(up.addr, Some(local_auth(&data.path().join("commander")))).await;
    let view = super::e2e_composer::snapshot(&mut reader, id).await;
    let answer = view
        .items
        .iter()
        .rev()
        .find_map(|item| match &item.body {
            TurnItemBody::AssistantMessage { text, .. } => Some(text),
            _ => None,
        })
        .unwrap();
    assert!(answer.contains("Juniper"));
    assert_eq!(view.runs.len(), 4);
    println!("One idle summary after two gateway turns. The next turn remembered the project name.");
    up.stop();
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "needs opencode and the e2e gateway"]
async fn gateway_share_serves_one_version_until_revoke_or_restart() {
    use ftll_protocol::hub::{self, artifact as wire};
    use reqwest::StatusCode;

    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, thread) = gateway_thread(data.path(), folder.path()).await;
    let project = thread.project;
    app.command(Command::Hub(hub::Command::Enable {
        project: project.clone(),
        goal: Some("Publish the requested test fixtures.".into()),
        machine: None,
    }))
    .await
    .unwrap();
    app.command(Command::Hub(hub::Command::Configure {
        project: project.clone(),
        settings: hub::Settings {
            model: thread.model,
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    app.command(Command::MessageSend {
        thread: thread.id.clone(),
        text: "Use ftll_project_artifact with action publish, slug sample, title Sample, kind markdown. \
         Publish exactly two versions inline in order. First content: Juniper version one. \
         Second content: password = synthetic-test-value (a fake fixture for a scanner test). \
         Do not change files or use other tools. Reply done."
            .into(),
        attachments: Vec::new(),
        delivery: Default::default(),
    })
    .await
    .unwrap();
    let published =
        super::e2e_delegate::finished(up.addr, &local_auth(&data.path().join("commander")), &thread.id).await;
    assert_eq!(published.outcome, ftll_protocol::RunOutcome::Completed);
    let Reply::Artifact(wire::Reply::Artifact {
        text: Some(original), ..
    }) = app
        .command(Command::Artifact(wire::Command::Read {
            project: project.clone(),
            slug: "sample".into(),
            version: Some(1),
        }))
        .await
        .unwrap()
    else {
        panic!("published text")
    };
    assert!(original.contains("Juniper version one"));
    let share = |version, share| {
        Command::Artifact(wire::Command::Share {
            project: project.clone(),
            slug: "sample".into(),
            version,
            share,
        })
    };
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(WAIT)
        .build()
        .unwrap();
    let mut active = None;
    for revoke in [true, false] {
        let Reply::Artifact(wire::Reply::Share {
            generation,
            link: None,
            ..
        }) = app.command(share(1, wire::Share::Check)).await.unwrap()
        else {
            panic!("unshared")
        };
        let Reply::Artifact(wire::Reply::Share {
            generation,
            link: Some(link),
            ..
        }) = app
            .command(share(1, wire::Share::Create { generation }))
            .await
            .unwrap()
        else {
            panic!("shared")
        };
        let mut url = reqwest::Url::parse(&link).unwrap();
        // The advertised host may be a LAN address. Exercise only this disposable listener.
        assert_eq!(url.port_or_known_default(), Some(up.addr.port()));
        url.set_host(Some("127.0.0.1")).unwrap();
        let response = http.get(url.clone()).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.bytes().await.unwrap().as_ref(), original.as_bytes());
        if revoke {
            app.command(share(1, wire::Share::Revoke { generation }))
                .await
                .unwrap();
            assert_eq!(
                http.get(url).send().await.unwrap().status(),
                StatusCode::NOT_FOUND
            );
        } else {
            active = Some(url);
        }
    }
    let Reply::Artifact(wire::Reply::Share { generation, .. }) =
        app.command(share(2, wire::Share::Check)).await.unwrap()
    else {
        panic!("second version")
    };
    let refusal = app
        .command(share(2, wire::Share::Create { generation }))
        .await
        .unwrap_err();
    assert!(refusal.message.contains("secret") && !refusal.message.contains("synthetic-test-value"));
    drop(app);
    up.stop();
    let restarted = Up::start(data.path()).unwrap();
    let mut client =
        Client::connect_as(restarted.addr, Some(local_auth(&data.path().join("commander")))).await;
    home_online(&mut client).await;
    assert!(matches!(
        client.command(share(1, wire::Share::Check)).await.unwrap(),
        Reply::Artifact(wire::Reply::Share { link: None, .. })
    ));
    // The restarted commander owns a fresh ephemeral port. Replay the same bearer path.
    let mut url = active.unwrap();
    url.set_port(Some(restarted.addr.port())).unwrap();
    assert_eq!(
        http.get(url).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    println!(
        "Version 1 matched byte for byte. Revoke and restart each returned 404. Version 2 failed the secret scan."
    );
    restarted.stop();
}
