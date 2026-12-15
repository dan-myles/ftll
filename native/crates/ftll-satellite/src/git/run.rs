//! Running `git`: one process per call, async, with a deadline and a cap on what it may print.
//!
//! Every call gets the same environment: no prompts, no pager, no colour, the C locale, paths
//! printed as they are, and no optional locks, so a status read never rewrites the index under a
//! running agent.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

/// How long a read (status, refs, log) may take.
pub const READ: Duration = Duration::from_secs(20);
/// How long a change (switch, worktree add or remove, a checkpoint) may take.
pub const WRITE: Duration = Duration::from_secs(60);
/// Most bytes a call may print before it is stopped.
pub const OUTPUT: usize = 64 * 1024 * 1024;
/// Most bytes of stderr kept for an error message.
const STDERR: usize = 16 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("git could not start: {0}")]
    Spawn(std::io::Error),
    #[error("git took longer than {0:?}")]
    Timeout(Duration),
    #[error("git printed more than {0} bytes")]
    TooLarge(usize),
    /// Exited non-zero; `stderr` says why.
    #[error("{}", stderr.trim())]
    Failed { code: Option<i32>, stderr: String },
}

/// One `git` invocation in `dir`.
pub struct Git<'a> {
    dir: &'a Path,
    args: Vec<String>,
    env: Vec<(String, String)>,
    deadline: Duration,
    cap: usize,
}

pub fn git<'a>(dir: &'a Path, args: impl IntoIterator<Item = impl Into<String>>) -> Git<'a> {
    Git {
        dir,
        args: args.into_iter().map(Into::into).collect(),
        env: Vec::new(),
        deadline: READ,
        cap: OUTPUT,
    }
}

impl Git<'_> {
    pub fn env(mut self, key: &str, value: impl Into<String>) -> Self {
        self.env.push((key.to_owned(), value.into()));
        self
    }

    pub fn deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    pub fn cap(mut self, cap: usize) -> Self {
        self.cap = cap;
        self
    }

    /// Runs it and returns stdout, or why it failed.
    pub async fn output(self) -> Result<String, GitError> {
        let bytes = self.bytes().await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Runs it and returns stdout as bytes.
    pub async fn bytes(self) -> Result<Vec<u8>, GitError> {
        let mut command = Command::new("git");
        command
            .current_dir(self.dir)
            .args([
                "-c",
                "core.quotePath=false",
                "-c",
                "color.ui=false",
                "-c",
                "core.pager=cat",
            ])
            .args(&self.args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("LC_ALL", "C")
            // `git config` alone honors GIT_CONFIG. Inspect the same files as a push.
            .env_remove("GIT_CONFIG")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for (key, value) in &self.env {
            command.env(key, value);
        }
        let mut child = command.spawn().map_err(GitError::Spawn)?;
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            return Err(GitError::Spawn(std::io::Error::other("no pipes")));
        };
        let cap = self.cap;
        let work = async move {
            let (out, err) = tokio::join!(read_capped(stdout, cap), read_capped(stderr, STDERR));
            let status = child.wait().await.map_err(GitError::Spawn)?;
            let (out, over) = out.map_err(GitError::Spawn)?;
            if over {
                return Err(GitError::TooLarge(cap));
            }
            let (err, _) = err.unwrap_or_default();
            if !status.success() {
                return Err(GitError::Failed {
                    code: status.code(),
                    stderr: String::from_utf8_lossy(&err).into_owned(),
                });
            }
            Ok(out)
        };
        // Dropping `work` on the deadline drops the child, which kills it.
        match tokio::time::timeout(self.deadline, work).await {
            Ok(result) => result,
            Err(_) => Err(GitError::Timeout(self.deadline)),
        }
    }
}

/// Reads up to `cap` bytes; past it, keeps draining (so the child isn't blocked on a full pipe
/// while we wait for it) and says it was over.
async fn read_capped(mut from: impl AsyncRead + Unpin, cap: usize) -> std::io::Result<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    let mut over = false;
    loop {
        let n = from.read(&mut chunk).await?;
        if n == 0 {
            return Ok((out, over));
        }
        if out.len() + n > cap {
            over = true;
            let room = cap.saturating_sub(out.len());
            out.extend_from_slice(&chunk[..room]);
        } else if !over {
            out.extend_from_slice(&chunk[..n]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn output_past_the_cap_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), ["init", "-q"]).output().await.unwrap();
        let big = git(dir.path(), ["help", "-a"]).cap(10).output().await;
        assert!(matches!(big, Err(GitError::TooLarge(10))), "{big:?}");
    }

    #[tokio::test]
    async fn a_failure_says_what_git_said() {
        let dir = tempfile::tempdir().unwrap();
        let error = git(dir.path(), ["rev-parse", "HEAD"]).output().await.unwrap_err();
        assert!(matches!(error, GitError::Failed { .. }), "{error:?}");
    }

    #[tokio::test]
    async fn a_slow_call_is_stopped_at_its_deadline() {
        let dir = tempfile::tempdir().unwrap();
        // `git hash-object --stdin-paths` waits on stdin forever; stdin is null, so it doesn't.
        // A credential helper prompt would; use an alias that sleeps instead.
        let slow = git(dir.path(), ["-c", "alias.nap=!sleep 5", "nap"])
            .deadline(Duration::from_millis(200))
            .output()
            .await;
        assert!(matches!(slow, Err(GitError::Timeout(_))), "{slow:?}");
    }
}
