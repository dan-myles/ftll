use ftll_protocol::Request;
use ftll_protocol::queue::{Answer, Queue};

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
