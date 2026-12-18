use std::path::Path;
use std::process::{Child, Command as Process};
use std::time::{Duration, Instant};

use ftll_protocol::{
    ApprovalDecision, Command, Event, ItemStatus, Reply, Request, RunOutcome, StreamItem, Thread, ThreadId,
    TurnItemBody,
};
use ftll_testkit::Client;
use ftll_testkit::fleet::{LISTENING, spawn};
use tokio::io::AsyncReadExt;

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
pub(super) const MODEL: &str = "opencode/big-pickle";
const MODEL_WAIT: Duration = Duration::from_secs(240);

pub(super) fn free_tier_spent(outcome: &RunOutcome) -> bool {
    matches!(outcome, RunOutcome::Failed { message } if message.contains("Free usage limit") || message.contains("FreeUsageLimit"))
}

/// A child process, stopped with SIGTERM (so a satellite stops its `opencode serve`) when dropped.
pub(super) struct Stopping(pub(super) Child);

impl Drop for Stopping {
    fn drop(&mut self) {
        if let Ok(None) = self.0.try_wait() {
            let _ = Process::new("kill")
                .args(["-TERM", &self.0.id().to_string()])
                .status();
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                if let Ok(Some(_)) = self.0.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(super) fn satellite(root: &Path, name: &str, commander: std::net::SocketAddr) -> Stopping {
    let mut command = Process::new(FTLL);
    command
        .args(["satellite", "--port", "0", "--name", name, "--commander"])
        .arg(commander.to_string())
        .arg("--data-dir")
        .arg(root.join(name))
        .env("RUST_LOG", "warn,ftll_satellite::mcp=debug");
    // The Autopilot rehearsal maps GitHub to a local bare repo on the Construct alone.
    if std::env::var_os("FTLL_AP_TEST").is_some() {
        command.env("GIT_CONFIG_GLOBAL", "/dev/null");
    }
    let (child, _) = spawn(command, LISTENING, name).expect("the satellite starts");
    Stopping(child)
}

pub(super) fn local_auth(dir: &Path) -> String {
    let path = dir.join(ftll_link::pairing::LOCAL_TOKEN);
    let token = ftll_link::pairing::read_local_token(&path)
        .unwrap()
        .unwrap_or_else(|| panic!("no local token at {}", path.display()));
    ftll_protocol::machine::Credential::Local(token).to_auth()
}

pub(super) async fn command(client: &mut Client, command: Command) -> Reply {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        match client.command(command.clone()).await {
            Ok(reply) => return reply,
            Err(error) if Instant::now() < deadline => {
                println!("  retrying {command:?}: {error}");
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(error) => panic!("{command:?} failed: {error}"),
        }
    }
}

/// Every thread the commander serves, from a fresh shell snapshot.
pub(super) async fn threads(addr: std::net::SocketAddr, auth: &str) -> Vec<Thread> {
    let mut client = Client::connect_as(addr, Some(auth.to_owned())).await;
    client
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    loop {
        if let StreamItem::Shell(shell) = client.next_item_within(Duration::from_secs(10)).await {
            return shell.threads;
        }
    }
}

/// A new thread asks before tools run, `ftll_thread` included: approves a request once, as a
/// person would.
async fn approve(client: &mut Client, thread: &ThreadId, approval: &ftll_protocol::ApprovalId, action: &str) {
    println!("  {thread}: approving {approval} ({action})");
    let reply = command(
        client,
        Command::ApprovalRespond {
            thread: thread.clone(),
            approval: approval.clone(),
            decision: ApprovalDecision::Once,
        },
    )
    .await;
    assert_eq!(reply, Reply::Accepted);
}

/// How a thread's run went.
pub(super) struct Finished {
    pub(super) outcome: RunOutcome,
    /// Its last assistant message.
    pub(super) said: String,
}

/// Follows `thread` until its run finishes.
pub(super) async fn finished(addr: std::net::SocketAddr, auth: &str, thread: &ThreadId) -> Finished {
    let mut watcher = Client::connect_as(addr, Some(auth.to_owned())).await;
    watcher
        .request(Request::SubscribeThread {
            thread: thread.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    let mut last = String::new();
    let mut running = false;
    let deadline = Instant::now() + MODEL_WAIT;
    loop {
        assert!(Instant::now() < deadline, "thread {thread} never finished a run");
        let left = deadline.saturating_duration_since(Instant::now());
        match watcher.next_item_within(left).await {
            StreamItem::Thread(snapshot) => {
                for item in &snapshot.items {
                    match &item.body {
                        TurnItemBody::AssistantMessage { text, .. } => last = text.clone(),
                        TurnItemBody::ApprovalRequest { approval, action, .. }
                            if item.status == ItemStatus::Running =>
                        {
                            approve(&mut watcher, thread, approval, action).await;
                        }
                        _ => {}
                    }
                }
                let ended = snapshot.runs.iter().rev().find(|run| run.ended_at.is_some());
                running = snapshot.runs.iter().any(|run| run.ended_at.is_none());
                if !running && let Some(run) = ended {
                    let outcome = match run.status {
                        ftll_protocol::RunStatus::Completed => RunOutcome::Completed,
                        status => RunOutcome::Failed {
                            message: format!("{status:?}"),
                        },
                    };
                    return Finished { outcome, said: last };
                }
            }
            StreamItem::Event(record) => match record.event {
                Event::RunStarted { .. } => running = true,
                Event::ItemUpserted { item } => match item.body {
                    TurnItemBody::AssistantMessage { text, .. } => last = text,
                    // A new thread asks before tools run, `ftll_thread` included: approve each
                    // request once, as a person would.
                    TurnItemBody::ApprovalRequest { approval, action, .. }
                        if item.status == ItemStatus::Running =>
                    {
                        approve(&mut watcher, thread, &approval, &action).await;
                    }
                    _ => {}
                },
                Event::ItemTextAppended { text, .. } => last.push_str(&text),
                Event::RunFinished { outcome, .. } if running => {
                    return Finished { outcome, said: last };
                }
                _ => {}
            },
            _ => {}
        }
    }
}

pub(super) async fn read_request(stream: &mut tokio::net::TcpStream) -> Option<(String, Vec<u8>)> {
    read_http_request(stream)
        .await
        .map(|(_, path, body)| (path, body))
}

pub(super) async fn read_http_request(
    stream: &mut tokio::net::TcpStream,
) -> Option<(String, String, Vec<u8>)> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 8192];
    let end = loop {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..n]);
        if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let head = String::from_utf8_lossy(&buffer[..end]).to_string();
    let path = head.split_whitespace().nth(1)?.to_owned();
    let length: usize = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse().ok())?
        })
        .unwrap_or(0);
    while buffer.len() < end + length {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..n]);
    }
    Some((
        head.split_whitespace().next()?.to_owned(),
        path,
        buffer[end..].to_vec(),
    ))
}
