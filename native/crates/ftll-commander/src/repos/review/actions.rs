//! Resolve the PR under the per-issue edit lock. Only the original client
//! command can reach this module. Review reads from a machine cannot write.

use ftll_protocol::pulls::{Act, Method, Verdict};
use ftll_protocol::repos::RepoKey;
use ftll_protocol::{ErrorCode, RpcError};
use reqwest::Method as Http;
use serde_json::{Value, json};

use super::{GitHub, Graph, HEAD, incomplete, moved, variables};

const FIND: &str = r#"query ReviewedHead($owner:String!, $repo:String!, $number:Int!) {
    repository(owner:$owner,name:$repo) {
        id defaultBranchRef { name }
        pullRequest(number:$number) {
            id number headRefOid headRefName baseRefName isCrossRepository isDraft state
        }
    }
}"#;
const READY: &str = r#"mutation Ready($input:MarkPullRequestReadyForReviewInput!) {
    markPullRequestReadyForReview(input:$input) { pullRequest { isDraft } }
}"#;
const MERGE: &str = r#"mutation Merge($input:MergePullRequestInput!) {
    mergePullRequest(input:$input) { pullRequest { merged } }
}"#;
const DELETE: &str = r#"mutation DeleteBranch($input:UpdateRefsInput!) {
    updateRefs(input:$input) { __typename }
}"#;

async fn merge(
    graph: &Graph<'_>,
    repo: &Value,
    method: Method,
    head: &str,
    delete: bool,
) -> Result<(), RpcError> {
    let pr = &repo["pullRequest"];
    if pr["state"] == "MERGED" {
        return Ok(());
    }
    let method = match method {
        Method::Squash => "SQUASH",
        Method::Merge => "MERGE",
        Method::Rebase => "REBASE",
    };
    let reply = graph
        .ask(
            MERGE,
            json!({"input":{"pullRequestId":pr["id"],"expectedHeadOid":head,"mergeMethod":method}}),
        )
        .await?;
    if reply["mergePullRequest"]["pullRequest"]["merged"] != true {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "GitHub didn't confirm the merge. Refresh the pull request.",
        ));
    }
    // Never remove a fork, base, default branch, or a later push to this name.
    if delete
        && pr["isCrossRepository"] == false
        && let (Some(branch), Some(base), Some(default)) = (
            pr["headRefName"].as_str(),
            pr["baseRefName"].as_str(),
            repo["defaultBranchRef"]["name"].as_str(),
        )
        && branch != base
        && branch != default
        && ftll_protocol::repos::branch_ok(branch)
    {
        let input = json!({"repositoryId":repo["id"],"refUpdates":[{
            "name":format!("refs/heads/{branch}"),"beforeOid":head,"afterOid":"0".repeat(40)
        }]});
        if let Err(error) = graph.ask(DELETE, json!({"input":input})).await {
            tracing::warn!(%error,branch,"GitHub merged the PR but did not confirm branch deletion");
        }
    }
    Ok(())
}

pub(super) async fn run(github: &GitHub, key: &RepoKey, number: u64, act: &Act) -> Result<(), RpcError> {
    let graph = github.graph().await?;
    if let Act::Labels { add, remove } = act {
        return super::super::issues::labels(&graph, key, number, add, remove).await;
    }
    let data = graph.ask(FIND, variables(key, number)?).await?;
    let repo = &data["repository"];
    let pr = &repo["pullRequest"];
    if pr["number"] != number || !pr["id"].is_string() || !pr["headRefOid"].is_string() {
        return Err(incomplete());
    }
    if let Act::Review { head, .. } | Act::Merge { head, .. } = act {
        let current = pr["headRefOid"].as_str().ok_or_else(incomplete)?;
        if current != head {
            return Err(RpcError::head_moved(current));
        }
    }
    let path = format!("/repos/{}/pulls/{number}", key.short());
    let issue = format!("/repos/{}/issues/{number}", key.short());
    let (method, path, input) = match act {
        Act::Merge {
            method,
            head,
            delete_branch,
        } => {
            let result = merge(&graph, repo, *method, head, *delete_branch).await;
            // A push can still win between FIND and GitHub checking expectedHeadOid.
            if let Err(error) = &result
                && error.code == ErrorCode::Conflict
                && let Ok(data) = graph.ask(HEAD, variables(key, number)?).await
                && let Some(current) = data["repository"]["pullRequest"]["headRefOid"].as_str()
                && current != head
            {
                return Err(RpcError::head_moved(current));
            }
            return result;
        }
        Act::Ready => {
            if pr["isDraft"] == false {
                return Ok(());
            }
            let reply = graph
                .ask(READY, json!({"input":{"pullRequestId":pr["id"]}}))
                .await?;
            return if reply["markPullRequestReadyForReview"]["pullRequest"]["isDraft"] == false {
                Ok(())
            } else {
                Err(incomplete())
            };
        }
        Act::Close | Act::Reopen => {
            let state = if matches!(act, Act::Close) {
                "closed"
            } else {
                "open"
            };
            (Http::PATCH, path, json!({"state":state}))
        }
        Act::Comment { body } => (Http::POST, format!("{issue}/comments"), json!({"body":body})),
        Act::LineReply { parent, body } => (
            Http::POST,
            format!("{path}/comments/{parent}/replies"),
            json!({"body":body}),
        ),
        Act::LineComment {
            head,
            path: file,
            side,
            line,
            start,
            body,
        } => {
            if pr["headRefOid"] != *head {
                return Err(moved());
            }
            let mut input = json!({"body":body,"commit_id":head,"path":file,"line":line,"side":side});
            if let Some(start) = start {
                input["start_line"] = json!(start);
                input["start_side"] = json!(side);
            }
            (Http::POST, format!("{path}/comments"), input)
        }
        Act::Review { head, verdict, body } => {
            let event = match verdict {
                Verdict::Approve => "APPROVE",
                Verdict::RequestChanges => "REQUEST_CHANGES",
                Verdict::Comment => "COMMENT",
            };
            let mut input = json!({"event":event,"commit_id":head});
            if !body.is_empty() {
                input["body"] = json!(body);
            }
            (Http::POST, format!("{path}/reviews"), input)
        }
        Act::Reviewers { add, remove } => {
            let path = format!("{path}/requested_reviewers");
            let (_, owner, _) = key.parts();
            let selections = |names: &[String]| -> Result<Value, RpcError> {
                let (mut users, mut teams) = (vec![], vec![]);
                for name in names {
                    match name.trim().split_once('/') {
                        Some((org, slug))
                            if org.eq_ignore_ascii_case(owner) && !slug.contains('/') && !slug.is_empty() =>
                        {
                            teams.push(slug.to_owned())
                        }
                        Some(_) => {
                            return Err(RpcError::bad_request(
                                "Choose a team in the repository's organization.",
                            ));
                        }
                        None => users.push(name.trim().to_owned()),
                    }
                }
                Ok(json!({"reviewers":users,"team_reviewers":teams}))
            };
            let (added, removed) = (selections(add)?, selections(remove)?);
            if !add.is_empty() {
                graph.write(Http::POST, &path, added).await?;
            }
            if !remove.is_empty() {
                graph.write(Http::DELETE, &path, removed).await?;
            }
            return Ok(());
        }
        Act::Labels { .. } => unreachable!(),
    };
    graph.write(method, &path, input).await
}
