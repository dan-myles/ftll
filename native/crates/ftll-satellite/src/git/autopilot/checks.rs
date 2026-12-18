//! Only FTLL runs trusted repository checks. Use a fresh checkout of the
//! Construct's commit so ignored files left by a turn cannot influence them.

use super::super::{Target, conflict, git_error, hooks, publish, run::git};
use super::turn::{discard, trusted, worktree};
use super::*;
use std::{path::Path, process::Stdio, time::Duration};

impl<B: Backend> Orchestrator<B> {
    pub(super) async fn check_candidate(
        &self,
        lease: Lease,
        head: String,
        candidate: String,
    ) -> Result<Response, RpcError> {
        let _turn = self.enter_thread(&lease.thread).await;
        let target = self.git_target(&lease.thread).await?;
        if self.git.managed_link(&target.common).await?.is_none() || !self.can_check(&lease).await {
            return Ok(refused("Check the managed checkout and project trust"));
        }
        let mut change = self.git.prs.binding_changed.subscribe();
        let held = self.git.repo_lock(&target.common).lock_owned().await;
        let dir = worktree(&target, &candidate).await?;
        drop(held);
        let scratch = Target {
            dir: dir.clone(),
            worktree: true,
            ..target.clone()
        };
        let cancelled = async {
            while change.changed().await.is_ok() {
                if !self.can_check(&lease).await {
                    break;
                }
            }
        };
        let result = tokio::select! {
            _=cancelled => Ok(refused("Autopilot stopped")),
            r=tokio::time::timeout(Duration::from_secs(30*60), self.checks(&scratch,&lease,&head,&candidate)) =>
                r.unwrap_or_else(|_| Ok(Response::Failed { check:"project checks timed out".into() })),
        };
        let _repo = self.git.repo_lock(&target.common).lock_owned().await;
        discard(&target, &dir).await?;
        git(
            &target.dir,
            [
                "-c",
                "core.hooksPath=/dev/null",
                "update-ref",
                "-d",
                &format!("refs/ftll/candidates/{candidate}"),
                &candidate,
            ],
        )
        .output()
        .await
        .map_err(git_error)?;
        result
    }

    async fn can_check(&self, lease: &Lease) -> bool {
        let lease = lease.clone();
        self.with(move |inner, _| {
            !inner.active.contains_key(&lease.thread)
                && !guarded(&inner.store, &lease.thread)
                && trusted(&inner.store, &lease).unwrap_or(false)
        })
        .await
    }

    async fn checks(
        &self,
        target: &Target,
        lease: &Lease,
        head: &str,
        candidate: &str,
    ) -> Result<Response, RpcError> {
        let dir = target.dir.clone();
        let config = tokio::task::spawn_blocking(move || crate::scripts::read_config_blocking(&dir))
            .await
            .map_err(|e| conflict(e.to_string()))?
            .map_err(conflict)?;
        if let Some(config) = config {
            if !config.skipped.is_empty() {
                return Ok(refused("Review the skipped project checks"));
            }
            for script in config
                .scripts
                .iter()
                .filter(|s| s.run_on_settle || matches!(s.id.as_str(), "check" | "test" | "lint"))
            {
                if !self.can_check(lease).await {
                    return Ok(refused("Autopilot stopped"));
                }
                if !run(&target.dir, &script.command).await || !unchanged(&target.dir, candidate).await {
                    return Ok(Response::Failed {
                        check: script.id.clone(),
                    });
                }
            }
        }
        let plan = hooks::inspect(
            &target.dir,
            &target.project,
            Some(&lease.thread),
            lease.branch.clone(),
        )
        .await?;
        if !self.can_check(lease).await {
            return Ok(refused("Autopilot stopped"));
        }
        if publish::dry_run(
            &target.dir,
            &target.common,
            &lease.branch,
            Some(head),
            &plan,
            None,
            true,
        )
        .await
        .is_err()
            || !unchanged(&target.dir, candidate).await
        {
            return Ok(Response::Failed {
                check: "pre-push hook or checkout verification".into(),
            });
        }
        Ok(Response::Checked)
    }
}

async fn unchanged(dir: &Path, candidate: &str) -> bool {
    git(dir, ["rev-parse", "HEAD"])
        .output()
        .await
        .is_ok_and(|s| s.trim() == candidate)
        && git(dir, ["status", "--porcelain", "--untracked-files=normal"])
            .cap(1024)
            .output()
            .await
            .is_ok_and(|s| s.is_empty())
}

// Dropping the future on Pause or a deadline must stop the script's children too.
struct Group(i32);
impl Drop for Group {
    fn drop(&mut self) {
        let _ = nix::sys::signal::killpg(nix::unistd::Pid::from_raw(self.0), nix::sys::signal::SIGKILL);
    }
}

async fn run(dir: &Path, command: &str) -> bool {
    let Ok(mut child) = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", dir.parent().unwrap_or(dir))
        .env("CI", "true")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
    else {
        return false;
    };
    let Some(pid) = child.id() else { return false };
    let _group = Group(pid as i32);
    child.wait().await.is_ok_and(|status| status.success())
}
