//! A thread's PR, its latest checks and its reviews in one GitHub query. The commander
//! resolves the repository. A satellite can select a PR or a branch in that repository only.

use ftll_protocol::repos::{PullRead, PullSelector, RepoKey};
use ftll_protocol::{ErrorCode, RpcError};
use serde_json::{Value, json};

use super::github::{Error, GitHub};

const NUMBER: &str = r#"query ThreadPull($owner:String!, $repo:String!, $number:Int!) {
  viewer { login }
  repository(owner:$owner,name:$repo) { pullRequest(number:$number) { ...ThreadFields } }
}"#;
const BRANCH: &str = r#"query ThreadPull($owner:String!, $repo:String!, $branch:String!) {
  viewer { login }
  repository(owner:$owner,name:$repo) {
    pullRequests(states:OPEN, headRefName:$branch, first:5) { nodes { ...ThreadFields } }
  }
}"#;
const FIELDS: &str = r#"
fragment ThreadFields on PullRequest {
  number url title state isDraft headRefName baseRefName headRefOid reviewDecision
  author { login } body isCrossRepository additions deletions changedFiles
  commits(last:1) { nodes { commit { statusCheckRollup { contexts(first:100) { nodes {
    ... on CheckRun { name status conclusion detailsUrl startedAt completedAt }
    ... on StatusContext { context state targetUrl }
  } } } } } }
  reviewRequests(first:8) { nodes { requestedReviewer {
    ... on User { login }
    ... on Team { slug }
  } } }
  reviews(last:50) { nodes { id author { login } body state submittedAt } }
  comments(last:50) { nodes { id author { login } body createdAt url } }
}"#;

/// Flatten connection edges to the same records the satellite already reads from gh.
pub async fn read(
    github: &GitHub,
    key: &RepoKey,
    selector: &PullSelector,
    fresh: bool,
) -> Result<PullRead, RpcError> {
    let (host, owner, repo) = key.parts();
    if host != "github.com" {
        return Err(RpcError::new(
            ErrorCode::Unsupported,
            "This repository isn't on GitHub",
        ));
    }
    let number;
    let selector = if let PullSelector::Url(url) = selector {
        let (remote, suffix) = url
            .split_once("/pull/")
            .ok_or_else(|| RpcError::new(ErrorCode::BadRequest, "Invalid pull request URL"))?;
        if RepoKey::parse(remote).as_ref() != Some(key) {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                "The pull request belongs to another repository",
            ));
        }
        number = PullSelector::Number(
            suffix
                .split(['?', '#', '/'])
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or_default(),
        );
        &number
    } else {
        selector
    };
    let (query, variables) = match selector {
        PullSelector::Number(number) if (1..=i32::MAX as u64).contains(number) => {
            (NUMBER, json!({"owner":owner, "repo":repo, "number":number}))
        }
        PullSelector::Branch(branch) if ftll_protocol::repos::branch_ok(branch) => {
            (BRANCH, json!({"owner":owner, "repo":repo, "branch":branch}))
        }
        _ => return Err(RpcError::new(ErrorCode::BadRequest, "Invalid pull request")),
    };
    let response = match github
        .read_graphql(&format!("{query}{FIELDS}"), variables, fresh)
        .await
    {
        Ok(value) => value,
        Err(Error::Limited { .. }) => return Ok(PullRead::Limited),
        Err(error) => return Err(super::internal(error)),
    };
    if let Some(error) = response.pointer("/errors/0/message").and_then(Value::as_str) {
        return Err(RpcError::new(ErrorCode::Conflict, error));
    }
    let login = response
        .pointer("/data/viewer/login")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let repository = &response["data"]["repository"];
    let found = match selector {
        PullSelector::Number(_) | PullSelector::Url(_) => {
            repository.get("pullRequest").filter(|p| !p.is_null())
        }
        PullSelector::Branch(branch) => repository
            .pointer("/pullRequests/nodes")
            .and_then(Value::as_array)
            .and_then(|nodes| {
                nodes
                    .iter()
                    .find(|p| p["isCrossRepository"] == false && p["headRefName"].as_str() == Some(branch))
            }),
    };
    let Some(mut pr) = found.cloned() else {
        return Ok(PullRead::Missing);
    };
    let checks = pr
        .pointer("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes")
        .cloned()
        .unwrap_or(Value::Null);
    pr["statusCheckRollup"] = checks;
    pr["commits"] = Value::Null;
    if let Some(nodes) = pr
        .pointer_mut("/reviewRequests/nodes")
        .and_then(Value::as_array_mut)
    {
        pr["reviewRequests"] = Value::Array(
            nodes
                .iter_mut()
                .filter_map(|node| node.get_mut("requestedReviewer").map(Value::take))
                .filter(|v| !v.is_null())
                .collect(),
        );
    }
    for field in ["reviews", "comments"] {
        let nodes = pr[field].get_mut("nodes").map(Value::take).unwrap_or(Value::Null);
        pr[field] = nodes;
    }
    let view = pr.to_string();
    if view.len() > 2 * 1024 * 1024 {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "The pull request is too large to sync",
        ));
    }
    Ok(PullRead::Found { login, view })
}
