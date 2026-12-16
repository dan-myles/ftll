use std::sync::Arc;

use ftll_protocol::issues::{self, Act, Filter, Reason};
use ftll_protocol::{Command, Delivery, ErrorCode, Reply, placement::Place};
use ftll_testkit::Daemon;
use serde_json::{Value, json};

use super::{Seen, commander, fake_github, git};
use crate::routing::{HEARTBEAT, add, create, linked, local, online, prepared};

pub(super) fn answer(query: &Value, seen: &mut Seen) -> Value {
    let document = query["query"].as_str().unwrap();
    let vars = &query["variables"];
    let time = "2026-12-01T12:00:00Z";
    let mut issue = json!({
        "number":7,"id":"I7","title":"Start cleanly","url":"https://github.com/org/app/issues/7",
        "repository":{"nameWithOwner":"Org/App"}, "author":{"login":"lee"},"updatedAt":time,
        "body":"Steps", "state":"OPEN","labels":{"nodes":[{"name":"bug","color":"FF0000"}]},
        "assignees":{"nodes":[{"login":"sam"}]}
    });
    if document.starts_with("query IssueList") {
        assert_eq!(vars["limit"], 100);
        assert_eq!(
            vars["query"],
            "repo:org/app is:issue is:open assignee:@me sort:updated-desc -label:wip"
        );
        return json!({"viewer":{"login":"sam"},"search":{"nodes":[{},{"repository":{"nameWithOwner":"else/where"}},issue]}});
    }
    if document.starts_with("mutation ChangeIssue") {
        seen.edits.push(query.clone());
        return json!({"m0":{"__typename":"Payload"},"m1":{"__typename":"Payload"}});
    }
    assert_eq!(vars["owner"], "org");
    assert_eq!(vars["repo"], "app");
    if vars["number"] != 7 {
        return json!({"repository":{"issue":null}});
    }
    if document.starts_with("query IssuePage") {
        let older = vars["before"] == "C2";
        issue["comments"] = json!({
            "pageInfo":{"hasPreviousPage":!older,"startCursor":"C2"},
            "nodes":[{"id":if older {"C1"} else {"C2"},"createdAt":time,"body":"Done"}]
        });
    }
    json!({"viewer":{"login":"sam"},"repository":{"issue":issue,"n0":{"id":"L1"},"n1":{"id":"L2"}},"n0":{"id":"U1"}})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn github_issues_share_the_construct_account_and_replay_edits() {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), None).await;
    let (base, seen) = fake_github().await;
    let github = &commander.repos().github;
    github.point_at(&base, Arc::new(|| Some("construct-only".into())));
    let mut app = linked(&commander, addr).await;
    let mut other = linked(&commander, addr).await;
    let mut sats = Vec::new();
    let mut project = None;
    for name in ["desktop", "studio"] {
        let mut sat = Daemon::start(&prepared(root.path(), name)).await;
        sat.orchestrator.git.configure_forge(
            Arc::new(ftll_satellite::git::forge::Gh::new(root.path().join("no-gh"))),
            Default::default(),
        );
        sat.dial_commander(name, local(&commander, addr), HEARTBEAT);
        online(&commander, name).await;
        let folder = prepared(root.path(), &format!("{name}-app"));
        git(&folder, &["init", "-q", "-b", "main"]);
        git(
            &folder,
            &["remote", "add", "origin", "https://github.com/org/app.git"],
        );
        let added = add(&mut app, &folder, name, project.as_ref()).await;
        project = Some(added);
        sats.push(sat);
    }
    let project = project.unwrap();
    let thread = create(
        &mut app,
        &project,
        Place::Machine {
            machine: "studio".into(),
        },
    )
    .await;
    let list = Command::Issues(issues::Command::List {
        project: project.id.clone(),
        filter: Filter::Assigned,
        query: "-label:wip".into(),
        limit: 200,
    });
    let Reply::Issues(issues::Reply::List { rows, me }) = app.command(list.clone()).await.unwrap() else {
        panic!()
    };
    assert_eq!(me.as_deref(), Some("sam"));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].labels[0].name, "bug");
    assert_eq!(rows[0].assignees, ["sam"]);
    let view = Command::Issues(issues::Command::View {
        project: project.id.clone(),
        number: 7,
    });
    let Reply::Issues(issues::Reply::View { view }) = app.command(view).await.unwrap() else {
        panic!()
    };
    assert_eq!(
        view.comments.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["C1", "C2"]
    );
    let link = |number| {
        Command::Issues(issues::Command::Link {
            thread: thread.id.clone(),
            number: Some(number),
        })
    };
    assert_eq!(app.command(link(8)).await.unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(app.command(link(7)).await, Ok(Reply::Accepted));
    let id = thread.id.clone();
    let held = sats[1]
        .orchestrator
        .read(move |store| store.thread(&id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(held.issue.unwrap().title, "Start cleanly");
    let change = |act| {
        Command::Issues(issues::Command::Act {
            project: project.id.clone(),
            number: 7,
            act,
        })
    };
    let comment = change(Act::Comment { body: "Fixed".into() });
    let (a, b) = tokio::join!(
        app.command_with("send-once".into(), comment.clone(), Delivery::Now),
        other.command_with("send-once".into(), comment, Delivery::Now)
    );
    assert_eq!((a, b), (Ok(Reply::Accepted), Ok(Reply::Accepted)));
    let close = change(Act::Close {
        reason: Reason::NotPlanned,
    });
    assert_eq!(
        other
            .command_with("send-once".into(), close.clone(), Delivery::Now)
            .await
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );
    for cmd in [
        close,
        change(Act::Labels {
            add: vec!["bug".into()],
            remove: vec!["triage".into()],
        }),
        change(Act::Assignees {
            add: vec!["@me".into()],
            remove: vec![],
        }),
    ] {
        assert_eq!(app.command(cmd).await, Ok(Reply::Accepted));
    }
    github.set_token(Arc::new(|| None));
    assert_eq!(app.command(list).await.unwrap_err().code, ErrorCode::Unsupported);
    let seen = seen.lock().unwrap();
    assert!(
        seen.requests
            .iter()
            .all(|(path, auth, _)| path == "/graphql" && auth.as_deref() == Some("Bearer construct-only"))
    );
    assert_eq!(seen.edits.len(), 4);
    assert_eq!(
        seen.edits[0]["variables"]["input0"],
        json!({"subjectId":"I7","body":"Fixed"})
    );
    assert_eq!(seen.edits[1]["variables"]["input0"]["stateReason"], "NOT_PLANNED");
    assert_eq!(seen.edits[2]["variables"]["input0"]["labelIds"], json!(["L1"]));
    assert_eq!(seen.edits[2]["variables"]["input1"]["labelIds"], json!(["L2"]));
    assert_eq!(seen.edits[3]["variables"]["input0"]["assigneeIds"], json!(["U1"]));
}
