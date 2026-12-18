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
