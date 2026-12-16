//! GitHub traffic for a folder the user opened follows the same route as an
//! FTLL clone. Keep the separate managed-directory check for Autopilot.

use std::path::Path;

use ftll_link::Link;
use ftll_protocol::RpcError;
use ftll_protocol::repos::RepoKey;

use super::{Git, conflict, git_error, run::git};

fn github(url: &str) -> bool {
    let authority = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = authority.split('/').next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    let host = host.split(':').next().unwrap_or_default().trim_end_matches('.');
    host.eq_ignore_ascii_case("github.com") || host.eq_ignore_ascii_case("ssh.github.com")
}

fn changed() -> RpcError {
    conflict("The GitHub remote differs from the project's origin. Check the fetch and push URLs.")
}

impl Git {
    /// Use Git's expanded URLs as well as its saved origin. A push URL or
    /// insteadOf rule can point a local-looking remote at GitHub, or vice versa.
    pub(crate) async fn upstream_link(&self, dir: &Path, common: &Path) -> Result<Option<Link>, RpcError> {
        let managed = self.managed_link(common).await?;
        let remotes = git(dir, ["remote", "-v"]).output().await.map_err(git_error)?;
        let mut origin = Vec::new();
        let mut other = false;
        for line in remotes.lines() {
            let (name, rest) = line.split_once('\t').ok_or_else(changed)?;
            let (url, _) = rest.rsplit_once(" (").ok_or_else(changed)?;
            if name == "origin" {
                origin.push(url);
            } else if github(url) {
                other = true;
            }
        }
        let saved = match git(dir, ["config", "--get", "remote.origin.url"]).output().await {
            Ok(url) => url,
            Err(super::GitError::Failed { code: Some(1), .. }) => String::new(),
            Err(error) => return Err(git_error(error)),
        };
        let saved = saved.trim();
        if !github(saved) && !origin.iter().any(|url| github(url)) {
            if other && managed.is_none() {
                return Err(conflict(
                    "FTLL syncs GitHub repositories through origin. Check the project's remotes.",
                ));
            }
            return Ok(managed);
        }
        let key = RepoKey::remote(saved)
            .filter(|key| key.parts().0 == "github.com")
            .ok_or_else(changed)?;
        if origin.len() != 2
            || origin
                .iter()
                .any(|url| RepoKey::remote(url).as_ref() != Some(&key))
        {
            return Err(changed());
        }
        self.construct_link().map(Some)
    }
}
