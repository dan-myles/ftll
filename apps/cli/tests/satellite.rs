//! `ftll` as a child process: a satellite on port 0 and on stdio, `--version`, and `doctor`.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

use ftll_protocol::{ClientMessage, Command as Cmd, DaemonMessage, PROTOCOL_VERSION, Reply, decode, encode};
use ftll_testkit::Fleet;

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");

#[tokio::test]
async fn a_satellite_on_port_0_answers_a_handshake_and_stops_cleanly() {
    let root = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::new(FTLL, root.path());
    let index = fleet.add_satellite().unwrap();
    let satellite = fleet.satellite(index);
    assert_ne!(satellite.addr.port(), 0, "port 0 picked a real port");

    let mut client = satellite.client().await;
    let projects = client.command(Cmd::ProjectList).await;
    assert_eq!(projects, Ok(Reply::Projects { projects: vec![] }));
    drop(client);
    assert!(
        satellite.data_dir.join("ftlld.sqlite").is_file(),
        "it keeps its database in its own data folder"
    );

    let status = fleet.take(index).stop().unwrap();
    assert!(status.success(), "SIGTERM stops it cleanly: {status}");
}

#[tokio::test]
async fn the_handshake_names_the_machine_from_name() {
    let root = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::new(FTLL, root.path());
    fleet.add_satellite().unwrap();
    fleet.add_satellite().unwrap();
    for index in 0..2 {
        let mut client = ftll_testkit::Client::raw(fleet.satellite(index).addr).await;
        client
            .send(ClientMessage::Hello {
                protocol: PROTOCOL_VERSION,
                client: "test".into(),
            })
            .await;
        match client.receive().await {
            DaemonMessage::Welcome { machine, daemon, .. } => {
                assert_eq!(machine.0, format!("sat-{index}"));
                assert!(daemon.starts_with("ftll "), "{daemon}");
            }
            other => panic!("expected a welcome, got {other:?}"),
        }
    }
    fleet.stop().unwrap();
}

#[test]
fn a_satellite_on_stdio_speaks_the_protocol_and_stops_when_stdin_closes() {
    let data = tempfile::tempdir().unwrap();
    let mut child = Command::new(FTLL)
        .args([
            "satellite",
            "--stdio",
            "--no-opencode",
            "--name",
            "over-ssh",
            "--data-dir",
        ])
        .arg(data.path())
        .env("RUST_LOG", "info")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let hello = ClientMessage::Hello {
        protocol: PROTOCOL_VERSION,
        client: "test".into(),
    };
    stdin.write_all(encode(&hello).unwrap().as_bytes()).unwrap();
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    // Logs go to stderr, so the first line on stdout is the protocol's.
    match decode::<DaemonMessage>(&line).unwrap() {
        DaemonMessage::Welcome { machine, .. } => assert_eq!(machine.0, "over-ssh"),
        other => panic!("expected a welcome, got {other:?}"),
    }
    drop(stdin);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            panic!("the satellite kept running after stdin closed");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "{status}");
}

#[test]
fn version_prints_the_version() {
    let out = Command::new(FTLL).arg("--version").output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim(),
        concat!("ftll ", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn an_unknown_command_is_a_usage_error() {
    let out = Command::new(FTLL).arg("fly").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: ftll"));
}

#[test]
fn up_refuses_stdio() {
    let out = Command::new(FTLL).args(["up", "--stdio"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[cfg(unix)]
fn fake_opencode(dir: &std::path::Path, version: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("opencode");
    std::fs::write(&path, format!("#!/bin/sh\necho 'opencode v{version}'\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn doctor(args: &[&str]) -> (bool, String) {
    let out = Command::new(FTLL).arg("doctor").args(args).output().unwrap();
    (out.status.success(), String::from_utf8(out.stdout).unwrap())
}

#[cfg(unix)]
#[test]
fn doctor_reports_opencode_the_data_folder_and_the_port_in_sentences() {
    let root = tempfile::tempdir().unwrap();
    let good = fake_opencode(root.path(), "2.4.6");
    let data = root.path().join("data");
    let free = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
        .to_string();

    let (passed, report) = doctor(&[
        "--opencode-bin",
        good.to_str().unwrap(),
        "--data-dir",
        data.to_str().unwrap(),
        "--port",
        &free,
    ]);
    assert!(passed, "{report}");
    assert!(report.contains("OpenCode 2.4.6 is at"), "{report}");
    assert!(
        report.contains("doesn't exist yet; FTLL will create it."),
        "{report}"
    );
    assert!(report.contains(&format!("Port {free} is free.")), "{report}");

    let old_dir = root.path().join("old");
    std::fs::create_dir(&old_dir).unwrap();
    let old = fake_opencode(&old_dir, "2.3.0");
    let (passed, report) = doctor(&[
        "--opencode-bin",
        old.to_str().unwrap(),
        "--data-dir",
        data.to_str().unwrap(),
        "--port",
        &free,
    ]);
    assert!(!passed, "{report}");
    assert!(
        report.contains("is version 2.3.0, but FTLL needs 2.4.6."),
        "{report}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn doctor_recognizes_ftll_on_a_busy_port() {
    let root = tempfile::tempdir().unwrap();
    let good = fake_opencode(root.path(), "2.4.6");
    let mut fleet = Fleet::new(FTLL, root.path());
    fleet.add_satellite().unwrap();
    let port = fleet.satellite(0).addr.port().to_string();
    let data = fleet.satellite(0).data_dir.clone();
    let report = tokio::task::spawn_blocking(move || {
        doctor(&[
            "--opencode-bin",
            good.to_str().unwrap(),
            "--data-dir",
            data.to_str().unwrap(),
            "--port",
            &port,
        ])
    })
    .await
    .unwrap();
    let (passed, report) = report;
    assert!(passed, "a port held by FTLL is a note, not a failure: {report}");
    assert!(report.contains("is in use by FTLL (ftll "), "{report}");
    assert!(report.contains("on machine sat-0"), "{report}");
    fleet.stop().unwrap();
}
