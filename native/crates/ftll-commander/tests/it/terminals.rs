//! Terminals through the commander: an app linked only to the commander starts a terminal on the
//! machine that owns the thread, types into it over the relayed lane, sees its output, resizes,
//! lists and closes it; and the real `ftll-client` re-attaches through the commander after its
//! link drops.
#![cfg(unix)]

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_client::{Client as App, ClientConfig, TerminalEvent, TerminalSpec};
use ftll_commander::Commander;
use ftll_link::Lane;
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::placement::{self, Place};
use ftll_protocol::terminal::{Decoder, Frame, Open, Size, TerminalId};
use ftll_protocol::{Command, MachineId, Reply, Request, ThreadId};
use ftll_satellite::terminal::{Config, Shell};
use ftll_satellite::uplink::Target;
use ftll_testkit::{Client, Daemon};

const WAIT: Duration = Duration::from_secs(60);

async fn commander(dir: &Path) -> (Arc<Commander>, SocketAddr) {
    let commander = Commander::open_with(dir, "hq", None).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn({
        let commander = commander.clone();
        async move {
            let _ = commander.serve(listener).await;
        }
    });
    (commander, addr)
}

async fn online(commander: &Commander, id: &str) {
    let deadline = Instant::now() + WAIT;
    loop {
        let status = commander
            .read(|core| core.machines())
            .await
            .into_iter()
            .find(|m| m.id.as_str() == id)
            .map(|m| m.status);
        if status == Some(MachineStatus::Online) {
            return;
        }
        assert!(Instant::now() < deadline, "{id} never came online");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A TCP proxy in front of the commander whose connections the test can cut.
struct Proxy {
    addr: SocketAddr,
    pipes: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}

impl Proxy {
    async fn start(to: SocketAddr) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let pipes: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> = Arc::default();
        let kept = pipes.clone();
        tokio::spawn(async move {
            while let Ok((mut inbound, _)) = listener.accept().await {
                let Ok(mut outbound) = tokio::net::TcpStream::connect(to).await else {
                    continue;
                };
                kept.lock().unwrap().push(tokio::spawn(async move {
                    let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
                }));
            }
        });
        Self { addr, pipes }
    }

    fn cut(&self) {
        for pipe in self.pipes.lock().unwrap().drain(..) {
            pipe.abort();
        }
    }
}

struct Fleet {
    commander: Arc<Commander>,
    addr: SocketAddr,
    satellites: Vec<Daemon>,
    thread: ThreadId,
    _root: tempfile::TempDir,
}

/// A commander, two satellites running `/bin/sh` terminals, and a thread placed on the second.
async fn fleet() -> Fleet {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr) = commander(&root.path().join("commander")).await;
    let mut satellites = Vec::new();
    for name in ["sat-1", "sat-2"] {
        let data = root.path().join(name);
        std::fs::create_dir_all(&data).unwrap();
        let mut daemon = Daemon::start(&data).await;
        daemon.orchestrator.terminals.configure(Config {
            shell: Shell::Program(vec!["/bin/sh".into()]),
            ..Config::default()
        });
        let target = Target {
            addr: addr.to_string(),
            pin: None,
            auth: Some(commander.trust().local_credential()),
            iroh: None,
        };
        daemon.dial_commander(name, target, Duration::from_millis(50));
        online(&commander, name).await;
        satellites.push(daemon);
    }
    let folder = root.path().join("app");
    std::fs::create_dir_all(&folder).unwrap();
    let mut app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    let Ok(Reply::Project { project }) = app
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: folder.canonicalize().unwrap().to_str().unwrap().into(),
            machine: Some("sat-2".into()),
            project: None,
        }))
        .await
    else {
        panic!("a project")
    };
    let Ok(Reply::Thread { thread }) = app
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
            on: Place::Machine {
                machine: MachineId::from("sat-2"),
            },
        }))
        .await
    else {
        panic!("a thread")
    };
    Fleet {
        commander,
        addr,
        satellites,
        thread: thread.id,
        _root: root,
    }
}

async fn read_until(lane: &mut Lane, decoder: &mut Decoder, text: &mut String, needle: &str) {
    let deadline = Instant::now() + WAIT;
    while !text.contains(needle) {
        let left = deadline.saturating_duration_since(Instant::now());
        let chunk = tokio::time::timeout(left, lane.recv())
            .await
            .unwrap_or_else(|_| panic!("waiting for {needle:?}; have {text:?}"))
            .unwrap()
            .expect("the lane stays open");
        decoder.push(&chunk);
        while let Some(frame) = decoder.next_frame().unwrap() {
            if let Frame::Output(bytes) = frame {
                text.push_str(&String::from_utf8_lossy(&bytes));
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_terminal_runs_on_the_threads_machine_through_the_commander() {
    let fleet = fleet().await;
    let mut app = Client::connect_as(fleet.addr, Some(fleet.commander.trust().local_credential())).await;
    let id = TerminalId::parse("term-1").unwrap();
    let reply = app
        .request(Request::TerminalAttach {
            thread: fleet.thread.clone(),
            terminal: id.clone(),
            size: Size::new(80, 24),
            open: Some(Open::default()),
            after: None,
        })
        .await
        .unwrap();
    let Reply::TerminalAttached { ticket, terminal, .. } = reply else {
        panic!("an attach: {reply:?}")
    };
    assert_eq!(terminal.label, "sh");
    let mut lane = app.link().accept_lane(&ticket).await.unwrap();
    let (mut decoder, mut text) = (Decoder::default(), String::new());
    lane.send(b"echo through-the-$((6*7))-commander\n").await.unwrap();
    read_until(&mut lane, &mut decoder, &mut text, "through-the-42-commander").await;

    // It runs on the thread's machine, not the other.
    assert_eq!(fleet.satellites[0].orchestrator.terminals.count(), 0);
    assert_eq!(fleet.satellites[1].orchestrator.terminals.count(), 1);

    let resized = app
        .request(Request::TerminalResize {
            thread: fleet.thread.clone(),
            terminal: id.clone(),
            size: Size::new(101, 31),
        })
        .await;
    assert_eq!(resized, Ok(Reply::Accepted));
    lane.send(b"stty size\n").await.unwrap();
    read_until(&mut lane, &mut decoder, &mut text, "31 101").await;

    let Ok(Reply::Terminals { terminals }) = app
        .request(Request::TerminalList {
            thread: fleet.thread.clone(),
        })
        .await
    else {
        panic!("a list")
    };
    assert_eq!(terminals.len(), 1);

    let closed = app
        .request(Request::TerminalClose {
            thread: fleet.thread.clone(),
            terminal: id,
        })
        .await;
    assert_eq!(closed, Ok(Reply::Accepted));
    let deadline = Instant::now() + WAIT;
    loop {
        match tokio::time::timeout(deadline.saturating_duration_since(Instant::now()), lane.recv()).await {
            Ok(Ok(Some(chunk))) => {
                decoder.push(&chunk);
                let mut closed = false;
                while let Some(frame) = decoder.next_frame().unwrap() {
                    closed |= frame == Frame::Closed;
                }
                if closed {
                    break;
                }
            }
            other => panic!("the close reaches the app: {other:?}"),
        }
    }
    assert_eq!(fleet.satellites[1].orchestrator.terminals.count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_app_reattaches_through_the_commander_and_keeps_its_place() {
    let fleet = fleet().await;
    let proxy = Proxy::start(fleet.addr).await;
    let app = App::start(
        ClientConfig {
            addr: proxy.addr,
            launch: None,
            name: "terminal".into(),
            handshake_timeout: Duration::from_secs(10),
            auth: Some(fleet.commander.trust().local_credential()),
            remote: None,
        },
        |_| {},
    )
    .unwrap();
    let (handle, mut events) = app.terminal(TerminalSpec {
        thread: fleet.thread.clone(),
        id: TerminalId::parse("term-1").unwrap(),
        size: Size::new(80, 24),
        open: Some(Open::default()),
    });
    let mut text = String::new();
    let mut attached = 0;
    let mut wait = async |text: &mut String, attached: &mut usize, needle: &str| {
        let deadline = Instant::now() + WAIT;
        while !text.contains(needle) {
            let event =
                tokio::time::timeout(deadline.saturating_duration_since(Instant::now()), events.recv())
                    .await
                    .unwrap_or_else(|_| panic!("waiting for {needle:?}; have {text:?}"))
                    .unwrap();
            match event {
                TerminalEvent::Output(bytes) => text.push_str(&String::from_utf8_lossy(&bytes)),
                TerminalEvent::Reset { .. } => text.clear(),
                TerminalEvent::Attached(_) => *attached += 1,
                _ => {}
            }
        }
    };
    handle.write("echo first-$((1+1))\n");
    wait(&mut text, &mut attached, "first-2").await;
    // The app's link to the commander drops (its network, say); the app links again and its terminal picks up after what it had.
    handle.write("sleep 1; echo second-$((2+2))\n");
    wait(&mut text, &mut attached, "echo second-$((2+2))").await;
    proxy.cut();
    wait(&mut text, &mut attached, "second-4").await;
    assert_eq!(attached, 2, "attached again after the drop");
    assert_eq!(
        text.matches("first-2").count(),
        1,
        "nothing replayed twice: {text:?}"
    );
}
