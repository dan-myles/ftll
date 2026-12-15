//! The folder FTLL owns for OpenCode (`<data>/opencode`): `opencode.json`, `rules/<name>.md`,
//! `skills/<skill>/<path>`, and `loadout.json`, which records what was applied and every file it
//! wrote, by content hash.
//!
//! Writing a new set: first `loadout.json` is rewritten to own the old files and the new ones
//! together, then each file that changed is written to a temporary file and renamed into place
//! (`opencode.json` last, since OpenCode reloads when it changes), then files only the old set
//! had are removed, then `loadout.json` names the new set alone. A crash at any point leaves every
//! file FTLL wrote recorded as its own, so the next apply removes exactly those and never a file
//! someone else put here.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use ftll_protocol::config::{Item, Rev};
use ftll_protocol::lane::BlobId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::server::blobs_hex as hex;

/// What was applied, as kept beside the files: items name secrets, never hold their values.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stored {
    pub rev: Rev,
    pub hash: String,
    pub items: Vec<Item>,
    /// Every file FTLL owns here, relative to the folder, by the SHA-256 of its content.
    pub files: BTreeMap<String, String>,
    // Settings and providers
    /// The commander settings that came with the items, kept so a restart starts with them.
    #[serde(
        default,
        skip_serializing_if = "ftll_protocol::settings::MachineSettings::is_empty"
    )]
    pub settings: ftll_protocol::settings::MachineSettings,
}

pub const STATE: &str = "loadout.json";

/// One file to have in the folder.
pub enum Content {
    Text(String),
    Blob {
        path: PathBuf,
        id: BlobId,
        executable: bool,
    },
}

impl Content {
    fn digest(&self) -> String {
        match self {
            Content::Text(text) => hex(&Sha256::digest(text.as_bytes())),
            Content::Blob { id, executable, .. } => {
                if *executable {
                    format!("{id}+x")
                } else {
                    id.to_string()
                }
            }
        }
    }
}

pub fn load(dir: &Path) -> std::io::Result<Option<Stored>> {
    match std::fs::read(dir.join(STATE)) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(stored) => Ok(Some(stored)),
            Err(error) => {
                tracing::warn!(%error, "loadout.json is unreadable; starting over");
                Ok(None)
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// `bytes` into `path`, through a temporary file renamed into place.
pub fn write_atomic(path: &Path, bytes: &[u8], executable: bool) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("no parent folder"))?;
    std::fs::create_dir_all(parent)?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temp = parent.join(format!(".{name}.ftll-{}", std::process::id()));
    {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if executable { 0o755 } else { 0o644 };
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = executable;
    std::fs::rename(&temp, path)
}

fn save(dir: &Path, stored: &Stored) -> std::io::Result<()> {
    let json = serde_json::to_vec_pretty(stored).map_err(std::io::Error::other)?;
    write_atomic(&dir.join(STATE), &json, false)
}

/// `rel` under `dir`, refusing anything that would leave it.
fn inside(dir: &Path, rel: &str) -> std::io::Result<PathBuf> {
    let plain = !rel.is_empty()
        && !rel.starts_with('/')
        && rel
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if !plain {
        return Err(std::io::Error::other(format!(
            "{rel:?} is not a plain relative path"
        )));
    }
    Ok(dir.join(rel))
}

/// Makes the folder hold exactly `wanted` among the files FTLL owns, recording `next` (whose
/// `files` it fills in). `force` rewrites files whose content is unchanged too. Blocking.
pub fn write(
    dir: &Path,
    old: Option<&Stored>,
    wanted: BTreeMap<String, Content>,
    mut next: Stored,
    force: bool,
) -> std::io::Result<Stored> {
    std::fs::create_dir_all(dir)?;
    let previous = old.map(|old| old.files.clone()).unwrap_or_default();
    let digests: BTreeMap<String, String> = wanted
        .iter()
        .map(|(rel, content)| (rel.clone(), content.digest()))
        .collect();
    // 1. Own the old files and the new ones together.
    let mut owning = old.cloned().unwrap_or_default();
    owning.files.extend(digests.clone());
    save(dir, &owning)?;
    // 2. Write what changed, `opencode.json` last.
    let mut order: Vec<&String> = wanted.keys().collect();
    order.sort_by_key(|rel| (rel.as_str() == ftll_opencode::config::FILE, rel.as_str()));
    for rel in order {
        let content = &wanted[rel];
        let path = inside(dir, rel)?;
        let unchanged = previous.get(rel) == digests.get(rel) && path.is_file();
        if unchanged && !force {
            continue;
        }
        match content {
            Content::Text(text) => write_atomic(&path, text.as_bytes(), false)?,
            Content::Blob {
                path: source,
                executable,
                ..
            } => {
                let bytes = std::fs::read(source)?;
                write_atomic(&path, &bytes, *executable)?;
            }
        }
    }
    // 3. Remove what only the old set had, and folders that leaves empty.
    for rel in previous.keys().filter(|rel| !wanted.contains_key(*rel)) {
        let path = inside(dir, rel)?;
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let mut parent = path.parent();
        while let Some(folder) = parent {
            if folder == dir || !folder.starts_with(dir) || std::fs::remove_dir(folder).is_err() {
                break;
            }
            parent = folder.parent();
        }
    }
    // 4. Own exactly the new set.
    next.files = digests;
    save(dir, &next)?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Content {
        Content::Text(text.into())
    }

    #[test]
    fn a_new_set_replaces_exactly_the_files_the_old_one_owned() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        // Someone else's file in the folder stays.
        std::fs::create_dir_all(dir.join("rules")).unwrap();
        std::fs::write(dir.join("rules/theirs.md"), "mine").unwrap();
        let first = write(
            dir,
            None,
            [
                ("rules/a.md".to_owned(), text("a")),
                ("skills/x/SKILL.md".to_owned(), text("x")),
                ("opencode.json".to_owned(), text("{}")),
            ]
            .into(),
            Stored::default(),
            false,
        )
        .unwrap();
        assert_eq!(first.files.len(), 3);
        assert_eq!(load(dir).unwrap().unwrap(), first);
        let second = write(
            dir,
            Some(&first),
            [
                ("rules/b.md".to_owned(), text("b")),
                ("opencode.json".to_owned(), text("{\"x\":1}")),
            ]
            .into(),
            Stored {
                rev: Rev(2),
                ..Stored::default()
            },
            false,
        )
        .unwrap();
        assert!(!dir.join("rules/a.md").exists());
        assert!(!dir.join("skills/x").exists(), "an emptied folder goes too");
        assert_eq!(std::fs::read_to_string(dir.join("rules/b.md")).unwrap(), "b");
        assert_eq!(
            std::fs::read_to_string(dir.join("rules/theirs.md")).unwrap(),
            "mine"
        );
        assert_eq!(second.rev, Rev(2));
        assert_eq!(
            second.files.keys().collect::<Vec<_>>(),
            ["opencode.json", "rules/b.md"]
        );
    }

    #[test]
    fn a_write_that_dies_midway_leaves_every_file_it_wrote_owned() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let first = write(
            dir,
            None,
            [("rules/a.md".to_owned(), text("a"))].into(),
            Stored::default(),
            false,
        )
        .unwrap();
        // `rules/b.md` is written, then the missing blob stops the write, as a crash there would.
        let died = write(
            dir,
            Some(&first),
            [
                ("rules/b.md".to_owned(), text("b")),
                (
                    "skills/x/SKILL.md".to_owned(),
                    Content::Blob {
                        path: dir.join("no-such-blob"),
                        id: BlobId::parse(&"c".repeat(64)).unwrap(),
                        executable: false,
                    },
                ),
            ]
            .into(),
            Stored::default(),
            false,
        );
        assert!(died.is_err());
        assert!(dir.join("rules/b.md").is_file());
        // What the folder records owns both sets, so the next write cleans up after either.
        let recorded = load(dir).unwrap().unwrap();
        assert!(recorded.files.contains_key("rules/a.md") && recorded.files.contains_key("rules/b.md"));
        let next = write(
            dir,
            Some(&recorded),
            [("rules/c.md".to_owned(), text("c"))].into(),
            Stored::default(),
            false,
        )
        .unwrap();
        assert!(!dir.join("rules/a.md").exists() && !dir.join("rules/b.md").exists());
        assert_eq!(next.files.keys().collect::<Vec<_>>(), ["rules/c.md"]);
    }

    #[test]
    fn paths_that_leave_the_folder_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["../x", "/etc/passwd", "a/../../b", ""] {
            let result = write(
                dir.path(),
                None,
                [(bad.to_owned(), text("x"))].into(),
                Stored::default(),
                false,
            );
            assert!(result.is_err(), "{bad}");
        }
    }
}
