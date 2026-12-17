//! Builds (unit F2, `docs/FLEET.md` §3): this machine's two parts in one.
//!
//! - [`tree`]: as the machine a thread's code is on, its tree as blobs (`build.snapshot`), a thin
//!   bundle of what a host lacks (`build.bundle`), and artifacts written back (`build.place`).
//! - [`host`]: as a build host, a mirror and slot work trees per project, each build's run, log
//!   lane, artifacts and stop.
//! - [`pack`]: the small file pack untracked files and folder artifacts travel in.
//!
//! Only the commander this satellite dialed sends these, on its link.

pub mod host;
pub mod pack;
mod secret;
pub mod tree;

use std::path::PathBuf;
use std::sync::Arc;

use ftll_backend::Backend;
use ftll_link::{IncomingRequest, Link};
use ftll_protocol::build::{Command, Reply};
use ftll_protocol::{ErrorCode, Reply as MachineReply, RpcError, ThreadId};

use crate::orchestrator::Orchestrator;

/// This machine's builds: where they keep their work and blobs.
pub struct Builds {
    pub host: Arc<host::Host>,
    blobs: PathBuf,
}

impl Builds {
    /// Builds under `dir`, with blobs in `blobs` (the machine's blob store).
    pub fn new(dir: PathBuf, blobs: PathBuf) -> Self {
        Self {
            host: Arc::new(host::Host::new(dir, blobs.clone())),
            blobs,
        }
    }

    /// Answers `command` from the commander on `link`.
    pub fn request<B: Backend>(
        self: &Arc<Self>,
        orchestrator: &Arc<Orchestrator<B>>,
        incoming: IncomingRequest,
        link: &Link,
        command: Command,
    ) {
        let (builds, orchestrator, link) = (self.clone(), orchestrator.clone(), link.clone());
        tokio::spawn(async move {
            let outcome = builds.answer(&orchestrator, &link, command).await;
            let _ = match outcome {
                Ok(reply) => incoming.reply(&MachineReply::Build(reply)),
                Err(error) => incoming.fail(error),
            };
        });
    }

    async fn checkout<B: Backend>(
        orchestrator: &Orchestrator<B>,
        thread: &ThreadId,
    ) -> Result<PathBuf, RpcError> {
        orchestrator
            .git_workspace_dir(thread)
            .await
            .map(|(dir, _)| dir)
            .ok_or_else(|| {
                RpcError::new(
                    ErrorCode::NotFound,
                    format!("No thread {thread} on this machine."),
                )
            })
    }

    async fn answer<B: Backend>(
        &self,
        orchestrator: &Orchestrator<B>,
        link: &Link,
        command: Command,
    ) -> Result<Reply, RpcError> {
        // A restart cannot pass between the last idle check and a new build's
        // claim. Leave status, logs and stop available while a build drains.
        let _admitted = match command {
            Command::Start(_)
            | Command::SecretRun { .. }
            | Command::Snapshot { .. }
            | Command::Bundle { .. }
            | Command::Place { .. } => Some(orchestrator.gate.admit().await),
            _ => None,
        };
        match command {
            Command::SecretRun {
                thread,
                line,
                env,
                timeout_secs,
            } => {
                let dir = Self::checkout(orchestrator, &thread).await?;
                secret::direct(&dir, &line, env, timeout_secs).await
            }
            Command::Snapshot { thread, .. } => {
                let dir = Self::checkout(orchestrator, &thread).await?;
                let found = tree::snapshot(&dir, &self.blobs).await?;
                Ok(Reply::Snapshot {
                    commit: found.commit,
                    diff: found.diff,
                    untracked: found.untracked,
                })
            }
            Command::Bundle {
                thread,
                build,
                commit,
                not,
            } => {
                let dir = Self::checkout(orchestrator, &thread).await?;
                let bundle = tree::bundle(&dir, &self.blobs, &build, &commit, &not).await?;
                Ok(Reply::Bundle { bundle })
            }
            Command::Place { thread, into, files } => {
                let dir = Self::checkout(orchestrator, &thread).await?;
                let files = tree::place(&dir, &self.blobs, &into, files).await?;
                Ok(Reply::Placed { files })
            }
            Command::Have { project, commit } => {
                let (has, heads) = self.host.have(&project, &commit).await?;
                Ok(Reply::Have { has, heads })
            }
            Command::Start(start) => {
                let missing = self.host.missing(
                    &[&start.bundle, &start.diff, &start.untracked]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>(),
                );
                if !missing.is_empty() {
                    return Err(RpcError::new(
                        ErrorCode::Conflict,
                        format!("This machine lacks blobs the build needs: {missing:?}"),
                    ));
                }
                Ok(Reply::Status(
                    self.host.start_on(*start, Some(link.clone())).await?,
                ))
            }
            Command::Watch { build, after } => Ok(Reply::Watching {
                ticket: self.host.watch(link, &build, after).await?,
            }),
            Command::Status { build } => Ok(Reply::Status(self.host.status(&build).await?)),
            Command::Stop { build } => Ok(Reply::Status(self.host.stop(&build).await?)),
            Command::Cancel { .. } | Command::Logs { .. } => Err(RpcError::new(
                ErrorCode::Unsupported,
                "a build's cancel and log are the construct's, not a machine's",
            )),
        }
    }
}
