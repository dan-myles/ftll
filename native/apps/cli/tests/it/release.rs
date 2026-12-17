//! Auto-updates (U7): `ftll update` against a stand-in GitHub serving releases signed with a
//! throwaway key. The releases hold real builds of this binary with another version stamped in.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use ftll_release::fake::FakeGithub;
use ftll_release::sign::Keys;

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const STAMP: &[u8] = b"FTLL-VERSION-STAMP:";

/// A copy of this build at `to` that says it is `version` (unstamped when `None`), signed again on
/// macOS so it still runs.
pub fn build(to: &Path, version: Option<&str>) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    static CLI: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    copy_build(Path::new(FTLL), to, version, &CLI);
}

fn copy_build(source: &Path, to: &Path, version: Option<&str>, offset: &std::sync::OnceLock<usize>) {
    if let Some(version) = version {
        let mut bytes = std::fs::read(source).unwrap();
        let at = *offset.get_or_init(|| {
            bytes
                .windows(STAMP.len())
                .position(|w| w == STAMP)
                .expect("the binary carries its version stamp")
                + STAMP.len()
        });
        bytes[at..at + version.len()].copy_from_slice(version.as_bytes());
        std::fs::write(to, bytes).unwrap();
    } else {
        std::fs::copy(source, to).unwrap();
    }
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755)).unwrap();
    if cfg!(target_os = "macos") && version.is_some() {
        let signed = Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg(to)
            .output()
            .unwrap();
        assert!(
            signed.status.success(),
            "{}",
            String::from_utf8_lossy(&signed.stderr)
        );
    }
}

/// The release assets for `version`: this machine's tarball, and on macOS the app zip.
pub fn assets(dir: &Path, version: &str) -> Vec<(String, Vec<u8>)> {
    release_assets(dir, version, None)
}

pub(super) fn release_assets(dir: &Path, version: &str, desktop: Option<&Path>) -> Vec<(String, Vec<u8>)> {
    let folder = dir.join(format!("assets-{version}"));
    build(&folder.join("ftll"), Some(version));
    let tarball = folder.join("ftll.tar.gz");
    // Fastest compression: the debug build is large, and the test is about the bytes, not the size.
    let packed = Command::new("sh")
        .arg("-c")
        .arg(r#"tar -cf - -C "$1" ftll | gzip -1 > "$2""#)
        .arg("sh")
        .arg(&folder)
        .arg(&tarball)
        .status()
        .unwrap();
    assert!(packed.success());
    let mut assets = vec![(
        ftll_release::binary_asset().expect("a released platform"),
        std::fs::read(&tarball).unwrap(),
    )];
    if cfg!(target_os = "macos") {
        let app = folder.join("FTLL.app");
        let macos = app.join("Contents/MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::rename(folder.join("ftll"), macos.join("ftll")).unwrap();
        if let Some(source) = desktop {
            copy_build(
                source,
                &macos.join("ftll-desktop"),
                Some(version),
                &std::sync::OnceLock::new(),
            );
        }
        let zip = folder.join("app.zip");
        let zipped = Command::new("ditto")
            .args(["-c", "-k", "--sequesterRsrc", "--keepParent"])
            .arg(&app)
            .arg(&zip)
            .status()
            .unwrap();
        assert!(zipped.success());
        assets.push((ftll_release::APP_ASSET.into(), std::fs::read(&zip).unwrap()));
    }
    assets
}

/// Kills a child when the test ends.
pub(super) struct Stopping(pub(super) std::process::Child);

impl Drop for Stopping {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn update(ftll: &Path, github: &FakeGithub, keys: &Keys, args: &[&str]) -> Output {
    // A HOME of its own: `ftll update` never sees this machine's services or FTLL.
    let home = ftll.parent().unwrap().join(".home");
    std::fs::create_dir_all(&home).unwrap();
    Command::new(ftll)
        .arg("update")
        .args(args)
        .env(ftll_release::SOURCE_ENV, github.api())
        .env(ftll_release::KEY_ENV, keys.public())
        .env("HOME", &home)
        .env("FTLL_KEYCHAIN", "file")
        .output()
        .unwrap()
}

pub(super) fn says(ftll: &Path) -> String {
    let out = Command::new(ftll).arg("--version").output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ftll_update_takes_only_signed_releases_from_its_channel() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let github = FakeGithub::start().await;
    let keys = Keys::generate();
    let current = ftll_link::build::VERSION;
    let (next, nightly) = ftll_release::fake::newer_versions();
    let (next, nightly) = (next.as_str(), nightly.as_str());
    assert!(
        ftll_release::Version::parse(next).unwrap() > ftll_release::Version::parse(current).unwrap(),
        "bump the test's versions past the workspace's {current}"
    );
    let ftll: PathBuf = root.join("bin/ftll");
    build(&ftll, None);

    // A release whose asset was swapped after signing, and one signed by another key: refused,
    // and this ftll is untouched.
    let released = assets(&root, next);
    github.publish(&keys, &format!("v{next}"), "Fixes.", released.clone());
    let tarball = ftll_release::binary_asset().unwrap();
    github.tamper(&format!("v{next}"), &tarball, b"not ftll".to_vec());
    let refused = update(&ftll, &github, &keys, &["--self"]);
    assert!(!refused.status.success());
    assert!(
        text(&refused).contains("isn't the file that was signed"),
        "{}",
        text(&refused)
    );
    let forged = update(&ftll, &github, &Keys::generate(), &["--self"]);
    assert!(
        text(&forged).contains("signature doesn't verify"),
        "{}",
        text(&forged)
    );
    assert_eq!(says(&ftll), format!("ftll {current}"));
    assert!(!ftll.with_file_name("ftll.prev").exists());

    // The real one: --check only says so; then it's installed, the old build kept.
    github.publish(&keys, &format!("v{next}"), "Fixes.", released);
    github.publish(&keys, &format!("v{nightly}"), "Nightly.", assets(&root, nightly));
    let check = update(&ftll, &github, &keys, &["--check"]);
    assert!(
        text(&check).contains(&format!("ftll {next} is out on stable")),
        "{}",
        text(&check)
    );
    assert_eq!(says(&ftll), format!("ftll {current}"));
    let updated = update(&ftll, &github, &keys, &["--self"]);
    assert!(updated.status.success(), "{}", text(&updated));
    assert_eq!(says(&ftll), format!("ftll {next}"));
    assert_eq!(says(&ftll.with_file_name("ftll.prev")), format!("ftll {current}"));
    let again = update(&ftll, &github, &keys, &["--self"]);
    assert!(text(&again).contains("up to date on stable"), "{}", text(&again));

    // Nightly takes the nightly.
    let nightly_update = update(&ftll, &github, &keys, &["--self", "--channel", "nightly"]);
    assert!(nightly_update.status.success(), "{}", text(&nightly_update));
    assert_eq!(says(&ftll), format!("ftll {nightly}"));

    // In FTLL.app the whole app is replaced.
    if cfg!(target_os = "macos") {
        let app = root.join("Applications/FTLL.app");
        let inside = app.join("Contents/MacOS/ftll");
        build(&inside, None);
        std::fs::write(app.join("Contents/Info.plist"), "old").unwrap();
        let updated = update(&inside, &github, &keys, &["--self"]);
        assert!(updated.status.success(), "{}", text(&updated));
        assert_eq!(says(&inside), format!("ftll {next}"));
        assert!(
            !app.join("Contents/Info.plist").exists(),
            "the app was replaced whole"
        );
        assert_eq!(
            says(&root.join("Applications/FTLL.app.prev/Contents/MacOS/ftll")),
            format!("ftll {current}")
        );
        let leftovers: Vec<_> = std::fs::read_dir(root.join("Applications"))
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(leftovers.len(), 2, "only the app and its .prev: {leftovers:?}");
        #[cfg(target_os = "macos")]
        restart_agent(&root, &inside, &github, &keys, nightly).await;
    }
}

/// Waits until `check` passes, polling the commander every 200 ms, for up to [`FLEET_WAIT`].
async fn until<F, Fut>(what: &str, log: &Path, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = std::time::Instant::now() + FLEET_WAIT;
    while !check().await {
        assert!(
            std::time::Instant::now() < deadline,
            "never: {what}\n{}",
            std::fs::read_to_string(log).unwrap_or_default()
        );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

const FLEET_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

/// A link to the commander at `addr`, or `None` while it restarts.
async fn linked(addr: std::net::SocketAddr, token: &str) -> Option<ftll_testkit::Client> {
    use ftll_protocol::machine;
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        ftll_testkit::Client::try_connect_as(addr, Some(machine::Credential::Local(token.into()).to_auth())),
    )
    .await
    .ok()?
    .ok()
}

/// The commander's updates, or `None` while it restarts (it may hang up mid-request).
async fn status(addr: std::net::SocketAddr, token: &str) -> Option<ftll_protocol::update::Status> {
    use ftll_protocol::{Command as Wire, Reply, update};
    match linked(addr, token)
        .await?
        .try_command(Wire::Update(update::Command::Status))
        .await?
    {
        Ok(Reply::Release(update::Reply::Status { status })) => Some(*status),
        _ => None,
    }
}

/// Sends `command` to the commander at `addr`, linking again while it restarts. `None` when it
/// hung up before answering: a commander told to check a release it then applies restarts on it,
/// and may do so before the answer goes out.
async fn tell(
    addr: std::net::SocketAddr,
    token: &str,
    log: &Path,
    command: ftll_protocol::Command,
) -> Option<ftll_protocol::Reply> {
    let deadline = std::time::Instant::now() + FLEET_WAIT;
    loop {
        if let Some(mut client) = linked(addr, token).await {
            return client
                .try_command(command)
                .await
                .map(|reply| reply.expect("the construct's answer"));
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the construct never linked for {command:?}\n{}",
            std::fs::read_to_string(log).unwrap_or_default()
        );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_commander_takes_its_channels_release_and_its_satellite_follows_to_the_same_version() {
    use ftll_protocol::{Command as Wire, settings};
    use ftll_testkit::fleet::{COMMANDER_LISTENING, LISTENING, spawn, spawn_on};

    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let github = FakeGithub::start().await;
    let keys = Keys::generate();
    let current = ftll_link::build::VERSION;
    let (next, nightly) = ftll_release::fake::newer_versions();
    // `on` below waits on a 'static version.
    let (next, nightly): (&'static str, &'static str) = (next.leak(), nightly.leak());

    // The next patch is out, but its tarball was swapped after signing: the commander refuses it.
    let released = assets(&root, next);
    let tarball = ftll_release::binary_asset().unwrap();
    github.publish(&keys, &format!("v{next}"), "Fixes.", released.clone());
    github.tamper(&format!("v{next}"), &tarball, b"not ftll".to_vec());

    let env = |command: &mut Command| {
        command
            .env(ftll_release::SOURCE_ENV, github.api())
            .env(ftll_release::KEY_ENV, keys.public())
            .env("FTLL_UPDATE_FIRST_SECS", "0")
            .env("FTLL_UPDATE_TICK_SECS", "0.3")
            .env("FTLL_KEYCHAIN", "file")
            // No service of the person's is ever found or touched.
            .env("HOME", root.join("home"));
    };
    // A fixed port: the commander comes back on it after each restart. It starts on this
    // listener, so no other test can take the port first.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let commander_bin = root.join("c-bin/ftll");
    build(&commander_bin, None);
    let mut commander = Command::new(&commander_bin);
    commander
        .args(["commander", "--name", "commander", "--port"])
        .arg(port.to_string())
        .arg("--data-dir")
        .arg(root.join("commander"));
    env(&mut commander);
    let (commander, addr) = spawn_on(commander, COMMANDER_LISTENING, "ftll commander", &listener).unwrap();
    // The commander holds the port now. An updated build binds it again after a restart.
    drop(listener);
    let _commander = Stopping(commander);
    let satellite_bin = root.join("s-bin/ftll");
    build(&satellite_bin, None);
    let mut satellite = Command::new(&satellite_bin);
    satellite
        .args([
            "satellite",
            "--port",
            "0",
            "--name",
            "sat",
            "--no-opencode",
            "--commander",
        ])
        .arg(addr.to_string())
        .arg("--data-dir")
        .arg(root.join("sat"));
    env(&mut satellite);
    let (satellite, _) = spawn(satellite, LISTENING, "ftll satellite").unwrap();
    let _satellite = Stopping(satellite);
    let token =
        ftll_link::pairing::read_local_token(&root.join("commander").join(ftll_link::pairing::LOCAL_TOKEN))
            .unwrap()
            .unwrap();
    let log = root.join("commander").join(ftll_satellite::update::LOG);

    until("the tampered release refused", &log, || async {
        status(addr, &token).await.is_some_and(|s| {
            matches!(&s.phase, ftll_protocol::update::Phase::Failed { error } if error.contains("isn't the file that was signed"))
        })
    })
    .await;
    assert_eq!(says(&commander_bin), format!("ftll {current}"));

    // Published again, whole: the commander downloads it, puts it in place and restarts on it,
    // and the satellite follows to exactly that version.
    github.publish(&keys, &format!("v{next}"), "Fixes.", released);
    // It may restart on the release before it answers: then there is no answer.
    let _ = tell(
        addr,
        &token,
        &log,
        Wire::Update(ftll_protocol::update::Command::Check),
    )
    .await;
    let on = |version: &'static str| {
        let token = token.clone();
        move || {
            let token = token.clone();
            async move {
                status(addr, &token).await.is_some_and(|s| {
                    s.current == version
                        && s.machines
                            .iter()
                            .any(|m| m.name == "sat" && m.online && m.version.as_deref() == Some(version))
                })
            }
        }
    };
    until(
        "the construct and its satellite on the next patch",
        &log,
        on(next),
    )
    .await;
    assert_eq!(says(&commander_bin), format!("ftll {next}"));
    assert_eq!(says(&root.join("c-bin/ftll.prev")), format!("ftll {current}"));
    assert_eq!(says(&satellite_bin), format!("ftll {next}"));

    // Nightly: the channel switched, the nightly is taken, and the satellite follows again.
    github.publish(&keys, &format!("v{nightly}"), "Nightly.", assets(&root, nightly));
    let set = Wire::Settings(settings::Command::Set {
        key: "updates.channel".into(),
        level: settings::Level::Global,
        value: Some("nightly".into()),
        expect: None,
    });
    // Nothing is due, so the commander doesn't restart before it answers this.
    assert!(
        tell(addr, &token, &log, set).await.is_some(),
        "the channel is set"
    );
    let _ = tell(
        addr,
        &token,
        &log,
        Wire::Update(ftll_protocol::update::Command::Check),
    )
    .await;
    until(
        "the construct and its satellite on the nightly",
        &log,
        on(nightly),
    )
    .await;
    assert_eq!(says(&satellite_bin), format!("ftll {nightly}"));

    // The builds the watchdogs started belong to no test handle: stop them.
    for bin in [&commander_bin, &satellite_bin] {
        let _ = Command::new("pkill")
            .arg("-f")
            .arg(bin.to_str().unwrap())
            .status();
    }
}

/// Re-enter with a private HOME. The probe inherits stderr, so output() waits for any
/// detached start too. This exercises the start decision of an already open window.
#[cfg(target_os = "macos")]
#[test]
fn desktop_reconnect() {
    if let Some(probe) = std::env::var_os("FTLL_TEST_PROBE") {
        ftll_client::LocalDaemon {
            binary: Some(probe.into()),
            port: 7420,
        }
        .spawn()
        .unwrap();
    }
}

#[cfg(target_os = "macos")]
async fn restart_agent(root: &Path, ftll: &Path, github: &FakeGithub, keys: &Keys, nightly: &str) {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Stdio;

    let data = root.join("agent data");
    let dir = data.join("commander");
    let log = root.join("agent.log");
    let pid = root.join("pid");
    let script = |name: &str, body: &str| {
        let file = root.join(name);
        std::fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        file
    };
    script(
        "launchctl",
        r#"case "$1" in
        print) test -f "$HOME/bootstrap" && test -f "$HOME/pid" || exit 1
               printf '\tpid = %s\n' "$(/bin/cat "$HOME/pid")" ;;
        bootout) /bin/rm "$HOME/pid" ;;
        bootstrap) if test -f "$HOME/bootstrap"; then touch "$HOME/restarted"; else touch "$HOME/bootstrap"; fi ;;
        *) exit 2 ;;
    esac"#,
    );
    // No system launchctl on PATH, even if the shim disappears.
    for tool in ["id", "ditto", "touch"] {
        std::os::unix::fs::symlink(format!("/usr/bin/{tool}"), root.join(tool)).unwrap();
    }
    let probe = script("probe", r#"echo "desktop ran $*" >&2"#);
    let command = |exe: &Path| {
        let mut cmd = Command::new(exe);
        cmd.env("HOME", root)
            .env("FTLL_DATA_DIR", &data)
            .env("FTLL_KEYCHAIN", "file")
            .env("PATH", root)
            .env("RUST_LOG", "warn")
            .env_remove("FTLL_SERVICE_LOG")
            .env(ftll_release::SOURCE_ENV, github.api())
            .env(ftll_release::KEY_ENV, keys.public());
        cmd
    };
    let desktop = || {
        let out = command(&std::env::current_exe().unwrap())
            .args(["--exact", "release::desktop_reconnect"])
            .env("FTLL_TEST_PROBE", &probe)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", text(&out));
        String::from_utf8(out.stderr).unwrap()
    };
    std::fs::create_dir_all(&dir).unwrap();
    let handover = std::fs::File::create(dir.join(ftll_release::install::HANDOVER)).unwrap();
    handover.try_lock().unwrap();
    assert!(!desktop().contains("desktop ran"), "watchdog owns the restart");
    drop(handover);
    assert!(desktop().contains("desktop ran up --port 7420"));
    let start = || {
        let output = std::fs::File::create(&log).unwrap();
        let child = command(ftll)
            .args(["up", "--no-opencode", "--port", "0"])
            .env("FTLL_SERVICE_LOG", &log)
            .stdout(output.try_clone().unwrap())
            .stderr(output)
            .spawn()
            .unwrap();
        std::fs::write(&pid, child.id().to_string()).unwrap();
        Stopping(child)
    };
    let mut old = start();
    until("initial service listening", &log, || async {
        dir.join("update-ready").exists()
    })
    .await;
    let label = "dev.ftll.test-update";
    let installed = command(ftll)
        .args([
            "service",
            "install",
            "--label",
            label,
            "--role",
            "up",
            "--",
            "--no-opencode",
            "--port",
            "0",
        ])
        .output()
        .unwrap();
    assert!(installed.status.success(), "{}", text(&installed));
    let boot = root.join("restarted");
    let update_log = root.join("update.log");
    let output = std::fs::File::create(&update_log).unwrap();
    let mut updater = Stopping(
        command(ftll)
            .args(["update", "--label", label, "--channel", "nightly"])
            .stdin(Stdio::null())
            .stdout(output.try_clone().unwrap())
            .stderr(output)
            .spawn()
            .unwrap(),
    );
    until("agent restart", &update_log, || async { boot.exists() }).await;
    assert!(!pid.exists(), "the old agent was never booted out");
    old.0.kill().unwrap();
    old.0.wait().unwrap();
    let reconnect = desktop();
    eprintln!("During restart: {reconnect:?}");
    let mut stale_window = Stopping(
        command(ftll)
            .args(["up", "--port", "0", "--no-opencode"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    until("old desktop yielding to the installed service", &log, || {
        std::future::ready(stale_window.0.try_wait().unwrap().is_some())
    })
    .await;
    let mut refused = String::new();
    std::io::Read::read_to_string(&mut stale_window.0.stderr.take().unwrap(), &mut refused).unwrap();
    assert!(refused.contains(label), "{refused}");

    let busy = ftll_commander::lock(&dir).unwrap();
    let mut new = start();
    until("the new agent encountering the lock", &log, || async {
        std::fs::read_to_string(&log)
            .unwrap()
            .contains("another ftll construct")
    })
    .await;
    drop(busy);
    until("signed update finishing", &update_log, || {
        if let Some(status) = new.0.try_wait().unwrap() {
            panic!(
                "agent exited {status} on transient contention: {}",
                std::fs::read_to_string(&log).unwrap()
            );
        }
        std::future::ready(updater.0.try_wait().unwrap().is_some())
    })
    .await;
    let result = updater.0.wait().unwrap();
    let reported = std::fs::read_to_string(&update_log).unwrap();
    assert!(result.success(), "{reported}");
    assert!(
        reported.contains(&format!("{label} runs ftll {nightly}")),
        "{reported}"
    );
    assert_eq!(says(ftll), format!("ftll {nightly}"));
    assert_eq!(
        std::fs::read_to_string(dir.join("update-ready")).unwrap(),
        new.0.id().to_string()
    );
    assert!(!reconnect.contains("desktop ran"), "{reconnect}");
}
