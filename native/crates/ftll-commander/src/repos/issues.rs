//! The Construct resolves the repository before calling GitHub. A satellite only
//! needs the title and URL when it records the issue on a thread.

use ftll_protocol::issues::{self, Act, Command, Filter, IssueState, Reason, ThreadIssue};
use ftll_protocol::pulls::{Label, MAX_QUERY};
use ftll_protocol::repos::RepoKey;
use ftll_protocol::{ErrorCode, ProjectId, Reply, RequestId, RpcError};
use serde_json::{Value, json};

use super::{
    edits,
    github::{GitHub, Graph},
    internal,
};
use crate::Commander;

const ROW: &str = r#"fragment Row on Issue {
    number title state stateReason updatedAt author { login }
    labels(first:100) { nodes { name color } }
    assignees(first:100) { nodes { login } }
}"#;

const LIST: &str = r#"query IssueList($query:String!, $limit:Int!) {
    viewer { login }
    search(type:ISSUE, query:$query, first:$limit) {
        nodes { ... on Issue { repository { nameWithOwner } ...Row } }
    }
}"#;

const PAGE: &str = r#"query IssuePage($owner:String!, $repo:String!, $number:Int!, $before:String) {
    viewer { login }
    repository(owner:$owner, name:$repo) { issue(number:$number) {
        ...Row url body comments(last:100, before:$before) {
            pageInfo { hasPreviousPage startCursor }
            nodes { id body createdAt author { login } }
        }
    } }
}"#;

const LINK: &str = r#"query ThreadIssue($owner:String!, $repo:String!, $number:Int!) {
    repository(owner:$owner, name:$repo) { issue(number:$number) { number title url } }
}"#;

fn invalid() -> RpcError {
    RpcError::new(ErrorCode::Conflict, "GitHub returned an incomplete issue.")
}

fn text(value: &Value) -> Result<String, RpcError> {
    value.as_str().map(str::to_owned).ok_or_else(invalid)
}

fn login(value: &Value) -> Option<String> {
    value["login"].as_str().map(str::to_owned)
}

fn time(value: &Value) -> Result<i64, RpcError> {
    value
        .as_str()
        .and_then(|s| s.parse::<jiff::Timestamp>().ok())
        .map(|t| t.as_millisecond())
        .ok_or_else(invalid)
}

fn nodes(value: &Value) -> Result<&Vec<Value>, RpcError> {
    value["nodes"].as_array().ok_or_else(invalid)
}

fn row(issue: &Value) -> Result<issues::Row, RpcError> {
    Ok(issues::Row {
        number: issue["number"].as_u64().ok_or_else(invalid)?,
        title: text(&issue["title"])?,
        author: login(&issue["author"]),
        state: match issue["state"].as_str() {
            Some("CLOSED") if issue["stateReason"] == "NOT_PLANNED" => IssueState::NotPlanned,
            Some("CLOSED") => IssueState::Completed,
            Some("OPEN") => IssueState::Open,
            _ => return Err(invalid()),
        },
        updated: time(&issue["updatedAt"])?,
        labels: nodes(&issue["labels"])?
            .iter()
            .map(|l| {
                Ok(Label {
                    name: text(&l["name"])?,
                    color: text(&l["color"])?,
                })
            })
            .collect::<Result<_, RpcError>>()?,
        assignees: nodes(&issue["assignees"])?.iter().filter_map(login).collect(),
    })
}

fn variables(key: &RepoKey, number: u64) -> Result<Value, RpcError> {
    let (host, owner, repo) = key.parts();
    if host != "github.com" || !(1..=i32::MAX as u64).contains(&number) {
        return Err(RpcError::bad_request("Choose a GitHub issue in this project."));
    }
    Ok(json!({"owner":owner, "repo":repo, "number":number}))
}

fn checked(data: &Value, number: u64) -> Result<&Value, RpcError> {
    let issue = &data["repository"]["issue"];
    if issue["number"] != number {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("GitHub didn't find issue #{number}."),
        ));
    }
    Ok(issue)
}

pub(crate) async fn link(github: &GitHub, key: &RepoKey, number: u64) -> Result<ThreadIssue, RpcError> {
    let data = github.graph().await?.ask(LINK, variables(key, number)?).await?;
    let issue = checked(&data, number)?;
    Ok(ThreadIssue {
        number,
        title: text(&issue["title"])?,
        url: text(&issue["url"])?,
    })
}

async fn list(
    github: &GitHub,
    key: &RepoKey,
    filter: Filter,
    query: &str,
    limit: u32,
) -> Result<issues::Reply, RpcError> {
    if query.len() > MAX_QUERY || query.chars().any(char::is_control) {
        return Err(RpcError::bad_request(format!(
            "A search is at most {MAX_QUERY} characters on one line"
        )));
    }
    let filter = match filter {
        Filter::Open => "is:open",
        Filter::Closed => "is:closed",
        Filter::Assigned => "is:open assignee:@me",
        Filter::Created => "is:open author:@me",
    };
    let query = format!(
        "repo:{} is:issue {filter} sort:updated-desc {}",
        key.short(),
        query.trim()
    );
    let limit = limit.clamp(1, issues::MAX_LIST);
    let data = github
        .graph()
        .await?
        .ask(&format!("{LIST}\n{ROW}"), json!({"query":query,"limit":limit}))
        .await?;
    // Search syntax can add a second repo or match a PR. Neither belongs in this list.
    let rows = nodes(&data["search"])?
        .iter()
        .filter(|v| {
            v["repository"]["nameWithOwner"]
                .as_str()
                .is_some_and(|r| r.eq_ignore_ascii_case(key.short()))
        })
        .take(limit as usize)
        .map(row)
        .collect::<Result<_, _>>()?;
    Ok(issues::Reply::List {
        rows,
        me: login(&data["viewer"]),
    })
}

async fn page(github: &GitHub, key: &RepoKey, number: u64) -> Result<issues::Reply, RpcError> {
    let mut vars = variables(key, number)?;
    let graph = github.graph().await?;
    let query = format!("{PAGE}\n{ROW}");
    let data = graph.ask(&query, vars.clone()).await?;
    let issue = checked(&data, number)?;
    let mut comments = Vec::new();
    let mut connection = issue["comments"].clone();
    for page in 0..issues::MAX_COMMENTS.div_ceil(100) {
        if page > 0 {
            let info = &connection["pageInfo"];
            if info["hasPreviousPage"] != true {
                break;
            }
            vars["before"] = Value::String(text(&info["startCursor"])?);
            let older = graph.ask(&query, vars.clone()).await?;
            connection = checked(&older, number)?["comments"].clone();
        }
        for c in nodes(&connection)?
            .iter()
            .rev()
            .take(issues::MAX_COMMENTS - comments.len())
        {
            comments.push(issues::Comment {
                id: text(&c["id"])?,
                author: login(&c["author"]),
                body: text(&c["body"])?,
                at: time(&c["createdAt"])?,
            });
        }
    }
    comments.reverse();
    let view = issues::View {
        row: row(issue)?,
        url: text(&issue["url"])?,
        body: text(&issue["body"])?,
        comments,
        me: login(&data["viewer"]),
    };
    Ok(issues::Reply::View { view: Box::new(view) })
}

/// Look up all names and the issue in one document. Only generated indices enter
/// the document. A missing label or person stops the whole edit before a write.
async fn act(github: &GitHub, key: &RepoKey, number: u64, act: &Act) -> Result<(), RpcError> {
    let graph = github.graph().await?;
    apply(&graph, key, number, act, false).await
}

pub(super) async fn labels(
    graph: &Graph<'_>,
    key: &RepoKey,
    number: u64,
    add: &[String],
    remove: &[String],
) -> Result<(), RpcError> {
    apply(
        graph,
        key,
        number,
        &Act::Labels {
            add: add.to_vec(),
            remove: remove.to_vec(),
        },
        true,
    )
    .await
}

async fn apply(graph: &Graph<'_>, key: &RepoKey, number: u64, act: &Act, pull: bool) -> Result<(), RpcError> {
    let mut vars = variables(key, number)?;
    let mut arguments = String::new();
    let mut labels = String::new();
    let mut users = String::new();
    if let Act::Labels { add, remove } | Act::Assignees { add, remove } = act {
        for (i, name) in add.iter().chain(remove).enumerate() {
            if matches!(act, Act::Assignees { .. }) && name.trim() == "@me" {
                users.push_str(&format!(" n{i}:viewer {{ id }}"));
                continue;
            }
            arguments.push_str(&format!(", $name{i}:String!"));
            vars[format!("name{i}")] = Value::String(name.trim().to_owned());
            if matches!(act, Act::Labels { .. }) {
                labels.push_str(&format!(" n{i}:label(name:$name{i}) {{ id }}"));
            } else {
                users.push_str(&format!(" n{i}:user(login:$name{i}) {{ id }}"));
            }
        }
    }
    let target = if pull { "issue:pullRequest" } else { "issue" };
    let query = format!(
        "query IssueEdit($owner:String!, $repo:String!, $number:Int!{arguments}) {{
        repository(owner:$owner,name:$repo) {{ {target}(number:$number) {{ id number state }} {labels} }} {users}
    }}"
    );
    let data = graph.ask(&query, vars).await?;
    let issue = checked(&data, number)?;
    let id = text(&issue["id"])?;
    let mut changes = Vec::new();
    match act {
        Act::Comment { body } => changes.push(("addComment", json!({"subjectId":id,"body":body}))),
        Act::Close { reason } if issue["state"] != "CLOSED" => {
            let reason = match reason {
                Reason::Completed => "COMPLETED",
                Reason::NotPlanned => "NOT_PLANNED",
            };
            changes.push(("closeIssue", json!({"issueId":id,"stateReason":reason})));
        }
        Act::Reopen if issue["state"] != "OPEN" => changes.push(("reopenIssue", json!({"issueId":id}))),
        Act::Close { .. } | Act::Reopen => return Ok(()),
        Act::Labels { add, remove } | Act::Assignees { add, remove } => {
            let labels = matches!(act, Act::Labels { .. });
            let source = if labels { &data["repository"] } else { &data };
            let mut ids = add
                .iter()
                .chain(remove)
                .enumerate()
                .map(|(i, name)| {
                    text(&source[format!("n{i}")]["id"])
                        .map_err(|_| RpcError::bad_request(format!("GitHub didn't find {name}.")))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let removed = ids.split_off(add.len());
            for (adding, items) in [(true, ids), (false, removed)] {
                if items.is_empty() {
                    continue;
                }
                changes.push(match (labels, adding) {
                    (true, true) => ("addLabelsToLabelable", json!({"labelableId":id,"labelIds":items})),
                    (true, false) => (
                        "removeLabelsFromLabelable",
                        json!({"labelableId":id,"labelIds":items}),
                    ),
                    (false, true) => (
                        "addAssigneesToAssignable",
                        json!({"assignableId":id,"assigneeIds":items}),
                    ),
                    (false, false) => (
                        "removeAssigneesFromAssignable",
                        json!({"assignableId":id,"assigneeIds":items}),
                    ),
                });
            }
        }
    }
    let mut arguments = Vec::new();
    let mut fields = Vec::new();
    let mut vars = json!({});
    for (i, (name, input)) in changes.iter().enumerate() {
        let mut ty = name.to_string();
        ty[..1].make_ascii_uppercase();
        arguments.push(format!("$input{i}:{ty}Input!"));
        fields.push(format!("m{i}:{name}(input:$input{i}) {{ __typename }}"));
        vars[format!("input{i}")] = input.clone();
    }
    let query = format!(
        "mutation ChangeIssue({}) {{ {} }}",
        arguments.join(","),
        fields.join(" ")
    );
    let data = graph.ask(&query, vars).await?;
    if (0..changes.len()).any(|i| !data[format!("m{i}")]["__typename"].is_string()) {
        return Err(invalid());
    }
    Ok(())
}

/// Keep the local GitLab route. A GitHub checkout always uses the Construct,
/// including a folder added before FTLL had managed mirrors.
pub(crate) async fn repository(
    commander: &Commander,
    project: &ProjectId,
) -> Result<Option<RepoKey>, RpcError> {
    let id = project.clone();
    let Some(project) = commander
        .read(move |core| core.project(&id))
        .await
        .map_err(internal)?
    else {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            "This project no longer exists.",
        ));
    };
    let Some(key) = project.repo.filter(|key| key.parts().0 == "github.com") else {
        return Ok(None);
    };
    if project.sidebar.scratch || project.remote.as_deref().and_then(RepoKey::remote).as_ref() != Some(&key) {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "Check the GitHub origin for this project.",
        ));
    }
    Ok(Some(key))
}

pub(crate) async fn route(
    commander: &Commander,
    request: &RequestId,
    command: &Command,
) -> Result<Option<Reply>, RpcError> {
    let project = match command {
        Command::List { project, .. } | Command::View { project, .. } | Command::Act { project, .. } => {
            project
        }
        Command::Link { .. } => return Ok(None),
    };
    let Some(key) = repository(commander, project).await? else {
        return Ok(None);
    };
    let github = &commander.repos().github;
    let reply = match command {
        Command::List {
            filter, query, limit, ..
        } => list(github, &key, *filter, query, *limit).await?,
        Command::View { number, .. } => page(github, &key, *number).await?,
        Command::Act {
            number, act: change, ..
        } => {
            if let Some(why) = change.invalid() {
                return Err(RpcError::bad_request(why));
            }
            edits::once(
                commander,
                request.clone(),
                &key,
                *number,
                command,
                act(github, &key, *number, change),
            )
            .await?;
            return Ok(Some(Reply::Accepted));
        }
        Command::Link { .. } => unreachable!(),
    };
    Ok(Some(Reply::Issues(reply)))
}
