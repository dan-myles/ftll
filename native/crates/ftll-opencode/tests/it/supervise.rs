//! `opencode serve` dying after startup: the runs it was executing fail visibly, and a new server
//! takes over.
//!
//! The stand-in server is this test binary itself (`stand_in_opencode_server`, inert unless
//! `FTLL_FAKE_OPENCODE_PORT` is set), started through a launcher script that keeps it as a child,
//! as some installs of `opencode` do. Nothing outside the repository is needed.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use ftll_backend::{Backend, BackendEventKind, StartSession};
use ftll_opencode::{OpenCode, ServerConfig};
use ftll_protocol::{ItemStatus, RunId, RunOutcome, TurnItemBody};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

/// A fresh prompt id, as the daemon mints them.
fn message() -> ftll_backend::MessageRef {
    ftll_backend::MessageRef(ftll_opencode::ids::ascending_id("msg"))
}

const FAKE_PORT: &str = "FTLL_FAKE_OPENCODE_PORT";

/// Not a test: this test binary plays `ftll --watchdog` when started as one.
#[test]
fn watchdog_entry() {
    if std::env::var_os(ftll_opencode::watchdog::SPEC_ENV).is_some() {
        std::process::exit(ftll_opencode::watchdog::run());
    }
}

/// This test binary, in watchdog mode.
fn watchdog() -> ftll_opencode::watchdog::Launch {
    let exe = std::env::current_exe().unwrap();
    ftll_opencode::watchdog::Launch(
        [
            exe.into_os_string(),
            "--exact".into(),
            "supervise::watchdog_entry".into(),
            "--nocapture".into(),
            "--test-threads=1".into(),
        ]
        .into(),
    )
}

/// Not a test: the stand-in `opencode serve` the test below launches. Does nothing in a normal run.
#[test]
fn stand_in_opencode_server() {
    let Ok(port) = std::env::var(FAKE_PORT) else {
        return;
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async move {
        let listener = TcpListener::bind(("127.0.0.1", port.parse::<u16>().unwrap()))
            .await
            .unwrap();
        let sessions = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        loop {
            let (conn, _) = listener.accept().await.unwrap();
            tokio::spawn(answer(conn, sessions.clone()));
        }
    });
}

/// The permissions FTLL last set on a session, read back to confirm them.
static PERMISSIONS: std::sync::Mutex<serde_json::Value> = std::sync::Mutex::new(serde_json::Value::Null);

/// Enough of OpenCode 2's API for FTLL to start a server, open its event stream, create sessions
/// with their permissions and send prompts.
async fn answer(conn: TcpStream, sessions: std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let mut reader = BufReader::new(conn);
    let mut head = String::new();
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
            return;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
        if line == "\r\n" {
            break;
        }
        head.push_str(&line);
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).await.is_err() {
        return;
    }
    let mut conn = reader.into_inner();
    let target = head.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    let path = target.split('?').next().unwrap_or_default();
    if path == "GET /api/event" {
        let open = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
        let connected = "data: {\"type\":\"server.connected\",\"data\":{}}\n\n";
        if conn
            .write_all(format!("{open}{connected}").as_bytes())
            .await
            .is_err()
        {
            return;
        }
        while conn.write_all(b": heartbeat\n\n").await.is_ok() {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        return;
    }
    if path.starts_with("GET /api/experimental/session/") && path.ends_with("/log") {
        let body = "data: {\"type\":\"log.synced\",\"aggregateID\":\"ses\"}\n\n";
        let reply = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = conn.write_all(reply.as_bytes()).await;
        return;
    }
    let json = match path {
        // Approvals: the version it claims, from a file a test can change.
        "GET /api/info" => {
            let version = std::env::var("FTLL_FAKE_VERSION_FILE")
                .ok()
                .and_then(|file| std::fs::read_to_string(file).ok())
                .unwrap_or_else(|| "2.4.6".into());
            serde_json::json!({ "version": version.trim() })
        }
        "GET /api/model/default" => {
            serde_json::json!({ "data": { "id": "big-pickle", "providerID": "opencode" } })
        }
        "GET /api/session/active" => serde_json::json!({ "data": {} }),
        _ if path.ends_with("/inbox") || path.ends_with("/message") || path.ends_with("/permission") => {
            serde_json::json!({ "data": [] })
        }
        "POST /api/session" => {
            let n = sessions.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            serde_json::json!({ "data": { "id": format!("ses_{n}") } })
        }
        // Approvals
        _ if path.starts_with("PATCH /api/session/") => {
            let patch: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            *PERMISSIONS.lock().unwrap() = patch["permissions"].clone();
            serde_json::json!({})
        }
        _ if path.starts_with("GET /api/session/") && path.matches('/').count() == 3 => {
            serde_json::json!({ "data": { "permissions": PERMISSIONS.lock().unwrap().clone() } })
        }
        // Like OpenCode, a prompt answers with its message's id.
        prompt if prompt.starts_with("POST /api/session/") && prompt.ends_with("/prompt") => {
            serde_json::json!({ "data": { "id": "msg_1" } })
        }
        _ => serde_json::json!({ "data": {} }),
    };
    let body = json.to_string();
    let reply = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = conn.write_all(reply.as_bytes()).await;
}

/// A launcher for the stand-in: takes `serve --hostname H --port P` like `opencode` and runs the
/// server as its child. Each start adds a line to `dir/launches`.
fn launcher(dir: &Path) -> std::path::PathBuf {
    let exe = std::env::current_exe().unwrap();
    let script = format!(
        "#!/bin/sh\necho >> '{}'\nport=\nwhile [ $# -gt 0 ]; do\n  [ \"$1\" = --port ] && port=$2\n  shift\ndone\n\
         {FAKE_PORT}=$port '{}' --exact supervise::stand_in_opencode_server --nocapture --test-threads=1 &\nwait\n",
        dir.join("launches").display(),
        exe.display()
    );
    let path = dir.join("opencode");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn recorded_pid(pidfile: &Path) -> Option<u32> {
    let record: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(pidfile).ok()?).ok()?;
    record
        .get("pid")?
        .as_u64()
        .and_then(|pid| u32::try_from(pid).ok())
}

fn alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[tokio::test]
async fn a_server_that_dies_fails_its_runs_and_is_replaced() {
    // The backend's own account of the restart, printed if the test fails.
    let _ = tracing_subscriber::fmt()
        .with_env_filter("ftll_opencode=debug")
        .with_test_writer()
        .try_init();
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("opencode.pid");
    let config = ServerConfig {
        binary: launcher(dir.path()),
        pidfile: Some(pidfile.clone()),
        watchdog: watchdog(),
        ..ServerConfig::default()
    };
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::start(&config, sink).await.unwrap();
    let session = backend
        .start_session(StartSession {
            directory: dir.path().to_string_lossy().into_owned(),
            config: ftll_backend::SessionConfig::default(),
            project_config: true,
        })
        .await
        .unwrap();
    backend
        .send(&session, &RunId::from("run_1"), &message(), "work".into())
        .await
        .unwrap();

    let first = recorded_pid(&pidfile).expect("the server is recorded");
    assert!(
        std::process::Command::new("kill")
            .args(["-KILL", &first.to_string()])
            .status()
            .unwrap()
            .success()
    );

    let mut failed = Vec::new();
    let mut not_taken = false;
    while failed.len() < 2 {
        let event = tokio::time::timeout(Duration::from_secs(10), events.recv())
            .await
            .expect("the backend reports the lost run")
            .unwrap();
        assert_eq!(event.session, session);
        // The message, admitted and then lost with the server, shows as undelivered.
        if let BackendEventKind::NotTaken { withdrawn, .. } = event.kind {
            assert!(!withdrawn);
            not_taken = true;
            continue;
        }
        failed.push(event.kind);
    }
    assert!(not_taken, "the daemon hears the message never reached the agent");
    assert!(
        matches!(&failed[0], BackendEventKind::Item { status: ItemStatus::Failed, body: TurnItemBody::Error { message }, .. } if message.contains("restarting")),
        "an error item says what happened: {failed:?}"
    );
    assert!(matches!(
        &failed[1],
        BackendEventKind::RunFinished {
            outcome: RunOutcome::Failed { .. }
        }
    ));

    backend
        .send(&session, &RunId::from("run_2"), &message(), "again".into())
        .await
        .expect("the restarted server takes prompts");
    let second = recorded_pid(&pidfile).expect("the restarted server is recorded");
    assert_ne!(second, first);
    drop(backend);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while alive(second) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "dropping the backend stops the replacement too"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

// Approvals, review 5 F5: an OpenCode updated while FTLL runs isn't used when the server restarts;
// once the audited version is back, the next restart takes over.
#[tokio::test]
async fn a_restart_runs_only_the_audited_opencode_version() {
    let dir = tempfile::tempdir().unwrap();
    let (pidfile, version) = (dir.path().join("opencode.pid"), dir.path().join("version"));
    std::fs::write(&version, "2.4.6").unwrap();
    let config = ServerConfig {
        binary: launcher(dir.path()),
        pidfile: Some(pidfile.clone()),
        watchdog: watchdog(),
        env: vec![("FTLL_FAKE_VERSION_FILE".into(), version.clone().into())],
        // Shorter waits than FTLL's own, so the refusals below take seconds, not half a minute:
        // a server of the wrong version is given up on after 10 s, a send waits 11 s for the
        // event stream, and restarts come tens of milliseconds apart.
        ready_timeout: Duration::from_secs(10),
        deadlines: ftll_opencode::http::Deadlines {
            subscribe: Duration::from_secs(3),
            ..Default::default()
        },
        restart: ftll_retry::Backoff {
            first: Duration::from_millis(20),
            max: Duration::from_millis(100),
        },
        ..ServerConfig::default()
    };
    let (sink, _events) = crate::transcript_events();
    let backend = OpenCode::start(&config, sink).await.unwrap();
    let session = backend
        .start_session(StartSession {
            directory: dir.path().to_string_lossy().into_owned(),
            config: ftll_backend::SessionConfig::default(),
            project_config: true,
        })
        .await
        .unwrap();

    std::fs::write(&version, "2.5.0").unwrap();
    let first = recorded_pid(&pidfile).unwrap();
    std::process::Command::new("kill")
        .args(["-KILL", &first.to_string()])
        .status()
        .unwrap();
    // A restart has found 2.5.0 installed.
    let launches = dir.path().join("launches");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while std::fs::read_to_string(&launches).map_or(0, |text| text.lines().count()) < 2 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the supervisor restarts the server"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let refused = backend
        .send(&session, &RunId::from("run_refused"), &message(), "work".into())
        .await;
    println!("with OpenCode 2.5.0 installed: {refused:?}");
    assert!(refused.is_err(), "no server of an unaudited version took over");

    std::fs::write(&version, "2.4.6").unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    for attempt in 0.. {
        let run = RunId::from(format!("run_{attempt}").as_str());
        if backend
            .send(&session, &run, &message(), "work".into())
            .await
            .is_ok()
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the audited version is used again"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
