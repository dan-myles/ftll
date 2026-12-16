//! In a native thread, a scope check must not send a grant. A changed
//! request must not inherit the draft. Run scripts/e2e/macos.sh
//! up::approvals::review_a_changed_request_and_answer_the_agent.

use ftll_backend::BackendEventKind;
use ftll_protocol::{ApprovalKind, Command, ItemStatus, QuestionOption, Reply, TurnItemBody};
use ftll_testkit::{Client, Daemon};
use serde_json::json;
use tokio::time::timeout;

use super::WAIT;
use super::construct::{capture, fleet, open_desktop};
use super::macos::Desktop;
use crate::e2e_captain::project;

async fn ask(app: &mut Client, project: &ftll_protocol::ProjectId, prompt: &str) -> ftll_protocol::ThreadId {
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: project.clone(),
            title: Some(format!("Review {prompt}")),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    app.command(Command::MessageSend {
        thread: thread.id.clone(),
        text: prompt.into(),
        attachments: vec![],
        delivery: Default::default(),
    })
    .await
    .unwrap();
    thread.id
}

async fn open_request(desktop: &mut Desktop, id: &ftll_protocol::ThreadId) {
    // The thread appears before its first request can move the sidebar row.
    desktop.log_until("ftll-desktop: Dock 1").await;
    desktop.click("main", &format!("thread-{id}")).await;
    desktop.wait("main", &format!("title-of-{id}")).await;
}

async fn expect_scope(desktop: &mut Desktop, label: &str) {
    timeout(WAIT, async {
        loop {
            desktop.wait("main", "approve-per_1").await;
            let tree = desktop.call("tree", json!({"window":"main"})).await;
            if tree["tree"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["exiting"] != true && e["key"] == "approve-per_1" && e["label"] == label)
            {
                return;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("approval button never showed {label}"));
}

/// The scripted backend can amend a request while a person reads it.
fn replace(sat: &Daemon, key: &str, edit: impl FnOnce(&mut TurnItemBody)) {
    let (session, run, body) = {
        let mut pending = sat.backend.asking.lock().unwrap();
        let (session, run, _, body) = pending.iter_mut().find(|(_, _, k, _)| k == key).unwrap();
        edit(body);
        (session.clone(), run.clone(), body.clone())
    };
    sat.backend.emit(
        &session,
        &run,
        BackendEventKind::Item {
            key: key.into(),
            status: ItemStatus::Running,
            body,
            parent: None,
        },
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop and ftll-desktop next to ftll"]
async fn review_a_changed_request_and_answer_the_agent() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (_commander, sat, mut app, addr) = fleet(&root).await;
    let garden = project(&mut app, &root.join("garden")).await;
    let mut desktop = open_desktop(&root, addr).await;
    let id = ask(&mut app, &garden.id, "ask").await;
    open_request(&mut desktop, &id).await;
    capture(&mut desktop, "approve-per_1", "thread-command").await;
    desktop.click("main", "always-per_1").await;
    expect_scope(&mut desktop, "Always in this thread").await;
    assert!(sat.backend.answered.lock().unwrap().is_empty());
    replace(&sat, "approval:per_1", |body| {
        let TurnItemBody::ApprovalRequest {
            kind,
            action,
            resources,
            always,
            diff,
            ..
        } = body
        else {
            panic!("command")
        };
        *kind = ApprovalKind::FileEdit;
        *action = "edit".into();
        *resources = vec!["garden.md".into()];
        *always = vec!["garden.md".into()];
        *diff = Some("--- garden.md\n+++ garden.md\n@@ -1 +1 @@\n-basil\n+carrots".into());
    });
    capture(&mut desktop, "diff-more-per_1", "thread-file").await;
    expect_scope(&mut desktop, "Allow once").await;
    desktop.click("main", "diff-more-per_1").await;
    capture(&mut desktop, "diff-per_1-0-0-1", "thread-patch").await;
    desktop.click("main", "approve-per_1").await;
    capture(&mut desktop, "outcome-per_1", "thread-resolved").await;
    desktop.log_until("ftll-desktop: Dock clear").await;
    let id = ask(&mut app, &garden.id, "question files").await;
    open_request(&mut desktop, &id).await;
    desktop.wait("main", "typed-frm_1-0").await;
    replace(&sat, "question:frm_1", |body| {
        let TurnItemBody::UserInputRequest { questions, .. } = body else {
            panic!("question")
        };
        questions[0].options = ["Herbs", "Vegetables"]
            .into_iter()
            .map(|name| QuestionOption {
                value: name.into(),
                label: name.into(),
                description: None,
            })
            .collect();
    });
    capture(&mut desktop, "option-frm_1-0-0", "thread-choice").await;
    desktop.click("main", "option-frm_1-0-0").await;
    replace(&sat, "question:frm_1", |body| {
        let TurnItemBody::UserInputRequest { questions, .. } = body else {
            panic!("question")
        };
        let mut second = questions[0].clone();
        second.key = "q1".into();
        second.question = "Any special instructions?".into();
        second.header = "Notes".into();
        second.options.clear();
        questions.push(second);
    });
    capture(&mut desktop, "typed-frm_1-1", "thread-questions").await;
    desktop.click("main", "typed-frm_1-1").await;
    desktop
        .call(
            "input",
            json!({"window":"main","type":"type","text":"Keep the basil."}),
        )
        .await;
    capture(&mut desktop, "attach-answer-frm_1-1", "thread-typed").await;
    desktop.click("main", "submit-frm_1").await;
    desktop.wait("main", "outcome-frm_1").await;
    timeout(WAIT, async {
        while sat.backend.answered.lock().unwrap().len() != 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("both answers reached the satellite");
    let answers = sat.backend.answered.lock().unwrap().clone();
    assert_eq!(answers[0], "per_1 Once");
    assert!(
        answers[1].contains("Herbs") && answers[1].contains("Keep the basil."),
        "{answers:?}"
    );
    println!("One file grant and both question answers reached the satellite.");
    desktop.quit().await;
}

/// The test launcher offers a non-reading local stand-in for the 1Password CLI.
/// No vault is touched. The operator dismisses the request after switching sources.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run scripts/e2e/macos.sh up::approvals::review_project_and_private_input"]
async fn review_project_and_private_input() {
    use ftll_protocol::{Request, StreamItem};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (_commander, _sat, mut app, addr) = fleet(&root).await;
    let folder = root.join("garden");
    super::git::git(&root, &["init", "-q", "-b", "main", "garden"]);
    std::fs::write(folder.join("opencode.json"), "{}").unwrap();
    let garden = project(&mut app, &folder).await;
    let mut desktop = open_desktop(&root, addr).await;
    desktop.click("main", "home-new-thread").await;
    capture(&mut desktop, "trust-card", "project-trust").await;
    desktop.click("main", "trust-without").await;
    desktop.click("main", "runtime-mode").await;
    capture(&mut desktop, "runtime-mode-menu", "permission-mode").await;
    desktop.click("main", "mode-approval-required").await;
    timeout(WAIT, async {
        loop {
            desktop.wait("main", "runtime-mode").await;
            let tree = desktop.call("tree", json!({"window":"main"})).await;
            if !tree["tree"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["exiting"] != true && e["key"] == "runtime-mode-menu")
            {
                return;
            }
        }
    })
    .await
    .expect("permission mode menu closed");
    app.request(Request::SubscribeQueue).await.unwrap();
    let args = json!({"name":"GARDEN_DEMO", "reason":"Check the private planting calendar."});
    ask(&mut app, &garden.id, &format!("tool request_secret {args}")).await;
    let key = timeout(WAIT, async {
        loop {
            if let StreamItem::Queue(q) = app.next_item().await
                && let Some(e) = q
                    .entries
                    .iter()
                    .find(|e| e.secret_name.as_deref() == Some("GARDEN_DEMO"))
            {
                assert!(q.one_password_available);
                break e.key.clone();
            }
        }
    })
    .await
    .expect("private request in the Inbox");
    desktop.log_until("ftll-desktop: Dock 1").await;
    desktop.click("main", "rail-inbox").await;
    let row = format!("queue-{key}");
    capture(&mut desktop, &row, "private-inbox").await;
    desktop.click("main", &row).await;
    desktop.wait("main", &format!("private-{key}")).await;
    desktop.click("main", "secret-input").await;
    let sample = "fictional-input";
    desktop
        .call("input", json!({"window":"main","type":"type","text":sample}))
        .await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(!tree.to_string().contains(sample));
    capture(&mut desktop, "secret-save", "private-input").await;
    desktop.click("main", "secret-source-1Password").await;
    capture(&mut desktop, "secret-source-Enter a value", "private-reference").await;
    desktop.click("main", "secret-decline").await;
    timeout(WAIT, async {
        loop {
            if let StreamItem::Queue(q) = app.next_item().await
                && q.entries.iter().all(|e| e.key != key)
            {
                break;
            }
        }
    })
    .await
    .expect("request dismissed");
    println!("Ran without local config, chose Ask before changes and dismissed the masked request.");
    desktop.quit().await;
}
