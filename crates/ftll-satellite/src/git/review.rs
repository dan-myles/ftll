//! Reviewing a project's pull requests (`pr.*`): the list, one pull request's page, its diff, and
//! acting on it, through `gh` in the project's folder.
//!
//! Every value that reaches `gh`'s arguments goes as `--flag=value`, so text that starts with a
//! dash is never read as a flag; [`Act::invalid`] refuses names with commas or control
//! characters. Acts on one pull request run one at a time on this machine. A merge names the head
//! the user reviewed (`--match-head-commit`), so GitHub refuses it if the branch moved since, and
//! the machine's checkout is never touched: a branch deleted after a merge is deleted on the
//! remote only, through GitHub's API.

use std::path::{Path, PathBuf};

use ftll_backend::Backend;
use ftll_protocol::git::FileChange;
use ftll_protocol::pulls::{
    self, Act, CheckOutcome, Command, DIFF_INLINE, Filter, MAX_FILES, MAX_LIST, MAX_QUERY, MAX_REMARKS,
    Mergeable, Method, Patch, Reply, Verdict,
};
use ftll_protocol::{ErrorCode, ProjectId, Reply as AnyReply, RpcError};
use serde::Deserialize;

use super::forge::{
    Comment, ForgeError, Gh, Login, OUTPUT, Outcome, Review, Rollup, checks_of, login, millis, remarks_of,
    review_of, state_of, summarize,
};
use super::{bad, parse, pr::forge_error};
use crate::orchestrator::{Orchestrator, internal, not_found};

/// What `gh pr list` is asked for.
const LIST_FIELDS: &str = "number,title,author,state,isDraft,headRefName,baseRefName,updatedAt,statusCheckRollup,reviewDecision,labels,additions,deletions";
/// What `gh pr view` is asked for on a pull request's page.
const PAGE_FIELDS: &str = "number,title,author,state,isDraft,headRefName,baseRefName,updatedAt,statusCheckRollup,reviewDecision,labels,additions,deletions,url,body,headRefOid,isCrossRepository,mergeable,mergeStateStatus,reviewRequests,reviews,comments,files";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    number: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    author: Option<Login>,
    #[serde(default)]
    state: String,
    #[serde(default)]
    is_draft: bool,
    #[serde(default)]
    head_ref_name: String,
    #[serde(default)]
    base_ref_name: String,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    status_check_rollup: Option<Vec<Rollup>>,
    #[serde(default)]
    review_decision: Option<String>,
    #[serde(default)]
    labels: Option<Vec<LabelJson>>,
    #[serde(default)]
    additions: u32,
    #[serde(default)]
    deletions: u32,
}

#[derive(Deserialize)]
struct LabelJson {
    #[serde(default)]
    name: String,
    #[serde(default)]
    color: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    #[serde(flatten)]
    item: Item,
    #[serde(default)]
    url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    head_ref_oid: Option<String>,
    #[serde(default)]
    is_cross_repository: bool,
    #[serde(default)]
    mergeable: Option<String>,
    #[serde(default)]
    merge_state_status: Option<String>,
    #[serde(default)]
    review_requests: Option<Vec<Requested>>,
    #[serde(default)]
    reviews: Option<Vec<Review>>,
    #[serde(default)]
    comments: Option<Vec<Comment>>,
    #[serde(default)]
    files: Option<Vec<FileJson>>,
}

/// A user (`login`) or a team (`slug`, `name`) asked for a review.
#[derive(Deserialize)]
struct Requested {
    #[serde(default)]
    login: Option<String>,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileJson {
    #[serde(default)]
    path: String,
    #[serde(default)]
    additions: u32,
    #[serde(default)]
    deletions: u32,
    #[serde(default)]
    change_type: String,
}

fn unreadable(e: serde_json::Error) -> ForgeError {
    ForgeError::Failed(format!("gh printed something FTLL can't read: {e}"))
}

fn row_of(item: Item) -> pulls::Row {
    let checks = checks_of(item.status_check_rollup.unwrap_or_default());
    pulls::Row {
        number: item.number,
        title: item.title,
        author: login(item.author),
        state: state_of(&item.state, item.is_draft),
        head: item.head_ref_name,
        base: item.base_ref_name,
        updated: millis(item.updated_at.as_deref()),
        checks: summarize(&checks),
        review: review_of(item.review_decision.as_deref()),
        labels: item
            .labels
            .unwrap_or_default()
            .into_iter()
            .filter(|l| !l.name.is_empty())
            .map(|l| pulls::Label {
                name: l.name,
                color: l.color,
            })
            .collect(),
        additions: item.additions,
        deletions: item.deletions,
    }
}

/// What `gh pr list --json LIST_FIELDS` printed.
pub fn rows(json: &str) -> Result<Vec<pulls::Row>, ForgeError> {
    let items: Vec<Item> = serde_json::from_str(json).map_err(unreadable)?;
    Ok(items.into_iter().map(row_of).collect())
}

fn mergeable_of(mergeable: Option<&str>, status: Option<&str>) -> Mergeable {
    let upper = |s: Option<&str>| s.unwrap_or("").to_ascii_uppercase();
    match (upper(mergeable).as_str(), upper(status).as_str()) {
        ("CONFLICTING", _) | (_, "DIRTY") => Mergeable::Conflicting,
        (_, "BLOCKED") => Mergeable::Blocked,
        (_, "BEHIND") => Mergeable::Behind,
        (_, "CLEAN" | "UNSTABLE" | "HAS_HOOKS") => Mergeable::Clean,
        _ => Mergeable::Unknown,
    }
}

fn change_of(change: &str) -> FileChange {
    match change.to_ascii_uppercase().as_str() {
        "ADDED" => FileChange::Added,
        "DELETED" => FileChange::Deleted,
        "RENAMED" => FileChange::Renamed,
        "COPIED" => FileChange::Copied,
        _ => FileChange::Modified,
    }
}

/// What `gh pr view --json PAGE_FIELDS` printed, and whether its head lives in the same repository.
pub fn page_of(json: &str) -> Result<(pulls::View, bool), ForgeError> {
    let page: Page = serde_json::from_str(json).map_err(unreadable)?;
    let mut item = page.item;
    let found = checks_of(item.status_check_rollup.take().unwrap_or_default());
    let summary = summarize(&found);
    let checks: Vec<pulls::Check> = found
        .into_iter()
        .map(|c| pulls::Check {
            name: c.name,
            outcome: match c.outcome {
                Outcome::Pending => CheckOutcome::Pending,
                Outcome::Passed => CheckOutcome::Passed,
                Outcome::Failed => CheckOutcome::Failed,
                Outcome::Quiet => CheckOutcome::Quiet,
            },
            url: c.url,
        })
        .collect();
    let mut remarks: Vec<pulls::Remark> = remarks_of(
        page.reviews.unwrap_or_default(),
        page.comments.unwrap_or_default(),
    )
    .into_iter()
    // A review with nothing to say and no verdict (a reply to a review comment) is noise here.
    .filter(|r| !(r.body.trim().is_empty() && r.review.as_deref().is_none_or(|v| v == "commented")))
    .map(|r| pulls::Remark {
        id: r.id,
        author: r.author,
        body: r.body,
        verdict: r.review.as_deref().map(|v| match v {
            "approved" => Verdict::Approve,
            "changes_requested" => Verdict::RequestChanges,
            _ => Verdict::Comment,
        }),
        at: r.at,
    })
    .collect();
    if remarks.len() > MAX_REMARKS {
        remarks.drain(..remarks.len() - MAX_REMARKS);
    }
    let mut row = row_of(item);
    // The page's own checks decide its summary too, so the two never disagree.
    row.checks = summary;
    let open = row.state.is_open();
    let view = pulls::View {
        stack: None,
        inline: vec![],
        notes: vec![],
        url: page.url,
        body: page.body.unwrap_or_default(),
        head_oid: page.head_ref_oid.unwrap_or_default(),
        mergeable: if open {
            mergeable_of(page.mergeable.as_deref(), page.merge_state_status.as_deref())
        } else {
            Mergeable::Unknown
        },
        requested: page
            .review_requests
            .unwrap_or_default()
            .into_iter()
            .filter_map(|r| r.login.or(r.slug).or(r.name))
            .filter(|n| !n.is_empty())
            .collect(),
        checks,
        remarks,
        files: page
            .files
            .unwrap_or_default()
            .into_iter()
            .take(MAX_FILES)
            .map(|f| pulls::File {
                path: f.path,
                change: change_of(&f.change_type),
                additions: f.additions,
                deletions: f.deletions,
            })
            .collect(),
        me: None,
        row,
    };
    Ok((view, !page.is_cross_repository))
}

/// A search query gh can take as one argument.
fn query_ok(query: &str) -> bool {
    query.len() <= MAX_QUERY && !query.chars().any(char::is_control)
}

pub(super) async fn list(
    gh: &Gh,
    dir: &Path,
    filter: Filter,
    query: &str,
    limit: u32,
) -> Result<Vec<pulls::Row>, ForgeError> {
    let limit = format!("--limit={}", limit.clamp(1, MAX_LIST));
    let fields = format!("--json={LIST_FIELDS}");
    let state = match filter {
        Filter::Closed => "--state=closed",
        _ => "--state=open",
    };
    let mut search = query.trim().to_owned();
    if filter == Filter::ReviewRequested {
        search = format!("review-requested:@me {search}").trim().to_owned();
    }
    let search = (!search.is_empty()).then(|| format!("--search={search}"));
    let mut args = vec!["pr", "list", state, limit.as_str(), fields.as_str()];
    if filter == Filter::Mine {
        args.push("--author=@me");
    }
    if let Some(search) = &search {
        args.push(search);
    }
    rows(&gh.run(Some(dir), &args).await?)
}

pub(super) async fn page(gh: &Gh, dir: &Path, number: u64) -> Result<(pulls::View, bool), ForgeError> {
    let number = number.to_string();
    let fields = format!("--json={PAGE_FIELDS}");
    let out = gh.run(Some(dir), &["pr", "view", &number, &fields]).await?;
    let (mut view, same) = page_of(&out)?;
    let (stack, comments) = tokio::join!(
        details::stack(gh, dir, view.row.number),
        details::comments(gh, dir, view.row.number),
    );
    match stack {
        Ok(stack) => view.stack = stack,
        Err(error) => view.notes.push(format!("Couldn’t load the stack. {error}")),
    }
    match comments {
        Ok(comments) => {
            if comments.len() == 100 {
                view.notes.push("Showing the latest 100 line comments.".into());
            }
            view.inline = comments;
        }
        Err(error) => view.notes.push(format!("Couldn’t load line comments. {error}")),
    }
    Ok((view, same))
}

mod details;
mod guide;

pub(super) async fn diff(gh: &Gh, dir: &Path, number: u64) -> Result<(String, bool), ForgeError> {
    let number = number.to_string();
    let out = gh
        .run(Some(dir), &["pr", "diff", &number, "--color=never"])
        .await?;
    // `run` stops reading at its cap, so output that fills it was cut.
    let cut = out.len() >= OUTPUT;
    Ok((out, cut))
}

/// `branch` with every byte a URL path can't carry as is escaped; `/` stays.
fn path_escape(branch: &str) -> String {
    let mut out = String::new();
    for b in branch.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(super) async fn act(
    gh: &Gh,
    dir: &Path,
    number: u64,
    act: &Act,
    branch: Option<&str>,
) -> Result<(), ForgeError> {
    let n = number.to_string();
    let flags = |flag: &str, names: &[String]| -> Vec<String> {
        names
            .iter()
            .map(|name| format!("--{flag}={}", name.trim()))
            .collect()
    };
    let owned: Vec<String> = match act {
        Act::LineReply { parent, body } => vec![
            "api".into(),
            "--method=POST".into(),
            format!("repos/{{owner}}/{{repo}}/pulls/{number}/comments/{parent}/replies"),
            format!("--raw-field=body={body}"),
        ],
        Act::LineComment {
            head,
            path,
            side,
            line,
            start,
            body,
        } => {
            let side = match side {
                pulls::Side::Left => "LEFT",
                pulls::Side::Right => "RIGHT",
            };
            let mut args = vec![
                "api".into(),
                "--method=POST".into(),
                format!("repos/{{owner}}/{{repo}}/pulls/{number}/comments"),
                format!("--raw-field=commit_id={head}"),
                format!("--raw-field=path={path}"),
                format!("--raw-field=side={side}"),
                format!("--field=line={line}"),
                format!("--raw-field=body={body}"),
            ];
            if let Some(start) = start {
                args.extend([
                    format!("--field=start_line={start}"),
                    format!("--raw-field=start_side={side}"),
                ]);
            }
            args
        }
        Act::Comment { body } => vec!["pr".into(), "comment".into(), n, format!("--body={body}")],
        Act::Review { verdict, body } => {
            let verdict = match verdict {
                Verdict::Approve => "--approve",
                Verdict::RequestChanges => "--request-changes",
                Verdict::Comment => "--comment",
            };
            let mut args = vec!["pr".into(), "review".into(), n, verdict.into()];
            if !body.trim().is_empty() {
                args.push(format!("--body={body}"));
            }
            args
        }
        Act::Merge { method, head, .. } => {
            let method = match method {
                Method::Squash => "--squash",
                Method::Merge => "--merge",
                Method::Rebase => "--rebase",
            };
            vec![
                "pr".into(),
                "merge".into(),
                n,
                method.into(),
                format!("--match-head-commit={head}"),
            ]
        }
        Act::Labels { add, remove } => {
            let mut args = vec!["pr".into(), "edit".into(), n];
            args.extend(flags("add-label", add));
            args.extend(flags("remove-label", remove));
            args
        }
        Act::Reviewers { add, remove } => {
            let mut args = vec!["pr".into(), "edit".into(), n];
            args.extend(flags("add-reviewer", add));
            args.extend(flags("remove-reviewer", remove));
            args
        }
        Act::Close => vec!["pr".into(), "close".into(), n],
        Act::Reopen => vec!["pr".into(), "reopen".into(), n],
        Act::Ready => vec!["pr".into(), "ready".into(), n],
    };
    let args: Vec<&str> = owned.iter().map(String::as_str).collect();
    gh.run(Some(dir), &args).await?;
    if let (
        Act::Merge {
            delete_branch: true, ..
        },
        Some(branch),
    ) = (act, branch)
    {
        let path = format!("repos/{{owner}}/{{repo}}/git/refs/heads/{}", path_escape(branch));
        // The merge stands even if the branch can't go (a protected branch, say).
        if let Err(error) = gh.run(Some(dir), &["api", "--method=DELETE", &path]).await {
            tracing::warn!(%error, branch, "a merged pull request's branch stayed on the remote");
        }
    }
    Ok(())
}

/// Every patch, in order, inline until [`DIFF_INLINE`] bytes; and whether any was left out.
pub fn patches(text: &str, cut: bool) -> (Vec<Patch>, bool) {
    let mut files = parse::diff(text);
    // A diff cut at the cap ends mid-file: that file's patch is partial.
    if cut && let Some(last) = files.last_mut() {
        last.patch = None;
    }
    super::ops::inline_within(&mut files, DIFF_INLINE);
    let left_out = cut || files.iter().any(|f| f.patch.is_none() && !f.binary);
    (
        files
            .into_iter()
            .map(|f| Patch {
                path: f.path,
                patch: f.patch,
            })
            .collect(),
        left_out,
    )
}

async fn verify_head(
    forge: &dyn super::forge::Forge,
    dir: &Path,
    number: u64,
    head: &str,
) -> Result<(), RpcError> {
    let current = forge.view(dir, &number.to_string()).await.map_err(forge_error)?;
    if !current.is_some_and(|pr| pr.number == number && pr.head_oid.as_deref() == Some(head)) {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "The pull request changed. Refresh it before reviewing the diff.",
        ));
    }
    Ok(())
}

impl<B: Backend> Orchestrator<B> {
    /// The project's folder, resolved, for `gh` to run in.
    pub(super) async fn pulls_dir(&self, project: ProjectId) -> Result<PathBuf, RpcError> {
        let found = self
            .read(move |store| store.project(&project))
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found("that project"))?;
        tokio::fs::canonicalize(&found.path)
            .await
            .map_err(|_| RpcError::new(ErrorCode::NotFound, format!("The folder {} is gone", found.path)))
    }

    /// Runs a `pr.*` command.
    pub(crate) async fn pulls_command(&self, command: Command) -> Result<AnyReply, RpcError> {
        let forge = self.git.forge();
        let me = match forge.status().await {
            ftll_protocol::git::Forge::Ready { login } => login,
            other => {
                let why = other
                    .why()
                    .unwrap_or("Pull requests aren't available on this machine yet");
                return Err(RpcError::new(ErrorCode::Unsupported, why));
            }
        };
        let reply = match command {
            Command::List {
                project,
                filter,
                captain,
                query,
                limit,
            } => {
                if captain.is_some() {
                    return Err(bad("Only the commander can filter by swarm."));
                }
                if !query_ok(&query) {
                    return Err(bad(format!(
                        "A search is at most {MAX_QUERY} characters on one line"
                    )));
                }
                let dir = self.pulls_dir(project).await?;
                let rows = forge
                    .list(&dir, filter, &query, limit)
                    .await
                    .map_err(forge_error)?;
                Reply::List { rows, me }
            }
            Command::View { project, number } => {
                let dir = self.pulls_dir(project).await?;
                let (mut view, _) = forge.page(&dir, number).await.map_err(forge_error)?;
                view.me = me;
                Reply::View { view: Box::new(view) }
            }
            Command::Diff {
                project,
                number,
                head,
            } => {
                let dir = self.pulls_dir(project).await?;
                let (text, cut) = forge.diff(&dir, number).await.map_err(forge_error)?;
                if let Some(head) = head {
                    verify_head(forge.as_ref(), &dir, number, &head).await?;
                }
                let (files, cut) = tokio::task::spawn_blocking(move || patches(&text, cut))
                    .await
                    .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?;
                Reply::Diff { files, cut }
            }
            Command::Guide {
                project,
                number,
                thread,
                head,
            } => self.review_guide(project, number, thread, head).await?,
            Command::Act { project, number, act } => {
                if let Some(why) = act.invalid() {
                    return Err(bad(why));
                }
                let dir = self.pulls_dir(project).await?;
                // One act at a time on a pull request, from every client.
                let held = self.git.repo_lock(&dir.join(format!(".ftll-pr-{number}")));
                let _held = held.lock().await;
                let branch = match &act {
                    Act::LineComment { head, .. } => {
                        verify_head(forge.as_ref(), &dir, number, head).await?;
                        None
                    }
                    Act::Merge {
                        delete_branch: true, ..
                    } => {
                        let page = forge
                            .view(&dir, &number.to_string())
                            .await
                            .map_err(forge_error)?
                            .ok_or_else(|| not_found("that pull request"))?;
                        // Only a branch in this repository, and never the base itself.
                        (page.same_repo && page.head != page.base && !page.head.is_empty())
                            .then_some(page.head)
                    }
                    _ => None,
                };
                forge
                    .act(&dir, number, &act, branch.as_deref())
                    .await
                    .map_err(forge_error)?;
                return Ok(AnyReply::Accepted);
            }
        };
        Ok(AnyReply::Pulls(reply))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"{
        "number": 7, "title": "Add a thing", "author": {"login": "ana"}, "state": "OPEN",
        "isDraft": false, "headRefName": "feat/x", "baseRefName": "main",
        "updatedAt": "2026-12-01T10:00:00Z", "reviewDecision": "REVIEW_REQUIRED",
        "statusCheckRollup": [
            {"__typename": "CheckRun", "name": "test", "status": "COMPLETED", "conclusion": "FAILURE", "detailsUrl": "https://ci/1"},
            {"__typename": "StatusContext", "context": "lint", "state": "SUCCESS"}
        ],
        "labels": [{"name": "bug", "color": "d73a4a"}],
        "additions": 10, "deletions": 2, "url": "https://github.com/o/r/pull/7", "body": "Why",
        "headRefOid": "0123456789abcdef", "isCrossRepository": false,
        "mergeable": "MERGEABLE", "mergeStateStatus": "BLOCKED",
        "reviewRequests": [{"__typename": "User", "login": "bo"}, {"__typename": "Team", "slug": "core", "name": "Core"}],
        "reviews": [
            {"id": "R1", "author": {"login": "bo"}, "body": "", "state": "COMMENTED", "submittedAt": "2026-12-01T11:00:00Z"},
            {"id": "R2", "author": {"login": "cy"}, "body": "Rename it", "state": "CHANGES_REQUESTED", "submittedAt": "2026-12-01T12:00:00Z"}
        ],
        "comments": [{"id": "C1", "author": {"login": "ana"}, "body": "Ready", "createdAt": "2026-12-01T10:30:00Z"}],
        "files": [{"path": "src/a.rs", "additions": 10, "deletions": 2, "changeType": "MODIFIED"}]
    }"#;

    #[test]
    fn a_page_reads_its_checks_remarks_requests_and_files() {
        let (view, same) = page_of(PAGE).unwrap();
        assert!(same);
        assert_eq!(view.row.number, 7);
        assert_eq!(view.row.checks, ftll_protocol::git::PrChecks::Failing);
        assert_eq!(view.row.labels[0].name, "bug");
        assert_eq!(view.mergeable, Mergeable::Blocked);
        assert_eq!(view.requested, ["bo", "core"]);
        // The empty "commented" review is left out; the rest are oldest first.
        let said: Vec<_> = view.remarks.iter().map(|r| (r.id.as_str(), r.verdict)).collect();
        assert_eq!(said, [("C1", None), ("R2", Some(Verdict::RequestChanges))]);
        assert_eq!(view.files[0].change, FileChange::Modified);
        assert_eq!(view.checks[0].outcome, CheckOutcome::Failed);
        assert_eq!(view.checks[1].outcome, CheckOutcome::Passed);
        // A closed one says nothing about merging.
        let closed = PAGE.replace(r#""state": "OPEN""#, r#""state": "MERGED""#);
        assert_eq!(page_of(&closed).unwrap().0.mergeable, Mergeable::Unknown);
    }

    #[test]
    fn a_cut_diff_drops_its_partial_file_and_branches_escape() {
        let text = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-a\n+b\ndiff --git a/b.txt b/b.txt\n--- a/b.txt\n+++ b/b.txt\n@@ -1 +1 @@\n-c\n";
        let (files, cut) = patches(text, false);
        assert!(!cut);
        assert!(files.iter().all(|f| f.patch.is_some()));
        let (files, cut) = patches(text, true);
        assert!(cut);
        assert!(files[0].patch.is_some() && files[1].patch.is_none());
        assert_eq!(path_escape("feat/a b#1"), "feat/a%20b%231");
    }
}
