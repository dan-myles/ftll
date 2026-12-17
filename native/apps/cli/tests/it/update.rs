//! Self-update (U6): a real commander and satellite as two processes. The satellite, running
//! build A from a folder of its own, is updated to build B (A with its stamp patched), then back to
//! A, and then handed a build that never comes back, which its watchdog rolls back to A.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process};
use std::time::{Duration, Instant};

use ftll_protocol::machine::{self, Machine, MachineStatus};
use ftll_protocol::{Command, MachineId, Reply, Request, StreamItem};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, LISTENING, spawn};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);
const STAMP: &[u8] = b"FTLL-BUILD-STAMP:";

/// Stops a child the test started.
struct Stopping(Child);

impl Drop for Stopping {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The watchdog starts satellites outside our child handles. Stop them even on a failed RPC,
/// and print the watchdog log before the temporary folder goes away.
pub(super) struct Restarts<'a> {
    pub(super) installed: &'a Path,
    pub(super) data: &'a Path,
}

impl Drop for Restarts<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("update.log:\n{}", log(self.data));
        }
        let _ = Process::new("pkill").arg("-f").arg(self.installed).status();
    }
}

/// Two real executables that differ only in their build stamp and, on macOS, signature.
fn builds(a: &Path, b: &Path) {
    std::fs::create_dir_all(a.parent().unwrap()).unwrap();
    std::fs::create_dir_all(b.parent().unwrap()).unwrap();
    // An update RPC includes the whole transfer. Leave Linux's debug sections out of the
    // test copies so the link needn't carry hundreds of MB of symbols in each direction.
    std::fs::copy(FTLL, a).unwrap();
    if cfg!(target_os = "linux") {
        let stripped = Process::new("strip").arg(a).output().unwrap();
        assert!(
            stripped.status.success(),
            "{}",
            String::from_utf8_lossy(&stripped.stderr)
        );
    }
    let mut bytes = std::fs::read(a).unwrap();
    let at = bytes
        .windows(STAMP.len())
        .position(|w| w == STAMP)
        .expect("the binary carries its build stamp")
        + STAMP.len();
    bytes[at] = b'1';
    std::fs::write(b, bytes).unwrap();
    std::fs::set_permissions(b, std::fs::metadata(a).unwrap().permissions()).unwrap();
    if cfg!(target_os = "macos") {
        let signed = Process::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg(b)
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

fn log(data: &Path) -> String {
    std::fs::read_to_string(data.join(ftll_satellite::update::LOG))
        .unwrap_or_else(|error| format!("no update.log: {error}"))
}

/// The fleet subscription sends its current state, then each change. A rollback returns to the
/// same build, so skip any queued snapshots of the registration before the failed update.
async fn online_on(client: &mut Client, want: &str, step: &str, before: Option<&Machine>) -> Machine {
    let deadline = Instant::now() + WAIT;
    let mut last = None;
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        let Some((_, item)) = client.try_next_stream_within(remaining).await else {
            break;
        };
        let StreamItem::Fleet(fleet) = item else {
            panic!("expected a fleet snapshot");
        };
        for entry in fleet.machines {
            let sat = entry.machine;
            if sat.name != "sat" {
                continue;
            }
            if sat.status == MachineStatus::Online
                && ftll_link::build::build_of(&sat.software).is_some_and(|b| want.starts_with(b))
                && before.is_none_or(|old| old.id == sat.id && old.last_seen != sat.last_seen)
            {
                return sat;
            }
            last = Some((sat.status, sat.software));
        }
    }
    panic!(
        "sat never came back {step} (wanted {}). Last seen: {last:?}",
        &want[..12]
    )
}

/// The next install copies over the watchdog's executable. On Linux it stays busy until the
/// watchdog sees the ready mark and exits. Check without truncating or writing the backup.
async fn watchdog_done(installed: &Path) {
    if cfg!(target_os = "linux") {
        let prev = ftll_satellite::update::prev_of(installed);
        tokio::time::timeout(WAIT, async {
            loop {
                match tokio::fs::OpenOptions::new().write(true).open(&prev).await {
                    Ok(_) => return,
                    Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => continue,
                    Err(error) => panic!("opening {}: {error}", prev.display()),
                }
            }
        })
        .await
        .expect("the watchdog releases the backup");
    }
}

/// The commander can publish the fleet before the satellite gets its registration reply and
/// writes its pid. Ignore an empty mark while the write is in progress.
pub(super) async fn ready_pid(data: &Path) -> u32 {
    let path = data.join(ftll_satellite::update::READY);
    tokio::time::timeout(WAIT, async {
        loop {
            if let Ok(mark) = tokio::fs::read_to_string(&path).await
                && let Ok(pid) = mark.parse()
            {
                return pid;
            }
        }
    })
    .await
    .expect("the registered satellite writes its pid")
}

async fn update(client: &mut Client, sat: &MachineId, offer: &Path, to: &Path) {
    let size = std::fs::copy(to, offer).unwrap();
    eprintln!("update.machine to {} ({size} bytes)", to.display());
    let reply = client
        .command(Command::Update(ftll_protocol::update::Command::Machine {
            machine: sat.clone(),
        }))
        .await;
    assert_eq!(reply.unwrap(), Reply::Accepted);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_satellite_takes_its_commanders_build_and_back_and_a_bad_one_rolls_back() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let (a, b, broken) = (root.join("a/ftll"), root.join("b/ftll"), root.join("broken/ftll"));
    builds(&a, &b);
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
    let data = root.join("sat");
    let _restarts = Restarts {
        installed: &installed,
        data: &data,
    };
    assert_eq!(
        client.request(Request::SubscribeFleet).await.unwrap(),
        Reply::Subscribed
    );
    let sat = online_on(&mut client, &digest_a, "on A", None).await.id;

    // A to B.
    update(&mut client, &sat, &offer, &b).await;
    online_on(&mut client, &digest_b, "on B", None).await;
    assert_eq!(digest(&installed), digest_b, "B is in place");
    assert_eq!(digest(&root.join("sat-bin/ftll.prev")), digest_a, "A is kept");
    eprintln!("update.machine while already on B");
    let refused = client
        .command(Command::Update(ftll_protocol::update::Command::Machine {
            machine: sat.clone(),
        }))
        .await;
    assert_eq!(
        refused.unwrap_err().code,
        ftll_protocol::ErrorCode::Conflict,
        "already on B"
    );

    // And back to A.
    watchdog_done(&installed).await;
    update(&mut client, &sat, &offer, &a).await;
    let before = online_on(&mut client, &digest_a, "on A again", None).await;
    let pid = ready_pid(&data).await;
    assert_eq!(digest(&installed), digest_a);

    // A again after the failed build must be a new process.
    watchdog_done(&installed).await;
    update(&mut client, &sat, &offer, &broken).await;
    online_on(&mut client, &digest_a, "after the rollback", Some(&before)).await;
    assert_ne!(ready_pid(&data).await, pid, "a new process registered");
    assert_eq!(digest(&installed), digest_a);
    let log = log(&data);
    assert!(log.contains("rolling back"), "{log}");
}
