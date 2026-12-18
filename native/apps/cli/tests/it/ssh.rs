#![cfg(target_os = "macos")]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::time::{Duration, Instant};

use ftll_protocol::machine::{Fleet, MachineStatus, Route};
use ftll_protocol::{MachineId, Request, StreamItem};
use ftll_testkit::Client;
use ftll_testkit::fleet::{KEYCHAIN, UP_LISTENING, spawn};

use crate::e2e_two_satellites::accounts::{Stopping, log_file};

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
