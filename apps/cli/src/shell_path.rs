//! Finding `opencode` when `ftll` starts without a shell's `PATH`.
//!
//! An app opened from Finder or the Dock, and so the `ftll up` it starts, gets launchd's bare
//! `PATH` (`/usr/bin:/bin:/usr/sbin:/sbin`), which has neither `opencode` nor the `node` it runs
//! on. When `opencode` isn't on `PATH`, this asks the user's login shell for its `PATH`, as a
//! terminal would have it, and runs `opencode serve` with that.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use ftll_opencode::ServerConfig;

use crate::service::output_within;

/// How long the login shell may take to start and print its `PATH`; slow shell configurations
/// exist, and past this FTLL starts without agents rather than hang.
const PATIENCE: Duration = Duration::from_secs(5);
/// Marks the `PATH` in the shell's output, which a chatty profile may add lines to.
const MARK: &str = "__FTLL_PATH__";

/// `name` in one of the folders of a `PATH`.
pub fn find_on(name: &str, path: &OsStr) -> Option<PathBuf> {
    let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(path)
        .map(|dir| dir.join(&name))
        .find(|path| path.is_file())
}

/// The `PATH` between the marks in a shell's output.
fn marked(output: &str) -> Option<&str> {
    let (_, rest) = output.split_once(MARK)?;
    let (path, _) = rest.split_once(MARK)?;
    let path = path.trim();
    (!path.is_empty()).then_some(path)
}

/// The `PATH` the user's login shell sets up, or `None` if it didn't say in time.
pub(crate) fn login_path() -> Option<String> {
    let shell = std::env::var_os("SHELL")
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "/bin/sh".into());
    let mut command = Command::new(shell);
    // Login and interactive, so both the profile and the rc file run, as in a terminal.
    command
        .args(["-l", "-i", "-c"])
        .arg(format!("printf '{MARK}%s{MARK}' \"$PATH\""));
    let output = output_within(command, PATIENCE).ok()?;
    marked(&String::from_utf8_lossy(&output.stdout)).map(str::to_owned)
}

/// Gives `opencode serve` the login shell's `PATH` when the default `opencode` isn't on this
/// process's. Leaves a `--opencode-bin` alone.
pub fn find_opencode(config: &mut Option<ServerConfig>) {
    let Some(config) = config else { return };
    if config.binary != std::path::Path::new("opencode") {
        return;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    if find_on("opencode", &path).is_some() {
        return;
    }
    match login_path() {
        Some(login) if find_on("opencode", OsStr::new(&login)).is_some() => {
            tracing::info!("opencode is not on PATH; using the login shell's PATH");
            config.env.push(("PATH".into(), login.into()));
        }
        _ => tracing::warn!("opencode is on neither PATH nor the login shell's PATH"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_is_read_between_the_marks() {
        assert_eq!(
            marked("Welcome!\n__FTLL_PATH__/opt/homebrew/bin:/usr/bin__FTLL_PATH__"),
            Some("/opt/homebrew/bin:/usr/bin")
        );
        assert_eq!(marked("__FTLL_PATH____FTLL_PATH__"), None);
        assert_eq!(marked("no marks"), None);
    }

    #[test]
    fn find_on_looks_in_each_folder() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        std::fs::write(bin.join("opencode"), "").unwrap();
        let path = std::env::join_paths([dir.path().join("none"), bin.clone()]).unwrap();
        assert_eq!(find_on("opencode", &path), Some(bin.join("opencode")));
        assert_eq!(find_on("node", &path), None);
    }
}
