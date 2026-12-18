//! The project review browser and review guide share the Construct's GitHub
//! account. The satellite parses the same bounded records as thread PR sync.

mod actions;

use ftll_protocol::pulls::{self, Filter, MAX_QUERY};
use ftll_protocol::repos::{RepoKey, ReviewData, ReviewRead};
use ftll_protocol::{ErrorCode, Reply, RequestId, RpcError};
use serde_json::{Value, json};

use super::github::{GitHub, Graph};
use crate::Commander;

const LIST: &str = r#"query ReviewList($query:String!, $limit:Int!) {
    viewer { login }
    search(type:ISSUE, query:$query, first:$limit) {
        nodes { ... on PullRequest {
            repository { nameWithOwner }
            number title state isDraft author { login } headRefName baseRefName
            updatedAt reviewDecision additions deletions labels(first:20) { nodes { name color } }
            commits(last:1) { nodes { commit { statusCheckRollup { state } } } }
        } }
    }
}"#;

const PAGE: &str = r#"query ReviewPage($owner:String!, $repo:String!, $number:Int!) {
    viewer { login }
    repository(owner:$owner,name:$repo) { pullRequest(number:$number) {
        number title state isDraft author { login } headRefName baseRefName updatedAt
        reviewDecision additions deletions labels(first:100) { nodes { name color } }
        url body headRefOid isCrossRepository mergeable mergeStateStatus
        reviewRequests(first:100) { nodes { requestedReviewer {
            ... on User { login }
            ... on Team { slug }
        } } }
        reviews(last:100) { nodes { id author { login } body state submittedAt } }
        comments(last:100) { nodes { id author { login } body createdAt } }
        commits(last:1) { nodes { commit { statusCheckRollup { state contexts(first:100) {
            pageInfo { hasNextPage }
            nodes {
                ... on CheckRun { name status conclusion detailsUrl startedAt completedAt summary }
                ... on StatusContext { context state targetUrl }
            }
        } } } } }
        files(first:100) { pageInfo { hasNextPage endCursor } nodes { path changeType additions deletions } }
    } }
}"#;

const HEAD: &str = r#"query ReviewHead($owner:String!, $repo:String!, $number:Int!) {
    repository(owner:$owner,name:$repo) { pullRequest(number:$number) { headRefOid } }
}"#;

const MORE: &str = r#"query ReviewFiles($owner:String!, $repo:String!, $number:Int!, $after:String!) {
    repository(owner:$owner,name:$repo) { pullRequest(number:$number) {
        headRefOid files(first:100, after:$after) {
            pageInfo { hasNextPage endCursor } nodes { path changeType additions deletions }
        }
    } }
}"#;

fn incomplete() -> RpcError {
    RpcError::new(ErrorCode::Conflict, "GitHub returned an incomplete pull request.")
}

fn bounded(value: &Value) -> Result<String, RpcError> {
    let text = value.to_string();
    if text.len() > 4 * 1024 * 1024 {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "The review is too large to send.",
        ));
    }
    Ok(text)
}

fn login(data: &Value) -> Option<String> {
    data["viewer"]["login"].as_str().map(str::to_owned)
}

async fn list(
    graph: &Graph<'_>,
    key: &RepoKey,
    filter: Filter,
    query: &str,
    limit: u32,
) -> Result<ReviewData, RpcError> {
    if query.len() > MAX_QUERY || query.chars().any(char::is_control) {
        return Err(RpcError::bad_request(format!(
            "A search is at most {MAX_QUERY} characters on one line"
        )));
    }
    let filter = match filter {
        Filter::Open => "is:open",
        Filter::Closed => "is:closed",
        Filter::Mine => "is:open author:@me",
        Filter::ReviewRequested => "is:open review-requested:@me",
    };
    let limit = limit.clamp(1, pulls::MAX_LIST);
    let query = format!(
        "repo:{} is:pr {filter} sort:updated-desc {}",
        key.short(),
        query.trim()
    );
    let mut data = graph.ask(LIST, json!({"query":query,"limit":limit})).await?;
    let mut rows = Vec::new();
    for pr in data["search"]["nodes"]
        .as_array_mut()
        .ok_or_else(incomplete)?
        .iter_mut()
        .take(limit as usize)
    {
        if !pr["repository"]["nameWithOwner"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(key.short()))
        {
            continue;
        }
        pr["labels"] = pr["labels"]["nodes"].take();
        let state = &pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"];
        if state.is_string() {
            pr["statusCheckRollup"] = json!([{"state":state}]);
        }
        pr["commits"] = Value::Null;
        rows.push(pr.take());
    }
    Ok(ReviewData::List {
        login: login(&data),
        rows: bounded(&Value::Array(rows))?,
    })
}

fn variables(key: &RepoKey, number: u64) -> Result<Value, RpcError> {
    let (_, owner, repo) = key.parts();
    if !(1..=i32::MAX as u64).contains(&number) {
        return Err(RpcError::bad_request("Choose a pull request number."));
    }
    Ok(json!({"owner":owner,"repo":repo,"number":number}))
}

async fn page(graph: &Graph<'_>, key: &RepoKey, number: u64) -> Result<ReviewData, RpcError> {
    let mut vars = variables(key, number)?;
    let mut data = graph.ask(PAGE, vars.clone()).await?;
    let mut pr = data["repository"]["pullRequest"].take();
    if pr["number"] != number {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("No pull request #{number}."),
        ));
    }
    if pr["headRefOid"].as_str().is_none_or(str::is_empty) {
        return Err(incomplete());
    }
    let mut notes = Vec::new();
    let mut connection = pr["files"].take();
    let mut files = Vec::new();
    // Bound both requests and accumulated text, even if GitHub repeats a cursor.
    let mut remaining: usize = 4 * 1024 * 1024;
    for page in 1..=pulls::MAX_FILES.div_ceil(100) {
        let nodes = connection["nodes"].as_array_mut().ok_or_else(incomplete)?;
        if nodes.len() > 100 {
            return Err(incomplete());
        }
        remaining = remaining
            .checked_sub(serde_json::to_vec(nodes).map_err(RpcError::internal)?.len())
            .ok_or_else(incomplete)?;
        files.append(nodes);
        if !connection["pageInfo"]["hasNextPage"]
            .as_bool()
            .ok_or_else(incomplete)?
        {
            break;
        }
        if page == pulls::MAX_FILES.div_ceil(100) && files.len() < pulls::MAX_FILES {
            return Err(incomplete());
        }
        if files.len() >= pulls::MAX_FILES {
            notes.push(format!("Showing the first {} files.", pulls::MAX_FILES));
            break;
        }
        let after = connection["pageInfo"]["endCursor"].take();
        if !after.is_string() || after == vars["after"] {
            return Err(incomplete());
        }
        vars["after"] = after;
        let mut next = graph.ask(MORE, vars.clone()).await?;
        let next = &mut next["repository"]["pullRequest"];
        if next["headRefOid"] != pr["headRefOid"] {
            return Err(moved());
        }
        connection = next["files"].take();
    }
    pr["files"] = Value::Array(files);
    pr["labels"] = pr["labels"]["nodes"].take();
    if pr.pointer("/commits/nodes/0/commit/statusCheckRollup/contexts/pageInfo/hasNextPage")
        == Some(&Value::Bool(true))
    {
        notes.push("Showing the first 100 checks. The status covers all checks.".into());
        pr["checkState"] = pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"].take();
        if !pr["checkState"].is_string() {
            return Err(incomplete());
        }
    }
    super::pulls::flatten(&mut pr);
    // Keep team names distinct from logins when the user removes a reviewer.
    if let Some(requests) = pr["reviewRequests"].as_array_mut() {
        let (_, owner, _) = key.parts();
        for reviewer in requests {
            if let Some(slug) = reviewer["slug"].as_str() {
                reviewer["slug"] = json!(format!("{owner}/{slug}"));
            }
        }
    }
    let view = bounded(&pr)?;
    let path = format!("/repos/{}", key.short());
    let comments = format!("{path}/pulls/{number}/comments?sort=created&direction=desc&per_page=100");
    let (stack, comments) = tokio::join!(stack(graph, &path, number), graph.get(&comments));
    let stack = stack.unwrap_or_else(|e| {
        notes.push(format!("Couldn’t load the stack. {e}"));
        None
    });
    let inline = match comments {
        Ok(value) => match bounded(&value) {
            Ok(text) => Some(text),
            Err(_) => {
                notes.push("Line comments are too large to display.".into());
                None
            }
        },
        Err(error) => {
            notes.push(format!("Couldn’t load line comments. {error}"));
            None
        }
    };
    // Each JSON record can double in size when escaped inside the link frame.
    if view.len() + stack.as_ref().map_or(0, String::len) + inline.as_ref().map_or(0, String::len)
        > 7 * 1024 * 1024
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "The review is too large to send.",
        ));
    }
    Ok(ReviewData::Page {
        login: login(&data),
        view,
        stack,
        inline,
        notes,
    })
}

async fn stack(graph: &Graph<'_>, path: &str, number: u64) -> Result<Option<String>, RpcError> {
    let list = match graph.get(&format!("{path}/stacks?pull_request={number}")).await {
        Err(super::github::Error::Http { status: 404, .. }) => return Ok(None),
        result => result.map_err(super::github::rpc_error)?,
    };
    let Some(first) = list.as_array().ok_or_else(incomplete)?.first() else {
        return Ok(None);
    };
    let id = first["number"].as_u64().ok_or_else(incomplete)?;
    let stack = graph
        .get(&format!("{path}/stacks/{id}"))
        .await
        .map_err(super::github::rpc_error)?;
    if stack["number"] != id {
        return Err(moved());
    }
    bounded(&stack).map(Some)
}

fn moved() -> RpcError {
    RpcError::new(
        ErrorCode::Conflict,
        "The pull request changed. Refresh it before reviewing the diff.",
    )
}

pub(crate) async fn read(github: &GitHub, key: &RepoKey, read: ReviewRead) -> Result<ReviewData, RpcError> {
    if key.parts().0 != "github.com" {
        return Err(RpcError::bad_request("Choose a GitHub project."));
    }
    let graph = github.graph().await?;
    match read {
        ReviewRead::List { filter, query, limit } => list(&graph, key, filter, &query, limit).await,
        ReviewRead::Page { number } => page(&graph, key, number).await,
        ReviewRead::Head { number } => {
            let data = graph.ask(HEAD, variables(key, number)?).await?;
            let oid = data["repository"]["pullRequest"]["headRefOid"]
                .as_str()
                .ok_or_else(incomplete)?;
            Ok(ReviewData::Head { oid: oid.to_owned() })
        }
        ReviewRead::Diff { number } => {
            variables(key, number)?;
            let text = graph
                .diff(&format!("/repos/{}/pulls/{number}", key.short()))
                .await?;
            Ok(ReviewData::Diff { text })
        }
    }
}

pub(crate) async fn change(
    commander: &Commander,
    id: &RequestId,
    command: &pulls::Command,
) -> Result<Option<Reply>, RpcError> {
    let pulls::Command::Act { project, number, act } = command else {
        return Ok(None);
    };
    let Some(key) = super::issues::repository(commander, project).await? else {
        return Ok(None);
    };
    if let Some(why) = act.invalid() {
        return Err(RpcError::bad_request(why));
    }
    super::edits::once(
        commander,
        id.clone(),
        &key,
        *number,
        command,
        actions::run(&commander.repos().github, &key, *number, act),
    )
    .await?;
    Ok(Some(Reply::Accepted))
}
