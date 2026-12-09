//! Starting this machine's `ftlld` when the app finds none running.
//!
//! The daemon outlives the app that started it: it is the machine's, not the window's, and agent
//! runs keep going after the window closes. The next app launch connects to it.

use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub struct LocalDaemon {
    /// The `ftlld` binary, or `None` to look beside this executable, then on `PATH`.
    pub binary: Option<PathBuf>,
    pub port: u16,
}

fn binary_name() -> String {
    format!("ftlld{}", std::env::consts::EXE_SUFFIX)
}

impl LocalDaemon {
    pub fn new(port: u16) -> Self {
        Self { binary: None, port }
    }

    fn binary(&self) -> PathBuf {
        if let Some(binary) = &self.binary {
            return binary.clone();
        }
        let beside = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join(binary_name())))
            .filter(|path| path.is_file());
        beside.unwrap_or_else(|| PathBuf::from(binary_name()))
    }

    /// Starts `ftlld` detached from this process; it keeps running after the app exits.
    pub fn spawn(&self) -> std::io::Result<()> {
        let binary = self.binary();
        let mut command = Command::new(&binary);
        command
            .args(["--port", &self.port.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Its own process group, so Ctrl-C in the app's terminal doesn't stop the daemon too.
            command.process_group(0);
        }
        let child = command
            .spawn()
            .map_err(|error| std::io::Error::new(error.kind(), format!("{}: {error}", binary.display())))?;
        tracing::info!(pid = child.id(), binary = %binary.display(), "started ftlld");
        Ok(())
    }
}
