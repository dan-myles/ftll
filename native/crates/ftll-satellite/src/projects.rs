//! Projects: folders on this machine.

use std::path::Path;

use ftll_protocol::{ErrorCode, Project, ProjectId, RpcError};

// Repos, not folders (G1)
/// What a folder is, as git goes: a repository, and its `origin` remote.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inspected {
    pub git: bool,
    pub remote: Option<String>,
}

/// Looks at `path`: a git repository (its own `.git`, or a worktree's) and its `origin`. Blocking.
pub fn inspect(path: &str) -> Inspected {
    if !Path::new(path).join(".git").exists() {
        return Inspected::default();
    }
    let remote = std::process::Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["config", "--get", "remote.origin.url"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|remote| ftll_protocol::repos::RepoKey::remote(remote).is_some());
    Inspected { git: true, remote }
}

/// Records what `seen` found on `project`. A folder that isn't a repository is marked so only
/// when `mark_missing` (the one-time look at projects from before repos, G1): one added since is
/// left unmarked.
pub fn apply(project: &mut Project, seen: &Inspected, mark_missing: bool) {
    if seen.git {
        project.git = Some(true);
        project.repo = seen
            .remote
            .as_deref()
            .and_then(ftll_protocol::repos::RepoKey::parse);
        project.remote = seen.remote.clone();
    } else if mark_missing {
        project.git = Some(false);
    }
}

/// The canonical form of a folder a client asked to add: absolute, existing, symlinks resolved, so
/// the same folder added twice is one project.
pub fn resolve(path: &str) -> Result<String, RpcError> {
    let given = Path::new(path.trim());
    if !given.is_absolute() {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            format!("{path:?} is not an absolute path"),
        ));
    }
    let canonical = given
        .canonicalize()
        .map_err(|error| RpcError::new(ErrorCode::NotFound, format!("{path}: {error}")))?;
    if !canonical.is_dir() {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            format!("{path} is not a folder"),
        ));
    }
    canonical
        .into_os_string()
        .into_string()
        .map_err(|_| RpcError::new(ErrorCode::BadRequest, format!("{path} is not valid UTF-8")))
}

pub fn new_project(path: String, now: i64) -> Project {
    with_id(
        ProjectId(format!("prj_{}", uuid::Uuid::new_v4().simple())),
        path,
        now,
    )
}

// Commander
/// A project of `id`, which another machine made: this machine's checkout of it.
pub fn with_id(id: ProjectId, path: String, now: i64) -> Project {
    let name = Path::new(&path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(&path)
        .to_owned();
    Project {
        id,
        name,
        path,
        created_at: now,
        sidebar: Default::default(),
        checkouts: Vec::new(),
        trust: Default::default(),
        git: None,
        remote: None,
        repo: None,
    }
}

/// A project id from elsewhere is taken only if it looks like one this crate makes.
pub fn check_id(id: &ProjectId) -> Result<(), RpcError> {
    let plain = id.as_str().len() <= 64
        && id
            .as_str()
            .strip_prefix("prj_")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric()));
    if plain {
        Ok(())
    } else {
        Err(RpcError::new(
            ErrorCode::BadRequest,
            format!("{id} is not a project id"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_and_missing_paths_are_refused() {
        assert_eq!(resolve("src/app").unwrap_err().code, ErrorCode::BadRequest);
        assert_eq!(
            resolve("/no/such/ftll/folder").unwrap_err().code,
            ErrorCode::NotFound
        );
    }

    #[test]
    fn a_folder_resolves_to_its_canonical_path_and_is_named_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("my-app");
        std::fs::create_dir(&inner).unwrap();
        let resolved = resolve(&format!("{}/../my-app/", inner.display())).unwrap();
        assert_eq!(resolved, inner.canonicalize().unwrap().to_str().unwrap());
        assert_eq!(new_project(resolved, 0).name, "my-app");
    }
}
