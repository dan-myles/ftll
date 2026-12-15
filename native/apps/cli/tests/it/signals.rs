//! Ctrl-C in a terminal sends SIGINT to the whole foreground process group. `ftll satellite`
//! stops in order, and nothing it started outlives it: the watchdog runs in a group of its own, so the
//! signal can't kill it before it stops the server.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn alive(pid: u32) -> bool {
    let out = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "stat="])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    !stat.trim().is_empty() && !stat.trim().starts_with('Z')
}

fn parent(pid: u32) -> Option<u32> {
    let out = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "ppid="])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

fn signal_group(group: u32, signal: &str) {
    let _ = Command::new("/bin/kill")
        .args([&format!("-{signal}"), "--", &format!("-{group}")])
        .status();
}

/// Long enough that only a hang reaches it, on a machine loaded by parallel builds.
const WAIT: Duration = Duration::from_secs(60);

fn until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    done()
}

fn server_pid(data: &Path) -> Option<u32> {
    let record = std::fs::read_to_string(data.join("opencode.pid")).ok()?;
    let record: serde_json::Value = serde_json::from_str(&record).ok()?;
    record.get("pid")?.as_u64().map(|pid| pid as u32)
}

#[test]
fn ctrl_c_to_the_daemons_group_leaves_nothing_running() {
    let root = tempfile::tempdir().unwrap();
    // A server that never answers: the daemon is still starting it when the signal comes.
    let server = root.path().join("opencode");
    std::fs::write(&server, "#!/bin/sh\nexec sleep 60\n").unwrap();
    std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
    let data = root.path().join("data");
    let mut daemon = Command::new(env!("CARGO_BIN_EXE_ftll"))
        .args(["satellite", "--port", "0", "--data-dir"])
        .arg(&data)
        // Never the real keychain: a locked one holds the satellite's start.
        .env(ftll_testkit::fleet::KEYCHAIN.0, ftll_testkit::fleet::KEYCHAIN.1)
        .arg("--opencode-bin")
        .arg(&server)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // A terminal's foreground group, with the daemon as its leader.
        .process_group(0)
        .spawn()
        .unwrap();
    let group = daemon.id();

    let mut server_pid_seen = None;
    assert!(
        until(WAIT, || {
            server_pid_seen = server_pid(&data);
            server_pid_seen.is_some()
        }),
        "the daemon started the server"
    );
    let server = server_pid_seen.unwrap();
    let watchdog = parent(server).expect("the server's parent is the watchdog");
    assert!(alive(server) && alive(watchdog));

    signal_group(group, "INT");
    let exited = until(WAIT, || daemon.try_wait().unwrap().is_some());
    let gone = until(WAIT, || !alive(server) && !alive(watchdog));
    // Clean up whatever is left before asserting.
    let _ = daemon.kill();
    let _ = daemon.wait();
    signal_group(server, "KILL");
    if alive(watchdog) {
        let _ = Command::new("/bin/kill")
            .args(["-KILL", &watchdog.to_string()])
            .status();
    }
    assert!(exited, "the daemon stopped on SIGINT");
    assert!(gone, "the server and its watchdog are gone");
}
