//! Loopback Slack Web API and Socket Mode with fixed test credentials.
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

use serde_json::{Value, json};

pub struct Slack {
    pub addr: std::net::SocketAddr,
    ws: TcpListener,
    rx: tokio::sync::mpsc::Receiver<Value>,
    allow_publish: Arc<tokio::sync::Notify>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for Slack {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Slack {
    pub async fn start() -> Self {
        let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ws = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = http.local_addr().unwrap();
        let socket = ws.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::channel(8);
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
                            "/apps.connections.open" => {
                                json!({"ok":true,"url":format!("ws://{socket}/socket")})
                            }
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
        Self {
            addr,
            ws,
            rx,
            allow_publish,
            server,
        }
    }

    /// A mention, a bound reply and a Home answer, including redeliveries,
    /// an unbound reply and another user's attempts to mention and answer.
    pub async fn exercise(&mut self, before_answer: impl AsyncFnOnce()) {
        let Self {
            ws,
            rx,
            allow_publish,
            ..
        } = self;
        let mut before_answer = Some(before_answer);
        let (stream, _) = ws.accept().await.unwrap();
        let (_, mut socket) = ServerBuilder::new().accept(stream).await.unwrap();
        let view = rx.recv().await.unwrap();
        assert_eq!(view["user_id"], "U1");
        let button = &view["view"]["blocks"][2]["elements"][0];
        assert_eq!(button["text"]["text"], "Yes");
        let event = |kind: &str, user: &str, ts: &str, root: &str| {
            let text = if kind == "app_mention" {
                "Check the release"
            } else {
                "Also check the notes"
            };
            json!({
                "type":"events_api", "payload":{"team_id":"T1","event":{
                    "type":kind,"channel":"C1","user":user,"ts":ts,"thread_ts":root,"text":text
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
                before_answer.take().unwrap()().await;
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
        socket
            .send(Message::text(r#"{"type":"disconnect"}"#))
            .await
            .unwrap();
    }
}
