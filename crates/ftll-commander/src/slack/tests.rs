//! A local Web API and Socket Mode server. No Slack tokens are installed in the vault.

use ftll_testkit::slack::Slack;
use std::sync::Arc;

use super::*;

#[tokio::test]
async fn local_socket_binds_one_thread_and_home_buttons_answer_only_once() {
    tokio::time::timeout(Duration::from_secs(60), exercise())
        .await
        .unwrap();
}

async fn exercise() {
    let dir = tempfile::tempdir().unwrap();
    let commander = Commander::open(dir.path(), "local").await.unwrap();
    assert!(connection(&commander).await.is_none());
    use ftll_protocol::settings::{Reply, SlackList};
    assert!(choices(&commander, SlackList::Workspace, "").await.is_err());
    let binding = commander
        .with(|inner| {
            let core = &mut inner.core;
            core.write(vec![], |tx| {
                tx.execute("INSERT INTO hubs(project,updated) VALUES ('p1', 0)", [])?;
                for (key, value) in [
                    ("slack.team", json!("T1")),
                    ("slack.user", json!("U1")),
                    ("slack.channel", json!("C1")),
                    ("slack.project", json!("p1")),
                    ("slack.enabled", json!(true)),
                ] {
                    settings::store::put(tx, key, &ftll_protocol::settings::Level::Global, Some(&value), 1)?;
                }
                let notice = json!({
                    "id":"n1","project":"p1","thread":"pm","machine":"m1","level":"attention",
                    "title":"Review now?", "options":["Yes","No"], "at":ftll_store::now()
                });
                tx.execute(
                    "INSERT INTO queue_notices(id,project,thread,level,dedupe,at,json)
                VALUES('n1','p1','pm','attention','review',?1,?2)",
                    params![ftll_store::now(), notice.to_string()],
                )?;
                Ok(())
            })
            .unwrap();
            Binding::read(core).unwrap().unwrap()
        })
        .await;
    let mut slack = Slack::start().await;
    let web = socket::Api::local(slack.addr);
    let token = SecretValue("xoxb-test".into());
    for (list, cursor, expected, more) in [
        (SlackList::Workspace, "", vec![("T1", "Atelier")], None),
        (SlackList::Channels, "", vec![("C1", "general")], Some("next=")),
        (SlackList::Channels, "next=", vec![("G2", "studio")], None),
        (SlackList::Members, "", vec![("U1", "Robin"), ("W2", "Sam")], None),
    ] {
        let Some(Reply::SlackList { choices, next }) = web.list(&token, list, cursor).await else {
            panic!()
        };
        assert_eq!(
            choices
                .iter()
                .map(|c| (c.id.as_str(), c.name.as_str()))
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(next.as_deref(), more);
    }
    let weak = Arc::downgrade(&commander);
    let client = tokio::spawn(async move {
        web.serve(
            &weak,
            &Connection {
                binding,
                app: SecretValue("xapp-test".into()),
                bot: SecretValue("xoxb-test".into()),
            },
        )
        .await
    });
    slack
        .exercise(async || {
            assert!(
                commander
                    .read(|c| hub::outbox::notices(c).unwrap()[0].answer.is_none())
                    .await
            );
        })
        .await;
    commander
        .read(|c| {
            let count: i64 = c
                .conn()
                .query_row(
                    "SELECT count(*) FROM hub_inbox WHERE origin LIKE 'slack:%' OR origin='notice:n1'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(count, 3);
            assert_eq!(hub::outbox::notices(c).unwrap()[0].answer.as_deref(), Some("Yes"));
        })
        .await;
    client.await.unwrap().unwrap();
}
