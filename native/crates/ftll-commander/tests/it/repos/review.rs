use serde_json::{Value, json};

use super::Seen;

const TIP: &str = "1234567890abcdef1234567890abcdef12345678";

pub(super) fn answer(query: &Value, seen: &mut Seen) -> Option<Value> {
    let document = query["query"].as_str()?;
    let vars = &query["variables"];
    let mut pr = json!({
        "number":17,"id":"P17","title":"First run","url":"https://github.com/org/app/pull/17",
        "repository":{"nameWithOwner":"org/app"},"headRefOid":TIP,"headRefName":"fix/docs","baseRefName":"main",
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
