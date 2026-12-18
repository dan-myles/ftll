//! The link handshake as a satellite answers it: who may link, and what it says about itself.

use std::time::Duration;

use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Dialer, Link, LinkConfig, LinkError};
use ftll_protocol::link::{RefusalCode, Role};
use ftll_testkit::{Daemon, client_config};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

async fn dial(daemon: &Daemon, config: LinkConfig) -> Result<Link, LinkError> {
    let stream = TcpDialer::new(daemon.addr.to_string()).dial().await.unwrap();
    Link::dial(stream, config).await.map(|(link, _, _)| link)
}

#[tokio::test]
async fn only_apps_dial_a_satellite_which_dials_its_commander_itself() {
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
