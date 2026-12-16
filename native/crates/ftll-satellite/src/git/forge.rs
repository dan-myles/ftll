//! GitHub through gh and GitLab through glab. Both use the CLI's own login and bounded,
//! non-interactive subprocesses on the satellite.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ftll_protocol::git::{Forge as ForgeState, PrChecks, PrInfo, PrReview, PrState, ThreadPr};
// Pull requests (N3)
use ftll_protocol::pulls::{self, Act, Filter};
// Issues (N3)
use ftll_protocol::issues;
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt};

/// How long one `gh` call may take.
pub const DEADLINE: Duration = Duration::from_secs(45);
/// Most bytes one `gh` call may print.
pub(super) const OUTPUT: usize = 8 * 1024 * 1024;
/// How long a signed-in check is trusted, and a failed one.
pub(super) const READY_FOR: Duration = Duration::from_secs(10 * 60);
pub(super) const UNREADY_FOR: Duration = Duration::from_secs(60);
/// Characters of a pull request's description kept for a thread's brief.
const BODY_KEPT: usize = 4000;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ForgeError {
    #[error("the GitHub CLI (gh) isn't installed on this machine")]
    Missing,
    #[error("The forge reached its rate limit. FTLL will try again later.")]
    RateLimited,
    #[error("The Construct is waiting for GitHub. FTLL will try again later.")]
    GatewayLimited,
    #[error("The forge CLI took longer than {0:?}")]
    Timeout(Duration),
    #[error("{0}")]
    Failed(String),
}

/// A new pull request.
#[derive(Debug, Clone)]
pub struct NewPr<'a> {
    /// The branch on the remote it merges from.
    pub head: &'a str,
    pub base: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub draft: bool,
}

/// One check on a pull request's head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub summary: Option<String>,
    pub started: Option<i64>,
    pub completed: Option<i64>,
    pub name: String,
    pub outcome: Outcome,
    pub url: Option<String>,
}

impl Check {
    /// What tells one run of a check from another: a re-run has a new URL.
    pub fn key(&self) -> String {
        format!("{}|{}", self.name, self.url.as_deref().unwrap_or(""))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Pending,
    Passed,
    Failed,
    /// Skipped or neutral: neither passing nor failing.
    Quiet,
}

/// A review or a comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remark {
    pub id: String,
    pub author: Option<String>,
    pub body: String,
    /// `approved`, `changes_requested`, `commented`; `None` for a comment.
    pub review: Option<String>,
    pub at: i64,
    pub url: Option<String>,
}

/// Everything FTLL reads of a pull request.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Detail {
    pub updated_at: Option<i64>,
    pub closed_at: Option<i64>,
    pub number: u64,
    pub url: String,
    pub title: String,
    pub state: PrState,
    pub head: String,
    pub base: String,
    pub head_oid: Option<String>,
    pub review: PrReview,
    pub checks: Vec<Check>,
    pub requested: Vec<String>,
    pub remarks: Vec<Remark>,
    pub author: Option<String>,
    pub body: String,
    pub same_repo: bool,
    pub additions: u32,
    pub deletions: u32,
    pub files: u32,
}

impl Detail {
    pub fn checks_summary(&self) -> PrChecks {
        summarize(&self.checks)
    }

    /// As a thread shows it; `watch` is the thread's own.
    pub fn thread_pr(&self, watch: bool) -> ThreadPr {
        use ftll_protocol::pulls::CheckOutcome;
        const SHOWN: usize = 8;
        let mut checks: Vec<_> = self.checks.iter().collect();
        // A failed check beyond the preview must never leave eight green rows.
        if checks.len() > SHOWN {
            checks.sort_by_key(|c| match c.outcome {
                Outcome::Failed => 0,
                Outcome::Pending => 1,
                _ => 2,
            });
        }
        ThreadPr {
            check_rows: checks
                .into_iter()
                .take(SHOWN)
                .map(|c| ftll_protocol::git::ThreadCheck {
                    name: c.name.chars().take(96).collect(),
                    outcome: match c.outcome {
                        Outcome::Pending => CheckOutcome::Pending,
                        Outcome::Passed => CheckOutcome::Passed,
                        Outcome::Failed => CheckOutcome::Failed,
                        Outcome::Quiet => CheckOutcome::Quiet,
                    },
                    started: c.started,
                    completed: c.completed,
                })
                .collect(),
            more_checks: self.checks.len().saturating_sub(SHOWN) as u32,
            requested: self
                .requested
                .iter()
                .take(8)
                .map(|n| n.chars().take(64).collect())
                .collect(),
            number: self.number,
            url: self.url.clone(),
            state: self.state,
            checks: self.checks_summary(),
            review: self.review,
            title: self.title.clone(),
            head: self.head.clone(),
            base: self.base.clone(),
            watch,
        }
    }

    pub fn info(&self) -> PrInfo {
        PrInfo {
            number: self.number,
            url: self.url.clone(),
            title: self.title.clone(),
            state: self.state,
            head: self.head.clone(),
            base: self.base.clone(),
            author: self.author.clone(),
            body: self.body.chars().take(BODY_KEPT).collect(),
            same_repo: self.same_repo,
            additions: self.additions,
            deletions: self.deletions,
            files: self.files,
        }
    }
}

/// Failing if any failed, else pending if any is still going, else passing; none without checks.
pub fn summarize(checks: &[Check]) -> PrChecks {
    if checks.is_empty() {
        PrChecks::None
    } else if checks.iter().any(|c| c.outcome == Outcome::Failed) {
        PrChecks::Failing
    } else if checks.iter().any(|c| c.outcome == Outcome::Pending) {
        PrChecks::Pending
    } else {
        PrChecks::Passing
    }
}

/// A forge holding pull requests. Each call runs in `dir`, a checkout of the repository.
pub trait Forge: Send + Sync {
    fn head_ref(&self, number: u64) -> String {
        format!("refs/pull/{number}/head")
    }

    /// Whether it can be used now, and as whom. Cached; cheap to call often.
    fn status(&self) -> BoxFuture<'_, ForgeState>;

    /// Pull request `selector` (a number, a URL, or a head branch), or `None` if there is none.
    fn view<'a>(
        &'a self,
        dir: &'a Path,
        selector: &'a str,
    ) -> BoxFuture<'a, Result<Option<Detail>, ForgeError>>;

    /// Opens a pull request and returns its URL.
    fn create<'a>(&'a self, dir: &'a Path, new: NewPr<'a>) -> BoxFuture<'a, Result<String, ForgeError>>;

    /// Dogfood follow-ups (F3): whether the repository in `dir` is on this forge, so a "Commit,
    /// push & PR" says it can't open the pull request before it commits anything. An error says
    /// why in a sentence.
    fn serves<'a>(&'a self, dir: &'a Path) -> BoxFuture<'a, Result<(), ForgeError>>;

    // Pull requests (N3)
    /// The pull requests `filter` and `query` pick, most recently updated first.
    fn list<'a>(
        &'a self,
        dir: &'a Path,
        filter: Filter,
        query: &'a str,
        limit: u32,
    ) -> BoxFuture<'a, Result<Vec<pulls::Row>, ForgeError>>;

    /// Pull request `number` as its page shows it (`me` left for the caller), and whether its
    /// head branch lives in the same repository.
    fn page<'a>(
        &'a self,
        dir: &'a Path,
        number: u64,
    ) -> BoxFuture<'a, Result<(pulls::View, bool), ForgeError>>;

    /// Its diff as `git diff` prints one, and whether the output was cut at the cap.
    fn diff<'a>(&'a self, dir: &'a Path, number: u64) -> BoxFuture<'a, Result<(String, bool), ForgeError>>;

    /// Does `act` to it. After a merge that asks for it, deletes `branch` on the remote.
    fn act<'a>(
        &'a self,
        dir: &'a Path,
        number: u64,
        act: &'a Act,
        branch: Option<&'a str>,
    ) -> BoxFuture<'a, Result<(), ForgeError>>;

    // New and publish (N1)
    /// Makes repository `name` (`name` or `owner/name`) from the repository in `dir` and adds
    /// it as `origin`, without pushing. Returns its web address.
    fn publish<'a>(
        &'a self,
        dir: &'a Path,
        name: &'a str,
        private: bool,
    ) -> BoxFuture<'a, Result<String, ForgeError>>;

    /// The organizations the signed-in account belongs to, at most `limit`.
    fn orgs(&self, limit: usize) -> BoxFuture<'_, Result<Vec<String>, ForgeError>>;

    // Issues (N3)
    /// The issues `filter` and `query` pick, most recently updated first.
    fn issue_list<'a>(
        &'a self,
        dir: &'a Path,
        filter: issues::Filter,
        query: &'a str,
        limit: u32,
    ) -> BoxFuture<'a, Result<Vec<issues::Row>, ForgeError>>;

    /// Issue `number` as its page shows it (`me` left for the caller).
    fn issue_page<'a>(
        &'a self,
        dir: &'a Path,
        number: u64,
    ) -> BoxFuture<'a, Result<issues::View, ForgeError>>;

    /// Does `act` to issue `number`.
    fn issue_act<'a>(
        &'a self,
        dir: &'a Path,
        number: u64,
        act: &'a issues::Act,
    ) -> BoxFuture<'a, Result<(), ForgeError>>;
}

/// GitHub through `gh`.
pub struct Gh {
    bin: PathBuf,
    checked: Mutex<Option<(Instant, ForgeState)>>,
}

impl Gh {
    /// `gh` at `bin`; a bare name is looked up on `PATH`.
    pub fn new(bin: impl Into<PathBuf>) -> Self {
        Self {
            bin: bin.into(),
            checked: Mutex::new(None),
        }
    }

    pub(super) async fn run(&self, dir: Option<&Path>, args: &[&str]) -> Result<String, ForgeError> {
        run_cli(&self.bin, dir, args).await
    }

    async fn check(&self) -> ForgeState {
        match self.run(None, &["auth", "status"]).await {
            Ok(_) => {
                let login = self
                    .run(None, &["api", "user", "--jq", ".login"])
                    .await
                    .ok()
                    .map(|l| l.trim().to_owned())
                    .filter(|l| !l.is_empty());
                ForgeState::Ready { login }
            }
            Err(ForgeError::Missing) => ForgeState::Missing,
            Err(_) => ForgeState::SignedOut,
        }
    }
}

/// The fields `gh pr view --json` is asked for.
pub const FIELDS: &str = "number,url,title,state,updatedAt,closedAt,isDraft,headRefName,baseRefName,headRefOid,reviewDecision,reviewRequests,statusCheckRollup,reviews,comments,author,body,isCrossRepository,additions,deletions,changedFiles";

impl Forge for Gh {
    fn status(&self) -> BoxFuture<'_, ForgeState> {
        Box::pin(async move {
            if let Some((at, state)) = &*self.checked.lock().unwrap_or_else(|e| e.into_inner()) {
                let fresh = if state.ready() { READY_FOR } else { UNREADY_FOR };
                if at.elapsed() < fresh {
                    return state.clone();
                }
            }
            let state = self.check().await;
            *self.checked.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), state.clone()));
            state
        })
    }

    fn view<'a>(
        &'a self,
        dir: &'a Path,
        selector: &'a str,
    ) -> BoxFuture<'a, Result<Option<Detail>, ForgeError>> {
        Box::pin(async move {
            match self
                .run(Some(dir), &["pr", "view", selector, "--json", FIELDS])
                .await
            {
                Ok(out) => detail(&out).map(Some),
                Err(ForgeError::Failed(message))
                    if message.to_lowercase().contains("no pull requests found") =>
                {
                    Ok(None)
                }
                Err(error) => Err(error),
            }
        })
    }

    fn create<'a>(&'a self, dir: &'a Path, new: NewPr<'a>) -> BoxFuture<'a, Result<String, ForgeError>> {
        Box::pin(async move {
            let mut args = vec![
                "pr", "create", "--head", new.head, "--base", new.base, "--title", new.title, "--body",
                new.body,
            ];
            if new.draft {
                args.push("--draft");
            }
            let out = self.run(Some(dir), &args).await?;
            out.lines()
                .rev()
                .map(str::trim)
                .find(|l| l.starts_with("http"))
                .map(str::to_owned)
                .ok_or_else(|| ForgeError::Failed("gh made the pull request but printed no URL".into()))
        })
    }

    fn serves<'a>(&'a self, dir: &'a Path) -> BoxFuture<'a, Result<(), ForgeError>> {
        Box::pin(self.repo(dir))
    }

    // Pull requests (N3)
    fn list<'a>(
        &'a self,
        dir: &'a Path,
        filter: Filter,
        query: &'a str,
        limit: u32,
    ) -> BoxFuture<'a, Result<Vec<pulls::Row>, ForgeError>> {
        Box::pin(super::review::list(self, dir, filter, query, limit))
    }

    fn page<'a>(
        &'a self,
        dir: &'a Path,
        number: u64,
    ) -> BoxFuture<'a, Result<(pulls::View, bool), ForgeError>> {
        Box::pin(super::review::page(self, dir, number))
    }

    fn diff<'a>(&'a self, dir: &'a Path, number: u64) -> BoxFuture<'a, Result<(String, bool), ForgeError>> {
        Box::pin(super::review::diff(self, dir, number))
    }

    fn act<'a>(
        &'a self,
        dir: &'a Path,
        number: u64,
        act: &'a Act,
        branch: Option<&'a str>,
    ) -> BoxFuture<'a, Result<(), ForgeError>> {
        Box::pin(super::review::act(self, dir, number, act, branch))
    }

    // New and publish (N1)
    fn publish<'a>(
        &'a self,
        dir: &'a Path,
        name: &'a str,
        private: bool,
    ) -> BoxFuture<'a, Result<String, ForgeError>> {
        Box::pin(async move {
            let visibility = if private { "--private" } else { "--public" };
            let out = self
                .run(
                    Some(dir),
                    &[
                        "repo", "create", name, visibility, "--source", ".", "--remote", "origin",
                    ],
                )
                .await?;
            out.lines()
                .rev()
                .map(str::trim)
                .find(|l| l.starts_with("http"))
                .map(str::to_owned)
                .ok_or_else(|| ForgeError::Failed("gh made the repository but printed no URL".into()))
        })
    }

    fn orgs(&self, limit: usize) -> BoxFuture<'_, Result<Vec<String>, ForgeError>> {
        Box::pin(async move {
            let out = self.run(None, &["api", "user/orgs", "--jq", ".[].login"]).await?;
            Ok(out
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && l.len() <= 100)
                .take(limit)
                .map(str::to_owned)
                .collect())
        })
    }

    // Issues (N3)
    fn issue_list<'a>(
        &'a self,
        dir: &'a Path,
        filter: issues::Filter,
        query: &'a str,
        limit: u32,
    ) -> BoxFuture<'a, Result<Vec<issues::Row>, ForgeError>> {
        Box::pin(super::issues::list(self, dir, filter, query, limit))
    }

    fn issue_page<'a>(
        &'a self,
        dir: &'a Path,
        number: u64,
    ) -> BoxFuture<'a, Result<issues::View, ForgeError>> {
        Box::pin(super::issues::page(self, dir, number))
    }

    fn issue_act<'a>(
        &'a self,
        dir: &'a Path,
        number: u64,
        act: &'a issues::Act,
    ) -> BoxFuture<'a, Result<(), ForgeError>> {
        Box::pin(super::issues::act(self, dir, number, act))
    }
}

impl Gh {
    /// `gh repo view` finds the repository from the remotes before it asks GitHub anything, so a
    /// repository off GitHub fails at once, in gh's words that [`first_line`] makes a sentence of.
    async fn repo(&self, dir: &Path) -> Result<(), ForgeError> {
        self.run(Some(dir), &["repo", "view", "--json", "url", "--jq", ".url"])
            .await
            .map(drop)
    }
}

pub(super) async fn run_cli(bin: &Path, dir: Option<&Path>, args: &[&str]) -> Result<String, ForgeError> {
    let mut command = tokio::process::Command::new(bin);
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    command
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GH_SPINNER_DISABLED", "1")
        .env("GLAB_SEND_TELEMETRY", "false")
        .env("GLAB_CHECK_UPDATE", "false")
        .env("NO_COLOR", "1")
        .env("CLICOLOR", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => ForgeError::Missing,
        _ => ForgeError::Failed(format!("The forge CLI could not start: {e}")),
    })?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(ForgeError::Failed("The forge CLI had no pipes".into()));
    };
    let work = async move {
        let (out, err) = tokio::join!(read_capped(stdout, OUTPUT), read_capped(stderr, 16 * 1024));
        let status = child
            .wait()
            .await
            .map_err(|e| ForgeError::Failed(e.to_string()))?;
        let out = out.map_err(|e| ForgeError::Failed(e.to_string()))?;
        let err = String::from_utf8_lossy(&err.unwrap_or_default()).into_owned();
        if status.success() {
            Ok(String::from_utf8_lossy(&out).into_owned())
        } else if is_rate_limit(&err) {
            Err(ForgeError::RateLimited)
        } else {
            Err(ForgeError::Failed(first_line(&err)))
        }
    };
    tokio::time::timeout(DEADLINE, work)
        .await
        .unwrap_or(Err(ForgeError::Timeout(DEADLINE)))
}

fn is_rate_limit(stderr: &str) -> bool {
    let lower = stderr.to_lowercase();
    lower.contains("rate limit") || lower.contains("secondary rate")
}

fn first_line(stderr: &str) -> String {
    // gh's own words for a repository whose remotes aren't on GitHub, as a sentence for the app.
    if stderr.contains("point to a known GitHub host") {
        return "This repository's remotes aren't on GitHub, so gh can't open a pull request for it".into();
    }
    stderr
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("The forge CLI failed")
        .trim_start_matches("error: ")
        .chars()
        .take(500)
        .collect()
}

async fn read_capped(mut from: impl AsyncRead + Unpin, cap: usize) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let n = from.read(&mut chunk).await?;
        if n == 0 {
            return Ok(out);
        }
        let room = cap.saturating_sub(out.len()).min(n);
        out.extend_from_slice(&chunk[..room]);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    updated_at: Option<String>,
    closed_at: Option<String>,
    number: u64,
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    is_draft: bool,
    #[serde(default)]
    head_ref_name: String,
    #[serde(default)]
    base_ref_name: String,
    #[serde(default)]
    head_ref_oid: Option<String>,
    #[serde(default)]
    review_decision: Option<String>,
    #[serde(default)]
    review_requests: Option<Vec<Requested>>,
    #[serde(default)]
    status_check_rollup: Option<Vec<Rollup>>,
    #[serde(default)]
    reviews: Option<Vec<Review>>,
    #[serde(default)]
    comments: Option<Vec<Comment>>,
    #[serde(default)]
    author: Option<Login>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    is_cross_repository: bool,
    #[serde(default)]
    additions: u32,
    #[serde(default)]
    deletions: u32,
    #[serde(default)]
    changed_files: u32,
}

#[derive(Deserialize)]
pub(super) struct Login {
    #[serde(default)]
    login: String,
}

/// A user (`login`) or a team (`slug`, `name`) asked for a review.
#[derive(Deserialize)]
pub(super) struct Requested {
    #[serde(default)]
    pub(super) login: Option<String>,
    #[serde(default)]
    pub(super) slug: Option<String>,
    #[serde(default)]
    pub(super) name: Option<String>,
}

/// A check run or a commit status context, as `statusCheckRollup` mixes them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Rollup {
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    workflow_name: Option<String>,
    #[serde(default)]
    started_at: Option<String>,
    #[serde(default)]
    completed_at: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    details_url: Option<String>,
    #[serde(default)]
    target_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Review {
    #[serde(default)]
    id: String,
    #[serde(default)]
    author: Option<Login>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    submitted_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Comment {
    #[serde(default)]
    id: String,
    #[serde(default)]
    author: Option<Login>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

fn outcome(r: &Rollup) -> Outcome {
    let upper = |s: &Option<String>| s.as_deref().unwrap_or("").to_ascii_uppercase();
    // A commit status context: SUCCESS, FAILURE, ERROR, PENDING, EXPECTED.
    if r.context.is_some() || (r.state.is_some() && r.status.is_none()) {
        return match upper(&r.state).as_str() {
            "SUCCESS" => Outcome::Passed,
            "FAILURE" | "ERROR" => Outcome::Failed,
            _ => Outcome::Pending,
        };
    }
    // A check run: pending until COMPLETED, then by its conclusion.
    if upper(&r.status) != "COMPLETED" {
        return Outcome::Pending;
    }
    match upper(&r.conclusion).as_str() {
        "SUCCESS" => Outcome::Passed,
        "FAILURE" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE" | "STALE" => {
            Outcome::Failed
        }
        _ => Outcome::Quiet,
    }
}

/// A UTC time as GitHub prints it (`2026-12-01T10:00:00Z`, fractions allowed) as milliseconds
/// since the epoch; 0 when unreadable.
pub fn millis(text: Option<&str>) -> i64 {
    text.and_then(utc_millis).unwrap_or_default()
}

fn utc_millis(text: &str) -> Option<i64> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let (hms, fraction) = time.split_once('.').unwrap_or((time, ""));
    let mut t = hms.split(':').map(|p| p.parse::<i64>().ok());
    let (h, min, sec) = (t.next()??, t.next()??, t.next()??);
    let ms = fraction
        .get(..fraction.len().min(3))
        .and_then(|f| format!("{f:0<3}").parse::<i64>().ok())
        .unwrap_or(0);
    // Days from civil (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 24 + h) * 60 + min) * 60_000 + sec * 1000 + ms)
}

/// A pull request's state as GitHub names it.
pub(super) fn state_of(state: &str, draft: bool) -> PrState {
    match state.to_ascii_uppercase().as_str() {
        "MERGED" => PrState::Merged,
        "CLOSED" => PrState::Closed,
        _ if draft => PrState::Draft,
        _ => PrState::Open,
    }
}

/// Its review decision as GitHub names it.
pub(super) fn review_of(decision: Option<&str>) -> PrReview {
    match decision.map(str::to_ascii_uppercase).as_deref() {
        Some("APPROVED") => PrReview::Approved,
        Some("CHANGES_REQUESTED") => PrReview::ChangesRequested,
        _ => PrReview::None,
    }
}

/// A login, or `None` for a deleted user.
pub(super) fn login(author: Option<Login>) -> Option<String> {
    author.map(|a| a.login).filter(|l| !l.is_empty())
}

/// The checks of a `statusCheckRollup`.
pub(super) fn checks_of(rollup: Vec<Rollup>) -> Vec<Check> {
    rollup
        .iter()
        .map(|r| Check {
            summary: r
                .summary
                .as_ref()
                .or(r.workflow_name.as_ref())
                .map(|s| s.chars().take(1024).collect()),
            started: r.started_at.as_deref().and_then(utc_millis).filter(|t| *t > 0),
            completed: r.completed_at.as_deref().and_then(utc_millis).filter(|t| *t > 0),
            name: r
                .name
                .clone()
                .or_else(|| r.context.clone())
                .unwrap_or_else(|| "check".into()),
            outcome: outcome(r),
            url: r.details_url.clone().or_else(|| r.target_url.clone()),
        })
        .collect()
}

/// Reviews and comments together, oldest first.
pub(super) fn remarks_of(reviews: Vec<Review>, comments: Vec<Comment>) -> Vec<Remark> {
    let mut remarks: Vec<Remark> = reviews
        .into_iter()
        .filter(|r| !r.id.is_empty())
        .map(|r| Remark {
            id: r.id,
            author: login(r.author),
            body: r.body,
            review: Some(r.state.to_ascii_lowercase()),
            at: millis(r.submitted_at.as_deref()),
            url: None,
        })
        .collect();
    remarks.extend(comments.into_iter().filter(|c| !c.id.is_empty()).map(|c| Remark {
        id: c.id,
        author: login(c.author),
        body: c.body,
        review: None,
        at: millis(c.created_at.as_deref()),
        url: c.url,
    }));
    remarks.sort_by_key(|r| r.at);
    remarks
}

/// What `gh pr view --json FIELDS` printed.
pub fn detail(json: &str) -> Result<Detail, ForgeError> {
    let v: View = serde_json::from_str(json)
        .map_err(|e| ForgeError::Failed(format!("gh printed something FTLL can't read: {e}")))?;
    let state = state_of(&v.state, v.is_draft);
    let review = review_of(v.review_decision.as_deref());
    let checks = checks_of(v.status_check_rollup.unwrap_or_default());
    let remarks = remarks_of(v.reviews.unwrap_or_default(), v.comments.unwrap_or_default());
    Ok(Detail {
        updated_at: v.updated_at.as_deref().and_then(utc_millis),
        closed_at: v.closed_at.as_deref().and_then(utc_millis),
        requested: v
            .review_requests
            .unwrap_or_default()
            .into_iter()
            .filter_map(|r| r.login.or(r.slug).or(r.name))
            .filter(|n| !n.is_empty())
            .take(8)
            .collect(),
        number: v.number,
        url: v.url,
        title: v.title,
        state,
        head: v.head_ref_name,
        base: v.base_ref_name,
        head_oid: v.head_ref_oid,
        review,
        checks,
        remarks,
        author: login(v.author),
        body: v.body.unwrap_or_default(),
        same_repo: !v.is_cross_repository,
        additions: v.additions,
        deletions: v.deletions,
        files: v.changed_files,
    })
}

/// A pull request reference a user typed: a number (`123`, `#123`) or a pull request URL.
pub fn selector(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.len() > ftll_protocol::git::MAX_PR_REF {
        return None;
    }
    let digits = text.trim_start_matches(['#', '!']);
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        return digits
            .parse::<u64>()
            .ok()
            .filter(|n| *n > 0)
            .map(|n| n.to_string());
    }
    let url = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))?;
    if let Some((_, n)) = url.split_once("/-/merge_requests/") {
        return (!text.contains(char::is_whitespace)
            && n.split(['?', '#', '/']).next()?.parse::<u64>().ok()? > 0)
            .then(|| text.to_owned());
    }
    let mut parts = url.split('/');
    let (_host, _owner, _repo, pull, number) = (
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
    );
    let number = number.split(['#', '?']).next()?;
    (pull == "pull"
        && !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit())
        && !text.contains(char::is_whitespace))
    .then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: &str = r#"{
        "number": 12, "url": "https://github.com/o/r/pull/12", "title": "Add a thing",
        "state": "OPEN", "isDraft": false, "headRefName": "feat/x", "baseRefName": "main",
        "headRefOid": "abc123", "reviewDecision": "CHANGES_REQUESTED",
        "reviewRequests": [{"login":"ana"}, {"slug":"core"}],
        "statusCheckRollup": [
            {"__typename": "CheckRun", "name": "test", "status": "COMPLETED", "conclusion": "FAILURE",
             "startedAt":"2026-12-01T09:10:00Z", "completedAt":"2026-12-01T09:10:52Z",
             "detailsUrl": "https://github.com/o/r/actions/runs/1/job/2"},
            {"__typename": "CheckRun", "name": "lint", "status": "IN_PROGRESS", "conclusion": ""},
            {"__typename": "StatusContext", "context": "ci/legacy", "state": "SUCCESS", "targetUrl": "https://ci"}
        ],
        "reviews": [{"id": "PRR_1", "author": {"login": "ana"}, "body": "Please rename", "state": "CHANGES_REQUESTED",
                     "submittedAt": "2026-12-01T10:00:00Z"}],
        "comments": [{"id": "IC_1", "author": {"login": "bo"}, "body": "Looks close", "createdAt": "2026-12-01T09:00:00Z",
                      "url": "https://github.com/o/r/pull/12#issuecomment-1"}],
        "author": {"login": "me"}, "body": "Body", "isCrossRepository": false,
        "additions": 3, "deletions": 1, "changedFiles": 2
    }"#;

    #[test]
    fn a_view_reads_state_checks_review_and_remarks() {
        let d = detail(VIEW).unwrap();
        assert_eq!(d.number, 12);
        assert_eq!(d.state, PrState::Open);
        assert_eq!(d.review, PrReview::ChangesRequested);
        let outcomes: Vec<_> = d.checks.iter().map(|c| c.outcome).collect();
        assert_eq!(outcomes, [Outcome::Failed, Outcome::Pending, Outcome::Passed]);
        assert_eq!(d.checks_summary(), PrChecks::Failing);
        let pr = d.thread_pr(false);
        assert_eq!(pr.requested, ["ana", "core"]);
        let check = &pr.check_rows[0];
        assert_eq!(check.completed.unwrap() - check.started.unwrap(), 52_000);
        assert_eq!(d.checks[2].name, "ci/legacy");
        // Oldest first: the comment came before the review.
        let ids: Vec<_> = d.remarks.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["IC_1", "PRR_1"]);
        assert_eq!(d.remarks[1].review.as_deref(), Some("changes_requested"));
        assert!(d.same_repo);

        let mut many = d;
        many.checks.splice(..0, vec![many.checks[2].clone(); 8]);
        let preview = many.thread_pr(false);
        assert_eq!((preview.check_rows.len(), preview.more_checks), (8, 3));
        assert_eq!(preview.check_rows[0].name, "test");
        assert_eq!(preview.check_rows[1].name, "lint");
    }

    #[test]
    fn states_and_check_sums_follow_github() {
        let with = |state: &str, draft: bool| {
            detail(&format!(
                r#"{{"number":1,"url":"u","state":"{state}","isDraft":{draft}}}"#
            ))
            .unwrap()
            .state
        };
        assert_eq!(with("OPEN", true), PrState::Draft);
        assert_eq!(with("MERGED", false), PrState::Merged);
        assert_eq!(with("CLOSED", false), PrState::Closed);
        let check = |outcome| Check {
            summary: None,
            started: None,
            completed: None,
            name: "c".into(),
            outcome,
            url: None,
        };
        assert_eq!(summarize(&[]), PrChecks::None);
        assert_eq!(
            summarize(&[check(Outcome::Passed), check(Outcome::Quiet)]),
            PrChecks::Passing
        );
        assert_eq!(
            summarize(&[check(Outcome::Passed), check(Outcome::Pending)]),
            PrChecks::Pending
        );
        assert_eq!(
            summarize(&[check(Outcome::Failed), check(Outcome::Pending)]),
            PrChecks::Failing
        );
    }

    #[test]
    fn references_are_numbers_or_pull_request_urls() {
        assert_eq!(selector(" #42 ").as_deref(), Some("42"));
        assert_eq!(selector("7").as_deref(), Some("7"));
        assert_eq!(
            selector("https://github.com/o/r/pull/9").as_deref(),
            Some("https://github.com/o/r/pull/9")
        );
        assert_eq!(selector("0"), None);
        assert_eq!(selector("--web"), None);
        assert_eq!(selector("https://github.com/o/r/issues/9"), None);
        assert_eq!(selector("feat/x"), None);
    }

    #[test]
    fn github_times_read_as_epoch_millis() {
        assert_eq!(millis(Some("1970-01-01T00:00:00Z")), 0);
        assert_eq!(millis(Some("2026-12-01T10:00:00Z")), 1_796_119_200_000);
        assert_eq!(millis(Some("2026-12-01T10:00:00.250Z")), 1_796_119_200_250);
        assert_eq!(millis(Some("yesterday")), 0);
    }

    #[test]
    fn a_remote_off_github_reads_as_a_sentence() {
        let gh = "none of the git remotes configured for this repository point to a known GitHub host. \
                  To tell gh about a new GitHub host, please use `gh auth login`\n";
        assert_eq!(
            first_line(gh),
            "This repository's remotes aren't on GitHub, so gh can't open a pull request for it"
        );
    }

    #[test]
    fn rate_limits_are_told_apart() {
        assert!(is_rate_limit("API rate limit exceeded for user"));
        assert!(!is_rate_limit("could not resolve to a PullRequest"));
    }
}
