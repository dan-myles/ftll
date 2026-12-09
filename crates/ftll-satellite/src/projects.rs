//! Projects: folders on this machine.

use std::path::Path;

use ftll_protocol::{ErrorCode, Project, ProjectId, RpcError};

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
