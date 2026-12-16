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

#[cfg(test)]
mod tests {
    use super::*;
    use ftll_protocol::{Event, ProjectTrust, git::ThreadPr, repos::RepoKey};
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    async fn only_trusted_checks_and_hooks_see_the_disposable_candidate() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().canonicalize().unwrap();
        git(&root, ["init", "--quiet", "-b", "fix"])
            .output()
            .await
            .unwrap();
        let file = root.join("name.txt");
        std::fs::write(&file, "original\n").unwrap();
        std::fs::write(
            root.join("ftll.json"),
            r#"{"scripts":[{"name":"Test","command":"grep -qx fixed name.txt"}]}"#,
        )
        .unwrap();
        let commit = async || {
            git(&root, ["add", "."]).output().await.unwrap();
            git(
                &root,
                [
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@ftll.invalid",
                    "commit",
                    "-qm",
                    "fixture",
                ],
            )
            .output()
            .await
            .unwrap();
            git(&root, ["rev-parse", "HEAD"])
                .output()
                .await
                .unwrap()
                .trim()
                .to_owned()
        };
        let head = commit().await;
        std::fs::write(&file, "fixed\n").unwrap();
        let candidate = commit().await;
        git(&root, ["reset", "--hard", &head]).output().await.unwrap();
        let hook = root.join(".git/hooks/pre-push");
        let marker = root.join(".git/checked");
        std::fs::write(&hook,format!("#!/bin/sh\nread src tip dst old || exit 1\ntest \"$tip\" = {candidate} && test \"$old\" = {head} && git rev-parse HEAD > '{}'\n",marker.display())).unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut project = crate::projects::new_project(root.to_string_lossy().into_owned(), 1);
        let key = RepoKey::remote("https://github.com/org/app.git").unwrap();
        project.repo = Some(key.clone());
        let mut thread = crate::threads::new_thread(project.id.clone(), "opencode", None, None, 1);
        thread.pr = Some(ThreadPr {
            number: 42,
            url: "https://github.com/org/app/pull/42".into(),
            head: "fix".into(),
            base: "main".into(),
            ..Default::default()
        });
        let lease = Lease {
            thread: thread.id.clone(),
            epoch: 1,
            repo: key,
            number: 42,
            branch: "fix".into(),
            base: "main".into(),
        };
        let target = Target {
            thread: thread.id.clone(),
            project: project.id.clone(),
            repo: true,
            dir: root.clone(),
            common: root.join(".git"),
            worktree: false,
        };
        let mut store = Store::open_in_memory().unwrap();
        store
            .append(Batch {
                events: vec![Event::ProjectAdded { project }, Event::ThreadCreated { thread }],
                ..Batch::default()
            })
            .unwrap();
        let sat = Orchestrator::<ftll_opencode::OpenCode>::new(store, None).unwrap();
        assert_eq!(
            sat.autopilot(
                "bind".into(),
                Step::Bind {
                    lease: lease.clone(),
                    active: true,
                    paused: false
                }
            )
            .await
            .unwrap(),
            Response::Bound
        );
        assert!(!sat.can_check(&lease).await);
        let id = target.project.clone();
        sat.with(move |inner, live| {
            inner.commit(
                live,
                Batch {
                    events: vec![Event::ProjectTrustSet {
                        project: id,
                        trust: ProjectTrust::Trusted,
                    }],
                    ..Batch::default()
                },
            )
        })
        .await
        .unwrap();
        let scratch = Target {
            dir: worktree(&target, &head).await.unwrap(),
            ..target.clone()
        };
        assert_eq!(
            sat.checks(&scratch, &lease, &head, &head).await.unwrap(),
            Response::Failed { check: "test".into() }
        );
        assert!(!marker.exists());
        std::fs::write(scratch.dir.join("leftover"), "reject").unwrap();
        discard(&target, &scratch.dir).await.unwrap();
        let scratch = Target {
            dir: worktree(&target, &candidate).await.unwrap(),
            ..target.clone()
        };
        assert!(!scratch.dir.join("leftover").exists());
        assert_eq!(
            sat.checks(&scratch, &lease, &head, &candidate).await.unwrap(),
            Response::Checked
        );
        assert_eq!(std::fs::read_to_string(marker).unwrap().trim(), candidate);
        discard(&target, &scratch.dir).await.unwrap();
        assert_eq!(std::fs::read_to_string(file).unwrap(), "original\n");
    }
}
