//! A local Web API and Socket Mode server. No Slack tokens are installed in the vault.

use futures_util::{SinkExt, StreamExt};
use http_body_util::{BodyExt, Full};
use hyper::{
    body::{Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio_websockets::{Message, ServerBuilder};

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
    let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ws = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let web = socket::Api::local(http.local_addr().unwrap());
    let socket = ws.local_addr().unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let allow_publish = Arc::new(tokio::sync::Notify::new());
    let release = allow_publish.clone();
    let server = tokio::spawn(async move {
        loop {
            let (stream, _) = http.accept().await.unwrap();
            let service = service_fn(|r: hyper::Request<Incoming>| {
                let tx = tx.clone();
                let release = release.clone();
                async move {
                    let path = r.uri().path().to_owned();
                    let auth = if path == "/apps.connections.open" {
                        "Bearer xapp-test"
                    } else {
                        "Bearer xoxb-test"
                    };
                    assert_eq!(r.headers()["authorization"], auth);
                    let query = r.uri().query().unwrap_or_default().to_owned();
                    let body = r.into_body().collect().await.unwrap().to_bytes();
                    let result = match path.as_str() {
                        "/auth.test" => json!({"ok":true,"team_id":"T1","team":"Atelier"}),
                        "/conversations.list" => {
                            assert!(query.contains("exclude_archived=true"));
                            if query.contains("cursor=next%3D") {
                                json!({"ok":true,"channels":[{"id":"G2","name":"studio"}]})
                            } else {
                                json!({"ok":true,"channels":[{"id":"C1","name":"general"},
                                   {"id":"C2","name":"old","is_archived":true},{"id":"U1","name":"bad"}],
                                   "response_metadata":{"next_cursor":"next="}})
                            }
                        }
                        "/users.list" => json!({"ok":true,"members":[
                            {"id":"U1","profile":{"display_name":"Robin"},"name":"login"},
                            {"id":"W2","profile":{"display_name":""},"real_name":"Sam"},
                            {"id":"U3","deleted":true,"name":"old"},{"id":"U4","is_bot":true,"name":"bot"}
                        ]}),
                        "/apps.connections.open" => json!({"ok":true,"url":format!("ws://{socket}/socket")}),
                        "/views.publish" => {
                            tx.send(serde_json::from_slice::<Value>(&body).unwrap())
                                .await
                                .unwrap();
                            // Keep the first HTTP response pending until the socket ACKs the events.
                            release.notified().await;
                            json!({"ok":true})
                        }
                        _ => panic!("unexpected Web API method"),
                    };
                    Ok::<_, std::convert::Infallible>(hyper::Response::new(Full::new(Bytes::from(
                        result.to_string(),
                    ))))
                }
            });
            http1::Builder::new()
                .keep_alive(false)
                .serve_connection(TokioIo::new(stream), service)
                .await
                .unwrap();
        }
    });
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
    let (stream, _) = ws.accept().await.unwrap();
    let (_, mut socket) = ServerBuilder::new().accept(stream).await.unwrap();
    let view = rx.recv().await.unwrap();
    assert_eq!(view["user_id"], "U1");
    let button = &view["view"]["blocks"][2]["elements"][0];
    assert_eq!(button["text"]["text"], "Yes");
    let event = |kind: &str, user: &str, ts: &str, root: &str| {
        json!({
            "type":"events_api", "payload":{"team_id":"T1","event":{
                "type":kind,"channel":"C1","user":user,"ts":ts,"thread_ts":root,"text":"Check the release"
            }}
        })
    };
    let click = |user: &str| {
        json!({
            "type":"interactive","payload":{"type":"block_actions","team":{"id":"T1"},
            "user":{"id":user},"view":{"type":"home"},"actions":[button]}
        })
    };
    for (i, mut envelope) in [
        event("message", "U1", "1.0", "0.1"),
        event("app_mention", "U2", "1.1", "1.1"),
        event("app_mention", "U1", "2.0", "2.0"),
        event("message", "U1", "2.1", "2.0"),
        event("message", "U1", "2.1", "2.0"),
        click("U2"),
        click("U1"),
        click("U1"),
    ]
    .into_iter()
    .enumerate()
    {
        if i == 6 {
            assert!(
                commander
                    .read(|c| hub::outbox::notices(c).unwrap()[0].answer.is_none())
                    .await
            );
        }
        envelope["envelope_id"] = json!(i.to_string());
        socket.send(Message::text(envelope.to_string())).await.unwrap();
        let ack = socket.next().await.unwrap().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(ack.as_text().unwrap()).unwrap(),
            json!({"envelope_id":i.to_string()})
        );
    }
    allow_publish.notify_one();
    let updated = rx.recv().await.unwrap();
    allow_publish.notify_one();
    assert_eq!(
        updated["view"]["blocks"][1]["text"]["text"],
        "No notices waiting."
    );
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
    socket
        .send(Message::text(r#"{"type":"disconnect"}"#))
        .await
        .unwrap();
    client.await.unwrap().unwrap();
    server.abort();
}
