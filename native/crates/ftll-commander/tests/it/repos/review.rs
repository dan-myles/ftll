use std::sync::Arc;

use ftll_protocol::pulls::{self, Act, Filter, Method, Side};
use ftll_protocol::{Command, Delivery, ErrorCode, Reply};
use ftll_testkit::Daemon;
use serde_json::{Value, json};

use super::{Seen, commander, fake_github, git};
use crate::routing::{HEARTBEAT, add, linked, local, online, prepared};

const TIP: &str = "1234567890abcdef1234567890abcdef12345678";
const OLD: &str = "1234567890abcdef1234567890abcdef12345677";

pub(super) fn answer(query: &Value, seen: &mut Seen) -> Option<Value> {
    let document = query["query"].as_str()?;
    let vars = &query["variables"];
    let mut pr = json!({
        "number":17,"id":"P17","title":"First run","url":"https://github.com/org/app/pull/17",
        "repository":{"nameWithOwner":"org/app"},"headRefOid":seen.branch_tip.as_deref().unwrap_or(TIP),"headRefName":"fix/docs","baseRefName":"main",
        "isCrossRepository":false,"state":"OPEN","isDraft":true,"labels":{"nodes":[{"name":"docs","color":"ffffff"}]},
        "commits":{"nodes":[{"commit":{"statusCheckRollup":{"state":"FAILURE","contexts":{"nodes":[
            {"name":"Lint","status":"COMPLETED","conclusion":"FAILURE"}
        ]}}}}]},
        "files":{"nodes":[{"path":"a.txt","changeType":"MODIFIED","additions":1,"deletions":1}],
            "pageInfo":{"hasNextPage":true,"endCursor":"files-1"}},
        "reviewRequests":{"nodes":[{"requestedReviewer":{"login":"lee"}},{"requestedReviewer":{"slug":"docs"}}]},
        "reviews":{"nodes":[]},"comments":{"nodes":[{"id":"C1","body":"Please fix"}]},
    });
    if document.starts_with("query ReviewList") {
        assert_eq!(
            vars["query"],
            "repo:org/app is:pr is:open review-requested:@me sort:updated-desc author:lee"
        );
        return Some(json!({"viewer":{"login":"sam"},"search":{"nodes":[pr,{}]}}));
    }
    if document.starts_with("mutation Merge(") {
        if let Some(next) = seen.push_on_merge.take() {
            assert_eq!(vars["input"]["expectedHeadOid"], TIP);
            seen.branch_tip = Some(next);
            return Some(json!({"errors":[{"message":"Head branch was modified"}]}));
        }
        seen.edits.push(query.clone());
        // A different push wins the race after merge, before deleting the branch.
        seen.branch_tip = Some("a".repeat(40));
        return Some(json!({"mergePullRequest":{"pullRequest":{"merged":true}}}));
    }
    if document.starts_with("mutation DeleteBranch(") {
        seen.edits.push(query.clone());
        let before = vars["input"]["refUpdates"][0]["beforeOid"].as_str();
        if before != seen.branch_tip.as_deref() {
            return Some(json!({"errors":[{"message":"Branch moved"}]}));
        }
        seen.branch_tip = None;
        return Some(json!({"updateRefs":{"__typename":"UpdateRefsPayload"}}));
    }
    if vars["number"] != 17 {
        return None;
    }
    if document.starts_with("query ReviewPage") {
        let checks = &mut pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"];
        checks["pageInfo"] = json!({"hasNextPage":true});
        checks["nodes"][0]["conclusion"] = json!("SUCCESS");
    }
    if document.starts_with("query ReviewFiles") {
        assert_eq!(vars["after"], "files-1");
        pr["files"] = json!({"nodes":[{"path":"b.txt","changeType":"ADDED","additions":1}],"pageInfo":{"hasNextPage":false}});
    }
    Some(
        json!({"viewer":{"login":"sam"},"repository":{"id":"repo","defaultBranchRef":{"name":"main"},"pullRequest":pr}}),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn review_reads_and_writes_use_the_construct_and_name_the_reviewed_commit() {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), None).await;
    let (base, seen) = fake_github().await;
    commander
        .repos()
        .github
        .point_at(&base, Arc::new(|| Some("construct-only".into())));
    let mut app = linked(&commander, addr).await;
    let mut sat = Daemon::start(&prepared(root.path(), "studio")).await;
    sat.dial_commander("studio", local(&commander, addr), HEARTBEAT);
    online(&commander, "studio").await;
    let dir = prepared(root.path(), "app");
    git(&dir, &["init", "-q", "-b", "main"]);
    git(
        &dir,
        &["remote", "add", "origin", "https://github.com/org/app.git"],
    );
    let project = add(&mut app, &dir, "studio", None).await.id;
    let list = Command::Pulls(pulls::Command::List {
        project: project.clone(),
        filter: Filter::ReviewRequested,
        query: "author:lee".into(),
        limit: 10,
        captain: None,
    });
    let Reply::Pulls(pulls::Reply::List { rows, me }) = app.command(list).await.unwrap() else {
        panic!()
    };
    assert_eq!(me.as_deref(), Some("sam"));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].checks, ftll_protocol::git::PrChecks::Failing);
    let page = Command::Pulls(pulls::Command::View {
        project: project.clone(),
        number: 17,
    });
    let Reply::Pulls(pulls::Reply::View { view }) = app.command(page).await.unwrap() else {
        panic!()
    };
    assert_eq!(view.requested, ["lee", "org/docs"]);
    assert_eq!(view.row.labels[0].name, "docs");
    assert_eq!(view.files[1].path, "b.txt");
    assert_eq!(view.inline[0].id, 97);
    assert_eq!(view.stack.as_ref().unwrap().number, 3);
    assert_eq!(view.notes.len(), 1);
    assert!(view.notes[0].contains("100 checks"));
    assert_eq!(view.row.checks, ftll_protocol::git::PrChecks::Failing);
    assert_eq!(view.checks[0].outcome, pulls::CheckOutcome::Passed);
    let diff = |head: &str| {
        Command::Pulls(pulls::Command::Diff {
            project: project.clone(),
            number: 17,
            head: Some(head.into()),
        })
    };
    assert_eq!(
        app.command(diff(OLD)).await.unwrap_err().code,
        ErrorCode::Conflict
    );
    let Reply::Pulls(pulls::Reply::Diff { files, cut }) = app.command(diff(TIP)).await.unwrap() else {
        panic!()
    };
    assert!(!cut && files[0].patch.as_ref().unwrap().contains("+fixed"));
    let change = |act| {
        Command::Pulls(pulls::Command::Act {
            project: project.clone(),
            number: 17,
            act,
        })
    };
    let line = |head: &str| {
        change(Act::LineComment {
            head: head.into(),
            path: "a.txt".into(),
            side: Side::Right,
            line: 5,
            start: Some(4),
            body: "Fix".into(),
        })
    };
    let merge = |head: &str| {
        change(Act::Merge {
            head: head.into(),
            method: Method::Squash,
            delete_branch: true,
        })
    };
    assert_eq!(
        app.command(line(OLD)).await.unwrap_err().code,
        ErrorCode::Conflict
    );
    let review = change(Act::Review {
        head: view.head_oid.clone(),
        verdict: pulls::Verdict::Approve,
        body: String::new(),
    });
    seen.lock().unwrap().branch_tip = Some(OLD.into());
    for bad in [review, merge(&view.head_oid)] {
        let error = app.command(bad).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::HeadMoved);
        assert_eq!(error.current_head.as_deref(), Some(OLD));
    }
    assert!(seen.lock().unwrap().edits.is_empty());
    seen.lock().unwrap().branch_tip = Some(TIP.into());
    seen.lock().unwrap().push_on_merge = Some(OLD.into());
    let refused = app.command(merge(TIP)).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::HeadMoved);
    assert_eq!(refused.current_head.as_deref(), Some(OLD));
    assert!(seen.lock().unwrap().edits.is_empty());
    seen.lock().unwrap().branch_tip = Some(TIP.into());
    assert_eq!(app.command(line(TIP)).await, Ok(Reply::Accepted));
    for _ in 0..2 {
        assert_eq!(
            app.command_with("merge".into(), merge(TIP), Delivery::Now).await,
            Ok(Reply::Accepted)
        );
    }
    let seen = seen.lock().unwrap();
    assert!(
        seen.requests
            .iter()
            .all(|(_, auth, _)| auth.as_deref() == Some("Bearer construct-only"))
    );
    assert_eq!(seen.edits.len(), 3);
    assert_eq!(seen.branch_tip, Some("a".repeat(40)));
    assert_eq!(seen.edits[0]["commit_id"], TIP);
    assert_eq!(seen.edits[0]["start_side"], "RIGHT");
    assert_eq!(seen.edits[1]["variables"]["input"]["expectedHeadOid"], TIP);
    let update = &seen.edits[2]["variables"]["input"]["refUpdates"][0];
    assert_eq!(update["beforeOid"], TIP);
    assert_eq!(update["afterOid"], "0".repeat(40));
    assert_eq!(update["name"], "refs/heads/fix/docs");
}
