//! Whether a project has OpenCode config of its own. OpenCode reads `opencode.json`,
//! `opencode.jsonc` and `.opencode/` in the project folder and every folder above it
//! (`config/discovery.ts`), and that config can run code: plugins, MCP servers, formatter commands.
//! FTLL doesn't try to tell which config runs what. Any of it means the user chooses, once per
//! project, whether it runs. `AGENTS.md` and `CLAUDE.md` alone aren't config.

use std::path::{Path, PathBuf};

/// The first OpenCode config in `project` or a folder above it.
pub fn found(project: &Path) -> Option<PathBuf> {
    project.ancestors().find_map(|dir| {
        ["opencode.json", "opencode.jsonc", ".opencode"]
            .iter()
            .map(|name| dir.join(name))
            .find(|path| path.symlink_metadata().is_ok())
    })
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
        assert_eq!(found(&repo), None);
    }

    #[test]
    fn any_opencode_config_here_or_above_counts() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(repo.join(".opencode")).unwrap();
        assert_eq!(
            found(&repo),
            Some(repo.join(".opencode")),
            "even an empty .opencode"
        );

        let other = root.path().join("other").join("deep");
        std::fs::create_dir_all(&other).unwrap();
        write(&root.path().join("other").join("opencode.jsonc"), "{}");
        assert_eq!(
            found(&other),
            Some(root.path().join("other").join("opencode.jsonc"))
        );
        write(&root.path().join("opencode.json"), "{}");
        let plain = root.path().join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(
            found(&plain),
            Some(root.path().join("opencode.json")),
            "a folder above"
        );
    }
}
