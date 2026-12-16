//! GitLab's REST API through glab. Pin both the host and the project on every request.
//! A checkout can select a project, but only the satellite operator can select another host.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use ftll_protocol::git::{Forge as State, PrState};
use ftll_protocol::{issues, pulls};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::sync::Mutex;

use super::forge::{self, BoxFuture, Check, Detail, Forge, ForgeError, NewPr, Outcome, Remark, millis};
use super::run::git;

type Result<T> = std::result::Result<T, ForgeError>;

#[derive(Clone)]
pub(super) struct GitLab {
    bin: PathBuf,
    host: String,
    checked: Arc<Mutex<Option<(Instant, State)>>>,
}

impl Default for GitLab {
    fn default() -> Self {
        Self::new(
            std::env::var_os("FTLL_GLAB")
                .unwrap_or_else(|| "glab".into())
                .into(),
        )
    }
}

impl GitLab {
    pub(super) fn new(bin: PathBuf) -> Self {
        Self {
            bin,
            host: std::env::var("FTLL_GITLAB_HOST").unwrap_or_else(|_| "gitlab.com".into()),
            checked: Arc::new(Mutex::default()),
        }
    }

    pub(super) async fn for_repo(&self, dir: &Path) -> Option<Arc<dyn Forge>> {
        let remotes = git(dir, ["remote"]).output().await.ok()?;
        let names = remotes.lines().map(String::from).collect::<Vec<_>>();
        let upstream = if names.len() > 1 {
            git(dir, ["rev-parse", "--abbrev-ref", "@{upstream}"])
                .output()
                .await
                .ok()
        } else {
            None
        };
        let remote = super::ops::push_remote(upstream.as_deref().map(str::trim), &names)?;
        let url = git(dir, ["remote", "get-url", "--", &remote])
            .output()
            .await
            .ok()?;
        let project = project_path(url.trim(), &self.host)?;
        Some(Arc::new(Repo {
            cli: self.clone(),
            project: project.into(),
        }))
    }

    async fn api(
        &self,
        dir: Option<&Path>,
        endpoint: &str,
        method: &str,
        fields: &[String],
    ) -> Result<String> {
        let mut args = vec!["api", "--hostname", &self.host, "--method", method, endpoint];
        for field in fields {
            // Only generated boolean fields use glab's type inference. User text is always literal.
            let flag = if field.starts_with("squash=") || field.starts_with("should_remove_source_branch=") {
                "--field"
            } else {
                "--raw-field"
            };
            args.extend([flag, field]);
        }
        forge::run_cli(&self.bin, dir, &args).await
    }
}

fn project_path<'a>(url: &'a str, expected: &str) -> Option<&'a str> {
    let (host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        if !matches!(scheme, "https" | "http" | "ssh" | "git") {
            return None;
        }
        rest.split_once('/')?
    } else {
        url.split_once(':')?
    };
    let host = host.rsplit('@').next()?;
    let path = path.strip_suffix(".git").unwrap_or(path);
    (host.eq_ignore_ascii_case(expected)
        && path.contains('/')
        && path.split('/').all(|p| {
            !matches!(p, "" | "." | "..")
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        }))
    .then_some(path)
}

fn encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"._~-".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

struct Repo {
    cli: GitLab,
    project: String,
}

fn parse<T: DeserializeOwned>(raw: &str) -> Result<T> {
    serde_json::from_str(raw).map_err(|e| ForgeError::Failed(format!("Invalid GitLab response. {e}")))
}

#[derive(Deserialize)]
struct User {
    username: String,
}

#[derive(Deserialize)]
struct Pipeline {
    status: String,
    web_url: Option<String>,
}

#[derive(Deserialize)]
struct Item {
    iid: u64,
    web_url: String,
    title: String,
    state: String,
    author: Option<User>,
    description: Option<String>,
    updated_at: Option<String>,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    assignees: Vec<User>,
}

impl Item {
    fn labels(&self) -> Vec<pulls::Label> {
        self.labels
            .iter()
            .map(|name| pulls::Label {
                name: name.clone(),
                color: String::new(),
            })
            .collect()
    }

    fn issue(&self) -> issues::Row {
        issues::Row {
            number: self.iid,
            title: self.title.clone(),
            state: if self.state == "closed" {
                issues::IssueState::Completed
            } else {
                issues::IssueState::Open
            },
            author: self.author.as_ref().map(|u| u.username.clone()),
            updated: millis(self.updated_at.as_deref()),
            labels: self.labels(),
            assignees: self.assignees.iter().map(|u| u.username.clone()).collect(),
        }
    }
}

#[derive(Deserialize)]
struct MergeRequest {
    #[serde(flatten)]
    item: Item,
    source_branch: String,
    target_branch: String,
    source_project_id: Option<u64>,
    target_project_id: u64,
    sha: Option<String>,
    #[serde(default)]
    draft: bool,
    head_pipeline: Option<Pipeline>,
    detailed_merge_status: Option<String>,
    #[serde(default)]
    reviewers: Vec<User>,
    changes_count: Option<String>,
}

impl MergeRequest {
    fn detail(&self) -> Detail {
        let checks = self
            .head_pipeline
            .iter()
            .map(|pipeline| Check {
                summary: None,
                started: None,
                completed: None,
                name: "GitLab pipeline".into(),
                url: pipeline.web_url.clone(),
                outcome: match pipeline.status.as_str() {
                    "success" => Outcome::Passed,
                    "failed" | "canceled" => Outcome::Failed,
                    "skipped" => Outcome::Quiet,
                    _ => Outcome::Pending,
                },
            })
            .collect();
        Detail {
            number: self.item.iid,
            url: self.item.web_url.clone(),
            title: self.item.title.clone(),
            state: match self.item.state.as_str() {
                "merged" => PrState::Merged,
                "closed" => PrState::Closed,
                _ if self.draft => PrState::Draft,
                _ => PrState::Open,
            },
            head: self.source_branch.clone(),
            base: self.target_branch.clone(),
            head_oid: self.sha.clone(),
            checks,
            author: self.item.author.as_ref().map(|u| u.username.clone()),
            body: self.item.description.clone().unwrap_or_default(),
            same_repo: self.source_project_id == Some(self.target_project_id),
            files: self
                .changes_count
                .as_deref()
                .and_then(|v| v.parse().ok())
                .unwrap_or_default(),
            ..Detail::default()
        }
    }

    fn row(&self) -> pulls::Row {
        let d = self.detail();
        pulls::Row {
            checks: d.checks_summary(),
            number: d.number,
            title: d.title,
            author: d.author,
            state: d.state,
            head: d.head,
            base: d.base,
            updated: millis(self.item.updated_at.as_deref()),
            review: d.review,
            labels: self.item.labels(),
            additions: d.additions,
            deletions: d.deletions,
        }
    }
}

#[derive(Deserialize)]
struct Note {
    id: u64,
    author: Option<User>,
    body: String,
    created_at: Option<String>,
    #[serde(default)]
    system: bool,
}

impl Repo {
    async fn call(&self, dir: &Path, path: &str, method: &str, fields: &[String]) -> Result<String> {
        let endpoint = format!("projects/{}{}", encode(&self.project), path);
        self.cli.api(Some(dir), &endpoint, method, fields).await
    }

    async fn get<T: DeserializeOwned>(&self, dir: &Path, path: &str) -> Result<T> {
        parse(&self.call(dir, path, "GET", &[]).await?)
    }

    async fn notes(&self, dir: &Path, path: &str) -> Result<Vec<Remark>> {
        let notes: Vec<Note> = self
            .get(
                dir,
                &format!("{path}/notes?per_page=100&sort=desc&order_by=created_at"),
            )
            .await?;
        Ok(notes
            .into_iter()
            .rev()
            .filter(|n| !n.system)
            .map(|n| Remark {
                id: n.id.to_string(),
                author: n.author.map(|u| u.username),
                body: n.body,
                review: None,
                at: millis(n.created_at.as_deref()),
                url: None,
            })
            .collect())
    }

    async fn write(&self, dir: &Path, path: &str, method: &str, fields: &[String]) -> Result<()> {
        self.call(dir, path, method, fields).await.map(drop)
    }

    async fn labels(&self, dir: &Path, path: &str, add: &[String], remove: &[String]) -> Result<()> {
        let mut fields = Vec::new();
        if !add.is_empty() {
            fields.push(format!("add_labels={}", add.join(",")));
        }
        if !remove.is_empty() {
            fields.push(format!("remove_labels={}", remove.join(",")));
        }
        self.write(dir, path, "PUT", &fields).await
    }
}

fn unsupported<T>(action: &str) -> Result<T> {
    Err(ForgeError::Failed(format!(
        "{action} isn't available through FTLL on GitLab."
    )))
}

impl Forge for Repo {
    fn head_ref(&self, number: u64) -> String {
        format!("refs/merge-requests/{number}/head")
    }

    fn status(&self) -> BoxFuture<'_, State> {
        Box::pin(async move {
            let mut checked = self.cli.checked.lock().await;
            if let Some((at, state)) = checked.as_ref() {
                let ttl = if state.ready() {
                    forge::READY_FOR
                } else {
                    forge::UNREADY_FOR
                };
                if at.elapsed() < ttl {
                    return state.clone();
                }
            }
            let state = match self
                .cli
                .api(None, "user", "GET", &[])
                .await
                .and_then(|s| parse::<User>(&s))
            {
                Ok(user) => State::Ready {
                    login: Some(user.username),
                },
                Err(ForgeError::Missing) => State::GlabMissing,
                Err(_) => State::GlabSignedOut,
            };
            *checked = Some((Instant::now(), state.clone()));
            state
        })
    }

    fn serves<'a>(&'a self, dir: &'a Path) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { self.call(dir, "", "GET", &[]).await.map(drop) })
    }

    fn view<'a>(&'a self, dir: &'a Path, selector: &'a str) -> BoxFuture<'a, Result<Option<Detail>>> {
        Box::pin(async move {
            let number = if selector.contains("://") {
                let prefix = format!("https://{}/{}/-/merge_requests/", self.cli.host, self.project);
                Some(
                    selector
                        .strip_prefix(&prefix)
                        .and_then(|s| s.split(['/', '?', '#']).next()?.parse::<u64>().ok())
                        .ok_or_else(|| {
                            ForgeError::Failed("Choose a merge request in this GitLab project.".into())
                        })?,
                )
            } else {
                selector.parse::<u64>().ok()
            };
            let number = match number {
                Some(n) => n,
                None => {
                    let rows: Vec<MergeRequest> = self
                        .get(
                            dir,
                            &format!(
                                "/merge_requests?state=opened&scope=all&source_branch={}&per_page=100",
                                encode(selector)
                            ),
                        )
                        .await?;
                    let Some(row) = rows.into_iter().find(|m| {
                        m.source_project_id == Some(m.target_project_id) && m.source_branch == selector
                    }) else {
                        return Ok(None);
                    };
                    row.item.iid
                }
            };
            let path = format!("/merge_requests/{number}");
            let mr: MergeRequest = self.get(dir, &path).await?;
            let mut detail = mr.detail();
            detail.remarks = self.notes(dir, &path).await?;
            Ok(Some(detail))
        })
    }

    fn create<'a>(&'a self, dir: &'a Path, new: NewPr<'a>) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move {
            let title = if new.draft {
                format!("Draft: {}", new.title)
            } else {
                new.title.to_owned()
            };
            let fields = [
                format!("source_branch={}", new.head),
                format!("target_branch={}", new.base),
                format!("title={title}"),
                format!("description={}", new.body),
            ];
            let item: Item = parse(&self.call(dir, "/merge_requests", "POST", &fields).await?)?;
            Ok(item.web_url)
        })
    }

    fn list<'a>(
        &'a self,
        dir: &'a Path,
        filter: pulls::Filter,
        query: &'a str,
        limit: u32,
    ) -> BoxFuture<'a, Result<Vec<pulls::Row>>> {
        Box::pin(async move {
            let limit = limit.clamp(1, pulls::MAX_LIST);
            let scope = match filter {
                pulls::Filter::Open => "state=opened&scope=all".into(),
                pulls::Filter::Mine => "state=opened&scope=created_by_me".into(),
                pulls::Filter::Closed => "state=closed&scope=all".into(),
                pulls::Filter::ReviewRequested => {
                    let State::Ready { login: Some(login) } = self.status().await else {
                        return unsupported("Looking up reviewers");
                    };
                    format!("state=opened&scope=all&reviewer_username={}", encode(&login))
                }
            };
            let items: Vec<MergeRequest> = self
                .get(
                    dir,
                    &format!(
                        "/merge_requests?{scope}&order_by=updated_at&per_page={limit}&search={}",
                        encode(query)
                    ),
                )
                .await?;
            Ok(items.iter().take(limit as usize).map(MergeRequest::row).collect())
        })
    }

    fn page<'a>(&'a self, dir: &'a Path, number: u64) -> BoxFuture<'a, Result<(pulls::View, bool)>> {
        Box::pin(async move {
            let path = format!("/merge_requests/{number}");
            let mr: MergeRequest = self.get(dir, &path).await?;
            let d = mr.detail();
            let (remarks, (diff, cut)) = tokio::try_join!(self.notes(dir, &path), self.diff(dir, number))?;
            let mut row = mr.row();
            let mut files = super::parse::diff(&diff);
            if cut {
                files.pop();
            }
            let mut notes = Vec::new();
            if cut || files.len() > pulls::MAX_FILES {
                notes.push("The GitLab diff was truncated.".into());
            }
            let files = files
                .into_iter()
                .take(pulls::MAX_FILES)
                .map(|f| {
                    row.additions += f.additions;
                    row.deletions += f.deletions;
                    pulls::File {
                        path: f.path,
                        change: f.change,
                        additions: f.additions,
                        deletions: f.deletions,
                    }
                })
                .collect();
            Ok((
                pulls::View {
                    row,
                    stack: None,
                    inline: Vec::new(),
                    notes,
                    url: d.url,
                    body: d.body,
                    head_oid: d.head_oid.unwrap_or_default(),
                    mergeable: match mr.detailed_merge_status.as_deref() {
                        Some("mergeable") => pulls::Mergeable::Clean,
                        Some("conflict") => pulls::Mergeable::Conflicting,
                        Some("need_rebase") => pulls::Mergeable::Behind,
                        Some("checking" | "unchecked" | "preparing") | None => pulls::Mergeable::Unknown,
                        _ => pulls::Mergeable::Blocked,
                    },
                    requested: mr.reviewers.into_iter().map(|u| u.username).collect(),
                    checks: d
                        .checks
                        .into_iter()
                        .map(|c| pulls::Check {
                            summary: c.summary,
                            started: c.started,
                            completed: c.completed,
                            name: c.name,
                            url: c.url,
                            outcome: match c.outcome {
                                Outcome::Pending => pulls::CheckOutcome::Pending,
                                Outcome::Passed => pulls::CheckOutcome::Passed,
                                Outcome::Failed => pulls::CheckOutcome::Failed,
                                Outcome::Quiet => pulls::CheckOutcome::Quiet,
                            },
                        })
                        .collect(),
                    remarks: remarks
                        .into_iter()
                        .map(|r| pulls::Remark {
                            id: r.id,
                            author: r.author,
                            body: r.body,
                            at: r.at,
                            verdict: None,
                        })
                        .collect(),
                    files,
                    me: None,
                },
                d.same_repo,
            ))
        })
    }

    fn diff<'a>(&'a self, dir: &'a Path, number: u64) -> BoxFuture<'a, Result<(String, bool)>> {
        Box::pin(async move {
            let text = self
                .call(dir, &format!("/merge_requests/{number}/raw_diffs"), "GET", &[])
                .await?;
            let cut = text.len() >= forge::OUTPUT;
            Ok((text, cut))
        })
    }

    fn act<'a>(
        &'a self,
        dir: &'a Path,
        number: u64,
        act: &'a pulls::Act,
        branch: Option<&'a str>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let path = format!("/merge_requests/{number}");
            match act {
                pulls::Act::Comment { body } => {
                    self.write(dir, &format!("{path}/notes"), "POST", &[format!("body={body}")])
                        .await
                }
                pulls::Act::Review { verdict, body } => match verdict {
                    pulls::Verdict::Comment => {
                        self.write(dir, &format!("{path}/notes"), "POST", &[format!("body={body}")])
                            .await
                    }
                    pulls::Verdict::Approve if body.trim().is_empty() => {
                        self.write(dir, &format!("{path}/approve"), "POST", &[]).await
                    }
                    pulls::Verdict::Approve => unsupported("Approval with a comment in one action"),
                    pulls::Verdict::RequestChanges => unsupported("Requesting changes"),
                },
                pulls::Act::Merge {
                    method,
                    head,
                    delete_branch,
                } => {
                    if *method == pulls::Method::Rebase {
                        return unsupported("Rebase and merge");
                    }
                    let fields = [
                        format!("sha={head}"),
                        format!("squash={}", *method == pulls::Method::Squash),
                        format!(
                            "should_remove_source_branch={}",
                            *delete_branch && branch.is_some()
                        ),
                    ];
                    self.write(dir, &format!("{path}/merge"), "PUT", &fields).await
                }
                pulls::Act::Labels { add, remove } => self.labels(dir, &path, add, remove).await,
                pulls::Act::Reviewers { .. } => unsupported("Changing reviewers"),
                pulls::Act::Close => self.write(dir, &path, "PUT", &["state_event=close".into()]).await,
                pulls::Act::Reopen => {
                    self.write(dir, &path, "PUT", &["state_event=reopen".into()])
                        .await
                }
                pulls::Act::Ready => unsupported("Marking a draft ready"),
                pulls::Act::LineReply { .. } | pulls::Act::LineComment { .. } => unsupported("Line comments"),
            }
        })
    }

    fn publish<'a>(
        &'a self,
        _dir: &'a Path,
        _name: &'a str,
        _private: bool,
    ) -> BoxFuture<'a, Result<String>> {
        Box::pin(async { unsupported("Publishing repositories") })
    }

    fn orgs(&self, _limit: usize) -> BoxFuture<'_, Result<Vec<String>>> {
        Box::pin(async { unsupported("Listing organizations") })
    }

    fn issue_list<'a>(
        &'a self,
        dir: &'a Path,
        filter: issues::Filter,
        query: &'a str,
        limit: u32,
    ) -> BoxFuture<'a, Result<Vec<issues::Row>>> {
        Box::pin(async move {
            let limit = limit.clamp(1, issues::MAX_LIST);
            let scope = match filter {
                issues::Filter::Closed => "state=closed&scope=all",
                issues::Filter::Created => "state=opened&scope=created_by_me",
                issues::Filter::Assigned => "state=opened&scope=assigned_to_me",
                issues::Filter::Open => "state=opened&scope=all",
            };
            let items: Vec<Item> = self
                .get(
                    dir,
                    &format!(
                        "/issues?{scope}&order_by=updated_at&per_page={limit}&search={}",
                        encode(query)
                    ),
                )
                .await?;
            Ok(items
                .into_iter()
                .take(limit as usize)
                .map(|i| i.issue())
                .collect())
        })
    }

    fn issue_page<'a>(&'a self, dir: &'a Path, number: u64) -> BoxFuture<'a, Result<issues::View>> {
        Box::pin(async move {
            let path = format!("/issues/{number}");
            let item: Item = self.get(dir, &path).await?;
            let comments: Vec<Remark> = self.notes(dir, &path).await?;
            Ok(issues::View {
                row: item.issue(),
                url: item.web_url,
                body: item.description.unwrap_or_default(),
                comments: comments
                    .into_iter()
                    .map(|n| issues::Comment {
                        id: n.id,
                        author: n.author,
                        body: n.body,
                        at: n.at,
                    })
                    .collect(),
                me: None,
            })
        })
    }

    fn issue_act<'a>(
        &'a self,
        dir: &'a Path,
        number: u64,
        act: &'a issues::Act,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let path = format!("/issues/{number}");
            match act {
                issues::Act::Comment { body } => {
                    self.write(dir, &format!("{path}/notes"), "POST", &[format!("body={body}")])
                        .await
                }
                issues::Act::Close {
                    reason: issues::Reason::NotPlanned,
                } => unsupported("Closing an issue as not planned"),
                issues::Act::Close { .. } => {
                    self.write(dir, &path, "PUT", &["state_event=close".into()]).await
                }
                issues::Act::Reopen => {
                    self.write(dir, &path, "PUT", &["state_event=reopen".into()])
                        .await
                }
                issues::Act::Labels { add, remove } => self.labels(dir, &path, add, remove).await,
                issues::Act::Assignees { .. } => unsupported("Changing issue assignees"),
            }
        })
    }
}
