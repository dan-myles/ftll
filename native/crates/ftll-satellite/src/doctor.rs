//! Onboarding's agent check (`setup.doctor`), run here because this machine runs the agents: the
//! harness binary and its version, whether its server answers, whether it has a model of the
//! user's own, and the data folder. `setup.fix` runs the fix a failed check offers, then checks
//! again. The sentences match `ftll doctor`'s.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ftll_protocol::setup::{Check, Fix, Report, Verdict};
use ftll_protocol::{ErrorCode, MachineId, RpcError};
use futures_util::future::BoxFuture;

/// How long `opencode --version` may take.
const VERSION_WAIT: Duration = Duration::from_secs(10);
/// How long `npm install` may take.
const INSTALL_WAIT: Duration = Duration::from_secs(300);
/// The npm package OpenCode ships as.
pub const OPENCODE_PACKAGE: &str = "@opencode/cli";

/// What the running harness says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Health {
    pub version: String,
    /// The model it uses when a thread names none, `provider/model`; `None` when the user has
    /// signed in to nothing.
    pub default_model: Option<String>,
}

/// The running agent harness, as the doctor asks it.
pub trait Harness: Send + Sync {
    fn health(&self) -> BoxFuture<'_, Result<Health, String>>;

    /// Whether its server started. One that failed to start at boot ([`crate::deferred`]) isn't.
    fn started(&self) -> bool {
        true
    }

    /// Starts its server if it isn't running: after a fix installed what it needed.
    fn start(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

impl Harness for ftll_opencode::OpenCode {
    fn health(&self) -> BoxFuture<'_, Result<Health, String>> {
        Box::pin(async move {
            let client = self.client().ok_or("OpenCode's server isn't running")?;
            let version = client.version().await.map_err(|error| error.to_string())?;
            let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
            let default_model = client
                .default_model(&home)
                .await
                .ok()
                .flatten()
                .and_then(|model| {
                    let provider = model.get("providerID")?.as_str()?;
                    let id = model.get("id").or_else(|| model.get("modelID"))?.as_str()?;
                    Some(format!("{provider}/{id}"))
                });
            Ok(Health {
                version,
                default_model,
            })
        })
    }
}

/// Set once the backend is up.
pub type HarnessSlot = Arc<OnceLock<Arc<dyn Harness>>>;

/// What the doctor needs to know about this satellite.
pub struct Doctor {
    pub machine: MachineId,
    pub data_dir: PathBuf,
    /// The `opencode` binary configured; `None` when this satellite runs without an agent backend.
    pub binary: Option<PathBuf>,
    pub harness: HarnessSlot,
    /// Restarts the backend with the config and secrets it runs with now.
    pub applier: Option<Arc<crate::loadout::Applier>>,
    /// The npm that installs OpenCode (`FTLL_NPM` names another, for tests).
    pub npm: PathBuf,
    /// One fix at a time.
    fixing: tokio::sync::Mutex<()>,
}

impl Doctor {
    pub fn new(machine: MachineId, data_dir: PathBuf, binary: Option<PathBuf>, harness: HarnessSlot) -> Self {
        Self {
            machine,
            data_dir,
            binary,
            harness,
            applier: None,
            npm: std::env::var_os("FTLL_NPM").map_or_else(|| PathBuf::from("npm"), PathBuf::from),
            fixing: tokio::sync::Mutex::new(()),
        }
    }

    /// Every check, in the order the app shows them.
    pub async fn report(&self) -> Report {
        let pinned = ftll_opencode::http::OPENCODE_VERSION;
        let mut checks = Vec::new();
        let health = match self.harness.get() {
            Some(harness) => Some(harness.health().await),
            None => None,
        };
        // A working server can outlive an upgrade or downgrade of the executable.
        // Report that server first, then explain which version a restart would use.
        let mut restart_note = None;
        match &self.binary {
            None => checks.push(Check {
                id: "opencode".into(),
                verdict: Verdict::Fail,
                sentence: format!(
                    "FTLL runs without an agent on {}: it was started with --no-opencode.",
                    self.machine
                ),
                next: Some("Quit FTLL and start it again without --no-opencode.".into()),
                fix: None,
            }),
            // Resolved now, not at boot: an install since then puts it on `PATH`.
            Some(binary) => {
                let configured = binary.clone();
                let resolved = tokio::task::spawn_blocking(move || resolve(&configured))
                    .await
                    .unwrap_or_else(|_| binary.clone());
                let installed = opencode_version(&resolved).await;
                let answering = health.as_ref().and_then(|h| h.as_ref().ok());
                if let (Some(server), Ok(version)) = (answering, &installed)
                    && server.version == pinned
                    && version != pinned
                {
                    restart_note = Some(restart_check(binary, version, pinned));
                } else {
                    checks.push(binary_check(&resolved, &installed, pinned));
                }
            }
        }
        // Its server.
        let harness = match (&health, &self.binary) {
            (Some(Ok(health)), _) => {
                checks.push(Check {
                    id: "server".into(),
                    verdict: Verdict::Ok,
                    sentence: format!(
                        "OpenCode {} answers on {}, with its own password.",
                        health.version, self.machine
                    ),
                    next: None,
                    fix: None,
                });
                Some(format!("OpenCode {}", health.version))
            }
            (Some(Err(error)), _) => {
                let binary_failed = checks
                    .iter()
                    .any(|c| c.id == "opencode" && c.verdict == Verdict::Fail);
                let started = self.harness.get().is_some_and(|h| h.started());
                checks.push(Check {
                    id: "server".into(),
                    verdict: Verdict::Fail,
                    sentence: if started {
                        format!("OpenCode's server isn't answering: {error}")
                    } else {
                        format!("OpenCode isn't running on {}: {error}", self.machine)
                    },
                    // Missing or the wrong version: the install's fix starts it too.
                    next: Some(if binary_failed {
                        "It starts once OpenCode is installed.".into()
                    } else {
                        "Start it again.".into()
                    }),
                    fix: (!binary_failed).then_some(Fix::RestartOpenCode),
                });
                None
            }
            (None, Some(_)) => {
                checks.push(Check {
                    id: "server".into(),
                    verdict: Verdict::Fail,
                    sentence: "OpenCode's server hasn't started.".into(),
                    next: Some("Start it.".into()),
                    fix: Some(Fix::RestartOpenCode),
                });
                None
            }
            (None, None) => None,
        };
        checks.extend(restart_note);
        // Models.
        if let Some(Ok(health)) = &health {
            checks.push(match &health.default_model {
                Some(model) => Check {
                    id: "models".into(),
                    verdict: Verdict::Ok,
                    sentence: format!("New threads use {model}."),
                    next: None,
                    fix: None,
                },
                None => Check {
                    id: "models".into(),
                    verdict: Verdict::Note,
                    sentence: format!(
                        "No provider is signed in, so new threads use the free {}.",
                        ftll_opencode::http::FALLBACK_MODEL
                    ),
                    next: Some("Sign in to one any time with `opencode auth login`.".into()),
                    fix: None,
                },
            });
        }
        // The data folder.
        let dir = self.data_dir.clone();
        let writable = tokio::task::spawn_blocking(move || writable(&dir))
            .await
            .unwrap_or(false);
        checks.push(if writable {
            Check {
                id: "data".into(),
                verdict: Verdict::Ok,
                sentence: format!("Threads and their history are kept in {}.", tilde(&self.data_dir)),
                next: None,
                fix: None,
            }
        } else {
            Check {
                id: "data".into(),
                verdict: Verdict::Fail,
                sentence: format!("FTLL can't write to {}.", tilde(&self.data_dir)),
                next: Some(format!(
                    "Make {} yours and writable, then start FTLL again.",
                    tilde(&self.data_dir)
                )),
                fix: None,
            }
        });
        Report {
            machine: self.machine.clone(),
            checks,
            harness,
        }
    }

    /// Runs `fix`, then checks again.
    pub async fn fix(&self, fix: Fix) -> Result<Report, RpcError> {
        let _one = self.fixing.lock().await;
        let failed = |message: String| RpcError::new(ErrorCode::Backend, message);
        match fix {
            Fix::InstallOpenCode => {
                drop(_one);
                self.install(ftll_opencode::http::OPENCODE_VERSION).await?;
            }
            Fix::RestartOpenCode => self.restart().await.map_err(failed)?,
        }
        Ok(self.report().await)
    }

    // Self-update (U6)
    /// Installs OpenCode `version` with npm, then starts it again. Only a version FTLL supports
    /// (beside its OpenAPI file); any other is refused before anything runs.
    pub async fn install(&self, version: &str) -> Result<(), RpcError> {
        let _one = self.fixing.lock().await;
        let failed = |message: String| RpcError::new(ErrorCode::Backend, message);
        let supported = ftll_opencode::http::supported_versions();
        if !supported.contains(&version) {
            return Err(RpcError::new(
                ErrorCode::Unsupported,
                format!(
                    "FTLL speaks to OpenCode {}; {version} isn't one it has been checked against",
                    supported.join(", ")
                ),
            ));
        }
        let package = format!("{OPENCODE_PACKAGE}@{version}");
        let installed = tokio::process::Command::new(&self.npm)
            .args(["install", "--global", "--no-fund", "--no-audit", &package])
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output();
        let output = tokio::time::timeout(INSTALL_WAIT, installed)
            .await
            .map_err(|_| {
                failed(format!(
                    "npm took over {} s to install {package}.",
                    INSTALL_WAIT.as_secs()
                ))
            })?
            .map_err(|error| {
                failed(format!(
                    "npm didn't run ({error}). FTLL installs OpenCode with npm: install Node.js first."
                ))
            })?;
        if !output.status.success() {
            return Err(failed(format!(
                "npm couldn't install {package}: {}",
                tail(&output.stderr)
            )));
        }
        // A running server keeps the binary it started with: start it again on the new one.
        // One that never started starts now, without restarting FTLL.
        if self.harness.get().is_some() {
            self.restart().await.map_err(failed)?;
        }
        Ok(())
    }

    /// Starts the server if it never started, or starts it again on what it runs with now.
    async fn restart(&self) -> Result<(), String> {
        if let Some(harness) = self.harness.get()
            && !harness.started()
        {
            return harness.start().await;
        }
        match &self.applier {
            Some(applier) => applier.restart_backend().await,
            None => Err("this machine can't restart its agent server".into()),
        }
    }
}

/// Answers one `setup.*` command this machine runs.
pub async fn answer(
    doctor: Option<&Doctor>,
    command: ftll_protocol::setup::Command,
) -> Result<ftll_protocol::Reply, RpcError> {
    use ftll_protocol::setup::{Command, Reply};
    let Some(doctor) = doctor else {
        return Err(RpcError::new(
            ErrorCode::Unsupported,
            "this machine can't check itself",
        ));
    };
    let report = match command {
        Command::Doctor { .. } => doctor.report().await,
        Command::Fix { fix, .. } => doctor.fix(fix).await?,
        _ => {
            return Err(RpcError::new(
                ErrorCode::Unsupported,
                "that command is for the construct, not a machine",
            ));
        }
    };
    Ok(ftll_protocol::Reply::Setup(Reply::Report { report }))
}

/// `binary` as found on `PATH` when it names no folder.
pub fn resolve(binary: &Path) -> PathBuf {
    if binary.components().count() > 1 {
        return binary.to_owned();
    }
    std::env::var_os("PATH")
        .and_then(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join(binary))
                .find(|candidate| candidate.is_file())
        })
        .unwrap_or_else(|| binary.to_owned())
}

/// `opencode --version`, or why it couldn't say.
async fn opencode_version(binary: &Path) -> Result<String, String> {
    let run = tokio::process::Command::new(binary)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = match tokio::time::timeout(VERSION_WAIT, run).await {
        Err(_) => return Err("it didn't answer --version".into()),
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => return Err("missing".into()),
        Ok(Err(error)) => return Err(error.to_string()),
        Ok(Ok(output)) => output,
    };
    let printed = String::from_utf8_lossy(&output.stdout);
    parse_version(&printed)
        .map(str::to_owned)
        .ok_or_else(|| format!("it printed no version ({})", printed.trim()))
}

/// `opencode v2.4.6` or `2.4.6` to `2.4.6`.
fn parse_version(output: &str) -> Option<&str> {
    output
        .split_whitespace()
        .map(|word| word.trim_start_matches('v'))
        .find(|word| word.split('.').count() >= 3 && word.starts_with(|c: char| c.is_ascii_digit()))
}

fn restart_check(binary: &Path, version: &str, pinned: &str) -> Check {
    let location = if binary.components().count() == 1 {
        format!("The {} on PATH", binary.display())
    } else {
        binary.display().to_string()
    };
    Check {
        id: "opencode".into(),
        verdict: Verdict::Note,
        sentence: format!("{location} is now {version}. FTLL will try it after a restart."),
        next: Some(format!("Install OpenCode {pinned} before restarting.")),
        fix: None,
    }
}

fn binary_check(binary: &Path, version: &Result<String, String>, pinned: &str) -> Check {
    let shown = binary.display();
    match version {
        Ok(version) if version == pinned => Check {
            id: "opencode".into(),
            verdict: Verdict::Ok,
            sentence: format!("OpenCode {version} is installed ({shown})."),
            next: None,
            fix: None,
        },
        Ok(version) => Check {
            id: "opencode".into(),
            verdict: Verdict::Fail,
            sentence: format!("OpenCode {version} is installed ({shown}), and FTLL needs {pinned}."),
            next: Some(format!("Install OpenCode {pinned}.")),
            fix: Some(Fix::InstallOpenCode),
        },
        Err(error) if error == "missing" => Check {
            id: "opencode".into(),
            verdict: Verdict::Fail,
            sentence: format!("OpenCode isn't installed: there is no {shown}."),
            next: Some(format!("Install OpenCode {pinned}.")),
            fix: Some(Fix::InstallOpenCode),
        },
        Err(error) => Check {
            id: "opencode".into(),
            verdict: Verdict::Fail,
            sentence: format!("{shown} is there, but {error}."),
            next: Some(format!("Install OpenCode {pinned}.")),
            fix: Some(Fix::InstallOpenCode),
        },
    }
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(".ftll-doctor");
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// `path` with the home folder as `~`.
fn tilde(path: &Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from) {
        Some(home) if path.starts_with(&home) => {
            format!("~/{}", path.strip_prefix(&home).unwrap_or(path).display())
        }
        _ => path.display().to_string(),
    }
}

/// The last lines of a command's error output, for a one-line failure.
fn tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(3)..]
        .join(" ")
        .chars()
        .take(400)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Self-update (U6)
    /// Only a supported OpenCode is installed; any other is refused before npm runs.
    #[tokio::test]
    async fn only_a_supported_opencode_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        let npm = dir.path().join("npm");
        let said = dir.path().join("said");
        std::fs::write(&npm, format!("#!/bin/sh\necho \"$@\" >> {}\n", said.display())).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&npm, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut doctor = Doctor::new("m".into(), dir.path().to_owned(), None, HarnessSlot::default());
        doctor.npm = npm;
        let refused = doctor.install("9.9.9").await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::Unsupported);
        assert!(refused.message.contains("2.4.6"), "{}", refused.message);
        assert!(!said.exists(), "npm never ran");
        assert!(ftll_opencode::http::supported_versions().contains(&ftll_opencode::http::OPENCODE_VERSION));
        doctor.install("2.4.6").await.unwrap();
        assert!(
            std::fs::read_to_string(&said)
                .unwrap()
                .contains("@opencode/cli@2.4.6")
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_running_server_outlives_a_change_to_its_executable() {
        use std::os::unix::fs::PermissionsExt;

        struct Running;
        impl Harness for Running {
            fn health(&self) -> BoxFuture<'_, Result<Health, String>> {
                Box::pin(async {
                    Ok(Health {
                        version: ftll_opencode::http::OPENCODE_VERSION.into(),
                        default_model: None,
                    })
                })
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("opencode");
        std::fs::write(&binary, "#!/bin/sh\necho 2.3.1\n").unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let doctor = Doctor::new(
            "studio".into(),
            dir.path().to_owned(),
            Some(binary),
            HarnessSlot::default(),
        );
        assert_eq!(
            doctor.report().await.first_failure().unwrap().fix,
            Some(Fix::InstallOpenCode)
        );
        assert!(doctor.harness.set(Arc::new(Running)).is_ok());
        let report = doctor.report().await;
        assert!(report.passed());
        let [server, note, ..] = report.checks.as_slice() else {
            panic!("missing checks")
        };
        assert!(server.sentence.contains(report.harness.as_deref().unwrap()));
        assert_eq!((note.verdict, note.fix), (Verdict::Note, None));
        assert!(note.sentence.contains("2.3.1") && note.sentence.contains("restart"));
    }

    #[test]
    fn versions_and_their_verdicts() {
        assert_eq!(parse_version("opencode v2.4.6\n"), Some("2.4.6"));
        assert_eq!(parse_version("2.4.6"), Some("2.4.6"));
        assert_eq!(parse_version("nothing here"), None);
        let bin = Path::new("/opt/homebrew/bin/opencode");
        assert_eq!(
            binary_check(bin, &Ok("2.4.6".into()), "2.4.6").verdict,
            Verdict::Ok
        );
        let old = binary_check(bin, &Ok("2.3.1".into()), "2.4.6");
        assert_eq!(
            (old.verdict, old.fix),
            (Verdict::Fail, Some(Fix::InstallOpenCode))
        );
        assert!(old.sentence.contains("FTLL needs 2.4.6"), "{}", old.sentence);
        let missing = binary_check(bin, &Err("missing".into()), "2.4.6");
        assert!(
            missing.sentence.starts_with("OpenCode isn't installed"),
            "{}",
            missing.sentence
        );
    }
}
