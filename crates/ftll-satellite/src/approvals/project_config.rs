//! Whether a project has OpenCode config of its own. OpenCode reads `opencode.json`,
//! `opencode.jsonc` and `.opencode/` in the project folder and every folder above it
//! (`config/discovery.ts`), and that config can run code: plugins, MCP servers, formatter commands.
//! FTLL doesn't try to tell which config runs what. Any of it means the user chooses, once per
//! project, whether it runs. `AGENTS.md` and `CLAUDE.md` alone aren't config.

use std::path::{Path, PathBuf};

/// The first OpenCode config in `project` or a folder above it. Recovery: an error when a place
/// it could be can't be checked (not "none"), since none means the project's sessions read their
/// config without asking.
pub fn found(project: &Path) -> std::io::Result<Option<PathBuf>> {
    for dir in project.ancestors() {
        for name in ["opencode.json", "opencode.jsonc", ".opencode"] {
            let path = dir.join(name);
            match path.symlink_metadata() {
                Ok(_) => return Ok(Some(path)),
                // Nothing there, or no folder for it to be in.
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) => {}
                Err(error) => {
                    return Err(std::io::Error::new(
                        error.kind(),
                        format!("could not check {}: {error}", path.display()),
                    ));
                }
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn instructions_alone_are_not_config() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        write(&repo.join("AGENTS.md"), "instructions");
        write(&repo.join("CLAUDE.md"), "instructions");
        write(
            &repo.join(".claude").join("skills").join("x").join("SKILL.md"),
            "a skill",
        );
        assert_eq!(found(&repo).unwrap(), None);
    }

    #[test]
    fn any_opencode_config_here_or_above_counts() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(repo.join(".opencode")).unwrap();
        assert_eq!(
            found(&repo).unwrap(),
            Some(repo.join(".opencode")),
            "even an empty .opencode"
        );

        let other = root.path().join("other").join("deep");
        std::fs::create_dir_all(&other).unwrap();
        write(&root.path().join("other").join("opencode.jsonc"), "{}");
        assert_eq!(
            found(&other).unwrap(),
            Some(root.path().join("other").join("opencode.jsonc"))
        );
        write(&root.path().join("opencode.json"), "{}");
        let plain = root.path().join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(
            found(&plain).unwrap(),
            Some(root.path().join("opencode.json")),
            "a folder above"
        );
    }

    /// S2-3 (approvals review): a place config could be that can't be checked is an error, not
    /// "no config", so the project isn't run with config nobody was asked about.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_cant_be_checked_is_not_taken_for_no_config() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::set_permissions(&repo, std::fs::Permissions::from_mode(0o000)).unwrap();
        let found = found(&repo);
        std::fs::set_permissions(&repo, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(found.unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    }
}
