//! Project setup edits the active config in the project's checkout. The sheet
//! can change Setup and Run without replacing other scripts or their options.

use std::io::{Read, Write};
use std::path::Path;

use cap_std::fs::{Dir, MetadataExt, OpenOptions, OpenOptionsExt, Permissions};
use ftll_backend::Backend;
use ftll_protocol::files::Scope;
use ftll_protocol::repo::{self, CONFIG_FILES, MAX_COMMAND, MAX_CONFIG_BYTES, ProjectScripts};
use ftll_protocol::{ErrorCode, ProjectId, RpcError};
use serde_json::{Value, json};

use crate::files::fsops::{STALE, bad, hash_hex, io_error, open_root};
use crate::orchestrator::Orchestrator;

struct Source {
    name: &'static str,
    text: String,
    permissions: Option<Permissions>,
}

impl Source {
    fn revision(&self) -> String {
        if self.permissions.is_none() {
            return "absent".into();
        }
        format!("{}:{}", self.name, hash_hex(self.text.as_bytes()))
    }
}

/// Hold the directory handle across lookup, read and replacement. Never read
/// through a link, including a link swapped in between inspection and open.
fn source(dir: &Dir) -> Result<Source, RpcError> {
    for name in CONFIG_FILES {
        let io = |e| io_error(name, &e);
        let checked = match dir.symlink_metadata(name) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(io(e)),
        };
        if !checked.is_file() {
            return Err(bad(format!("{name} isn't a plain file, so FTLL doesn't read it")));
        }
        if checked.len() > MAX_CONFIG_BYTES {
            return Err(bad(format!("{name} is over {} KB", MAX_CONFIG_BYTES / 1024)));
        }
        let mut options = OpenOptions::new();
        options
            .read(true)
            .custom_flags(nix::libc::O_NONBLOCK | nix::libc::O_NOFOLLOW);
        let file = dir.open_with(name, &options).map_err(io)?;
        let opened = file.metadata().map_err(io)?;
        if !opened.is_file() || (opened.dev(), opened.ino()) != (checked.dev(), checked.ino()) {
            return Err(RpcError::new(ErrorCode::Conflict, STALE));
        }
        let mut text = String::new();
        file.take(MAX_CONFIG_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(io)?;
        if text.len() as u64 > MAX_CONFIG_BYTES {
            return Err(bad(format!("{name} is over {} KB", MAX_CONFIG_BYTES / 1024)));
        }
        return Ok(Source {
            name,
            text,
            permissions: Some(opened.permissions()),
        });
    }
    Ok(Source {
        name: CONFIG_FILES[0],
        text: "{}".into(),
        permissions: None,
    })
}

pub(super) fn read(root: &Path) -> Result<Option<repo::RepoConfig>, String> {
    let file = open_root(root)
        .and_then(|dir| source(&dir))
        .map_err(|e| e.message)?;
    if file.permissions.is_none() {
        return Ok(None);
    }
    repo::parse_config(file.name, &file.text).map(Some)
}

fn commands(file: &Source) -> Result<ProjectScripts, RpcError> {
    let config = repo::parse_config(file.name, &file.text).map_err(bad)?;
    if let Some(reason) = config.skipped.first() {
        return Err(bad(format!("Fix {} before editing scripts. {reason}", file.name)));
    }
    let mut result = ProjectScripts {
        file: file.name.into(),
        revision: file.revision(),
        setup: String::new(),
        run: String::new(),
    };
    for script in config.scripts {
        if script.run_on_worktree_create && result.setup.is_empty() {
            result.setup = script.command;
        } else if !script.run_on_worktree_create
            && !script.run_on_settle
            && script.name.eq_ignore_ascii_case("Run")
            && result.run.is_empty()
        {
            result.run = script.command;
        }
    }
    Ok(result)
}

fn edit(file: &Source, setup: &str, run: &str) -> Result<String, RpcError> {
    let mut json: Value = serde_json::from_str(&file.text).map_err(|e| bad(e.to_string()))?;
    let scripts = json
        .as_object_mut()
        .ok_or_else(|| bad("The repository config must be an object"))?
        .entry("scripts")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(|| bad("The scripts must be a list"))?;
    for (name, command) in [("Setup", setup), ("Run", run)] {
        if command.len() > MAX_COMMAND || command.contains('\0') {
            return Err(bad(format!(
                "{name} needs a command of at most {MAX_COMMAND} bytes"
            )));
        }
        let at = scripts.iter().position(|s| {
            let automatic = s["runOnWorktreeCreate"] == true;
            if name == "Setup" {
                automatic
            } else {
                !automatic
                    && s["runOnSettle"] != true
                    && s["name"]
                        .as_str()
                        .is_some_and(|n| n.trim().eq_ignore_ascii_case("Run"))
            }
        });
        match (at, command.is_empty()) {
            (Some(i), true) => {
                scripts.remove(i);
            }
            (Some(i), false) => scripts[i]["command"] = json!(command),
            (None, false) => {
                let mut item = json!({"name": name, "command": command});
                if name == "Setup" {
                    item["runOnWorktreeCreate"] = json!(true);
                    item["icon"] = json!("configure");
                }
                scripts.push(item);
            }
            (None, true) => {}
        }
    }
    if scripts.len() > repo::MAX_SCRIPTS {
        return Err(bad(format!(
            "A config can hold at most {} scripts",
            repo::MAX_SCRIPTS
        )));
    }
    let text = serde_json::to_string_pretty(&json).map_err(|e| bad(e.to_string()))? + "\n";
    if text.len() as u64 > MAX_CONFIG_BYTES {
        return Err(bad("The updated repository config would be too large"));
    }
    Ok(text)
}

fn save(dir: &Dir, file: Source, text: &str) -> Result<ProjectScripts, RpcError> {
    let name = file.name;
    let temp = format!(".{name}.ftll-{}", uuid::Uuid::new_v4().simple());
    let io = |e| io_error(name, &e);
    let mut out = dir
        .open_with(&temp, OpenOptions::new().write(true).create_new(true))
        .map_err(io)?;
    let written = (|| {
        out.write_all(text.as_bytes()).map_err(io)?;
        out.sync_all().map_err(io)?;
        if source(dir)?.revision() != file.revision() {
            return Err(RpcError::new(ErrorCode::Conflict, STALE));
        }
        if let Some(permissions) = file.permissions {
            out.set_permissions(permissions).map_err(io)?;
            dir.rename(&temp, dir, name).map_err(io)?;
        } else {
            // Publish a fully written file only if the name is still free.
            dir.hard_link(&temp, dir, name).map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    RpcError::new(ErrorCode::Conflict, STALE)
                } else {
                    io(e)
                }
            })?;
        }
        commands(&source(dir)?)
    })();
    let _ = dir.remove_file(&temp);
    written
}

impl<B: Backend> Orchestrator<B> {
    pub(super) async fn project_scripts(
        &self,
        project: ProjectId,
        change: Option<(String, String, String)>,
    ) -> Result<ProjectScripts, RpcError> {
        if let Some((expect, setup, run)) = &change
            && (expect.len() > 80 || setup.len() > MAX_COMMAND || run.len() > MAX_COMMAND)
        {
            return Err(bad("The script or revision is too long"));
        }
        let root = self.files_root(&Scope::Project(project)).await?;
        // Share both locks with Files in a fixed order. A cancelled request
        // keeps them until the blocking write finishes.
        let first = self
            .files
            .save_lock(root.join(CONFIG_FILES[0]))
            .lock_owned()
            .await;
        let second = self
            .files
            .save_lock(root.join(CONFIG_FILES[1]))
            .lock_owned()
            .await;
        tokio::task::spawn_blocking(move || {
            let _locks = (first, second);
            let dir = open_root(&root)?;
            let file = source(&dir)?;
            let current = commands(&file)?;
            let Some((expect, setup, run)) = change else {
                return Ok(current);
            };
            if current.revision != expect {
                return Err(RpcError::new(ErrorCode::Conflict, STALE));
            }
            let (setup, run) = (setup.trim(), run.trim());
            if current.setup == setup && current.run == run {
                return Ok(current);
            }
            let text = edit(&file, setup, run)?;
            save(&dir, file, &text)
        })
        .await
        .map_err(RpcError::internal)?
    }
}
