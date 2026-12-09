mod common;

use common::{Client, Daemon};
use ftll_protocol::{ClientMessage, DaemonMessage, PROTOCOL_VERSION};

#[tokio::test]
async fn hello_then_ping() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::raw(daemon.addr).await;

    client
        .send(ClientMessage::Hello {
            protocol: PROTOCOL_VERSION,
            client: "test".into(),
        })
        .await;
    match client.receive().await {
        DaemonMessage::Welcome {
            protocol,
            machine,
            log,
            ..
        } => {
            assert_eq!(protocol, PROTOCOL_VERSION);
            assert_eq!(machine.as_str(), "test");
            assert!(log.as_str().starts_with("log_"));
        }
        other => panic!("expected welcome, got {other:?}"),
    }

    client.send(ClientMessage::Ping { nonce: 42 }).await;
    assert_eq!(client.receive().await, DaemonMessage::Pong { nonce: 42 });
}

#[tokio::test]
async fn a_client_must_say_hello_first() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::raw(daemon.addr).await;
    client.send(ClientMessage::Ping { nonce: 1 }).await;
    let reply = client.receive().await;
    assert!(matches!(reply, DaemonMessage::Goodbye { .. }), "got {reply:?}");
}

#[tokio::test]
async fn a_newer_protocol_is_turned_away() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::raw(daemon.addr).await;
    client
        .send(ClientMessage::Hello {
            protocol: PROTOCOL_VERSION + 1,
            client: "future".into(),
        })
        .await;
    let reply = client.receive().await;
    assert!(matches!(reply, DaemonMessage::Goodbye { .. }), "got {reply:?}");
}

#[tokio::test]
async fn a_protocol_2_client_is_turned_away() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::raw(daemon.addr).await;
    client
        .send(ClientMessage::Hello {
            protocol: 2,
            client: "before run-bound stops".into(),
        })
        .await;
    let reply = client.receive().await;
    assert!(matches!(reply, DaemonMessage::Goodbye { .. }), "got {reply:?}");
}
