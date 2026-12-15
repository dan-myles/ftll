//! The watchdog and the server around it, with stand-in servers: shell launchers run by `/bin/sh`
//! and by `dash` where it is installed (it is `/bin/sh` on Debian and Ubuntu), including children
//! that ignore TERM.

use std::os::unix::fs::PermissionsExt;

use super::*;

/// Not a test: this test binary plays the watchdog when started as one.
#[test]
fn watchdog_entry() {
    if std::env::var_os(watchdog::SPEC_ENV).is_some() {
        std::process::exit(watchdog::run());
    }
}

/// This test binary, in watchdog mode.
fn launch() -> Launch {
    let exe = std::env::current_exe().unwrap();
    Launch(
        [
            exe.into_os_string(),
            "--exact".into(),
            "server::tests::watchdog_entry".into(),
            "--nocapture".into(),
            "--test-threads=1".into(),
        ]
        .into(),
    )
}

fn alive(pid: u32) -> bool {
    // A zombie isn't alive: it only waits for its parent to read its status.
    let listed = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "stat="])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&listed.stdout);
    !stat.trim().is_empty() && !stat.trim().starts_with('Z')
}

/// Long enough that only a real hang fails a wait: a child that ignores TERM is gone only after
/// the watchdog's [`watchdog::GRACE`], and a loaded machine stretches that.
const WAIT: Duration = Duration::from_secs(60);

async fn gone_within(pid: u32, limit: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + limit;
    while tokio::time::Instant::now() < deadline {
        if !alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

/// Shells to run launchers with: `/bin/sh`, and `dash` when installed.
fn shells() -> Vec<&'static str> {
    ["/bin/sh", "/bin/dash", "/usr/bin/dash"]
        .into_iter()
        .filter(|shell| Path::new(shell).exists())
        .take(2)
        .collect()
}

/// A launcher, run by `shell`, that starts a child ignoring TERM, writes the child's pid to
/// `child_pid`, then either waits or exits with 7 after `exit_after`.
fn launcher(dir: &Path, shell: &str, exit_after: Option<&str>) -> (PathBuf, PathBuf) {
    let child_pid = dir.join(format!("child-{}.pid", shell.replace('/', "_")));
    let stubborn = dir.join("stubborn");
    std::fs::write(
        &stubborn,
        "#!/bin/sh\ntrap '' TERM\nwhile true; do sleep 1; done\n",
    )
    .unwrap();
    std::fs::set_permissions(&stubborn, std::fs::Permissions::from_mode(0o755)).unwrap();
    let end = match exit_after {
        Some(delay) => format!("sleep {delay}\nexit 7\n"),
        None => "wait\n".to_owned(),
    };
    let script = format!(
        "#!{shell}\n'{}' &\necho $! > '{}'\n{end}",
        stubborn.display(),
        child_pid.display()
    );
    let path = dir.join(format!("opencode-{}", shell.replace('/', "_")));
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    (path, child_pid)
}

async fn read_pid_file(path: &Path) -> u32 {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if let Some(pid) = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| t.trim().parse().ok())
        {
            return pid;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the launcher started its child"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Starts the watchdog on `program` with a short grace; returns it and the server's pid.
async fn watch(program: &Path) -> (Child, u32) {
    let spec = Spec {
        program: program.to_owned(),
        args: vec!["serve".into()],
        grace_ms: 500,
    };
    let mut child = launch().command(&spec).unwrap().spawn().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let pid = loop {
        let line = lines
            .next_line()
            .await
            .unwrap()
            .expect("the watchdog reports the server");
        if let Some((_, pid)) = line.split_once(watchdog::PID_LINE) {
            break pid.trim().parse().unwrap();
        }
    };
    (child, pid)
}

#[tokio::test]
async fn when_the_daemon_goes_the_servers_whole_group_goes_under_any_shell() {
    let dir = tempfile::tempdir().unwrap();
    for shell in shells() {
        let (program, child_pid) = launcher(dir.path(), shell, None);
        let (mut watchdog, server) = watch(&program).await;
        let stubborn = read_pid_file(&child_pid).await;

        // What SIGKILL of the daemon amounts to: the lifeline closes.
        drop(watchdog.stdin.take());
        assert!(
            gone_within(server, WAIT).await,
            "{shell}: the server outlived the daemon"
        );
        assert!(
            gone_within(stubborn, WAIT).await,
            "{shell}: a TERM-ignoring child outlived it"
        );
        let exited = tokio::time::timeout(WAIT, watchdog.wait()).await;
        assert!(
            exited.is_ok(),
            "{shell}: the watchdog exits once the group is gone"
        );
    }
}

#[tokio::test]
async fn a_server_that_exits_leaves_nothing_behind_before_the_watchdog_exits() {
    let dir = tempfile::tempdir().unwrap();
    for shell in shells() {
        let (program, child_pid) = launcher(dir.path(), shell, Some("0.3"));
        let (mut watchdog, _server) = watch(&program).await;
        let stubborn = read_pid_file(&child_pid).await;

        // Held like the daemon holds it: `Child::wait` would otherwise close it first.
        let _lifeline = watchdog.stdin.take();
        let status = tokio::time::timeout(WAIT, watchdog.wait())
            .await
            .expect("the watchdog exits after the server")
            .unwrap();
        assert_eq!(
            status.code(),
            Some(7),
            "{shell}: it reports the server's own exit code"
        );
        assert!(
            !alive(stubborn),
            "{shell}: the TERM-ignoring child was gone before the watchdog exited"
        );
    }
}

#[tokio::test]
async fn a_server_that_never_answers_fails_within_its_deadline_and_is_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let (program, child_pid) = launcher(dir.path(), "/bin/sh", None);
    let pidfile = dir.path().join("opencode.pid");
    let config = ServerConfig {
        binary: program,
        pidfile: Some(pidfile.clone()),
        ready_timeout: Duration::from_millis(600),
        watchdog: launch(),
        ..ServerConfig::default()
    };
    let started = tokio::time::Instant::now();
    let attempt = tokio::spawn(async move { Server::start(&config).await.map(drop) });
    let stubborn = read_pid_file(&child_pid).await;

    assert!(attempt.await.unwrap().is_err(), "start gave up");
    // Bounded, not timed: a start that ignored its 600 ms deadline would wait for the server
    // forever. How close to 600 ms it lands is a matter of load.
    assert!(started.elapsed() < WAIT, "the deadline bounded the whole wait");
    assert!(
        gone_within(stubborn, WAIT).await,
        "and the server's group was stopped"
    );
}

#[tokio::test]
async fn a_survivor_from_the_pidfile_is_reaped_with_its_group_but_nothing_else_is() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("opencode.pid");
    let spawn = async |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir(&path).unwrap();
        let (program, child_pid) = launcher(&path, "/bin/sh", None);
        let child = tokio::process::Command::new(program)
            .args(["serve", "--hostname", "127.0.0.1", "--port", "47998"])
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        read_pid_file(&child_pid).await;
        child
    };
    let mut unrelated = spawn("unrelated-web-server").await;
    let other = unrelated.id().unwrap();
    let mut survivor = spawn("opencode-survivor").await;
    let pid = survivor.id().unwrap();

    // The test is both launchers' parent. On Linux even a zombie keeps its group alive, so
    // collect both exit statuses while stop_group waits for the groups to disappear.
    let (send, done) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let record = |record: Record| {
            std::fs::write(&pidfile, serde_json::to_string(&record).unwrap()).unwrap();
        };

        // A reused pid: same command line and port, but not the process that was recorded.
        record(Record {
            pid: other,
            port: 47998,
            started: "Mon Jan  1 00:00:00 2024".into(),
        });
        reap(&pidfile);
        let kept_reused = alive(other);

        std::fs::write(&pidfile, format!("{other} 47998\n")).unwrap();
        reap(&pidfile);
        let kept_old = alive(other);

        record(Record::of(pid, 47998).unwrap());
        reap(&pidfile);
        let stopped = !watchdog::group_alive(pid);
        if !stopped {
            watchdog::signal_group(pid, "-KILL");
        }
        if alive(other) {
            watchdog::stop_group(other, Duration::ZERO);
        }
        assert!(!pidfile.exists());
        let _ = send.send((kept_reused, kept_old, stopped));
    });
    let (result, status, cleanup) = tokio::time::timeout(WAIT, async {
        tokio::join!(done, survivor.wait(), unrelated.wait())
    })
    .await
    .expect("both process groups exited");
    cleanup.unwrap();
    let (kept_reused, kept_old, stopped) = result.unwrap();
    assert!(kept_reused, "a different start time means it isn't ours");
    assert!(kept_old, "an old-style record is too ambiguous to act on");
    assert!(stopped, "reap stopped the survivor's whole group");
    assert!(!status.unwrap().success(), "the recorded survivor was stopped");
}
