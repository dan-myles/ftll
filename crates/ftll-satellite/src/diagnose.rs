//! Diagnostics (N3/S5): `machine.diagnose` runs this machine's `ftll doctor --json`, so the app's
//! Diagnostics page says what the command line would, for any machine in the fleet.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ftll_protocol::machine::Finding;
use ftll_protocol::{ErrorCode, RpcError};

/// Longer than every check `ftll doctor` makes, each of which has its own few seconds.
const PATIENCE: Duration = Duration::from_secs(60);

/// How to run `ftll doctor` here: this machine's `ftll`, the arguments that point it at this
/// satellite's data folder, and the port it listens on.
#[derive(Debug, Clone, Default)]
pub struct Doctor {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The PATH used to run OpenCode, when different from the service's.
    pub path: Option<std::ffi::OsString>,
    /// The listening port once bound. An outbound-only satellite has none.
    pub port: Arc<OnceLock<u16>>,
}

impl Doctor {
    /// `program doctor --json`, then `args`.
    pub fn new(program: PathBuf, args: impl IntoIterator<Item = String>) -> Self {
        let mut all = vec!["doctor".to_owned(), "--json".to_owned()];
        all.extend(args);
        Self {
            program,
            args: all,
            ..Self::default()
        }
    }

    /// What it found. Its exit status says only whether a check failed, which the findings
    /// already say, so only output that isn't findings is an error.
    pub async fn run(&self) -> Result<Vec<Finding>, RpcError> {
        let mut command = tokio::process::Command::new(&self.program);
        command.args(&self.args);
        command
            .arg("--port")
            .arg(self.port.get().copied().unwrap_or(0).to_string());
        if let Some(path) = &self.path {
            command.env("PATH", path);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let output = tokio::time::timeout(PATIENCE, command.output())
            .await
            .map_err(|_| {
                RpcError::new(
                    ErrorCode::Internal,
                    format!("ftll doctor took longer than {} seconds.", PATIENCE.as_secs()),
                )
            })?
            .map_err(|error| {
                RpcError::new(
                    ErrorCode::Unsupported,
                    format!("ftll doctor didn't start: {error}"),
                )
            })?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let line = stdout.lines().rev().find(|line| line.starts_with('['));
        line.and_then(|line| serde_json::from_str(line).ok())
            .ok_or_else(|| {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let why = stderr.lines().rev().find(|line| !line.trim().is_empty());
                RpcError::new(
                    ErrorCode::Internal,
                    format!(
                        "ftll doctor said nothing this FTLL reads{}",
                        why.map(|why| format!(": {why}")).unwrap_or_default()
                    ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftll_protocol::setup::Verdict;

    fn sh(script: &str) -> Doctor {
        Doctor {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            ..Doctor::default()
        }
    }

    #[tokio::test]
    async fn findings_come_back_whatever_the_exit_status_and_anything_else_is_an_error() {
        let found =
            sh(r#"echo noise; echo '[{"verdict":"fail","sentence":"OpenCode isn'"'"'t on PATH."}]'; exit 1"#)
                .run()
                .await
                .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].verdict, Verdict::Fail);
        assert_eq!(found[0].sentence, "OpenCode isn't on PATH.");

        let error = sh("echo 'ftll: unknown command doctor' >&2; exit 2")
            .run()
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::Internal);
        assert!(
            error.message.ends_with(": ftll: unknown command doctor"),
            "{}",
            error.message
        );

        let missing = Doctor::new("/nonexistent/ftll".into(), [])
            .run()
            .await
            .unwrap_err();
        assert_eq!(missing.code, ErrorCode::Unsupported);
    }
}
