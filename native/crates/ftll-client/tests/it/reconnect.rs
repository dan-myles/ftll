//! A scripted machine drops the first link; the client comes back, resumes the shell from its
//! cursor and resends the command that was never answered, with the same request id.

use std::sync::mpsc;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use ftll_client::{Client, ClientConfig, Outbox, Update};
use ftll_link::transport::tcp::TcpListener;
use ftll_link::{Inbound, Incoming, IncomingRequest, Link, LinkConfig, Trusted};
use ftll_protocol::link::Role;
use ftll_protocol::{ClientRequest, Command, Notification, Reply, Request, Seq, ShellSnapshot, StreamItem};

/// A scripted machine's end of one link.
struct Peer {
    link: Link,
    incoming: Incoming,
}

impl Peer {
    async fn accept(listener: &TcpListener) -> Self {
        let stream = listener.accept().await.unwrap();
        let mut config = LinkConfig::new(Role::Satellite, "m");
        config.software = Some("scripted".into());
        config.machine = Some("m".into());
        config.log = Some("log_1".into());
        let (link, incoming, accepted) = Link::accept(stream, config, &Trusted::roles([Role::Client]))
            .await
            .unwrap();
        assert_eq!(accepted.hello.role, Role::Client);
        Peer { link, incoming }
    }

    async fn read(&mut self) -> (IncomingRequest, ClientRequest) {
        let inbound = tokio::time::timeout(Duration::from_secs(10), self.incoming.next())
            .await
            .expect("the client writes in time")
            .expect("the client is still connected");
        let Inbound::Request(request) = inbound else {
            panic!("the client sends requests")
        };
        let body = request.decode().unwrap();
        (request, body)
    }

    fn send(&self, message: Notification) {
        self.link.notify(&message).unwrap();
    }
}

// The peer's link writes from its own task while this one blocks on the update channel.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_connection_resumes_from_the_cursor_and_resends_unanswered_commands() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (updates, received) = mpsc::channel();
    let client = Client::start(
        ClientConfig {
            addr: listener.local_addr().unwrap(),
            launch: None,
            name: "test".into(),
            handshake_timeout: Duration::from_secs(10),
            auth: None,
            remote: None,
        },
        move |update| {
            let _ = updates.send(update);
        },
    )
    .unwrap();

    let mut first = Peer::accept(&listener).await;
    let (
        subscribe,
        ClientRequest {
            id: shell,
            request: Request::SubscribeShell { after: None },
            ..
        },
    ) = first.read().await
    else {
        panic!("a new client subscribes to the shell from the start")
    };
    assert!(
        !client.pause_connecting(),
        "a late Cancel leaves the live session alone"
    );
    subscribe.reply(&Reply::Subscribed).unwrap();
    first.send(Notification::Stream {
        subscription: shell,
        item: StreamItem::Shell(ShellSnapshot {
            seq: Seq(5),
            projects: vec![],
            threads: vec![],
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
        }),
    });

    let sent = client.send(Command::ProjectList);
    let (unanswered, ClientRequest { id, .. }) = first.read().await;
    assert_eq!(id, sent, "the command goes out");
    std::mem::forget(unanswered);
    first.link.close("dropped");
    drop(first);

    let mut second = Peer::accept(&listener).await;
    let (
        _subscribe,
        ClientRequest {
            request: Request::SubscribeShell { after },
            ..
        },
    ) = second.read().await
    else {
        panic!("the client subscribes to the shell again")
    };
    assert_eq!(after, Some(Seq(5)), "it resumes after the last event it saw");
    let (resent, ClientRequest { id, request, .. }) = second.read().await;
    assert_eq!(
        id, sent,
        "the unanswered command goes out again, with its original id, so the daemon can deduplicate it"
    );
    assert_eq!(request, Request::Command(Command::ProjectList));
    resent.reply(&Reply::Projects { projects: vec![] }).unwrap();

    let mut connects = 0;
    loop {
        match received
            .recv_timeout(Duration::from_secs(10))
            .expect("updates arrive")
        {
            Update::Connected { .. } => connects += 1,
            Update::Replied { request, .. } => {
                assert_eq!(request, sent);
                break;
            }
            _ => {}
        }
    }
    assert_eq!(connects, 2);
}

#[tokio::test]
async fn a_daemon_that_never_answers_the_handshake_times_out_and_a_dropped_client_stops_waiting() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    // Accepts connections and says nothing.
    let held = tokio::spawn(async move {
        let mut open = Vec::new();
        loop {
            open.push(listener.accept().await.unwrap().0);
        }
    });

    let (updates, received) = mpsc::channel();
    let client = Client::start(
        ClientConfig {
            addr,
            launch: None,
            name: "test".into(),
            handshake_timeout: Duration::from_millis(300),
            auth: None,
            remote: None,
        },
        move |update| {
            let _ = updates.send(update);
        },
    )
    .unwrap();
    let reason = loop {
        match received
            .recv_timeout(Duration::from_secs(5))
            .expect("the attempt ends")
        {
            Update::Disconnected { reason } => break reason,
            _ => continue,
        }
    };
    assert!(reason.contains("handshake"), "got {reason:?}");

    let (updates, received) = mpsc::channel();
    // A separate listener makes each accept proof of a new dial by this client.
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let stuck = Client::start(
        ClientConfig {
            addr: silent.local_addr().unwrap(),
            launch: None,
            name: "test".into(),
            handshake_timeout: Duration::from_secs(600),
            auth: None,
            remote: None,
        },
        move |update| {
            let _ = updates.send(update);
        },
    )
    .unwrap();
    assert_eq!(
        received.recv_timeout(Duration::from_secs(5)),
        Ok(Update::Connecting)
    );
    let accept = || tokio::time::timeout(Duration::from_secs(60), silent.accept());
    let _first = accept().await.unwrap().unwrap();
    assert!(stuck.reconnect());
    let (mut second, _) = accept()
        .await
        .expect("retry interrupts a ten-minute handshake")
        .unwrap();
    assert!(stuck.pause_connecting());
    assert_eq!(stuck.retry_in(), None);
    tokio::time::timeout(Duration::from_secs(60), second.read_to_end(&mut Vec::new()))
        .await
        .expect("Cancel closes a stalled handshake")
        .unwrap();
    assert!(stuck.reconnect());
    let _third = accept().await.expect("Retry wakes the paused client").unwrap();
    assert!(stuck.pause_connecting());
    drop(stuck);
    drop(client);
    // The connection thread drops its callback, and so this channel's sender, once it exits.
    loop {
        match received.recv_timeout(Duration::from_secs(60)) {
            Ok(_) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("the dropped client is still waiting on the handshake")
            }
        }
    }
    held.abort();
}
