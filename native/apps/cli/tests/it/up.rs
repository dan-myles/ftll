use std::path::Path;
use std::process::{Child, Command as Process};
use std::time::{Duration, Instant};

use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::{Command, Event, Reply, StreamItem};
use ftll_testkit::Client;
use ftll_testkit::fleet::{UP_LISTENING, spawn};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);

struct Up {
    child: Child,
    addr: std::net::SocketAddr,
}

impl Up {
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

#[cfg(unix)]
mod activity;
#[cfg(target_os = "macos")]
mod approvals;
#[cfg(unix)]
mod autopilot;
#[cfg(target_os = "macos")]
mod construct;
#[cfg(unix)]
mod credentials;
#[cfg(unix)]
mod drafts;
#[cfg(unix)]
mod forge;
#[cfg(unix)]
mod git;
#[cfg(target_os = "macos")]
mod github;
#[cfg(unix)]
mod hubs;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(unix)]
mod navigation;
#[cfg(unix)]
mod operations;
#[cfg(unix)]
mod placement;
#[cfg(unix)]
mod reading;
#[cfg(target_os = "macos")]
// H1: the Artifact Studio, live in the desktop's webview.
mod studio;
#[cfg(unix)]
mod swarm_ui;
#[cfg(target_os = "macos")]
mod thread_windows;

// Onboarding
mod onboarding;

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
