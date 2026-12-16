//! Read one immutable pair of tips. A missing page, unclear result or changed binding
//! cannot promote a pull request to ready.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Binding;
use crate::repos::github::{Class, Error, GitHub};

const QUERY: &str = r#"query Autopilot($owner:String!, $repo:String!, $number:Int!) {
  viewer { login }
  repository(owner:$owner,name:$repo) {
    defaultBranchRef { name }
    pullRequest(number:$number) {
      id number state isDraft isCrossRepository headRefName headRefOid baseRefName baseRefOid
      mergeable mergeStateStatus reviewDecision author { login } viewerCanMergeAsAdmin
      headRef { branchProtectionRule { id } }
      baseRef { branchProtectionRule { requiresApprovingReviews requiresStatusChecks requiredStatusChecks { context app { slug } } } }
      files(first:100) { pageInfo { hasNextPage } nodes { path deletions } }
      commits(last:1) { nodes { commit { oid statusCheckRollup {
        state contexts(first:100) { pageInfo { hasNextPage } nodes {
          ... on CheckRun { id name status conclusion summary checkSuite { app { slug } } }
          ... on StatusContext { context state }
        } }
      } } } }
      reviewThreads(first:50) { pageInfo { hasNextPage } nodes {
        id isResolved path comments(last:10) { pageInfo { hasPreviousPage } nodes {
          id body author { login } createdAt
        } }
      } }
      reviews(last:50) { pageInfo { hasPreviousPage } nodes { id state body author { login } } }
      comments(last:50) { pageInfo { hasPreviousPage } nodes { id body author { login } createdAt } }
    }
  }
}"#;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Cause {
    pub key: String,
    pub evidence: String,
    pub summary: String,
    pub ask: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Observation {
    pub id: String,
    pub head: String,
    pub base: String,
    pub draft: bool,
    pub conflicts: bool,
    pub ahead: u32,
    pub behind: u32,
    pub passed: u32,
    pub checks: u32,
    pub green: bool,
    pub clean: bool,
    pub author_owned: bool,
    #[serde(default)]
    pub merge_allowed: bool,
    #[serde(default)]
    pub last_reply: std::collections::BTreeMap<String, String>,
    pub files: Vec<String>,
    pub causes: Vec<Cause>,
}

pub(super) enum Read {
    Open(Observation),
    Closed,
    Limited(i64),
    Incomplete,
}

fn string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str().filter(|s| !s.is_empty())
}

fn nodes<'a>(value: &'a Value, name: &str, backwards: bool) -> Option<&'a Vec<Value>> {
    let connection = &value[name];
    let more = if backwards {
        "hasPreviousPage"
    } else {
        "hasNextPage"
    };
    (connection["pageInfo"][more] == false).then(|| connection["nodes"].as_array())?
}

fn oid(value: &Value, field: &str) -> Option<String> {
    let s = string(value, field)?;
    (s.len() == 40 && s.bytes().all(|c| c.is_ascii_hexdigit())).then(|| s.to_owned())
}

fn failure(error: Error) -> Read {
    match error {
        Error::Limited { until } => Read::Limited(until),
        _ => Read::Incomplete,
    }
}

pub(super) async fn read(github: &GitHub, binding: &Binding, started: i64, class: Class) -> Read {
    let (_, owner, repo) = binding.repo.parts();
    let result = github
        .graphql_for(
            class,
            QUERY,
            json!({"owner":owner, "repo":repo, "number":binding.number}),
        )
        .await;
    let data = match result {
        Ok(value) if value.get("errors").is_none() => value,
        Ok(_) => return Read::Incomplete,
        Err(error) => return failure(error),
    };
    let repository = &data["data"]["repository"];
    let pr = &repository["pullRequest"];
    if matches!(pr["state"].as_str(), Some("CLOSED" | "MERGED")) {
        return Read::Closed;
    }
    let (Some(head), Some(base)) = (oid(pr, "headRefOid"), oid(pr, "baseRefOid")) else {
        return Read::Incomplete;
    };
    if pr["state"] != "OPEN"
        || pr["number"] != binding.number
        || pr["isCrossRepository"] != false
        || pr["headRefName"] != binding.branch
        || pr["baseRefName"] != binding.base
        || repository["defaultBranchRef"]["name"]
            .as_str()
            .is_none_or(|name| name == binding.branch)
        || pr.pointer("/commits/nodes/0/commit/oid") != Some(&pr["headRefOid"])
    {
        return Read::Incomplete;
    }
    let path = format!("/repos/{owner}/{repo}/compare/{base}...{head}?per_page=1");
    let compare = match github.get_for(class, &path).await {
        Ok(value) => value,
        Err(error) => return failure(error),
    };
    parse(pr, &data["data"]["viewer"], &compare, head, base, started).map_or(Read::Incomplete, Read::Open)
}

fn parse(
    pr: &Value,
    viewer: &Value,
    compare: &Value,
    head: String,
    base: String,
    started: i64,
) -> Option<Observation> {
    let login = string(viewer, "login")?;
    pr.get("reviewDecision")?;
    string(pr, "mergeStateStatus")?;
    let mut files = Vec::new();
    for file in nodes(pr, "files", false)? {
        files.push(string(file, "path")?.to_owned());
    }
    let conflicts = match string(pr, "mergeable")? {
        "MERGEABLE" => false,
        "CONFLICTING" => true,
        _ => return None,
    };
    let behind = u32::try_from(compare["behind_by"].as_u64()?).ok()?;
    let ahead = u32::try_from(compare["ahead_by"].as_u64()?).ok()?;
    let mut causes = Vec::new();
    if behind > 0 || conflicts {
        causes.push(Cause {
            key: "base".into(),
            evidence: base.clone(),
            summary: if conflicts {
                "Resolve conflicts with the base branch".into()
            } else {
                format!("Rebase onto the latest base ({behind} behind)")
            },
            ask: false,
        });
    }
    let mut unresolved = false;
    let mut last_reply = std::collections::BTreeMap::new();
    let mut reviewers = std::collections::BTreeMap::new();
    for thread in nodes(pr, "reviewThreads", false)? {
        if thread["isResolved"].as_bool()? {
            continue;
        }
        unresolved = true;
        let comments = nodes(thread, "comments", true)?;
        let comment = comments.last()?;
        let author = string(&comment["author"], "login")?;
        let path = string(thread, "path")?;
        reviewers
            .entry(path)
            .or_insert_with(Vec::new)
            .push((author, causes.len()));
        let id = string(thread, "id")?;
        let text = string(comment, "body")?;
        if author == login
            && let Some(marker) = marker(text)
        {
            last_reply.insert(format!("review/{id}"), marker.into());
        }
        let discussion = comments
            .iter()
            .rev()
            .take(3)
            .map(|item| {
                let body = string(item, "body")?.chars().take(800).collect::<String>();
                Some(format!("{}: {body}", string(&item["author"], "login")?))
            })
            .collect::<Option<Vec<_>>>()?;
        causes.push(Cause {
            key: format!("review/{id}"),
            evidence: string(comment, "id")?.into(),
            summary: format!("{path} (latest first)\n{}", discussion.join("\n")),
            ask: author == login || needs_decision(text),
        });
    }
    // Multiple reviewers on the same file may be asking for incompatible edits.
    // Leave unrelated checks eligible while the owner settles the review.
    for notes in reviewers.values() {
        if notes.iter().any(|(author, _)| *author != notes[0].0) {
            for &(_, index) in notes {
                causes[index].ask = true;
            }
        }
    }
    let reviews = nodes(pr, "reviews", true)?;
    if pr["reviewDecision"] == "CHANGES_REQUESTED" && !unresolved {
        let review = reviews.iter().rev().find(|r| r["state"] == "CHANGES_REQUESTED")?;
        causes.push(Cause {
            key: "changes".into(),
            evidence: string(review, "id")?.into(),
            summary: "A reviewer requested changes without an open inline conversation.".into(),
            ask: true,
        });
    }
    for comment in nodes(pr, "comments", true)? {
        // A PR's conversation also contains bot summaries and old discussion. Only
        // direct requests made during this opt-in count. Inline threads stand on their own.
        let at = string(comment, "createdAt")?
            .parse::<jiff::Timestamp>()
            .ok()?
            .as_millisecond();
        if at >= started
            && string(&comment["author"], "login")? == login
            && let Some(id) = marker(string(comment, "body")?)
        {
            last_reply.insert(format!("comment/{id}"), id.into());
        }
        if at >= started && string(&comment["author"], "login")? != login {
            let text = string(comment, "body")?;
            if !text.to_ascii_lowercase().contains("@ftll") {
                continue;
            }
            let id = string(comment, "id")?;
            causes.push(Cause {
                key: format!("comment/{id}"),
                evidence: id.into(),
                summary: text.chars().take(1000).collect(),
                ask: needs_decision(text),
            });
        }
    }
    causes.retain(|cause| !cause.key.starts_with("comment/") || !last_reply.contains_key(&cause.key));
    let rollup = &pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"];
    let mut required = Vec::new();
    let protection = pr["baseRef"].get("branchProtectionRule")?;
    if !protection.is_null() && protection["requiresStatusChecks"].as_bool()? {
        for context in protection["requiredStatusChecks"].as_array()? {
            let app = if context["app"].is_null() {
                None
            } else {
                Some(string(&context["app"], "slug")?)
            };
            required.push((string(context, "context")?, app));
        }
        if required.is_empty() {
            return None;
        }
    }
    let mut passed = 0;
    let mut checks = 0;
    if !rollup.is_null() {
        for check in nodes(rollup, "contexts", false)? {
            checks += 1;
            let (name, result) = if let Some(name) = string(check, "name") {
                if check["status"] != "COMPLETED" && !check["conclusion"].is_null() {
                    return None;
                }
                if check["status"] == "COMPLETED" && check["conclusion"] == "SUCCESS" {
                    let provider = string(&check["checkSuite"]["app"], "slug")?;
                    required.retain(|(context, app)| {
                        *context != name || app.is_some_and(|slug| slug != provider)
                    });
                }
                let app = string(&check["checkSuite"]["app"], "slug")?;
                (
                    format!("{app}/{name}"),
                    check["conclusion"].as_str().unwrap_or("PENDING"),
                )
            } else {
                let name = string(check, "context")?;
                if check["state"] == "SUCCESS" {
                    required.retain(|(context, app)| *context != name || app.is_some());
                }
                (name.to_string(), string(check, "state")?)
            };
            match result {
                "SUCCESS" => passed += 1,
                "FAILURE" | "ERROR" | "TIMED_OUT" | "STARTUP_FAILURE" | "ACTION_REQUIRED" => {
                    causes.push(Cause {
                        key: format!("check/{name}"),
                        evidence: string(check, "id").unwrap_or(&head).to_owned(),
                        summary: format!(
                            "Check failed: {name}\n{}",
                            string(check, "summary")
                                .unwrap_or("No log excerpt was reported")
                                .chars()
                                .take(1600)
                                .collect::<String>()
                        ),
                        ask: result == "ACTION_REQUIRED",
                    });
                }
                "SKIPPED" | "CANCELLED" | "NEUTRAL" | "STALE" => causes.push(Cause {
                    key: format!("check/{name}"),
                    evidence: head.clone(),
                    summary: format!("Check did not pass: {name}"),
                    ask: true,
                }),
                _ => {}
            }
        }
    }
    Some(Observation {
        id: string(pr, "id")?.into(),
        head,
        base,
        draft: pr["isDraft"].as_bool()?,
        conflicts,
        ahead,
        behind,
        passed,
        checks,
        green: checks > 0 && passed == checks && required.is_empty() && rollup["state"] == "SUCCESS",
        // A missing approval blocks a merge, but is exactly when the reviewer
        // needs a handoff. Explicit requests for changes remain blocking.
        clean: (pr["mergeStateStatus"] == "CLEAN"
            || (pr["mergeStateStatus"] == "BLOCKED" && pr["reviewDecision"] == "REVIEW_REQUIRED"))
            && pr["reviewDecision"] != "CHANGES_REQUESTED"
            && !unresolved,
        last_reply,
        merge_allowed: pr["mergeStateStatus"] == "CLEAN"
            && !protection.is_null()
            && protection["requiresApprovingReviews"] == true
            && protection["requiresStatusChecks"] == true
            && pr["reviewDecision"] == "APPROVED"
            && pr["viewerCanMergeAsAdmin"] == false,
        author_owned: pr["author"]["login"] == login
            && pr["headRef"]
                .get("branchProtectionRule")
                .is_some_and(Value::is_null),
        files,
        causes,
    })
}

fn marker(text: &str) -> Option<&str> {
    let (_, id) = text.rsplit_once("<!-- ftll-autopilot:")?;
    id.trim_end().strip_suffix(" -->")
}

fn needs_decision(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "?",
        "permission",
        "access",
        "token",
        "secret",
        "workflow",
        "skip test",
        "disable",
        "force push",
        "auth",
        "protocol",
        "disagree",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

pub(super) async fn merged(github: &GitHub, b: &Binding, v: &Observation) -> bool {
    let (_, owner, repo) = b.repo.parts();
    let Ok(reply)=github.graphql_for(Class::Action, "query($owner:String!,$repo:String!,$number:Int!){repository(owner:$owner,name:$repo){pullRequest(number:$number){id headRefOid merged}}}",json!({"owner":owner,"repo":repo,"number":b.number})).await else{return false};
    let pr = &reply["data"]["repository"]["pullRequest"];
    reply.get("errors").is_none() && pr["id"] == v.id && pr["headRefOid"] == v.head && pr["merged"] == true
}
