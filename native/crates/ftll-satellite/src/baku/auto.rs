//! Installing Baku by itself (B1, docs/FLEET.md §9.2): every macOS (Apple silicon) and Linux
//! x86_64 satellite gets the pinned Baku while the `fleet.3d` setting is on, which is the default.
//! The setting is the consent; the tile shows progress and the outcome.
//!
//! - **Only real installs install by themselves.** A satellite installs on its own only with the
//!   default data folder (`~/.ftll`) or `FTLL_INSTALL_TOOLS=1`; `FTLL_INSTALL_TOOLS=0` stops it.
//!   A throwaway data folder (tests, e2e runs) installs nothing unless it asks, so no test
//!   downloads Baku by accident. An admin's Retry on the tile ([`install_now`]) always runs.
//! - **One install at a time**, under [`INSTALL`]; the state is re-read under it.
//! - **Disk.** Nothing installs with less than [`BAKU_MIN_FREE`] free where the data folder is.
//! - Where it stands goes up the uplink as `machine.tools` ([`states`]).

use std::path::Path;
use std::sync::OnceLock;

use ftll_protocol::fleet::{BAKU_MIN_FREE, BAKU_VERSION, CapState, Tool, ToolState};
use ftll_protocol::{ErrorCode, RpcError};
use tokio::sync::{Mutex, watch};

use super::setup;

static STATE: OnceLock<watch::Sender<Vec<ToolState>>> = OnceLock::new();
/// The `fleet.3d` setting for this machine as last applied: on by default.
static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static INSTALL: Mutex<()> = Mutex::const_new(());

fn sender() -> &'static watch::Sender<Vec<ToolState>> {
    STATE.get_or_init(|| watch::channel(Vec::new()).0)
}

/// Where the tools this satellite installs itself stand, now and as they change.
pub fn states() -> watch::Receiver<Vec<ToolState>> {
    sender().subscribe()
}

fn say(state: CapState, reason: Option<String>, version: Option<String>) {
    let now = vec![ToolState {
        tool: Tool::Baku,
        state,
        reason,
        version,
    }];
    sender().send_if_modified(|was| {
        let changed = *was != now;
        *was = now;
        changed
    });
}

/// Whether this satellite installs tools by itself: see the module's notes.
fn installs_by_itself(data: &Path) -> bool {
    match std::env::var("FTLL_INSTALL_TOOLS").as_deref() {
        Ok("1") => true,
        Ok(_) => false,
        Err(_) => {
            std::env::var_os("FTLL_DATA_DIR").is_none()
                && std::env::var_os("HOME").is_some_and(|home| Path::new(&home).join(".ftll") == data)
        }
    }
}

/// Free bytes where `dir` is, from `df -Pk` (POSIX output on macOS and Linux). Blocking.
fn free_bytes(dir: &Path) -> Option<u64> {
    let out = std::process::Command::new("df")
        .arg("-Pk")
        .arg(dir)
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let kb: u64 = text.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()?;
    Some(kb * 1024)
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// The settings say whether 3D is `on` for this machine: install Baku in the background when it
/// should be and isn't. Returns at once.
pub fn want(data: &Path, on: bool) {
    ENABLED.store(on, std::sync::atomic::Ordering::Relaxed);
    if !super::SUPPORTED {
        say(
            CapState::Unavailable,
            Some("Baku needs macOS (Apple silicon) or Linux x86_64".into()),
            None,
        );
        return;
    }
    if !on || !installs_by_itself(data) {
        return;
    }
    let data = data.to_path_buf();
    tokio::spawn(async move {
        if let Err(error) = install_now(&data).await {
            tracing::warn!(%error, "Baku didn't install");
        }
    });
}

/// Whether agents here get `ftll_3d`: Baku has a build for this machine, 3D is on, and Baku is
/// installed or installing (a call made meanwhile says to wait). Cheap: one look at a few files.
pub fn usable() -> bool {
    super::SUPPORTED
        && ENABLED.load(std::sync::atomic::Ordering::Relaxed)
        && (super::program().is_some()
            || sender()
                .borrow()
                .iter()
                .any(|t| t.tool == Tool::Baku && t.state == CapState::Installing))
}

/// Installs the pinned Baku now unless it is there, saying so as it goes. Answers what it did.
pub async fn install_now(data: &Path) -> Result<Vec<String>, RpcError> {
    if !super::SUPPORTED {
        return Err(RpcError::new(
            ErrorCode::Unsupported,
            "Baku needs macOS (Apple silicon) or Linux x86_64",
        ));
    }
    let _one = INSTALL.lock().await;
    let tools = setup::Tools::pinned(data);
    if let Some(version) = setup::installed(&tools.home).await
        && version == BAKU_VERSION
    {
        say(CapState::Available, None, Some(version.clone()));
        return Ok(vec![format!("Baku {version} is installed")]);
    }
    let dir = data.to_path_buf();
    let free = tokio::task::spawn_blocking(move || free_bytes(&dir))
        .await
        .ok()
        .flatten();
    if let Some(free) = free
        && free < BAKU_MIN_FREE
    {
        let reason = format!(
            "Not enough disk for Baku: {} free, needs {}",
            gigabytes(free),
            gigabytes(BAKU_MIN_FREE)
        );
        say(CapState::Unavailable, Some(reason.clone()), None);
        return Err(RpcError::new(ErrorCode::Unsupported, reason));
    }
    say(CapState::Installing, Some("Installing Baku".into()), None);
    match setup::run(&tools, data).await {
        Ok(steps) => {
            // The `baku` label: found again now, before saying so wakes the uplink's look.
            crate::fleet::fresh(std::time::Duration::ZERO).await;
            say(CapState::Available, None, Some(BAKU_VERSION.into()));
            Ok(steps)
        }
        Err(error) => {
            say(CapState::Failed, Some(error.message.clone()), None);
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_default_data_folder_installs_by_itself() {
        // The test process sets neither variable for this folder.
        let data = std::path::Path::new("/tmp/not-a-home/.ftll");
        if std::env::var_os("FTLL_INSTALL_TOOLS").is_none() {
            assert!(!super::installs_by_itself(data));
        }
    }

    /// The real pinned release into a throwaway data folder: run explicitly, it downloads about
    /// 200 MB. `cargo test -p ftll-satellite --lib baku::auto -- --ignored`
    #[tokio::test]
    #[ignore = "downloads Baku's release; run explicitly"]
    async fn the_pinned_release_installs_into_the_data_folder() {
        let dir = tempfile::tempdir().unwrap();
        let steps = super::install_now(dir.path()).await.unwrap();
        assert_eq!(
            steps.last().unwrap(),
            &format!("Installed Baku {}", super::BAKU_VERSION)
        );
        let home = super::super::Home::new(dir.path());
        assert_eq!(
            super::setup::installed(&home).await.as_deref(),
            Some(super::BAKU_VERSION)
        );
        assert!(home.skills().join("baku/SKILL.md").is_file());
        let again = super::install_now(dir.path()).await.unwrap();
        assert_eq!(again, vec![format!("Baku {} is installed", super::BAKU_VERSION)]);
    }

    #[test]
    fn free_space_reads_from_df() {
        let free = super::free_bytes(std::path::Path::new("/")).unwrap();
        assert!(free > 0);
        assert_eq!(super::gigabytes(3_100_000_000), "3.1 GB");
    }
}
