//! Repositories, not folders (G1, docs/REPOS.md): a repository's name, from its remote. A
//! repository on a disk (`file:///srv/git/org/app.git`) is `local/org/app`.

use serde::{Deserialize, Serialize};

/// The longest repository name taken: host, owner and repository together.
pub const MAX_KEY: usize = 200;

/// A repository named by its remote: `host/owner/repo`, lowercase, as T3 Code's `canonicalKey`.
/// Made only by [`RepoKey::parse`], so every one is safe as a relative path (no `..`, no empty
/// segment, no separators but its two slashes).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RepoKey(String);

impl RepoKey {
    /// The key of a remote URL: `https://host/owner/repo(.git)`, `ssh://user@host[:port]/owner/repo`,
    /// `user@host:owner/repo`, or the key itself. Credentials, a trailing slash and `.git` go;
    /// a non-default port stays on the host (`host:2222`). `None` for anything else.
    pub fn parse(url: &str) -> Option<RepoKey> {
        let url = url.trim();
        let (host, path) = if let Some(rest) = url.strip_prefix("file://") {
            // A repository on a disk: `local/<owner>/<repo>` from its last two folders.
            let rest = rest.trim_end_matches('/');
            let rest = rest.strip_suffix(".git").unwrap_or(rest);
            let mut parts = rest.rsplit('/');
            let (repo, owner) = (parts.next()?, parts.next()?);
            ("local".to_owned(), format!("{owner}/{repo}"))
        } else if let Some((scheme, rest)) = url.split_once("://") {
            if !matches!(scheme, "https" | "http" | "ssh" | "git") {
                return None;
            }
            let (authority, path) = rest.split_once('/')?;
            let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
            let host = match host.rsplit_once(':') {
                Some((name, port))
                    if (scheme == "https" && port == "443")
                        || (scheme == "http" && port == "80")
                        || (scheme == "ssh" && port == "22") =>
                {
                    name
                }
                _ => host,
            };
            (host.to_owned(), path.to_owned())
        } else if let Some((authority, path)) = url.split_once(':') {
            // scp-like: user@host:owner/repo. A bare key (`host/owner/repo`) has no colon.
            if authority.contains('/') {
                return None;
            }
            let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
            (host.to_owned(), path.to_owned())
        } else {
            let (host, path) = url.split_once('/')?;
            (host.to_owned(), path.to_owned())
        };
        let path = path.trim_end_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        let mut parts = path.split('/');
        let (owner, repo) = (parts.next()?, parts.next()?);
        if parts.next().is_some() {
            return None;
        }
        let ok = |part: &str| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        };
        let host_ok = !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b':'))
            && !host.starts_with('.');
        if !host_ok || !ok(owner) || !ok(repo) {
            return None;
        }
        let key = format!("{host}/{owner}/{repo}").to_ascii_lowercase();
        (key.len() <= MAX_KEY).then_some(RepoKey(key))
    }

    /// Only clone addresses that can be shared with every checkout. A key alone isn't a URL.
    pub fn remote(url: &str) -> Option<RepoKey> {
        crate::repo::clone_url_ok(url).then(|| Self::parse(url))?
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `host`, `owner` and `repo`.
    pub fn parts(&self) -> (&str, &str, &str) {
        let mut parts = self.0.splitn(3, '/');
        let host = parts.next().unwrap_or_default();
        let owner = parts.next().unwrap_or_default();
        (host, owner, parts.next().unwrap_or_default())
    }

    /// `owner/repo`, as people say it.
    pub fn short(&self) -> &str {
        self.0.split_once('/').map_or(&self.0, |(_, rest)| rest)
    }
}

impl std::fmt::Display for RepoKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for RepoKey {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        RepoKey::parse(&text).ok_or_else(|| format!("{text} isn't a repository"))
    }
}

impl From<RepoKey> for String {
    fn from(key: RepoKey) -> String {
        key.0
    }
}

/// The initial bundle for a reserved checkout, already delivered over the blob lane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloneSource {
    /// An empty upstream has no commits to bundle.
    pub bundle: Option<crate::build::BlobRef>,
    pub default_branch: Option<String>,
}

/// The commander's steps for a repository on one of its machines (docs/REPOS.md §2.3, §2.4).
/// Only the commander sends them, on the machine's own link; a commander refuses them from a
/// client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    // Autopilot (AP1)
    #[serde(rename = "repos.autopilot")]
    Autopilot { work: Box<crate::autopilot::Step> },
    /// Reserve a destination before fetching the mirror. Only the Construct may start a job.
    #[serde(rename = "repos.prepare_clone")]
    PrepareClone {
        request: crate::RequestId,
        url: String,
        destination: crate::placement::CloneDestination,
        project: Option<crate::ProjectId>,
    },
    /// Deliver the reserved job's bundle, or end it with the mirror's failure.
    #[serde(rename = "repos.finish_clone")]
    FinishClone {
        job: String,
        source: Result<CloneSource, String>,
    },
    /// The commits this machine's copy of `repo` has at its branch and tag tips. Replies
    /// [`Reply::Heads`] (empty when it has no copy).
    #[serde(rename = "repos.heads")]
    Heads { repo: RepoKey },
    /// Brings this machine's copy of `repo` up from `bundle` (a blob already here), cloning it the
    /// first time; `url` is the upstream, which the copy names as `origin`. No bundle: nothing
    /// new, but the copy must exist. Replies [`Reply::Checkout`].
    #[serde(rename = "repos.receive")]
    Receive {
        repo: RepoKey,
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bundle: Option<crate::build::BlobRef>,
        /// The upstream's default branch, checked out in a new copy.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default_branch: Option<String>,
    },
    /// A bundle of `branch` in this machine's copy of `repo`, without what `not` (commits the
    /// commander's mirror has) reaches. Replies [`Reply::Bundle`].
    #[serde(rename = "repos.send")]
    Send {
        repo: RepoKey,
        branch: String,
        #[serde(default)]
        not: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    // Autopilot (AP1)
    #[serde(rename = "repos.autopilot")]
    Autopilot { result: crate::autopilot::Response },
    #[serde(rename = "repos.clone")]
    Clone { job: crate::repo::CloneJob },
    #[serde(rename = "repos.heads")]
    Heads { heads: Vec<String> },
    /// Where this machine's copy is.
    #[serde(rename = "repos.checkout")]
    Checkout { path: String },
    /// Recent GitHub repositories, the commander's API budget and any error that kept it
    /// from listing repositories ([`crate::placement::Command::GitHubRepos`]).
    #[serde(rename = "repos.github")]
    GitHub {
        repos: Vec<crate::repo::HostRepo>,
        budget: GitHubBudget,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    /// The shared commander's last observation, read without a GitHub request.
    #[serde(rename = "repos.github_budget")]
    Budget { budget: GitHubBudget },
    /// The branch's commit and a bundle of what the mirror lacks of it (none when it lacks
    /// nothing).
    #[serde(rename = "repos.bundle")]
    Bundle {
        commit: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bundle: Option<crate::build::BlobRef>,
    },
}

/// GitHub's rate budget as the commander's client last saw it (docs/REPOS.md §2.5).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubBudget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    /// When it refills (Unix ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<crate::Millis>,
    /// Nothing goes to GitHub before this (Unix ms), after it asked FTLL to wait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_until: Option<crate::Millis>,
    #[serde(default)]
    pub authenticated: bool,
}

/// Both ends check branch names before they become refspecs.
pub fn branch_ok(branch: &str) -> bool {
    !branch.is_empty()
        && branch.len() <= 200
        && !branch.starts_with('-')
        && !branch.contains("..")
        && !branch.starts_with('/')
        && !branch.ends_with('/')
        && !branch.ends_with(".lock")
        && branch
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
        && !branch.ends_with('.')
        && branch
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

/// The original client command supplies the repository name and visibility.
/// The satellite reports its existing origin and the exact first branch tip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum CreateStep {
    Create { origin: Option<RepoKey> },
    Push { branch: String, commit: String },
}

/// The branch under the satellite's repository lock. The commander resolves the machine,
/// repository, remote and any pull request text from its own pending action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publish {
    pub request: crate::RequestId,
    pub thread: crate::ThreadId,
    pub branch: String,
    /// Local branch in the satellite's worktree. A PR worktree may track a different name.
    pub source: String,
    pub commit: String,
    /// A base branch asks to open a PR. Without one, push the branch.
    pub base: Option<String>,
}

/// Which upstream ref to carry. A PR number also works for heads in forks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FetchRef {
    Default,
    Branch(String),
    Pull(u64),
}

/// A pull request in the checkout's repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullSelector {
    Number(u64),
    Url(String),
    Branch(String),
}

/// A bounded record in the same format as `gh pr view --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullRead {
    Found { login: Option<String>, view: String },
    Missing,
    Limited,
}

/// A review can ask for records only in its registered project. All writes
/// remain on the Construct, under the original client's command and request id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "read", rename_all = "snake_case")]
pub enum ReviewRead {
    List {
        filter: crate::pulls::Filter,
        query: String,
        limit: u32,
    },
    Page {
        number: u64,
    },
    Diff {
        number: u64,
    },
    Head {
        number: u64,
    },
}

/// The same bounded GitHub records the satellite parses for linked PRs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReviewData {
    List {
        login: Option<String>,
        rows: String,
    },
    Page {
        login: Option<String>,
        view: String,
        stack: Option<String>,
        inline: Option<String>,
        notes: Vec<String>,
    },
    Diff {
        text: String,
    },
    Head {
        oid: String,
    },
}

/// The most repositories the picker lists.
pub const MAX_GITHUB_REPOS: usize = 100;

/// The most commits a machine reports at its tips, and the most a step leaves out.
pub const MAX_HEADS: usize = 4096;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_of_writing_a_remote_names_the_same_repository() {
        let key = |url: &str| RepoKey::parse(url).map(|k| k.to_string());
        let want = Some("github.com/org/repo".to_owned());
        for url in [
            "https://github.com/Org/Repo.git",
            "https://user:token@github.com/org/repo/",
            "https://github.com:443/org/repo",
            "ssh://git@github.com/org/repo.git",
            "ssh://git@github.com:22/org/repo",
            "git@github.com:org/repo.git",
            "github.com/org/repo",
        ] {
            assert_eq!(key(url), want, "{url}");
        }
        assert_eq!(
            key("file:///srv/git/Org/App.git"),
            Some("local/org/app".to_owned())
        );
        assert_eq!(
            key("ssh://git@git.example.com:2222/a/b"),
            Some("git.example.com:2222/a/b".to_owned())
        );
        for bad in [
            "",
            "/tmp/repo",
            "file:///repo",
            "https://github.com/org",
            "https://github.com/org/repo/extra",
            "https://github.com/../repo",
            "git@github.com:org/re po",
            "https://github.com/org/..",
        ] {
            assert_eq!(key(bad), None, "{bad}");
        }
        let parsed = RepoKey::parse("git@github.com:org/repo.git").unwrap();
        assert_eq!(parsed.parts(), ("github.com", "org", "repo"));
        assert_eq!(parsed.short(), "org/repo");
        assert_eq!(RepoKey::remote("ssh://git@github.com/org/repo.git"), Some(parsed));
        for url in [
            "https://user:token@github.com/org/repo",
            "https://token@github.com/org/repo",
            "ssh://user:password@github.com/org/repo",
            "github.com/org/repo",
        ] {
            assert!(RepoKey::remote(url).is_none());
        }
    }
}
