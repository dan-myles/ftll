//! Check both sides of a task link and follow its worker through the review limit.
use ftll_protocol::hub::artifact::{Anchor, Command as Artifact, Reply as ArtifactReply};
use ftll_protocol::hub::board::{BoardView, Task, TaskStatus};
use ftll_protocol::visual;

use super::*;

async fn comments(app: &mut Client, project: &ProjectId) {
    let post = |anchor, text: &str, parent| {
        Command::Artifact(Artifact::Comment {
            project: project.clone(),
            slug: "plan".into(),
            version: 1,
            anchor,
            text: text.into(),
            parent,
        })
    };
    let quote = "Verify the archive";
    let anchor = Anchor::Text {
        quote: quote.into(),
        occurrence: 0,
    };
    let Reply::Artifact(ArtifactReply::Commented { comment, .. }) = app
        .command(post(anchor.clone(), "Which build?", None))
        .await
        .unwrap()
    else {
        panic!("comment")
    };
    app.command(post(Anchor::Document, "The latest release", Some(comment)))
        .await
        .unwrap();
    app.command(Command::Artifact(Artifact::Resolve {
        project: project.clone(),
        slug: "plan".into(),
        comment,
        resolved: true,
    }))
    .await
    .unwrap();
    let Reply::Artifact(ArtifactReply::Artifact {
        artifact,
        text,
        comments,
        tasks,
        ..
    }) = app
        .command(Command::Artifact(Artifact::Read {
            project: project.clone(),
            slug: "plan".into(),
            version: None,
        }))
        .await
        .unwrap()
    else {
        panic!("plan")
    };
    assert_eq!(artifact.open_comments, 0);
    let [first, reply] = comments.as_slice() else {
        panic!("one comment and a reply")
    };
    assert_eq!(first.id, comment);
    assert_eq!(first.anchor, anchor);
    assert!(first.resolved && !first.outdated);
    let (start, end) = first.range.unwrap();
    assert_eq!(&text.unwrap()[start as usize..end as usize], quote);
    assert_eq!(reply.parent, Some(comment));
    assert_eq!(reply.text, "The latest release");
    assert!(reply.range.is_none());
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].seq, 1);
    assert_eq!(tasks[0].title, "Release check 1");
    println!("Plan linked back to task #1 and kept the exact passage, reply and resolution.");
}

async fn html(app: &mut Client, project: &ProjectId) {
    let Reply::Visual(visual::Reply::Link { url, .. }) = app
        .command(Command::Artifact(Artifact::Open {
            project: project.clone(),
            slug: "report".into(),
            version: 1,
            dark: true,
        }))
        .await
        .unwrap()
    else {
        panic!("HTML link")
    };
    let url = reqwest::Url::parse(&url).unwrap();
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(WAIT)
        .build()
        .unwrap();
    let response = http.get(url).send().await.expect("local HTML preview");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert!(
        response.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    assert!(response.text().await.unwrap().contains("Release build 105"));
    println!("The commander served the published report at its signed HTML link.");
}

async fn task(watch: &mut Client, ready: impl Fn(&Task) -> bool) -> Task {
    tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Board(page) = watch.next_item().await
                && let Some(detail) = page.detail
                && detail.task.seq == 1
                && ready(&detail.task)
            {
                assert_eq!(detail.artifacts.len(), 1);
                assert_eq!(detail.artifacts[0].slug, "plan");
                assert_eq!(detail.artifacts[0].title.as_deref(), Some("Plan"));
                assert_eq!(
                    page.waiting,
                    u32::from(detail.task.review.as_ref().is_some_and(|r| r.waiting))
                );
                break detail.task;
            }
        }
    })
    .await
    .expect("Board task update")
}

pub(super) async fn check(app: &mut Client, watch: &mut Client, thread: &Thread) {
    let project = &thread.project;
    comments(app, project).await;
    html(app, project).await;
    let mut view = BoardView::tasks(project.clone(), 10);
    view.open = Some(1);
    watch.request(Request::SubscribeBoard { view }).await.unwrap();
    task(watch, |t| t.status == TaskStatus::Todo).await;
    // Only a person can grant a third round. Use the worker to submit all three.
    for (round, head) in (1..).zip(["aaa1111", "bbb2222", "ccc3333"]) {
        let reopen = if round == 1 {
            ""
        } else {
            "First call reopen_task for task #1 with summary 'Update the heading'. "
        };
        let prompt = format!(
            "Use only ftll_project_board. {reopen}Call claim_task for task #1, then complete_task for task #1 with branch feat/notes and head {head}. Stop even if a person must grant another round. Reply only done."
        );
        gateway_tool_turn(app, &thread.id, &prompt, &["ftll_project_board"]).await;
        if round <= board::REVIEW_CAP {
            let current = task(watch, |t| {
                t.status == TaskStatus::InReview && t.review.as_ref().is_some_and(|r| r.round == round)
            })
            .await;
            let review = current.review.unwrap();
            assert_eq!(review.head.as_deref(), Some(head));
            assert_eq!(review.cap, board::REVIEW_CAP);
            assert!(!review.waiting);
        }
    }
    let held = task(watch, |t| t.review.as_ref().is_some_and(|r| r.waiting)).await;
    assert_eq!(held.status, TaskStatus::InProgress);
    assert_eq!(held.lease.unwrap().thread, thread.id);
    let review = held.review.unwrap();
    assert_eq!(review.round, 2);
    app.command(Command::Board(board::Command::ReviewGrant {
        ask: review.ask,
        project: project.clone(),
        seq: 1,
    }))
    .await
    .unwrap();
    let granted = task(watch, |t| {
        t.review.as_ref().is_some_and(|r| r.cap == 3 && !r.waiting)
    })
    .await;
    assert_eq!(granted.review.unwrap().round, 2);
    println!(
        "Task #1 showed the linked plan and held its third review until the user granted another round."
    );
}
