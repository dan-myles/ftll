//! GitLab issues and thread links. GitHub issue commands run on the Construct.
//! Test builds also exercise the original local CLI using a stand-in.

use std::path::Path;

use ftll_backend::Backend;
use ftll_protocol::issues::{
    self, Act, Command, Filter, IssueState, MAX_COMMENTS, MAX_LIST, Reason, Reply, ThreadIssue,
};
use ftll_protocol::pulls::{Label, MAX_QUERY};
use ftll_protocol::{ErrorCode, Event, Reply as AnyReply, RpcError};
use serde::Deserialize;

use super::forge::{ForgeError, Gh, Login, login, millis};
use super::{bad, pr::forge_error};
use crate::orchestrator::{Orchestrator, internal, not_found};
use crate::store::Batch;

const LIST_FIELDS: &str = "number,title,author,state,stateReason,updatedAt,labels,assignees";
const PAGE_FIELDS: &str =
    "number,title,author,state,stateReason,updatedAt,labels,assignees,url,body,comments";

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
    state_reason: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    labels: Option<Vec<LabelJson>>,
    #[serde(default)]
    assignees: Option<Vec<Login>>,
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
    comments: Option<Vec<CommentJson>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommentJson {
    #[serde(default)]
    id: String,
    #[serde(default)]
    author: Option<Login>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    created_at: Option<String>,
}

fn unreadable(e: serde_json::Error) -> ForgeError {
    ForgeError::Failed(format!("gh printed something FTLL can't read: {e}"))
}

fn state_of(state: &str, reason: Option<&str>) -> IssueState {
    match (
        state.to_ascii_uppercase().as_str(),
        reason.unwrap_or("").to_ascii_uppercase().as_str(),
    ) {
        ("CLOSED", "NOT_PLANNED") => IssueState::NotPlanned,
        ("CLOSED", _) => IssueState::Completed,
        _ => IssueState::Open,
    }
}

fn row_of(item: Item) -> issues::Row {
    issues::Row {
        number: item.number,
        title: item.title,
        author: login(item.author),
        state: state_of(&item.state, item.state_reason.as_deref()),
        updated: millis(item.updated_at.as_deref()),
        labels: item
            .labels
            .unwrap_or_default()
            .into_iter()
            .filter(|l| !l.name.is_empty())
            .map(|l| Label {
                name: l.name,
                color: l.color,
            })
            .collect(),
        assignees: item
            .assignees
            .unwrap_or_default()
            .into_iter()
            .filter_map(|a| login(Some(a)))
            .collect(),
    }
}

/// What `gh issue list --json LIST_FIELDS` printed.
pub fn rows(json: &str) -> Result<Vec<issues::Row>, ForgeError> {
    let items: Vec<Item> = serde_json::from_str(json).map_err(unreadable)?;
    Ok(items.into_iter().map(row_of).collect())
}

/// What `gh issue view --json PAGE_FIELDS` printed.
pub fn page_of(json: &str) -> Result<issues::View, ForgeError> {
    let page: Page = serde_json::from_str(json).map_err(unreadable)?;
    let mut comments: Vec<issues::Comment> = page
        .comments
        .unwrap_or_default()
        .into_iter()
        .map(|c| issues::Comment {
            id: c.id,
            author: login(c.author),
            body: c.body,
            at: millis(c.created_at.as_deref()),
        })
        .collect();
    comments.sort_by_key(|c| c.at);
    if comments.len() > MAX_COMMENTS {
        comments.drain(..comments.len() - MAX_COMMENTS);
    }
    Ok(issues::View {
        row: row_of(page.item),
        url: page.url,
        body: page.body.unwrap_or_default(),
        comments,
        me: None,
    })
}

pub(super) async fn list(
    gh: &Gh,
    dir: &Path,
    filter: Filter,
    query: &str,
    limit: u32,
) -> Result<Vec<issues::Row>, ForgeError> {
    let limit = format!("--limit={}", limit.clamp(1, MAX_LIST));
    let fields = format!("--json={LIST_FIELDS}");
    let state = match filter {
        Filter::Closed => "--state=closed",
        _ => "--state=open",
    };
    let query = query.trim();
    let search = (!query.is_empty()).then(|| format!("--search={query}"));
    let mut args = vec!["issue", "list", state, limit.as_str(), fields.as_str()];
    match filter {
        Filter::Assigned => args.push("--assignee=@me"),
        Filter::Created => args.push("--author=@me"),
        Filter::Open | Filter::Closed => {}
    }
    if let Some(search) = &search {
        args.push(search);
    }
    rows(&gh.run(Some(dir), &args).await?)
}

pub(super) async fn page(gh: &Gh, dir: &Path, number: u64) -> Result<issues::View, ForgeError> {
    let number = number.to_string();
    let fields = format!("--json={PAGE_FIELDS}");
    page_of(&gh.run(Some(dir), &["issue", "view", &number, &fields]).await?)
}

pub(super) async fn act(gh: &Gh, dir: &Path, number: u64, act: &Act) -> Result<(), ForgeError> {
    let n = number.to_string();
    let flags = |flag: &str, names: &[String]| -> Vec<String> {
        names
            .iter()
            .map(|name| format!("--{flag}={}", name.trim()))
            .collect()
    };
    let args: Vec<String> = match act {
        Act::Comment { body } => vec!["issue".into(), "comment".into(), n, format!("--body={body}")],
        Act::Close { reason } => vec![
            "issue".into(),
            "close".into(),
            n,
            match reason {
                Reason::Completed => "--reason=completed".into(),
                Reason::NotPlanned => "--reason=not planned".into(),
            },
        ],
        Act::Reopen => vec!["issue".into(), "reopen".into(), n],
        Act::Labels { add, remove } => {
            let mut args = vec!["issue".into(), "edit".into(), n];
            args.extend(flags("add-label", add));
            args.extend(flags("remove-label", remove));
            args
        }
        Act::Assignees { add, remove } => {
            let mut args = vec!["issue".into(), "edit".into(), n];
            args.extend(flags("add-assignee", add));
            args.extend(flags("remove-assignee", remove));
            args
        }
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    gh.run(Some(dir), &args).await.map(drop)
}

impl<B: Backend> Orchestrator<B> {
    async fn issue_forge(
        &self,
        dir: &Path,
    ) -> Result<(std::sync::Arc<dyn super::forge::Forge>, Option<String>), RpcError> {
        let forge = match self.git.gitlab.for_repo(dir).await {
            Some(forge) => forge,
            #[cfg(feature = "test-seams")]
            None => self.git.forge(),
            #[cfg(not(feature = "test-seams"))]
            None => {
                return Err(RpcError::new(
                    ErrorCode::Unsupported,
                    "Open a project with a GitHub or GitLab origin to see issues.",
                ));
            }
        };
        match forge.status().await {
            ftll_protocol::git::Forge::Ready { login } => Ok((forge, login)),
            other => Err(RpcError::new(
                ErrorCode::Unsupported,
                other.why().unwrap_or("Issues aren't available yet"),
            )),
        }
    }

    async fn issue_for_thread(
        &self,
        thread: &ftll_protocol::Thread,
        number: u64,
    ) -> Result<ThreadIssue, RpcError> {
        let id = thread.project.clone();
        let project = self
            .read(move |store| store.project(&id))
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found("that project"))?;
        if project
            .repo
            .as_ref()
            .is_some_and(|key| key.parts().0 == "github.com")
        {
            let link = self.git.construct_link()?;
            let read = ftll_protocol::machine::Uplink::RepoIssueRead {
                thread: thread.id.clone(),
                number,
            };
            return link
                .request_within(&read, super::forge::DEADLINE)
                .await
                .map_err(|error| match error {
                    ftll_link::LinkError::Remote(error) => error,
                    error => RpcError::new(ErrorCode::Unreachable, error.to_string()),
                });
        }
        let dir = self.pulls_dir(thread.project.clone()).await?;
        let (forge, _) = self.issue_forge(&dir).await?;
        let view = forge.issue_page(&dir, number).await.map_err(forge_error)?;
        Ok(ThreadIssue {
            number: view.row.number,
            url: view.url,
            title: view.row.title,
        })
    }

    /// Runs an `issue.*` command.
    pub(crate) async fn issues_command(&self, command: Command) -> Result<AnyReply, RpcError> {
        match command {
            Command::List {
                project,
                filter,
                query,
                limit,
            } => {
                if query.len() > MAX_QUERY || query.chars().any(char::is_control) {
                    return Err(bad(format!(
                        "A search is at most {MAX_QUERY} characters on one line"
                    )));
                }
                let dir = self.pulls_dir(project).await?;
                let (forge, me) = self.issue_forge(&dir).await?;
                let rows = forge
                    .issue_list(&dir, filter, &query, limit)
                    .await
                    .map_err(forge_error)?;
                Ok(AnyReply::Issues(Reply::List { rows, me }))
            }
            Command::View { project, number } => {
                let dir = self.pulls_dir(project).await?;
                let (forge, me) = self.issue_forge(&dir).await?;
                let mut view = forge.issue_page(&dir, number).await.map_err(forge_error)?;
                view.me = me;
                Ok(AnyReply::Issues(Reply::View { view: Box::new(view) }))
            }
            Command::Act { project, number, act } => {
                if let Some(why) = act.invalid() {
                    return Err(bad(why));
                }
                let dir = self.pulls_dir(project).await?;
                let (forge, _) = self.issue_forge(&dir).await?;
                let held = self.git.repo_lock(&dir.join(format!(".ftll-issue-{number}")));
                let _held = held.lock().await;
                forge.issue_act(&dir, number, &act).await.map_err(forge_error)?;
                Ok(AnyReply::Accepted)
            }
            Command::Link { thread, number } => {
                // Every change to the thread's issue runs under its lock, so two links (two
                // clients, a retry under a new id) land one after the other, the last one winning.
                let held = self.git.prs.thread_lock(&thread);
                let _held = held.lock().await;
                let id = thread.clone();
                let found = self
                    .read(move |store| store.thread(&id))
                    .await
                    .map_err(internal)?
                    .ok_or_else(|| not_found(format!("thread {thread}")))?;
                let issue = match number {
                    None => None,
                    Some(number) => Some(self.issue_for_thread(&found, number).await?),
                };
                if found.issue == issue {
                    return Ok(AnyReply::Accepted);
                }
                self.with(move |inner, live| {
                    // The thread may have moved during the read.
                    inner
                        .store
                        .thread(&thread)
                        .map_err(internal)?
                        .filter(|t| t.project == found.project)
                        .ok_or_else(|| not_found(format!("thread {thread} in this project")))?;
                    inner.commit(
                        live,
                        Batch {
                            events: vec![Event::ThreadIssueSet { thread, issue }],
                            ..Batch::default()
                        },
                    )?;
                    Ok(AnyReply::Accepted)
                })
                .await
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_issue_page_reads_its_state_labels_assignees_and_comments() {
        let json = r#"{"number":4,"title":"Crash on start","author":{"login":"ana"},"state":"CLOSED",
            "stateReason":"NOT_PLANNED","updatedAt":"2026-12-01T10:00:00Z",
            "labels":[{"name":"bug","color":"d73a4a"}],"assignees":[{"login":"bo"}],
            "url":"https://github.com/o/r/issues/4","body":"Steps",
            "comments":[{"id":"C2","author":{"login":"bo"},"body":"later","createdAt":"2026-12-02T10:00:00Z"},
                        {"id":"C1","author":{"login":"ana"},"body":"first","createdAt":"2026-12-01T11:00:00Z"}]}"#;
        let view = page_of(json).unwrap();
        assert_eq!(view.row.state, IssueState::NotPlanned);
        assert_eq!(view.row.labels[0].name, "bug");
        assert_eq!(view.row.assignees, ["bo"]);
        let ids: Vec<_> = view.comments.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["C1", "C2"]);
        assert_eq!(state_of("OPEN", None), IssueState::Open);
        assert_eq!(state_of("CLOSED", Some("COMPLETED")), IssueState::Completed);
    }
}
