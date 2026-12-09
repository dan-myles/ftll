//! A scripted daemon drops the first connection; the client comes back, resumes the shell from
//! its cursor and resends the command that was never answered, with the same request id.

use std::sync::mpsc;
use std::time::Duration;

use ftll_client::{Client, ClientConfig, Outbox, Update};
use ftll_protocol::{
    ClientMessage, Command, DaemonMessage, PROTOCOL_VERSION, Reply, Request, Seq, ShellSnapshot, StreamItem,
    decode, encode,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

struct Peer {
    lines: tokio::io::Lines<BufReader<tokio::net::tcp::OwnedReadHalf>>,
    write: tokio::net::tcp::OwnedWriteHalf,
}

impl Peer {
    async fn accept(listener: &TcpListener) -> Self {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, write) = stream.into_split();
        let mut peer = Peer {
            lines: BufReader::new(read).lines(),
            write,
        };
        assert!(matches!(
            peer.read().await,
            ClientMessage::Hello {
                protocol: PROTOCOL_VERSION,
                ..
            }
        ));
        peer.send(DaemonMessage::Welcome {
            protocol: PROTOCOL_VERSION,
            daemon: "scripted".into(),
            machine: "m".into(),
            log: "log_1".into(),
        })
        .await;
        peer
    }

    async fn read(&mut self) -> ClientMessage {
        let line = tokio::time::timeout(Duration::from_secs(10), self.lines.next_line())
            .await
            .expect("the client writes in time")
            .unwrap()
            .expect("the client is still connected");
        decode(&line).unwrap()
    }

    async fn send(&mut self, message: DaemonMessage) {
        self.write
            .write_all(encode(&message).unwrap().as_bytes())
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_dropped_connection_resumes_from_the_cursor_and_resends_unanswered_commands() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (updates, received) = mpsc::channel();
    let client = Client::start(
        ClientConfig {
            addr: listener.local_addr().unwrap(),
            launch: None,
            name: "test".into(),
            handshake_timeout: Duration::from_secs(10),
        },
        move |update| {
            let _ = updates.send(update);
        },
    )
    .unwrap();

    let mut first = Peer::accept(&listener).await;
    let ClientMessage::Request {
        id: shell,
        request: Request::SubscribeShell { after: None },
    } = first.read().await
    else {
        panic!("a new client subscribes to the shell from the start")
    };
    first
        .send(DaemonMessage::Reply {
            id: shell.clone(),
            reply: Reply::Subscribed,
        })
        .await;
    first
        .send(DaemonMessage::Stream {
            subscription: shell,
            item: StreamItem::Shell(ShellSnapshot {
                seq: Seq(5),
                projects: vec![],
                threads: vec![],
            }),
        })
        .await;

    let sent = client.send(Command::ProjectList);
    let ClientMessage::Request { id, .. } = first.read().await else {
        panic!("the command goes out")
    };
    assert_eq!(id, sent);
    drop(first);

    let mut second = Peer::accept(&listener).await;
    let ClientMessage::Request {
        request: Request::SubscribeShell { after },
        ..
    } = second.read().await
    else {
        panic!("the client subscribes to the shell again")
    };
    assert_eq!(after, Some(Seq(5)), "it resumes after the last event it saw");
    let ClientMessage::Request { id, request } = second.read().await else {
        panic!("the unanswered command goes out again")
    };
    assert_eq!(id, sent, "with its original id, so the daemon can deduplicate it");
    assert_eq!(request, Request::Command(Command::ProjectList));
    second
        .send(DaemonMessage::Reply {
            id: sent.clone(),
            reply: Reply::Projects { projects: vec![] },
        })
        .await;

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
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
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
    let stuck = Client::start(
        ClientConfig {
            addr,
            launch: None,
            name: "test".into(),
            handshake_timeout: Duration::from_secs(600),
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
    drop(stuck);
    drop(client);
    // The connection thread drops its callback, and so this channel's sender, once it exits.
    loop {
        match received.recv_timeout(Duration::from_secs(3)) {
            Ok(_) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("the dropped client is still waiting on the handshake")
            }
        }
    }
    held.abort();
}
