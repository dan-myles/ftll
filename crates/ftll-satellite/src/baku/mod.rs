//! Baku (B1, docs/FLEET.md §9): the headless Blender agents model with, on this machine.
//!
//! - [`setup`]: installing the pinned Baku, as an admin confirmed.
//! - Finding `ba`: [`program`].

pub mod setup;

use std::path::{Path, PathBuf};

/// Where FTLL notes that it set Baku up here, in the satellite's data folder, so `ftll doctor`
/// can say when it went missing.
pub const SET_UP_FILE: &str = "baku.setup";

/// The `ba` this machine runs: `FTLL_BAKU_BIN`, else `ba` on the PATH, else where Baku's
/// installer links it (`$BAKU_INSTALL`, by default `~/.local/bin`), which a satellite started at
/// login may not have on its PATH.
pub fn program() -> Option<PathBuf> {
    if let Some(bin) = std::env::var_os("FTLL_BAKU_BIN").filter(|b| !b.is_empty()) {
        return Some(PathBuf::from(bin));
    }
    let name = if cfg!(windows) { "ba.exe" } else { "ba" };
    std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join(name))
        .chain(std::env::var_os("BAKU_INSTALL").map(|d| PathBuf::from(d).join(name)))
        .chain(home().map(|h| h.join(".local/bin").join(name)))
        .find(|p| is_program(p))
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).filter(|h| !h.as_os_str().is_empty())
}

fn is_program(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file())
}

/// `ba 0.6.1 (6f66abc 2026-12-13)` → `0.6.1`.
pub fn version(text: &str) -> Option<String> {
    text.split_whitespace()
        .skip_while(|w| *w != "ba")
        .nth(1)
        .filter(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(str::to_owned)
}

/// Whether Baku renders on a GPU here: Metal on Apple silicon always; NVIDIA on Linux, when
/// `nvidia-smi -L` lists a card. Blocking.
pub fn has_gpu() -> bool {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return true;
    }
    if cfg!(target_os = "linux") {
        return std::process::Command::new("nvidia-smi")
            .arg("-L")
            .stdin(std::process::Stdio::null())
            .output()
            .is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).contains("GPU "));
    }
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions_read_the_way_ba_prints_them() {
        assert_eq!(super::version("ba 0.6.1 (6f66abc 2026-12-13)\n").as_deref(), Some("0.6.1"));
        assert_eq!(super::version("Installed ba 0.7.0-dev.3").as_deref(), Some("0.7.0-dev.3"));
        assert_eq!(super::version("ba: command not found").as_deref(), None);
    }
}
