//! Construct's choices (`ftll_chief decide`, `docs/GENERATIVE-CANVAS.md` §5): only Construct files
//! one, only a person answers it, only with one of its own options, and only once.

use ftll_protocol::queue::{self, Answer};

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_choice_is_answered_once_by_a_person_with_one_of_its_own_options() {
    let Fleet {
        commander,
        mut app,
        project,
        _root: root,
        ..
    } = fleet().await;
    let chief = create(&mut app, &project, "sat-1").await;
    let other = create(&mut app, &project, "sat-1").await;
    rusqlite::Connection::open(root.path().join("commander").join(ftll_commander::core::DATABASE))
        .unwrap()
        .execute(
            "INSERT INTO captain_sessions (thread, captain, reason, at) VALUES (?1, ?2, 'test', 0)",
            [chief.id.as_str(), ftll_protocol::chief::ID],
        )
        .unwrap();
    let decide = json!({
        "action": "decide",
        "question": "Ship the iOS checkout fix tonight?",
        "options": [
            { "title": "Wait for review", "changes": "Ships at 10:00, reviewed" },
            { "title": "Ship tonight", "changes": "Unreviewed payment code" }
        ],
        "recommended": 0
    });

    // Only Construct files one.
    let (text, error) = agent(&mut app, &commander, &other, "chief", decide.clone()).await;
    assert!(error, "{text}");
    let (text, error) = agent(&mut app, &commander, &chief, "chief", decide).await;
    assert!(!error, "{text}");
    let key = json_of(&text)["entry"].as_str().unwrap().to_owned();
    assert!(key.starts_with("choice:"), "{key}");

    // No agent answers it, Construct included: it is the person's.
    for who in [&chief, &other] {
        let (text, error) = agent(
            &mut app,
            &commander,
            who,
            "queue",
            json!({ "action": "answer", "entry": key, "answer": { "answer": "text", "text": "Ship tonight" } }),
        )
        .await;
        assert!(error, "an agent answered a choice: {text}");
    }

    let answer = |entry: &str, text: &str| {
        Command::Queue(queue::Command::Answer {
            entry: entry.into(),
            answer: Answer::Text { text: text.into() },
        })
    };
    // Only with one of its own options.
    assert!(app.command(answer(&key, "Delete every backup")).await.is_err());
    // A choice this Construct never filed.
    assert!(
        app.command(answer("choice:9999", "Wait for review"))
            .await
            .is_err()
    );
    // The first answer stands; another is refused, the same one changes nothing.
    app.command(answer(&key, "Wait for review")).await.unwrap();
    let refused = app.command(answer(&key, "Ship tonight")).await;
    assert!(refused.is_err(), "{refused:?}");
    app.command(answer(&key, "Wait for review")).await.unwrap();
}
