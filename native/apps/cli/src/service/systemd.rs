//! The service as a systemd user unit, managed with `systemctl --user`.

use std::path::{Path, PathBuf};

use super::files::{self, Installed};
use super::{Manager, Spec, Status, checked, manage};

pub struct Systemd;

fn unit_name(label: &str) -> String {
    format!("{label}.service")
}

/// Fills `status` from `systemctl --user show -p …` output: `Name=value` lines.
pub fn read_show(text: &str, status: &mut Status) {
    let fields: std::collections::HashMap<&str, &str> =
        text.lines().filter_map(|line| line.split_once('=')).collect();
    status.loaded = fields.get("LoadState") == Some(&"loaded");
    let active = fields.get("ActiveState").copied().unwrap_or_default();
    let sub = fields.get("SubState").copied().unwrap_or_default();
    status.state = match (active, sub) {
        ("", _) => String::new(),
        (active, "") => active.to_owned(),
        (active, sub) => format!("{active} ({sub})"),
    };
    status.pid = fields
        .get("MainPID")
        .and_then(|pid| pid.parse::<u32>().ok())
        .filter(|&pid| pid > 0);
    let code = fields.get("ExecMainCode").copied().unwrap_or_default();
    let exit = fields.get("ExecMainStatus").copied().unwrap_or_default();
    // ExecMainCode is 0 before the first exit, 1 for an exit, 2 for a kill, 3 for a dump.
    status.last_exit = match code {
        "1" => Some(exit.to_owned()),
        "2" | "3" => Some(format!("signal {exit}")),
        _ => None,
    };
}

impl Manager for Systemd {
    fn file(&self, label: &str) -> std::io::Result<PathBuf> {
        let config = match std::env::var_os("XDG_CONFIG_HOME").filter(|dir| !dir.is_empty()) {
            Some(dir) => PathBuf::from(dir),
            None => PathBuf::from(
                std::env::var_os("HOME")
                    .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "HOME is not set"))?,
            )
            .join(".config"),
        };
        Ok(config.join("systemd/user").join(unit_name(label)))
    }

    fn render(&self, spec: &Spec) -> String {
        files::unit(spec)
    }

    fn parse(&self, text: &str) -> Option<Installed> {
        files::parse_unit(text)
    }

    fn load(&self, label: &str, _: &Path) -> Result<(), String> {
        let unit = unit_name(label);
        checked("systemctl", &["--user", "daemon-reload"])?;
        checked("systemctl", &["--user", "enable", &unit])?;
        // `restart` starts it, or replaces one a reinstall changed.
        checked("systemctl", &["--user", "restart", &unit])?;
        Ok(())
    }

    fn unload(&self, label: &str, file: &Path) -> Result<(), String> {
        let unit = unit_name(label);
        // Fails when the unit isn't loaded, which is what this wants anyway.
        let _ = manage("systemctl", &["--user", "disable", "--now", &unit])?;
        match std::fs::remove_file(file) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", file.display())),
        }
        checked("systemctl", &["--user", "daemon-reload"])?;
        let _ = manage("systemctl", &["--user", "reset-failed", &unit]);
        Ok(())
    }

    fn query(&self, label: &str, status: &mut Status) -> Result<(), String> {
        let output = checked(
            "systemctl",
            &[
                "--user",
                "show",
                &unit_name(label),
                "-p",
                "LoadState,ActiveState,SubState,MainPID,ExecMainCode,ExecMainStatus",
            ],
        )?;
        read_show(&String::from_utf8_lossy(&output.stdout), status);
        Ok(())
    }

    fn after_install(&self) -> Option<String> {
        let user = std::env::var("USER").ok()?;
        let output = manage("loginctl", &["show-user", &user, "-p", "Linger"]).ok()?;
        let linger = String::from_utf8_lossy(&output.stdout);
        (linger.trim() == "Linger=no").then(|| {
            format!(
                "It stops when you log out. To keep it running, and start it at boot: loginctl enable-linger {user}"
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systemctl_show_says_running_with_its_pid() {
        let shown = "LoadState=loaded\nActiveState=active\nSubState=running\nMainPID=812\nExecMainCode=0\nExecMainStatus=0\n";
        let mut status = Status::default();
        read_show(shown, &mut status);
        assert!(status.loaded);
        assert_eq!(status.state, "active (running)");
        assert_eq!(status.pid, Some(812));
        assert_eq!(status.last_exit, None);
    }

    #[test]
    fn a_killed_unit_waiting_to_restart_has_no_pid() {
        let shown = "LoadState=loaded\nActiveState=activating\nSubState=auto-restart\nMainPID=0\nExecMainCode=2\nExecMainStatus=9\n";
        let mut status = Status::default();
        read_show(shown, &mut status);
        assert_eq!(status.pid, None);
        assert_eq!(status.state, "activating (auto-restart)");
        assert_eq!(status.last_exit.as_deref(), Some("signal 9"));
        let mut gone = Status::default();
        read_show(
            "LoadState=not-found\nActiveState=inactive\nSubState=dead\nMainPID=0\n",
            &mut gone,
        );
        assert!(!gone.loaded);
    }
}
