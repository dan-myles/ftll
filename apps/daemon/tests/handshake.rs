use ftll_daemon::Daemon;
use ftll_protocol::{ClientMessage, DaemonMessage, MachineId, PROTOCOL_VERSION, decode, encode};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

async fn connect() -> (
    BufReader<tokio::net::tcp::OwnedReadHalf>,
    tokio::net::tcp::OwnedWriteHalf,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(Daemon::new(MachineId("test".into())).serve(listener));
    let (read, write) = TcpStream::connect(addr).await.unwrap().into_split();
    (BufReader::new(read), write)
}

async fn exchange(
    read: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
    write: &mut tokio::net::tcp::OwnedWriteHalf,
    message: ClientMessage,
) -> DaemonMessage {
    write
        .write_all(encode(&message).unwrap().as_bytes())
        .await
        .unwrap();
    let mut line = String::new();
    read.read_line(&mut line).await.unwrap();
    decode(&line).unwrap()
}

#[tokio::test]
async fn hello_then_ping() {
    let (mut read, mut write) = connect().await;

    let hello = ClientMessage::Hello {
        protocol: PROTOCOL_VERSION,
        client: "test".into(),
    };
    match exchange(&mut read, &mut write, hello).await {
        DaemonMessage::Welcome {
            protocol, machine, ..
        } => {
            assert_eq!(protocol, PROTOCOL_VERSION);
            assert_eq!(machine, MachineId("test".into()));
        }
        other => panic!("expected welcome, got {other:?}"),
    }

    let pong = exchange(&mut read, &mut write, ClientMessage::Ping { nonce: 42 }).await;
    assert_eq!(pong, DaemonMessage::Pong { nonce: 42 });
}

#[tokio::test]
async fn a_client_must_say_hello_first() {
    let (mut read, mut write) = connect().await;
    let reply = exchange(&mut read, &mut write, ClientMessage::Ping { nonce: 1 }).await;
    assert!(matches!(reply, DaemonMessage::Goodbye { .. }), "got {reply:?}");
}

#[tokio::test]
async fn a_newer_protocol_is_turned_away() {
    let (mut read, mut write) = connect().await;
    let hello = ClientMessage::Hello {
        protocol: PROTOCOL_VERSION + 1,
        client: "future".into(),
    };
    let reply = exchange(&mut read, &mut write, hello).await;
    assert!(matches!(reply, DaemonMessage::Goodbye { .. }), "got {reply:?}");
}
