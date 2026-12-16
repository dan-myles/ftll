//! The decision queue over real links (`docs/COMMANDER.md` §7.2, H4): two satellites on the
//! scripted backend, the swarm's PM on sat-1, a thread on sat-2 asking for approval, and an app
//! following `subscribe_queue`.
//!
//! - The approval from sat-2 and the swarm's question (`notify_user`) are in one queue, oldest
//!   first, each naming its machine.
//! - Answered from the queue while sat-2 is away, the approval reaches sat-2 when it is back,
//!   once, and its run goes on.
//! - The question answered with its recommended option comes back to the PM as an inbox event.

use ftll_protocol::Request;
use ftll_protocol::hub::Settings;
use ftll_protocol::queue::{Answer, Kind, Queue};
use ftll_protocol::{ApprovalDecision, ThreadStatus};

use super::*;

/// The next queue on subscription `id`. When none comes within [`WAIT`], it fails saying what the
/// subscription sent last, what the commander would send now, and each thread's status: a queue
/// the commander has but never sent, and one it never had, read differently.
async fn next_queue(commander: &Commander, app: &mut Client, id: &RequestId, last: Option<&Queue>) -> Queue {
    loop {
        let Some((subscription, item)) = app.try_next_stream_within(WAIT).await else {
            let (now, threads) = commander
                .read(|core| {
                    let now =
                        ftll_commander::queue::snapshot(core, ftll_store::now()).map(|(queue, _)| queue);
                    let threads = core.shell_snapshot().map(|shell| {
                        shell
                            .threads
                            .into_iter()
                            .map(|thread| (thread.id, thread.machine, thread.status))
                            .collect::<Vec<_>>()
                    });
                    (now, threads)
                })
                .await;
            panic!(
                "no queue within {WAIT:?}.\nLast sent: {last:#?}\nThe commander's queue now: {now:#?}\nThreads: {threads:#?}"
            );
        };
        if &subscription == id
            && let ftll_protocol::StreamItem::Queue(queue) = item
        {
            return *queue;
        }
    }
}

async fn queue_until(
    commander: &Commander,
    app: &mut Client,
    id: &RequestId,
    ready: impl Fn(&Queue) -> bool,
) -> Queue {
    let mut last = None;
    loop {
        let queue = next_queue(commander, app, id, last.as_ref()).await;
        if ready(&queue) {
            return queue;
        }
        last = Some(queue);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approval_on_satellite_two_and_a_swarm_question_share_one_queue_and_each_answer_lands_once() {
    let Fleet {
        _root,
        commander,
        addr,
        mut app,
        project,
        one,
        mut two,
        two_uplink,
        ..
    } = fleet().await;
    let follow = RequestId("follow-queue".into());
    assert_eq!(
        app.request_as(follow.clone(), Request::SubscribeQueue).await,
        Ok(Reply::Subscribed)
    );
    assert!(
        next_queue(&commander, &mut app, &follow, None)
            .await
            .entries
            .is_empty()
    );

    // The swarm, its PM on sat-1 (the least busy, and first).
    for command in [
        ftll_protocol::hub::Command::Enable {
            project: project.id.clone(),
            goal: Some("Ship the login page".into()),
            machine: Some("sat-1".into()),
        },
        ftll_protocol::hub::Command::Configure {
            project: project.id.clone(),
            settings: Settings {
                coalesce_ms: Some(0),
                ..Settings::default()
            },
        },
    ] {
        assert_eq!(app.command(Command::Hub(command)).await, Ok(Reply::Accepted));
    }
    let pm = until("the PM", async || {
        let project = project.id.clone();
        commander
            .read(move |core| {
                let hubs = ftll_commander::hub::snapshot(core, ftll_store::now()).ok()?;
                let pm = hubs.get(&project)?.pm.clone()?;
                ftll_commander::hub::mirrored(core, &pm)
            })
            .await
    })
    .await;

    // A thread on sat-2 asks for approval; then the PM asks the user a question.
    let worker = create(&mut app, &project, "sat-2").await;
    let sent = app
        .command(Command::MessageSend {
            thread: worker.id.clone(),
            text: "ask".into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        })
        .await;
    assert!(matches!(sent, Ok(Reply::MessageSent { .. })), "{sent:?}");
    queue_until(&commander, &mut app, &follow, |q| q.entries.len() == 1).await;
    let mut decision = json!({
        "context":"The staging build passed 12 checks.",
        "why_human":"Only you can choose whether to skip review.",
        "links":[{"kind":"source","label":"12 checks"},{"kind":"web","url":"https://github.com/example/site/pull/5","label":"PR #5"}],
        "options":[{"label":"Deploy","consequence":"Users get the new login page today.",
                    "diagram":{"action":"mermaid","source":"flowchart LR\nStaging --> Production"}},
                   {"label":"Wait for review","consequence":""}]
    });
    let (why, error) = agent(
        &mut app,
        &commander,
        &pm,
        "project_hub",
        json!({"action":"notify_user","title":"Deploy the login page now?",
               "options":["Deploy","Wait for review"],"recommended":0,"decision_card":decision}),
    )
    .await;
    assert!(error && why.contains("consequence"), "{why}");
    decision["options"][1]["consequence"] = json!("Keep the old login page until review.");
    let (said, error) = agent(
        &mut app,
        &commander,
        &pm,
        "project_hub",
        json!({ "action": "notify_user", "title": "Deploy the login page now?",
                "options": ["Deploy", "Wait for review"], "recommended": 0, "decision_card":decision }),
    )
    .await;
    assert!(!error, "{said}");
    let both = queue_until(&commander, &mut app, &follow, |q| q.entries.len() == 2).await;
    let approval = both.entries[0].clone();
    let notice = both.entries[1].clone();
    assert_eq!(
        (approval.kind, approval.machine.as_ref().map(MachineId::as_str)),
        (Kind::Approval, Some("sat-2")),
        "the older first: {both:#?}"
    );
    assert_eq!(approval.thread.as_ref(), Some(&worker.id));
    let card = approval.decision_card.as_ref().unwrap();
    assert_eq!(card.options.len(), approval.options.len());
    assert!(card.why_human.contains("permissions"));
    let card = notice.decision_card.as_ref().unwrap();
    assert_eq!(card.links.len(), 2);
    assert!(card.options[0].diagram.is_some());
    assert!(card.options[1].consequence.contains("old login page"));
    assert_eq!(
        (
            notice.kind,
            notice.swarm,
            notice.recommended,
            notice.machine.as_ref().map(MachineId::as_str)
        ),
        (Kind::Notice, true, Some(0), Some("sat-1"))
    );

    // sat-2 goes away; the approval is answered from the queue, and leaves it at once.
    two_uplink.abort();
    offline(&commander, "sat-2").await;
    let allow = Command::Queue(ftll_protocol::queue::Command::Answer {
        entry: approval.key.clone(),
        answer: Answer::Approval {
            decision: ApprovalDecision::Once,
        },
    });
    assert_eq!(app.command(allow.clone()).await, Ok(Reply::Accepted));
    assert_eq!(
        app.command(allow).await,
        Ok(Reply::Accepted),
        "a second device, the same answer"
    );
    queue_until(&commander, &mut app, &follow, |q| {
        q.entries.len() == 1 && q.entries[0].key == notice.key
    })
    .await;
    assert!(two.backend.answered.lock().unwrap().is_empty());
    // Back, sat-2 takes the answer once and the run goes on.
    two.dial_commander("sat-2", local(&commander, addr), HEARTBEAT);
    online(&commander, "sat-2").await;
    until("sat-2 to take the answer", async || {
        (!two.backend.answered.lock().unwrap().is_empty()).then_some(())
    })
    .await;
    until("the worker to go on", async || {
        let thread = worker.id.clone();
        let status = two
            .orchestrator
            .read(move |s| s.thread(&thread))
            .await
            .ok()??
            .status;
        (status == ThreadStatus::Running).then_some(())
    })
    .await;
    assert_eq!(*two.backend.answered.lock().unwrap(), ["per_1 Once"]);

    // The question, by its recommended option: the PM hears of it once.
    let pick = Command::Queue(ftll_protocol::queue::Command::Answer {
        entry: notice.key.clone(),
        answer: Answer::Text {
            text: notice.options[0].clone(),
        },
    });
    assert_eq!(app.command(pick).await, Ok(Reply::Accepted));
    let other = Command::Queue(ftll_protocol::queue::Command::Answer {
        entry: notice.key.clone(),
        answer: Answer::Text {
            text: "Wait for review".into(),
        },
    });
    assert_eq!(
        app.command(other).await.unwrap_err().code,
        ftll_protocol::ErrorCode::Conflict
    );
    queue_until(&commander, &mut app, &follow, |q| q.entries.is_empty()).await;
    let wake = until("the PM's inbox event", async || {
        one.backend
            .sent
            .lock()
            .unwrap()
            .iter()
            .find(|text| text.starts_with("<ftll-wake") && text.contains("outbox_answered"))
            .cloned()
    })
    .await;
    assert!(
        wake.contains("Deploy the login page now?") && wake.contains("Deploy"),
        "{wake}"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agents_push_hooks_wait_for_the_user_and_a_resend_pushes_once() {
    use std::os::unix::fs::PermissionsExt;
    let mut f = fleet().await;
    let work = f._root.path().join("app-1");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .current_dir(&work)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["init", "--bare", "-q", "../remote.git"]);
    git(&["remote", "add", "origin", "../remote.git"]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "commit",
        "--allow-empty",
        "-qm",
        "initial",
    ]);
    git(&["config", "core.hooksPath", ".git/hooks"]);
    let path = work.join(".git/hooks/pre-push");
    std::fs::write(&path, "#!/bin/sh\necho pushed >> .git/ran\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let thread = create(&mut f.app, &f.project, "sat-1").await;
    let follow = RequestId("follow-hooks".into());
    assert_eq!(
        f.app.request_as(follow.clone(), Request::SubscribeQueue).await,
        Ok(Reply::Subscribed)
    );
    let call = ToolCall {
        request: RequestId("tool:push".into()),
        caller: thread.id.clone(),
        run: None,
        tool: "git".into(),
        arguments: json!({"action": "act", "git_action": "push", "thread": thread.id}),
        upload: None,
        checkout: None,
    };
    let run = |call: ToolCall| {
        let commander = f.commander.clone();
        tokio::spawn(
            async move { ftll_commander::tools::Tools::call(&commander, &machine("sat-1"), call).await },
        )
    };
    let mut forged = call.clone();
    forged.request = RequestId("tool:forged-approval".into());
    forged.arguments["approved_hooks"] = json!({"digest": "fake", "choice":"always"});
    assert!(run(forged).await.unwrap().error);
    for allow in [false, true] {
        let mut call = call.clone();
        call.request = RequestId(format!("tool:push-{allow}"));
        let task = run(call.clone());
        let queue = queue_until(&f.commander, &mut f.app, &follow, |q| !q.entries.is_empty()).await;
        let entry = &queue.entries[0];
        assert!(entry.title.contains("origin/main") && entry.title.contains("pre-push"));
        assert!(!entry.other && !work.join(".git/ran").exists());
        let pick = Command::Queue(ftll_protocol::queue::Command::Answer {
            entry: entry.key.clone(),
            answer: Answer::Text {
                text: if allow { "Allow once" } else { "Decline" }.into(),
            },
        });
        assert_eq!(f.app.command(pick).await, Ok(Reply::Accepted));
        let result = tokio::time::timeout(WAIT, task).await.unwrap().unwrap();
        assert_eq!(result.error, !allow, "{result:?}");
        assert_eq!(run(call).await.unwrap(), result);
        queue_until(&f.commander, &mut f.app, &follow, |q| q.entries.is_empty()).await;
    }
    assert_eq!(
        std::fs::read_to_string(work.join(".git/ran")).unwrap(),
        "pushed\n"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn secret_requests_commit_one_encrypted_value_and_only_the_outcome_reaches_the_thread() {
    use ftll_protocol::config::SecretValue;
    let mut f = fleet().await;
    f.commander
        .loadouts()
        .set_keychain(ftll_keychain::Keychain::file(f._root.path()));
    let thread = create(&mut f.app, &f.project, "sat-1").await;
    let follow = RequestId("follow-private".into());
    assert_eq!(
        f.app.request_as(follow.clone(), Request::SubscribeQueue).await,
        Ok(Reply::Subscribed)
    );
    let call = ToolCall {
        request: RequestId("tool:private".into()),
        caller: thread.id.clone(),
        run: None,
        tool: "request_secret".into(),
        arguments: json!({"name": "REGISTRY_TOKEN", "reason": "Download private packages."}),
        upload: None,
        checkout: None,
    };
    let commander = f.commander.clone();
    let task =
        tokio::spawn(
            async move { ftll_commander::tools::Tools::call(&commander, &machine("sat-1"), call).await },
        );
    let queue = queue_until(&f.commander, &mut f.app, &follow, |q| !q.entries.is_empty()).await;
    let entry = &queue.entries[0];
    assert_eq!(entry.secret_name.as_deref(), Some("REGISTRY_TOKEN"));
    let question = tool::QuestionId(entry.key.strip_prefix("ask:").unwrap().to_owned());
    let public = Command::Queue(ftll_protocol::queue::Command::Answer {
        entry: entry.key.clone(),
        answer: Answer::Text {
            text: "must-never-be-logged".into(),
        },
    });
    assert!(f.app.command(public).await.is_err());
    let save = |value: &str| {
        Command::Tool(tool::Command::SecretAnswer {
            question: question.clone(),
            value: SecretValue(value.into()),
            one_password: false,
        })
    };
    let mut second = Client::connect_as(f.addr, Some(f.commander.trust().local_credential())).await;
    let one = || {
        (
            RequestId("secret-1".into()),
            Request::Command(save("fake-private-one")),
        )
    };
    let two = || {
        (
            RequestId("secret-2".into()),
            Request::Command(save("fake-private-two")),
        )
    };
    let (i, x) = one();
    let (j, y) = two();
    let (a, b) = tokio::join!(f.app.request_as(i, x), second.request_as(j, y));
    assert_ne!(a.is_ok(), b.is_ok(), "{a:?} {b:?}");
    let (i, x) = if a.is_ok() { one() } else { two() };
    assert_eq!(f.app.request_as(i, x).await, Ok(Reply::Accepted));
    let result = tokio::time::timeout(WAIT, task).await.unwrap().unwrap();
    assert!(!result.error && result.text.contains("Saved to the FTLL vault."));
    let events = f.commander.read(|core| core.events()).await.unwrap();
    let log = format!("{events:?} {result:?}");
    assert!(!log.contains("fake-private") && !log.contains("must-never-be-logged"));
    assert_eq!(
        events
            .iter()
            .filter(|r| matches!(r.event, ftll_protocol::Event::Tool(tool::Event::Answered { .. })))
            .count(),
        1
    );
    let Ok(Reply::Config(ftll_protocol::config::Reply::Secrets { secrets })) = f
        .app
        .command(Command::Config(ftll_protocol::config::Command::SecretList))
        .await
    else {
        panic!("expected the new secret")
    };
    assert_eq!(secrets.len(), 1);
    assert_eq!(secrets[0].name, "REGISTRY_TOKEN");
}
