//! Repositories, not folders (G1, docs/REPOS.md): the commander's mirrors, the only copies that
//! talk to the host, and its one GitHub API client.

pub mod carry;
pub mod github;
pub mod mirror;

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use crate::Commander;

/// The name of the FTLL secret holding a GitHub token, in Settings, Secrets.
pub const TOKEN_SECRET: &str = "github.token";
/// How long a token from `gh auth token` is reused before asking `gh` again.
const GH_TOKEN_FOR: Duration = Duration::from_secs(10 * 60);

/// The commander's repositories.
pub struct Repos {
    pub mirrors: mirror::Mirrors,
    pub github: github::GitHub,
}

impl Repos {
    /// With no token until [`token`] gives the client its source.
    pub fn new(data: &Path) -> Repos {
        Repos {
            mirrors: mirror::Mirrors::new(data),
            github: github::GitHub::new(Arc::new(|| None)),
        }
    }
}

/// Where the commander's GitHub token comes from: FTLL's secret [`TOKEN_SECRET`] when set, else
/// `gh auth token` on this machine (kept for a while), else none. Blocking: the client calls it
/// off the async workers.
pub fn token(commander: Weak<Commander>) -> github::Token {
    let from_gh: Arc<Mutex<Option<Asked>>> = Arc::default();
    Arc::new(move || {
        let secret = commander
            .upgrade()
            .and_then(|c| c.secrets_state().value_of(TOKEN_SECRET));
        if let Some(token) = secret.filter(|t| !t.trim().is_empty()) {
            return Some(token.trim().to_owned());
        }
        let mut kept = from_gh.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, token)) = kept.as_ref()
            && at.elapsed() < GH_TOKEN_FOR
        {
            return token.clone();
        }
        let token = gh_token();
        *kept = Some((Instant::now(), token.clone()));
        token
    })
}

/// When `gh` was last asked for a token, and what it said.
type Asked = (Instant, Option<String>);

/// `gh auth token` on this machine, if `gh` is there and signed in. Blocking, briefly.
fn gh_token() -> Option<String> {
    let out = std::process::Command::new("gh")
        .args(["auth", "token"])
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let token = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && !token.is_empty()).then_some(token)
}
