//! The link handshake as a satellite answers it: who may link, and what it says about itself.

use std::time::Duration;

use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Dialer, Link, LinkConfig, LinkError};
use ftll_protocol::link::{RefusalCode, Role};
use ftll_protocol::{PROTOCOL_VERSION, Reply};
use ftll_testkit::{Client, Daemon, client_config};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

async fn dial(daemon: &Daemon, config: LinkConfig) -> Result<Link, LinkError> {
    let stream = TcpDialer::new(daemon.addr.to_string()).dial().await.unwrap();
    Link::dial(stream, config).await.map(|(link, _, _)| link)
}

#[tokio::test]
async fn a_client_is_welcomed_with_the_machine_and_its_log() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let welcome = &client.welcome;
    assert_eq!(welcome.protocol, PROTOCOL_VERSION);
    assert_eq!(welcome.role, Role::Satellite);
    assert_eq!(welcome.machine.as_ref().unwrap().as_str(), "test");
    assert!(welcome.log.as_ref().unwrap().as_str().starts_with("log_"));
    assert!(welcome.software.as_ref().unwrap().starts_with("ftll "));
    let projects = client.command(ftll_protocol::Command::ProjectList).await;
    assert_eq!(projects, Ok(Reply::Projects { projects: vec![] }));
}

#[tokio::test]
async fn another_protocol_version_is_refused() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    // The dialer announces its own version; one off on either side is refused the same way.
    let stream = TcpDialer::new(daemon.addr.to_string()).dial().await.unwrap();
    let mut raw = RawHello::new(stream);
    let refusal = raw.hello(PROTOCOL_VERSION + 1, "client").await;
    assert!(refusal.contains(r#""code":"version""#), "got {refusal}");
}

#[tokio::test]
async fn satellites_and_commanders_are_refused_until_the_commander_exists() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    for role in [Role::Satellite, Role::Commander] {
        let mut config = client_config();
        config.role = role;
        match dial(&daemon, config).await {
            Err(LinkError::Refused(refusal)) => assert_eq!(refusal.code, RefusalCode::Role),
            other => panic!("expected a refusal for {role:?}, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn an_app_speaking_json_lines_is_told_to_update() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let stream = tokio::net::TcpStream::connect(daemon.addr).await.unwrap();
    let (read, mut write) = stream.into_split();
    write
        .write_all(b"{\"type\":\"hello\",\"protocol\":6,\"client\":\"old app\"}\n")
        .await
        .unwrap();
    let mut line = String::new();
    tokio::time::timeout(Duration::from_secs(10), BufReader::new(read).read_line(&mut line))
        .await
        .unwrap()
        .unwrap();
    let goodbye: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(goodbye["type"], "goodbye");
    assert!(
        goodbye["reason"].as_str().unwrap().contains("update the app"),
        "{goodbye}"
    );
}

#[tokio::test]
async fn bytes_that_are_not_a_link_are_hung_up_on() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut stream = tokio::net::TcpStream::connect(daemon.addr).await.unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
    let mut rest = Vec::new();
    let read = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut rest),
    )
    .await
    .expect("the satellite hangs up");
    assert!(read.is_ok() || rest.is_empty(), "nothing useful comes back");
    assert!(
        !String::from_utf8_lossy(&rest).contains("FTLL-LINK"),
        "no welcome"
    );

    // And it still serves real clients.
    Client::connect(daemon.addr).await;
}

/// Writes a link preamble and a hand-made hello, and returns the satellite's answer as JSON.
struct RawHello {
    stream: ftll_link::Stream,
}

impl RawHello {
    fn new(stream: ftll_link::Stream) -> Self {
        Self { stream }
    }

    async fn hello(&mut self, protocol: u32, role: &str) -> String {
        use tokio::io::AsyncReadExt;
        let body = format!(r#"{{"type":"hello","protocol":{protocol},"role":"{role}","name":"raw"}}"#);
        let mut bytes = ftll_protocol::link::PREAMBLE.to_vec();
        bytes.extend_from_slice(&((body.len() + 1) as u32).to_be_bytes());
        bytes.push(ftll_protocol::link::kind::HANDSHAKE);
        bytes.extend_from_slice(body.as_bytes());
        self.stream.writer.write_all(&bytes).await.unwrap();
        let mut preamble = [0u8; 12];
        self.stream.reader.read_exact(&mut preamble).await.unwrap();
        assert_eq!(&preamble, ftll_protocol::link::PREAMBLE);
        let mut len = [0u8; 4];
        self.stream.reader.read_exact(&mut len).await.unwrap();
        let mut frame = vec![0u8; u32::from_be_bytes(len) as usize];
        self.stream.reader.read_exact(&mut frame).await.unwrap();
        assert_eq!(frame[0], ftll_protocol::link::kind::HANDSHAKE);
        String::from_utf8(frame[1..].to_vec()).unwrap()
    }
}
