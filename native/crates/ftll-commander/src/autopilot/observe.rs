//! Read one immutable pair of tips. A missing page, unclear result or changed binding
//! cannot promote a pull request to ready.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Binding;
use crate::repos::github::{Error, GitHub};

const QUERY: &str = r#"query Autopilot($owner:String!, $repo:String!, $number:Int!) {
  viewer { login }
  repository(owner:$owner,name:$repo) {
    defaultBranchRef { name }
    pullRequest(number:$number) {
      id number state isDraft isCrossRepository headRefName headRefOid baseRefName baseRefOid
      mergeable mergeStateStatus reviewDecision author { login }
      headRef { branchProtectionRule { id } }
      baseRef { branchProtectionRule { requiresStatusChecks requiredStatusChecks { context app { slug } } } }
      files(first:100) { pageInfo { hasNextPage } nodes { path deletions } }
      commits(last:1) { nodes { commit { oid statusCheckRollup {
        state contexts(first:100) { pageInfo { hasNextPage } nodes {
          ... on CheckRun { name status conclusion databaseId checkSuite { app { slug } } }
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

pub(super) async fn read(github: &GitHub, binding: &Binding, started: i64) -> Read {
    let (_, owner, repo) = binding.repo.parts();
    let result = github
        .graphql(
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
    let compare = match github.get(&path).await {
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
    let mut reviewers = std::collections::BTreeMap::new();
    for thread in nodes(pr, "reviewThreads", false)? {
        if thread["isResolved"].as_bool()? {
            continue;
        }
        unresolved = true;
        let comment = nodes(thread, "comments", true)?.last()?;
        let author = string(&comment["author"], "login")?;
        let path = string(thread, "path")?;
        reviewers
            .entry(path)
            .or_insert_with(Vec::new)
            .push((author, causes.len()));
        let id = string(thread, "id")?;
        let text = string(comment, "body")?;
        causes.push(Cause {
            key: format!("review/{id}"),
            evidence: string(comment, "id")?.into(),
            summary: format!("{}: {}", path, text.chars().take(1000).collect::<String>()),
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
                        evidence: check["databaseId"]
                            .as_u64()
                            .map_or_else(|| head.clone(), |id| id.to_string()),
                        summary: format!("Check failed: {name}"),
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
        clean: pr["mergeStateStatus"] == "CLEAN"
            && pr["reviewDecision"] != "CHANGES_REQUESTED"
            && !unresolved,
        author_owned: pr["author"]["login"] == login
            && pr["headRef"]
                .get("branchProtectionRule")
                .is_some_and(Value::is_null),
        files,
        causes,
    })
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
