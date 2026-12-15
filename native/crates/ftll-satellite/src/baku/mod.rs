//! Baku (B1, docs/FLEET.md §9): the headless Blender agents model with, on this machine.
//!
//! FTLL keeps its own Baku in the satellite's data folder (`<data>/tools`), not in the user's
//! home: the pinned release under `tools/baku`, `ba` linked from `tools/bin`, and Baku's runtime,
//! cache, config and state beside them. So a throwaway data folder means a throwaway Baku, and
//! removing FTLL's data removes it.
//!
//! - [`setup`]: installing the pinned Baku.
//! - [`auto`]: installing it in the background where the `fleet.3d` setting wants it.
//! - [`scene`]: each thread's scene, driven by `ftll_3d`.
//! - [`stage`]: a scene on a stage lane, for the 3D tab.

pub mod auto;
pub mod scene;
pub mod settle;
pub mod setup;
pub mod stage;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use tokio::process::Command;

/// The longest socket path Baku takes, in bytes.
const SOCKET_LIMIT: usize = 100;

/// Where FTLL notes that it set Baku up here, in the satellite's data folder, so `ftll doctor`
/// can say when it went missing.
pub const SET_UP_FILE: &str = "baku.setup";

/// FTLL's own Baku in a data folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    pub data: PathBuf,
}

impl Home {
    pub fn new(data: &Path) -> Self {
        Self {
            data: data.to_path_buf(),
        }
    }

    fn tools(&self) -> PathBuf {
        self.data.join("tools")
    }

    /// The installer's `BAKU_PREFIX`.
    pub fn prefix(&self) -> PathBuf {
        self.tools().join("baku")
    }

    /// The installer's `BAKU_INSTALL`, where it links `ba`.
    pub fn bin(&self) -> PathBuf {
        self.tools().join("bin")
    }

    /// FTLL's own `ba`, installed or not.
    pub fn ba(&self) -> PathBuf {
        self.bin().join("ba")
    }

    /// Baku's skill folder (`baku/SKILL.md` inside), for the agents' config.
    pub fn skills(&self) -> PathBuf {
        self.prefix().join("current").join("skills")
    }

    /// Where Baku keeps its runtime: its session sockets and parked scenes. Under the data folder
    /// when a session's socket path fits Baku's 100-byte limit there (`<run>/sockets/<session>.sock`,
    /// sessions `ftll-thr_` and 32 hex digits); else a short private folder in `/tmp`, named
    /// from the data folder, as Baku's own README advises for a deep home. Made 0700.
    pub fn runtime(&self) -> PathBuf {
        let long = self.tools().join("run");
        let socket = long.as_os_str().len() + "/sockets/".len() + "ftll-thr_".len() + 32 + ".sock".len();
        let dir = if socket < SOCKET_LIMIT {
            long
        } else {
            let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
            for byte in self.data.as_os_str().as_encoded_bytes() {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
            PathBuf::from(format!("/tmp/ftll-baku-{:012x}", hash & 0xffff_ffff_ffff))
        };
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        if let Err(error) = builder.create(&dir) {
            tracing::debug!(%error, dir = %dir.display(), "Baku's runtime folder");
        }
        dir
    }

    /// `ba` with Baku's runtime, cache, config and state kept under the data folder (the runtime
    /// in a short folder when the data folder is too deep for its sockets: [`Home::runtime`]).
    pub fn command(&self, ba: &Path) -> Command {
        let tools = self.tools();
        let mut command = Command::new(ba);
        command
            .env("BAKU_RUNTIME_DIR", self.runtime())
            .env("BAKU_CACHE_DIR", tools.join("cache"))
            .env("XDG_CONFIG_HOME", tools.join("config"))
            .env("XDG_STATE_HOME", tools.join("state"))
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true);
        command
    }
}

/// This satellite's Baku home, once it started.
static HOME: OnceLock<Home> = OnceLock::new();

/// Names this satellite's data folder, once, at start.
pub fn init(data: &Path) {
    let _ = HOME.set(Home::new(data));
}

pub fn home() -> Option<&'static Home> {
    HOME.get()
}

/// The `ba` this machine runs: `FTLL_BAKU_BIN`, else FTLL's own, else `ba` on the PATH, else
/// Baku's default link (`~/.local/bin/ba`), which a satellite started at login may not have on
/// its PATH.
pub fn program() -> Option<PathBuf> {
    if let Some(bin) = std::env::var_os("FTLL_BAKU_BIN").filter(|b| !b.is_empty()) {
        return Some(PathBuf::from(bin));
    }
    let name = if cfg!(windows) { "ba.exe" } else { "ba" };
    home()
        .map(Home::ba)
        .into_iter()
        .chain(
            std::env::var_os("PATH")
                .iter()
                .flat_map(std::env::split_paths)
                .map(|dir| dir.join(name)),
        )
        .chain(
            std::env::var_os("HOME")
                .filter(|h| !h.is_empty())
                .map(|h| PathBuf::from(h).join(".local/bin").join(name)),
        )
        .find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file()))
}

/// `ba 0.6.1 (6f66abc 2026-12-13)` → `0.6.1`.
pub fn version(text: &str) -> Option<String> {
    text.split_whitespace()
        .skip_while(|w| *w != "ba")
        .nth(1)
        .filter(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(str::to_owned)
}

/// Whether Baku has a build for this machine: macOS on Apple silicon, Linux on x86_64.
pub const SUPPORTED: bool = cfg!(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "x86_64")
));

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
    /// A deep data folder (a macOS temp folder) moves the runtime somewhere short; a usual one
    /// keeps it under the data folder.
    #[test]
    fn baku_sockets_always_fit_their_path_limit() {
        let deep = super::Home::new(std::path::Path::new(
            "/private/var/folders/xy/abcdefghijklmnopqrstuvw0000gn/T/.tmpAbCdEf/studio",
        ));
        let run = deep.runtime();
        assert!(
            run.to_string_lossy().starts_with("/tmp/ftll-baku-"),
            "{}",
            run.display()
        );
        let socket = run
            .join("sockets")
            .join(format!("ftll-thr_{}.sock", "0".repeat(32)));
        assert!(
            socket.as_os_str().len() < super::SOCKET_LIMIT,
            "{}",
            socket.display()
        );
        assert_eq!(run, deep.runtime(), "the same folder each time");
        let _ = std::fs::remove_dir(&run);
        // A short data folder keeps its runtime: a temporary one, never a real home.
        let short = tempfile::Builder::new().prefix("b").tempdir_in("/tmp").unwrap();
        let usual = super::Home::new(short.path());
        assert_eq!(usual.runtime(), short.path().join("tools/run"));
    }

    #[test]
    fn versions_read_the_way_ba_prints_them() {
        assert_eq!(
            super::version("ba 0.6.1 (6f66abc 2026-12-13)\n").as_deref(),
            Some("0.6.1")
        );
        assert_eq!(
            super::version("Installed ba 0.7.0-dev.3").as_deref(),
            Some("0.7.0-dev.3")
        );
        assert_eq!(super::version("ba: command not found").as_deref(), None);
    }
}
