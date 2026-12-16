//! One push, or project approval by fingerprint. Script bodies and configured commands
//! travel only in a requested preview, never in the log or the model's tool result.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use crate::orchestrator::{Orchestrator, internal};
use ftll_backend::Backend;
use ftll_protocol::RpcError;
use ftll_protocol::git::{HookApproval, HookChoice, PushHooks};
use ftll_protocol::{ProjectId, ThreadId};
use sha2::{Digest, Sha256};

use super::run::{GitError, git};
use super::{actions::SLOW, conflict, git_error};

const EVENTS: [&str; 2] = ["pre-push", "reference-transaction"];
const LIMIT: usize = 1024 * 1024;
const SHIM: &str = "#!/usr/bin/env sh\n. \"$(dirname \"$0\")/h\"";

#[derive(Clone)]
pub(crate) struct Plan {
    hooks: PushHooks,
    fingerprints: Vec<String>,
    previews: Vec<String>,
    configured: Vec<String>,
    files: BTreeMap<PathBuf, Vec<u8>>,
}

impl Plan {
    pub(super) fn matches(&self, other: &Self) -> bool {
        self.hooks.digest == other.hooks.digest
    }

    pub(super) fn has_hooks(&self) -> bool {
        !self.fingerprints.is_empty()
    }

    pub(crate) async fn request<B: Backend>(
        &self,
        satellite: &Orchestrator<B>,
        approved: Option<&HookApproval>,
    ) -> Result<Option<PushHooks>, RpcError> {
        if let Some(approval) = approved {
            if approval.digest != self.hooks.digest {
                return Err(conflict(
                    "The push destination or hooks changed. Review them before pushing again.",
                ));
            }
            if approval.choice != HookChoice::Always {
                return Ok(None);
            }
        }
        if self.fingerprints.is_empty() {
            return Ok(None);
        }
        let project = self.hooks.project.clone();
        let hashes = self.fingerprints.clone();
        let remember = approved.is_some();
        let allowed = satellite
            .with(move |inner, _| -> rusqlite::Result<bool> {
                let tx = inner.store.conn().unchecked_transaction()?;
                for hash in hashes {
                    let params = [project.as_str(), hash.as_str()];
                    if remember {
                        tx.execute(
                            "INSERT OR IGNORE INTO push_hook_approvals(project, hash) VALUES (?1, ?2)",
                            params,
                        )?;
                    } else if !tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM push_hook_approvals WHERE project=?1 AND hash=?2)",
                        params,
                        |row| row.get::<_, bool>(0),
                    )? {
                        return Ok(false);
                    }
                }
                tx.commit()?;
                Ok(true)
            })
            .await
            .map_err(|e| internal(e.into()))?;
        Ok((!allowed).then(|| self.hooks.clone()))
    }

    /// Git reads only the file snapshots we inspected, even if a hook appears or is replaced
    /// as Git starts. Preserve the relative layout of Husky's launcher, runner and user script.
    pub(crate) async fn run(
        mut self,
        dir: &Path,
        args: Vec<&str>,
        approved: Option<&HookApproval>,
    ) -> Result<(), RpcError> {
        let skip = approved.is_some_and(|a| a.choice == HookChoice::Skip);
        if skip {
            self.files.clear();
        }
        let temp = tokio::task::spawn_blocking(move || -> std::io::Result<_> {
            let temp = tempfile::tempdir()?;
            std::fs::create_dir(temp.path().join("hooks"))?;
            for (name, bytes) in self.files {
                let path = temp.path().join(name);
                std::fs::write(&path, bytes)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
                }
            }
            Ok(temp)
        })
        .await
        .map_err(|e| conflict(e.to_string()))?
        .map_err(|e| conflict(format!("Could not prepare push hooks: {e}")))?;
        let path = temp.path().join("hooks");
        let path = path
            .to_str()
            .ok_or_else(|| conflict("Invalid temporary hook path"))?;
        let config = format!("core.hooksPath={path}");
        let mut command = vec![
            "-c".to_owned(),
            config,
            "-c".into(),
            "maintenance.auto=false".into(),
        ];
        if skip {
            for name in self.configured {
                command.extend(["-c".into(), format!("{name}.enabled=false")]);
            }
        }
        let mut args = args.into_iter();
        let operation = args.next();
        command.extend(operation.map(String::from));
        if skip && operation == Some("push") {
            command.push("--no-verify".into());
        }
        command.extend(args.map(String::from));
        let result = git(dir, command).deadline(SLOW).output().await;
        tokio::task::spawn_blocking(move || drop(temp))
            .await
            .map_err(|e| conflict(e.to_string()))?;
        result.map(drop).map_err(git_error)
    }
}

/// Git 2.54 also takes commands from hook.<name> sections, independently of core.hooksPath.
#[derive(Default)]
struct Config {
    events: Vec<String>,
    command: String,
    disabled: bool,
}

async fn configured(dir: &Path) -> Result<BTreeMap<String, Config>, RpcError> {
    let bytes = match git(
        dir,
        [
            "config",
            "--null",
            "--get-regexp",
            r"^hook\..*\.(command|event|enabled)$",
        ],
    )
    .cap(LIMIT)
    .bytes()
    .await
    {
        Ok(bytes) => bytes,
        Err(GitError::Failed {
            code: Some(1),
            stderr,
        }) if stderr.is_empty() => return Ok(BTreeMap::new()),
        Err(e) => return Err(git_error(e)),
    };
    let invalid = || conflict("Could not read Git's configured hooks.");
    let raw = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
    let mut configs = BTreeMap::<String, Config>::new();
    for record in raw.split_terminator('\0') {
        // A bare boolean means true. Only an explicit empty value clears the events.
        let (key, value) = record
            .split_once('\n')
            .map_or((record, None), |(k, v)| (k, Some(v)));
        let (name, field) = key.rsplit_once('.').ok_or_else(invalid)?;
        let hook = configs.entry(name.into()).or_default();
        let value = value.unwrap_or(match field {
            "enabled" => "true",
            "event" => "pre-push",
            _ => "",
        });
        match field {
            "command" => hook.command = value.into(),
            "enabled" => {
                hook.disabled = matches!(
                    value.to_ascii_lowercase().as_str(),
                    "false" | "off" | "no" | "0" | ""
                )
            }
            "event" if value.is_empty() => hook.events.clear(),
            "event" if EVENTS.contains(&value) => hook.events.push(value.into()),
            "event" => {}
            _ => return Err(invalid()),
        }
    }
    configs.retain(|_, c| !c.disabled && !c.events.is_empty());
    Ok(configs)
}

fn read(path: &Path, executable: bool) -> std::io::Result<Option<Vec<u8>>> {
    use std::fs::OpenOptions;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NONBLOCK);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Ok(None),
        Err(e) => return Err(e),
    };
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other("expected a regular hook file"));
    }
    #[cfg(unix)]
    if executable {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return Ok(None);
        }
    }
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err(std::io::Error::other("hook exceeds 1 MiB"));
    }
    Ok(Some(bytes))
}

pub(crate) async fn inspect(
    dir: &Path,
    project: &ProjectId,
    thread: Option<&ThreadId>,
    destination: String,
) -> Result<Plan, RpcError> {
    let (path, configs) = tokio::try_join!(
        async {
            git(dir, ["rev-parse", "--git-path", "hooks"])
                .cap(16_384)
                .bytes()
                .await
                .map_err(git_error)
        },
        configured(dir),
    )?;
    let path = std::str::from_utf8(&path).map_err(|_| conflict("Invalid Git hooks path"))?;
    let root = dir.join(path.strip_suffix('\n').unwrap_or(path));
    let mut hash = Sha256::new();
    hash.update(dir.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(project.as_str());
    hash.update([0]);
    hash.update(&destination);
    let mut names = Vec::new();
    let mut fingerprints = Vec::new();
    let mut previews = Vec::new();
    let mut configured = Vec::new();
    let mut add = |name: String, content: &[u8]| {
        let mut fingerprint = Sha256::new();
        fingerprint.update(name.as_bytes());
        fingerprint.update([0]);
        fingerprint.update(content);
        let fingerprint = fingerprint.finalize();
        hash.update(fingerprint);
        fingerprints.push(format!("{fingerprint:x}"));
        let head = String::from_utf8_lossy(&content[..content.len().min(4096)]);
        let mut preview = head.lines().take(12).collect::<Vec<_>>().join("\n");
        if content.len() > 4096 || head.lines().nth(12).is_some() {
            preview.push_str("\n…");
        }
        previews.push(preview);
        names.push(name);
    };
    for (key, config) in configs {
        add(
            format!("{}.command ({})", key, config.events.join(", ")),
            config.command.as_bytes(),
        );
        configured.push(key);
    }
    let files = tokio::task::spawn_blocking(move || -> std::io::Result<_> {
        let mut files = BTreeMap::new();
        for event in EVENTS {
            let path = root.join(event);
            let Some(bytes) = read(&path, true)? else { continue };
            if String::from_utf8_lossy(&bytes).trim().replace("\r\n", "\n") == SHIM {
                for (src, dest) in [(root.join("h"), "hooks/h"), (root.join("..").join(event), event)] {
                    if let Some(script) = read(&src, false)? {
                        files.insert(PathBuf::from(dest), (src, script));
                    }
                }
            }
            files.insert(Path::new("hooks").join(event), (path, bytes));
        }
        Ok(files)
    })
    .await
    .map_err(|e| conflict(e.to_string()))?
    .map_err(|e| conflict(format!("Could not read push hooks: {e}")))?;
    let mut snapshots = BTreeMap::new();
    for (dest, (path, bytes)) in files {
        let name = path.strip_prefix(dir).unwrap_or(&path).display().to_string();
        add(name, &bytes);
        snapshots.insert(dest, bytes);
    }
    if names.len() > 32 || names.iter().map(String::len).sum::<usize>() + destination.len() > 3000 {
        return Err(conflict(
            "Too many push hooks to review in FTLL. Push from a terminal.",
        ));
    }
    Ok(Plan {
        hooks: PushHooks {
            preview: None,
            destination,
            project: project.clone(),
            thread: thread.cloned(),
            names,
            digest: format!("{:x}", hash.finalize()),
        },
        files: snapshots,
        fingerprints,
        previews,
        configured,
    })
}

impl<B: Backend> Orchestrator<B> {
    /// Only an operating client may expand a hook. Re-discover it on this machine, and never
    /// put script text in a receipt, an Inbox event, or a model-visible tool result.
    pub(crate) async fn hook_preview(&self, hooks: PushHooks, index: u32) -> Result<String, RpcError> {
        let dir = if let Some(thread) = &hooks.thread {
            let target = self.git_target(thread).await?;
            if target.project != hooks.project {
                return Err(conflict("The checkout changed."));
            }
            target.dir
        } else {
            let project = hooks.project.clone();
            let project = self
                .read(move |store| store.project(&project))
                .await
                .map_err(internal)?
                .ok_or_else(|| conflict("The project is gone."))?;
            tokio::fs::canonicalize(&project.path)
                .await
                .map_err(|e| conflict(e.to_string()))?
        };
        let plan = inspect(
            &dir,
            &hooks.project,
            hooks.thread.as_ref(),
            hooks.destination.clone(),
        )
        .await?;
        // Outgoing commits describe the review, not the hook files being expanded.
        let mut hooks = hooks;
        hooks.preview = None;
        if plan.hooks != hooks {
            return Err(conflict("The hooks changed. Start the push again."));
        }
        plan.previews
            .into_iter()
            .nth(index as usize)
            .ok_or_else(|| conflict("There is no such hook."))
    }
}
