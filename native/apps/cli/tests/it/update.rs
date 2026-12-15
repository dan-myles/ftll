//! Self-update (U6): a real commander and satellite as two processes. The satellite, running
//! build A from a folder of its own, is updated to build B (A with its stamp patched), then back to
//! A, and then handed a build that never comes back, which its watchdog rolls back to A.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process};
use std::time::{Duration, Instant};

use ftll_protocol::machine::{self, Machine, MachineStatus};
use ftll_protocol::{Command, Reply};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, LISTENING, spawn};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(90);
const STAMP: &[u8] = b"FTLL-BUILD-STAMP:";

/// Kills a child (and whatever it left in its process group) when the test ends.
struct Stopping(Child);

impl Drop for Stopping {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A copy of this build at `to`, its stamp set to `stamp` (16 ASCII digits) when given, signed
/// again on macOS so it still runs.
fn build(to: &Path, stamp: Option<&str>) {
    let mut bytes = std::fs::read(FTLL).unwrap();
    if let Some(stamp) = stamp {
        let at = bytes
            .windows(STAMP.len())
            .position(|w| w == STAMP)
            .expect("the binary carries its build stamp")
            + STAMP.len();
        bytes[at..at + stamp.len()].copy_from_slice(stamp.as_bytes());
    }
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::write(to, bytes).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755)).unwrap();
    if cfg!(target_os = "macos") && stamp.is_some() {
        let signed = Process::new("codesign")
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

fn digest(path: &Path) -> String {
    ftll_link::build::file_digest(path).unwrap()
}

async fn machine(client: &mut Client, name: &str) -> Option<Machine> {
    match client.command(Command::Machine(machine::Command::List)).await {
        Ok(Reply::Machines { machines }) => machines.into_iter().find(|m| m.name == name),
        other => panic!("machines: {other:?}"),
    }
}

/// Waits until `name` is online on a build whose digest is `want`. On a timeout it says what the
/// machine last announced and what its watchdog wrote, if one started.
async fn online_on(client: &mut Client, name: &str, want: &str, what: &str, data: &Path) {
    let deadline = Instant::now() + WAIT;
    loop {
        let found = machine(client, name).await;
        if let Some(m) = &found
            && m.status == MachineStatus::Online
            && ftll_link::build::build_of(&m.software).is_some_and(|b| want.starts_with(b))
        {
            return;
        }
        if Instant::now() >= deadline {
            let log =
                std::fs::read_to_string(data.join(ftll_satellite::update::LOG)).unwrap_or_else(|error| {
                    format!(
                        "(no {}: {error}; no watchdog started)",
                        ftll_satellite::update::LOG
                    )
                });
            panic!(
                "{name} never came back {what} (want build {}). Last seen: {:?}\n--- {}:\n{log}",
                &want[..12],
                found.map(|m| (m.status, m.software)),
                ftll_satellite::update::LOG,
            );
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn update(client: &mut Client, offer: &Path, to: &Path, name: &str) -> Reply {
    std::fs::copy(to, offer).unwrap();
    let id = match machine(client, name).await {
        Some(m) => m.id,
        None => panic!("no {name}"),
    };
    client
        .command(Command::Update(ftll_protocol::update::Command::Machine {
            machine: id,
        }))
        .await
        .unwrap_or_else(|error| panic!("update.machine: {error}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_satellite_takes_its_commanders_build_and_back_and_a_bad_one_rolls_back() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let (a, b, broken) = (root.join("a/ftll"), root.join("b/ftll"), root.join("broken/ftll"));
    build(&a, None);
    build(&b, Some("0000000000000042"));
    std::fs::create_dir_all(broken.parent().unwrap()).unwrap();
    std::fs::write(&broken, "#!/bin/sh\nexit 3\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let (digest_a, digest_b) = (digest(&a), digest(&b));
    assert_ne!(digest_a, digest_b, "two builds");

    // The commander offers whatever is at `offer`; the satellite runs from a folder of its own.
    let offer = root.join("offer");
    std::fs::create_dir_all(root.join("home")).unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.join("commander"))
        .env("FTLL_UPDATE_OFFER", &offer)
        // Its auto-updater never sees this machine's services (`spawn` keeps it off GitHub).
        .env("HOME", root.join("home"));
    let (commander, addr) = spawn(commander, COMMANDER_LISTENING, "ftll commander").unwrap();
    let _commander = Stopping(commander);
    let installed: PathBuf = root.join("sat-bin/ftll");
    std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
    std::fs::copy(&a, &installed).unwrap();
    let mut satellite = Process::new(&installed);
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
        .arg(root.join("sat"))
        // The broken build's rollback, without the minute a real one gets.
        .env("FTLL_UPDATE_ROLLBACK_SECS", "15")
        .env("HOME", root.join("home"));
    let (satellite, _) = spawn(satellite, LISTENING, "ftll satellite").unwrap();
    let _satellite = Stopping(satellite);
    let token =
        ftll_link::pairing::read_local_token(&root.join("commander").join(ftll_link::pairing::LOCAL_TOKEN))
            .unwrap()
            .unwrap();
    let mut client = Client::connect_as(addr, Some(machine::Credential::Local(token).to_auth())).await;
    online_on(&mut client, "sat", &digest_a, "on A", &root.join("sat")).await;

    // A to B.
    assert_eq!(update(&mut client, &offer, &b, "sat").await, Reply::Accepted);
    online_on(&mut client, "sat", &digest_b, "on B", &root.join("sat")).await;
    assert_eq!(digest(&installed), digest_b, "B is in place");
    assert_eq!(digest(&root.join("sat-bin/ftll.prev")), digest_a, "A is kept");
    let sat = machine(&mut client, "sat").await.unwrap().id;
    let refused = client
        .command(Command::Update(ftll_protocol::update::Command::Machine {
            machine: sat,
        }))
        .await;
    assert_eq!(
        refused.unwrap_err().code,
        ftll_protocol::ErrorCode::Conflict,
        "already on B"
    );

    // And back to A.
    assert_eq!(update(&mut client, &offer, &a, "sat").await, Reply::Accepted);
    online_on(&mut client, "sat", &digest_a, "on A again", &root.join("sat")).await;
    assert_eq!(digest(&installed), digest_a);

    // A build that never comes back is rolled back to A: A is in place again, and a new process
    // registered (the ready mark names another pid).
    let ready = root.join("sat").join(ftll_satellite::update::READY);
    let before = std::fs::read_to_string(&ready).unwrap();
    assert_eq!(update(&mut client, &offer, &broken, "sat").await, Reply::Accepted);
    let deadline = Instant::now() + WAIT;
    loop {
        let again = std::fs::read_to_string(&ready).ok();
        if again.is_some_and(|pid| pid != before) && digest(&installed) == digest_a {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the old build never came back: {}",
            std::fs::read_to_string(root.join("sat").join(ftll_satellite::update::LOG)).unwrap_or_default()
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    online_on(
        &mut client,
        "sat",
        &digest_a,
        "after the rollback",
        &root.join("sat"),
    )
    .await;
    let log = std::fs::read_to_string(root.join("sat").join(ftll_satellite::update::LOG)).unwrap();
    assert!(log.contains("rolling back"), "{log}");

    // The satellites the watchdog started belong to no test handle: stop them.
    let _ = Process::new("pkill")
        .arg("-f")
        .arg(installed.to_str().unwrap())
        .status();
}
