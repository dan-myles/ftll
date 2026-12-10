//! Terminals through the real `ftll-client` connection and the real satellite, on `/bin/sh`:
//! typing reaches the shell, a dropped link re-attaches with only what was missed, and closing
//! stops it on the machine.
#![cfg(unix)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ftll_client::{Client as App, ClientConfig, TerminalEvent, TerminalEvents, TerminalSpec};
use ftll_protocol::terminal::{Open, Size, TerminalId};
use ftll_protocol::{Command, Reply};
use ftll_satellite::terminal::{Config, Shell};
use ftll_testkit::{Client, Daemon};
use tokio::net::{TcpListener, TcpStream};

/// A TCP proxy in front of the satellite whose connections the test can cut.
struct Proxy {
    addr: std::net::SocketAddr,
    pipes: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}

impl Proxy {
    async fn start(to: std::net::SocketAddr) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let pipes: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>> = Arc::default();
        let kept = pipes.clone();
        tokio::spawn(async move {
            while let Ok((mut inbound, _)) = listener.accept().await {
                let Ok(mut outbound) = TcpStream::connect(to).await else {
                    continue;
                };
                let pipe = tokio::spawn(async move {
                    let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
                });
                kept.lock().unwrap().push(pipe);
            }
        });
        Self { addr, pipes }
    }

    /// Drops every connection through it, as a network failure would.
    fn cut(&self) {
        for pipe in self.pipes.lock().unwrap().drain(..) {
            pipe.abort();
        }
    }
}

struct Screen {
    events: TerminalEvents,
    text: String,
    seen: Vec<TerminalEvent>,
}

impl Screen {
    async fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !done(self) {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = tokio::time::timeout(left, self.events.recv())
                .await
                .unwrap_or_else(|_| panic!("waiting for {what}; have {:?}", self.text))
                .unwrap_or_else(|| panic!("the events ended waiting for {what}"));
            match &event {
                TerminalEvent::Output(bytes) => self.text.push_str(&String::from_utf8_lossy(bytes)),
                TerminalEvent::Reset { .. } => self.text.clear(),
                _ => {}
            }
            self.seen.push(event);
        }
    }

    async fn until_text(&mut self, needle: &str) {
        let owned = needle.to_owned();
        self.until(needle, move |s| s.text.contains(&owned)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_terminal_survives_a_dropped_link_and_resumes_where_it_left_off() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    daemon.orchestrator.terminals.configure(Config {
        shell: Shell::Program(vec!["/bin/sh".into()]),
        ..Config::default()
    });
    let mut control = Client::connect(daemon.addr).await;
    let Ok(Reply::Project { project }) = control
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        panic!()
    };
    let Ok(Reply::Thread { thread }) = control
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    else {
        panic!()
    };
    let proxy = Proxy::start(daemon.addr).await;
    let app = App::start(
        ClientConfig {
            addr: proxy.addr,
            launch: None,
            name: "terminal".into(),
            handshake_timeout: Duration::from_secs(10),
            auth: None,
            remote: None,
        },
        |_| {},
    )
    .unwrap();
    let (handle, events) = app.terminal(TerminalSpec {
        thread: thread.id.clone(),
        id: TerminalId::parse("term-1").unwrap(),
        size: Size::new(80, 24),
        open: Some(Open::default()),
    });
    let mut screen = Screen {
        events,
        text: String::new(),
        seen: Vec::new(),
    };
    screen
        .until("the attach", |s| {
            matches!(s.seen.first(), Some(TerminalEvent::Attached(_)))
        })
        .await;
    handle.write("echo before-$((1+1))\n");
    screen.until_text("before-2").await;

    // The link drops while the shell sleeps, before it prints. Input in flight when a link
    // drops is lost, as over ssh, so the cut waits for the shell to echo the command.
    handle.write("sleep 1; echo during-$((2+2))\n");
    screen.until_text("echo during-$((2+2))").await;
    proxy.cut();
    screen
        .until("the detach", |s| s.seen.contains(&TerminalEvent::Detached))
        .await;
    handle.write("echo typed-offline-$((3+3))\n");
    let resets = |s: &Screen| {
        s.seen
            .iter()
            .filter(|e| matches!(e, TerminalEvent::Reset { .. }))
            .count()
    };
    let before = resets(&screen);
    screen.until_text("typed-offline-6").await;
    assert!(screen.text.contains("during-4"));
    assert_eq!(resets(&screen), before, "re-attaching sent only what was missed");
    assert_eq!(
        screen
            .seen
            .iter()
            .filter(|e| matches!(e, TerminalEvent::Attached(_)))
            .count(),
        2
    );

    // A resize reaches the PTY.
    handle.resize(Size::new(90, 33));
    tokio::time::sleep(Duration::from_millis(200)).await;
    handle.write("stty size\n");
    screen.until_text("33 90").await;

    // The machine lists it; closing stops it there.
    let listed = app.terminals(thread.id.clone()).await.unwrap().unwrap();
    assert_eq!(listed.len(), 1);
    handle.close();
    screen
        .until("the close", |s| s.seen.contains(&TerminalEvent::Closed))
        .await;
    let deadline = Instant::now() + Duration::from_secs(5);
    while daemon.orchestrator.terminals.count() > 0 {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    drop(app);
}
