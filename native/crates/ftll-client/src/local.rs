//! Starting this machine's FTLL (`ftll up`) when the app finds none running.
//!
//! It outlives the app that started it: it is the machine's, not the window's, and agent runs keep
//! going after the window closes. The next app launch connects to it.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use ftll_link::pairing;
use ftll_protocol::machine::Credential;

#[derive(Debug, Clone)]
pub struct LocalDaemon {
    /// The `ftll` binary, or `None` to look beside this executable, then on `PATH`.
    pub binary: Option<PathBuf>,
    pub port: u16,
}

fn binary_name() -> String {
    format!("ftll{}", std::env::consts::EXE_SUFFIX)
}

impl LocalDaemon {
    pub fn new(port: u16) -> Self {
        Self { binary: None, port }
    }

    fn binary(&self) -> PathBuf {
        match &self.binary {
            Some(binary) => binary.clone(),
            None => ftll_binary(),
        }
    }

    /// Recheck at each start. The window can outlive a service install or reconnect
    /// between stop and restart. False means another owner will bring the link back.
    pub fn spawn(&self) -> std::io::Result<bool> {
        if let Some(root) = crate::role::root() {
            if crate::role::service(&root)?.is_some() {
                return Ok(false);
            }
            let path = root
                .join(pairing::COMMANDER_FOLDER)
                .join(ftll_release::install::HANDOVER);
            match std::fs::File::open(path) {
                Ok(file) if file.try_lock().is_err() => return Ok(false),
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        let binary = self.binary();
        let mut command = Command::new(&binary);
        command
            .args(["up", "--port", &self.port.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Its own process group, so Ctrl-C in the app's terminal doesn't stop it too.
            command.process_group(0);
        }
        let child = command
            .spawn()
            .map_err(|error| std::io::Error::new(error.kind(), format!("{}: {error}", binary.display())))?;
        tracing::info!(pid = child.id(), binary = %binary.display(), "started ftll up");
        Ok(true)
    }
}

/// The `ftll` beside this executable (in `FTLL.app`), else the one on `PATH`.
pub fn ftll_binary() -> PathBuf {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(binary_name())))
        .filter(|path| path.is_file());
    beside.unwrap_or_else(|| PathBuf::from(binary_name()))
}

// Roles (O2)
/// The login service setup installs for this Mac's commander.
pub const SERVICE: &str = "dev.ftll.up";

/// Makes this Mac's FTLL a login service: runs `ftll service install --role up --replace`, which
/// writes a launch agent (macOS) or a systemd user unit (Linux) for `ftll up` on `port` with the
/// data folder `data_dir`, stops the `ftll up` the app started, and starts the service in its
/// place. Returns what the install said. Blocking: it waits for the service to run.
pub fn install_service(port: u16, data_dir: &std::path::Path) -> Result<String, String> {
    let binary = ftll_binary();
    let output = Command::new(&binary)
        .args(["service", "install", "--role", "up", "--replace", "--data-dir"])
        .arg(data_dir)
        .args(["--", "--port", &port.to_string()])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{}: {error}", binary.display()))?;
    let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
    if output.status.success() {
        Ok(said(&output.stdout))
    } else {
        let error = said(&output.stderr);
        Err(error
            .strip_prefix("ftll service: ")
            .unwrap_or(&error)
            .lines()
            .next()
            .unwrap_or("The service didn't install.")
            .to_owned())
    }
}

// Trust
/// `Hello.auth` for this machine's commander: its local token, from `FTLL_DATA_DIR/commander`
/// (`~/.ftll/commander` by default), when there is one. A satellite ignores it.
pub fn local_auth() -> Option<String> {
    let root = match std::env::var_os("FTLL_DATA_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => {
            PathBuf::from(std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?).join(".ftll")
        }
    };
    let path = root.join(pairing::COMMANDER_FOLDER).join(pairing::LOCAL_TOKEN);
    match pairing::read_local_token(&path) {
        Ok(token) => token.map(|token| Credential::Local(token).to_auth()),
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "could not read the construct's local token");
            None
        }
    }
}
