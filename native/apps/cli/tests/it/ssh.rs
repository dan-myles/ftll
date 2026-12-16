//! SSH bootstrap (P2, `docs/COMMANDER.md` §7.2): `ftll machines add --ssh` against a stand-in for
//! `ssh` that runs the remote command on this Mac, with a home and a data folder of its own. The
//! stand-in takes `ssh`'s options and target as `ssh` would, so the commander runs exactly what it
//! runs against a real machine: the probe script, the copy on stdin, and `ftll satellite --stdio`
//! on the session's stdin and stdout. (This Mac's Remote Login refuses this user's keys, and
//! turning it on or adding a key would change the machine, so the tests never use the real
//! `ssh localhost`.)
//!
//! - The everyday run: a machine joins over SSH, takes a project, is linked again after its
//!   satellite dies and after the commander restarts, and stops being linked when removed; a
//!   second add finds `ftll` up to date by its checksum; an unreachable host, a taken name and a
//!   newer `ftll` there each fail saying what to do.
//! - `--install` (ignored: it loads a launchd job, under a label of its own pointing at a
//!   throwaway folder, and removes it): the machine joins through its own service and stays
//!   online with no SSH session open.
//! - The gateway run (ignored: needs `opencode` and the coordinator's gateway): a thread on the
//!   machine added over SSH answers "Reply with exactly: pong" through BYOK.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Output, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::machine::{Fleet, MachineStatus, Route};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Event, MachineId, Reply, Request, StreamItem, credential};
use ftll_testkit::Client;
use ftll_testkit::fleet::{KEYCHAIN, UP_LISTENING, spawn};

use crate::e2e_two_satellites::accounts::{Stopping, gateway, local_auth, log_file};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
/// Long enough that only a hang reaches it.
const WAIT: Duration = Duration::from_secs(60);

/// The stand-in: skips `ssh`'s options, fails as `ssh` does for a host with "unreachable" in its
/// name, and otherwise runs the remote command with `sh`, in `SHIM_HOME`, on `SHIM_PATH`.
const SHIM: &str = r#"#!/bin/sh
while [ $# -gt 0 ]; do
  case "$1" in
    -o|-p|-F|-l|-i|-J) shift 2 ;;
    --) shift; break ;;
    -*) shift ;;
    *) break ;;
  esac
done
target="$1"; shift
case "$target" in
  dan@studio) echo "$target: Permission denied (publickey)." >&2; exit 255 ;;
  *probe-only*) case "$*" in *probed=1*) ;; *) echo "unexpected write" >&2; exit 1 ;; esac ;;
  *unreachable*) echo "ssh: Could not resolve hostname ${target#*@}: nodename nor servname provided, or not known" >&2; exit 255 ;;
esac
export HOME="$SHIM_HOME" PATH="$SHIM_PATH"
exec sh -c "$*"
"#;

fn script(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A throwaway fleet: `ftll up` with the stand-in as its `ssh`.
pub(crate) struct Setup {
    root: PathBuf,
    shim: PathBuf,
    /// The PATH the "remote" side runs on.
    remote_path: String,
}

impl Setup {
    /// `real_opencode`: the remote side finds the real `opencode` on PATH; otherwise one too old
    /// to drive, so its satellite runs without an agent.
    pub(crate) fn new(root: &Path, real_opencode: bool) -> Self {
        let bin = root.join("shim");
        std::fs::create_dir_all(&bin).unwrap();
        script(&bin.join("ssh"), SHIM);
        let path = std::env::var("PATH").unwrap_or_default();
        let remote_path = if real_opencode {
            path
        } else {
            script(&bin.join("opencode"), "#!/bin/sh\necho 'opencode v0.0.1'\n");
            format!("{}:{path}", bin.display())
        };
        std::fs::create_dir_all(root.join("remote-home")).unwrap();
        Self {
            root: root.to_owned(),
            shim: bin.join("ssh"),
            remote_path,
        }
    }

    fn env(&self, command: &mut Process) {
        command
            .env("FTLL_SSH", &self.shim)
            .env("SHIM_HOME", self.root.join("remote-home"))
            .env("SHIM_PATH", &self.remote_path)
            .env(KEYCHAIN.0, KEYCHAIN.1)
            .env("RUST_LOG", "info");
    }

    /// `ftll up` on a free port, with `flags`.
    pub(crate) fn up(&self, flags: &[&str], log: &str) -> (Stopping, std::net::SocketAddr) {
        let mut command = Process::new(FTLL);
        command
            .args([
                "up",
                "--port",
                "0",
                "--name",
                "hq",
                "--transport",
                "tcp",
                "--data-dir",
            ])
            .arg(self.root.join("up"))
            .args(flags)
            .stderr(log_file(&self.root, log));
        self.env(&mut command);
        let (child, addr) = spawn(command, UP_LISTENING, "ftll up").unwrap();
        (Stopping(child), addr)
    }

    pub(crate) fn commander_dir(&self) -> PathBuf {
        self.root.join("up").join(ftll_commander::config::FOLDER)
    }

    /// `ftll machines ARGS`, against `addr`.
    fn machines(&self, addr: std::net::SocketAddr, args: &[&str]) -> Output {
        let mut command = Process::new(FTLL);
        command
            .arg("machines")
            .args(args)
            .args(["--port", &addr.port().to_string(), "--data-dir"])
            .arg(self.commander_dir())
            .stdin(Stdio::null());
        self.env(&mut command);
        command.output().unwrap()
    }
}

fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The fleet once `ready` holds, from a fleet subscription; a hang fails after [`WAIT`].
pub(crate) async fn fleet_when(client: &mut Client, what: &str, ready: impl Fn(&Fleet) -> bool) -> Fleet {
    client.request(Request::SubscribeFleet).await.unwrap();
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "waited {WAIT:?} for {what}");
        if let StreamItem::Fleet(fleet) = client.next_item_within(left).await
            && ready(&fleet)
        {
            return *fleet;
        }
    }
}

fn status(fleet: &Fleet, id: &str) -> Option<(MachineStatus, Option<Route>)> {
    fleet
        .machine(&MachineId(id.into()))
        .map(|m| (m.machine.status, m.machine.route))
}

pub(crate) fn online_over_ssh(fleet: &Fleet, id: &str) -> bool {
    status(fleet, id) == Some((MachineStatus::Online, Some(Route::Ssh)))
}

#[tokio::test]
async fn a_machine_added_over_ssh_joins_takes_projects_and_stays_linked_until_removed() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let setup = Setup::new(&root, false);
    let (up, addr) = setup.up(&["--no-opencode"], "up");
    let forge = root.join("forge");
    let forge_dir = forge.to_str().unwrap();

    // An install request cannot override the copy opt-out or create a service on a bare target.
    let blocked = setup.machines(
        addr,
        &[
            "add",
            "--ssh",
            "dan@probe-only",
            "--name",
            "forge",
            "--remote-dir",
            forge_dir,
            "--no-copy",
            "--install",
        ],
    );
    assert_eq!(blocked.status.code(), Some(1), "{}", said(&blocked));
    assert!(
        said(&blocked).contains("Copying FTLL is off"),
        "{}",
        said(&blocked)
    );
    assert!(!forge.exists(), "the refused add must leave the target untouched");

    // Added: probed, copied, linked, online.
    let added = setup.machines(
        addr,
        &[
            "add",
            "--ssh",
            "dan@forge",
            "--name",
            "forge",
            "--remote-dir",
            forge_dir,
        ],
    );
    let out = said(&added);
    assert!(added.status.success(), "{out}");
    assert!(
        out.contains("Reached ") && out.contains("Copied ftll ") && out.contains("forge joined the fleet"),
        "{out}"
    );
    println!("ftll machines add --ssh dan@forge:\n{out}");
    let installed = std::fs::read(forge.join("bin/ftll")).unwrap();
    assert_eq!(
        installed,
        std::fs::read(FTLL).unwrap(),
        "the copy is this build, byte for byte"
    );
    let mut client = Client::connect_as(addr, Some(local_auth(&setup.commander_dir()))).await;
    let fleet = fleet_when(&mut client, "forge online over SSH", |f| {
        online_over_ssh(f, "forge")
    })
    .await;
    assert!(fleet.ssh.iter().any(|job| job.done && job.failure.is_none()));

    // It takes a project, routed over the SSH session. (Its satellite has no agent here, so its
    // threads run in the gateway run below.)
    let folder = root.join("forge-project");
    std::fs::create_dir_all(&folder).unwrap();
    let Ok(Reply::Project { project }) = client
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some("forge".into()),
            project: None,
        }))
        .await
    else {
        panic!("a project on forge")
    };
    assert_eq!(
        project.checkouts.first().map(|c| c.machine.as_str()),
        Some("forge"),
        "{project:?}"
    );

    // Again: the checksum matches, so nothing is copied; it is still the one machine.
    let again = setup.machines(
        addr,
        &[
            "add",
            "--no-copy",
            "--ssh",
            "dan@forge",
            "--name",
            "forge",
            "--remote-dir",
            forge_dir,
        ],
    );
    let out = said(&again);
    assert!(
        again.status.success() && out.contains("has this construct's ftll") && !out.contains("Copied"),
        "{out}"
    );

    // Failures say what went wrong and what to do.
    let unreachable = setup.machines(addr, &["add", "--ssh", "dan@unreachable.invalid"]);
    let out = said(&unreachable);
    assert_eq!(unreachable.status.code(), Some(1), "{out}");
    assert!(
        out.contains("Couldn't find a machine called unreachable.invalid") && out.contains("Check the name"),
        "{out}"
    );
    let taken = setup.machines(
        addr,
        &[
            "add",
            "--ssh",
            "dan@box",
            "--name",
            "hq",
            "--remote-dir",
            forge_dir,
        ],
    );
    assert!(
        said(&taken).contains("A machine called hq is already in this fleet"),
        "{}",
        said(&taken)
    );
    let newer = root.join("newer");
    std::fs::create_dir_all(newer.join("bin")).unwrap();
    script(&newer.join("bin/ftll"), "#!/bin/sh\necho 'ftll 99.0.0'\n");
    let refused = setup.machines(
        addr,
        &[
            "add",
            "--ssh",
            "dan@newer",
            "--name",
            "newer",
            "--remote-dir",
            newer.to_str().unwrap(),
        ],
    );
    let out = said(&refused);
    assert!(
        out.contains("has ftll 99.0.0, which is newer") && out.contains("Update FTLL on this machine first"),
        "{out}"
    );
    assert!(
        std::fs::read_to_string(newer.join("bin/ftll"))
            .unwrap()
            .contains("99.0.0"),
        "the newer ftll is left alone"
    );

    // Its satellite dies: the commander opens the session again.
    let killed = Process::new("pkill")
        .args(["-f", &format!("satellite --stdio --data-dir {forge_dir}")])
        .status()
        .unwrap();
    assert!(killed.success(), "the satellite over SSH was running");
    fleet_when(&mut client, "forge offline", |f| {
        status(f, "forge").is_some_and(|s| s.0 == MachineStatus::Offline)
    })
    .await;
    fleet_when(&mut client, "forge back over SSH", |f| {
        online_over_ssh(f, "forge")
    })
    .await;

    // The commander restarts: `ssh.json` links it again.
    drop(client);
    drop(up);
    let (_up, addr) = setup.up(&["--no-opencode"], "up-again");
    let mut client = Client::connect_as(addr, Some(local_auth(&setup.commander_dir()))).await;
    fleet_when(&mut client, "forge linked again after a restart", |f| {
        online_over_ssh(f, "forge")
    })
    .await;

    // Removed: offline, and kept no more.
    let removed = setup.machines(addr, &["rm", "forge"]);
    assert!(removed.status.success(), "{}", said(&removed));
    fleet_when(&mut client, "forge offline once removed", |f| {
        status(f, "forge").is_some_and(|s| s.0 == MachineStatus::Offline)
    })
    .await;
    let kept = std::fs::read_to_string(setup.commander_dir().join("ssh.json")).unwrap();
    assert!(!kept.contains("forge"), "{kept}");
    let again = setup.machines(addr, &["rm", "forge"]);
    assert!(said(&again).contains("isn't linked over SSH"), "{}", said(&again));
}

fn uid() -> String {
    let out = Process::new("id").arg("-u").output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// The FTLL lines of `launchctl list` and of this user's GUI domain (`launchctl print
/// gui/UID`, where `ftll service install` loads jobs; `list` from a shell outside the GUI session
/// doesn't show that domain), to show what is loaded before and after.
fn ftll_jobs() -> String {
    let lines = |args: &[&str]| {
        let out = Process::new("launchctl").args(args).output().unwrap();
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|line| line.contains("ftll"))
            .map(|line| line.trim().to_owned())
            .collect::<Vec<_>>()
    };
    let mut all = lines(&["list"]);
    all.extend(lines(&["print", &format!("gui/{}", uid())]));
    all.join("\n")
}

/// Unloads `label` from this user's launchd domain, whatever happens to the test.
struct Unload(String);

impl Drop for Unload {
    fn drop(&mut self) {
        let _ = Process::new("launchctl")
            .args(["bootout", &format!("gui/{}/{}", uid(), self.0)])
            .status();
    }
}

#[tokio::test]
#[ignore = "loads a launchd job (its own label, a throwaway folder) and unloads it"]
async fn with_install_the_machine_joins_through_its_own_service_and_needs_no_session() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let setup = Setup::new(&root, false);
    let (_up, addr) = setup.up(&["--no-opencode"], "up");
    let forge = root.join("forge");
    let forge_dir = forge.to_str().unwrap();
    // The label `--install` gives a folder other than `~/.ftll`: its own, never `dev.ftll.*`'s defaults.
    let label = {
        use sha2::Digest;
        let sum = sha2::Sha256::digest(forge_dir.as_bytes());
        format!(
            "dev.ftll.satellite.{}",
            sum[..4].iter().map(|b| format!("{b:02x}")).collect::<String>()
        )
    };
    let _unload = Unload(label.clone());
    println!("launchd's FTLL jobs, before:\n{}", ftll_jobs());

    let added = setup.machines(
        addr,
        &[
            "add",
            "--ssh",
            "dan@forge",
            "--install",
            "--name",
            "forge",
            "--remote-dir",
            forge_dir,
        ],
    );
    let out = said(&added);
    println!("ftll machines add --ssh dan@forge --install:\n{out}");
    assert!(added.status.success(), "{out}");
    assert!(out.contains(&format!("Installed {label} on forge")), "{out}");
    // The install's session is over; no `ssh` runs for forge, and it is online by its own link.
    let mut client = Client::connect_as(addr, Some(local_auth(&setup.commander_dir()))).await;
    let fleet = fleet_when(&mut client, "forge online through its service", |f| {
        status(f, "forge").is_some_and(|(s, route)| s == MachineStatus::Online && route != Some(Route::Ssh))
    })
    .await;
    println!("forge: {:?}", status(&fleet, "forge"));
    let sessions = Process::new("pgrep")
        .args(["-f", &format!("satellite --stdio --data-dir {forge_dir}")])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&sessions.stdout).trim().is_empty(),
        "no SSH session holds it up"
    );
    let during = ftll_jobs();
    println!("launchd's FTLL jobs, while it runs:\n{during}");
    assert!(during.contains(&label), "its service is loaded");
    assert!(
        !std::fs::read_to_string(setup.commander_dir().join("ssh.json"))
            .unwrap_or_default()
            .contains("forge")
    );

    // Cleaned up: unloaded, and its file (under the throwaway home) gone with the folder.
    drop(_unload);
    let plist = root
        .join("remote-home/Library/LaunchAgents")
        .join(format!("{label}.plist"));
    let _ = std::fs::remove_file(plist);
    println!("launchd's FTLL jobs, after:\n{}", ftll_jobs());
    assert!(!ftll_jobs().contains(&label));
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and the e2e gateway"]
async fn a_thread_on_a_machine_added_over_ssh_answers_through_the_gateway() {
    let Some(endpoint) = gateway() else {
        println!("no gateway file: the gateway run is owed");
        return;
    };
    println!("endpoint: the coordinator's gateway, model {}", endpoint.model);
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let setup = Setup::new(&root, true);
    let (_up, addr) = setup.up(&["--no-opencode"], "up");
    let forge = root.join("forge");
    let added = setup.machines(
        addr,
        &[
            "add",
            "--ssh",
            "dan@forge",
            "--name",
            "forge",
            "--remote-dir",
            forge.to_str().unwrap(),
        ],
    );
    let out = said(&added);
    println!("ftll machines add --ssh dan@forge:\n{out}");
    assert!(added.status.success(), "{out}");
    let auth = local_auth(&setup.commander_dir());
    let mut client = Client::connect_as(addr, Some(auth.clone())).await;
    fleet_when(&mut client, "forge online over SSH", |f| {
        online_over_ssh(f, "forge")
    })
    .await;

    // The gateway, once, on the commander, its key on stdin; forge takes it.
    let mut add = Process::new(FTLL)
        .args(["accounts", "--port", &addr.port().to_string(), "--data-dir"])
        .arg(setup.commander_dir())
        .args([
            "add-endpoint",
            "E2E gateway",
            "--base-url",
            &endpoint.base_url,
            "--models",
            &endpoint.model,
        ])
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        add.stdin
            .take()
            .unwrap()
            .write_all(endpoint.key.as_bytes())
            .unwrap();
    }
    assert!(
        add.wait_with_output().unwrap().status.success(),
        "ftll accounts add-endpoint failed"
    );
    let deadline = Instant::now() + WAIT;
    loop {
        let Ok(Reply::Account(credential::Reply::Accounts { accounts })) =
            client.command(Command::Account(credential::Command::List)).await
        else {
            panic!("accounts")
        };
        let on_forge = accounts.iter().any(|a| {
            a.machines
                .iter()
                .any(|m| m.machine.as_str() == "forge" && m.applied == credential::Applied::Applied)
        });
        if on_forge {
            break;
        }
        assert!(Instant::now() < deadline, "forge never took the account");
        // As the other gateway runs wait for accounts: nothing streams an account's state.
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let folder = root.join("forge-project");
    std::fs::create_dir_all(&folder).unwrap();
    let Ok(Reply::Project { project }) = client
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some("forge".into()),
            project: None,
        }))
        .await
    else {
        panic!("a project")
    };
    let model = format!("e2e-gateway/{}", endpoint.model);
    let Ok(Reply::Thread { thread }) = client
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: Some(model.clone()),
            workspace: Default::default(),
            on: Place::Machine {
                machine: "forge".into(),
            },
        }))
        .await
    else {
        panic!("a thread")
    };
    let mut watcher = Client::connect_as(addr, Some(auth)).await;
    watcher
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "Reply with exactly: pong".into(),
            attachments: Default::default(),
            delivery: Default::default(),
        })
        .await
        .unwrap();
    let asked = Instant::now();
    let mut streamed = String::new();
    let outcome = loop {
        let StreamItem::Event(record) = watcher.next_item_within(Duration::from_secs(240)).await else {
            continue;
        };
        match record.event {
            Event::ItemTextAppended { text, .. } => streamed.push_str(&text),
            Event::RunFinished { outcome, .. } => break outcome,
            _ => {}
        }
    };
    println!(
        "forge (over SSH), {model}: run.finished {outcome:?} after {} ms, streamed {streamed:?}",
        asked.elapsed().as_millis()
    );
    assert!(streamed.to_lowercase().contains("pong"), "{streamed:?}");
}
