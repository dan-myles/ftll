//! The service as a launchd agent in this user's GUI session (`gui/<uid>`), or in their
//! background session (`user/<uid>`) when there is no GUI session, as over SSH.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::files::{self, Installed};
use super::{Manager, Spec, Status, checked, manage};

pub struct Launchd {
    uid: String,
}

impl Launchd {
    pub fn new() -> Result<Self, String> {
        let output = checked("id", &["-u"])?;
        let uid = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if uid.is_empty() || !uid.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("`id -u` printed {uid:?}, not a user id"));
        }
        Ok(Launchd { uid })
    }

    fn domains(&self) -> [String; 2] {
        [format!("gui/{}", self.uid), format!("user/{}", self.uid)]
    }

    /// The domain that has `label` loaded, and what `launchctl print` said about it.
    fn loaded(&self, label: &str) -> Result<Option<(String, String)>, String> {
        for domain in self.domains() {
            let target = format!("{domain}/{label}");
            let output = manage("launchctl", &["print", &target])?;
            if output.status.success() {
                return Ok(Some((
                    target,
                    String::from_utf8_lossy(&output.stdout).into_owned(),
                )));
            }
        }
        Ok(None)
    }
}

/// The top-level `name = value` lines of `launchctl print`, which are indented by one tab.
pub fn print_fields(text: &str) -> Vec<(&str, &str)> {
    text.lines()
        .filter(|line| line.starts_with('\t') && !line.starts_with("\t\t"))
        .filter_map(|line| line.trim().split_once(" = "))
        .collect()
}

/// Fills `status` from `launchctl print`'s fields.
pub fn read_print(text: &str, status: &mut Status) {
    status.loaded = true;
    for (name, value) in print_fields(text) {
        match name {
            "state" => status.state = value.to_owned(),
            "pid" => status.pid = value.parse().ok(),
            "last exit code" if value != "(never exited)" => {
                status.last_exit.get_or_insert_with(|| value.to_owned());
            }
            "last terminating signal" => status.last_exit = Some(value.to_owned()),
            _ => {}
        }
    }
}

impl Manager for Launchd {
    fn file(&self, label: &str) -> std::io::Result<PathBuf> {
        let home = std::env::var_os("HOME")
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "HOME is not set"))?;
        Ok(PathBuf::from(home)
            .join("Library/LaunchAgents")
            .join(format!("{label}.plist")))
    }

    fn render(&self, spec: &Spec) -> String {
        files::plist(spec)
    }

    fn parse(&self, text: &str) -> Option<Installed> {
        files::parse_plist(text)
    }

    fn load(&self, label: &str, file: &Path) -> Result<(), String> {
        // A reinstall replaces what runs: stop the old one first.
        self.unload(label, file)?;
        let file = file.display().to_string();
        let mut errors = Vec::new();
        for domain in self.domains() {
            match checked("launchctl", &["bootstrap", &domain, &file]) {
                Ok(_) => return Ok(()),
                Err(error) => errors.push(error),
            }
        }
        Err(errors.join("; "))
    }

    fn unload(&self, label: &str, _: &Path) -> Result<(), String> {
        let Some((target, _)) = self.loaded(label)? else {
            return Ok(());
        };
        checked("launchctl", &["bootout", &target])?;
        // `bootout` returns once the job is told to go; wait until launchd has forgotten it.
        let deadline = Instant::now() + super::COMMAND_PATIENCE;
        while self.loaded(label)?.is_some() {
            if Instant::now() >= deadline {
                return Err(format!("{target} is still loaded after `launchctl bootout`"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    fn query(&self, label: &str, status: &mut Status) -> Result<(), String> {
        if let Some((_, printed)) = self.loaded(label)? {
            read_print(&printed, status);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRINTED: &str = "gui/501/dev.ftll.test-up = {
\tactive count = 1
\tpath = /Users/me/Library/LaunchAgents/dev.ftll.test-up.plist
\ttype = LaunchAgent
\tstate = running

\tprogram = /Users/me/ftll
\targuments = {
\t\t/Users/me/ftll
\t\tup
\t}

\tstdout path = /tmp/x/logs/dev.ftll.test-up.log
\truns = 2
\tpid = 4242
\tlast terminating signal = Killed: 9
\tlast exit code = (never exited)
\tspawn type = interactive (4)
\tproperties = keepalive | runatload | inferred program
}
";

    #[test]
    fn launchctl_print_says_running_with_its_pid() {
        let mut status = Status::default();
        read_print(PRINTED, &mut status);
        assert!(status.loaded);
        assert_eq!(status.state, "running");
        assert_eq!(status.pid, Some(4242));
        assert_eq!(status.last_exit.as_deref(), Some("Killed: 9"));
    }

    #[test]
    fn a_waiting_job_has_no_pid() {
        let printed = "gui/501/x = {\n\tstate = not running\n\tlast exit code = 1\n}\n";
        let mut status = Status::default();
        read_print(printed, &mut status);
        assert_eq!(status.state, "not running");
        assert_eq!(status.pid, None);
        assert_eq!(status.last_exit.as_deref(), Some("1"));
    }
}
