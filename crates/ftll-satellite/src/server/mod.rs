//! The transport: JSON lines over TCP on loopback (or one stream, such as stdio), one task per
//! connection.

mod subscriptions;

use std::collections::HashMap;
use std::sync::Arc;

use ftll_backend::Backend;
use ftll_protocol::{
    ClientMessage, DaemonMessage, ErrorCode, MachineId, PROTOCOL_VERSION, Reply, Request, RequestId,
    RpcError, decode, encode,
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::orchestrator::Orchestrator;
use subscriptions::Topic;

/// Messages queued for one client before its subscriptions wait (and, if it stays slow, fall
/// behind and replay from the store).
const OUTBOX: usize = 256;

/// A connection's subscription tasks. Dropping it, on any exit from the connection, stops them:
/// a dropped `AbortHandle` alone would leave them running.
#[derive(Default)]
struct Subscriptions(HashMap<RequestId, AbortHandle>);

impl Drop for Subscriptions {
    fn drop(&mut self) {
        for task in self.0.values() {
            task.abort();
        }
    }
}

pub struct Server<B> {
    pub machine: MachineId,
    pub orchestrator: Arc<Orchestrator<B>>,
}

impl<B: Backend> Server<B> {
    /// Accepts clients until the listener fails.
    pub async fn serve(self: Arc<Self>, listener: TcpListener) -> std::io::Result<()> {
        loop {
            let (stream, peer) = listener.accept().await?;
            let server = self.clone();
            tokio::spawn(async move {
                if let Err(error) = server.client(stream).await {
                    tracing::warn!(%peer, %error, "client connection ended with an error");
                }
            });
        }
    }

    async fn client(self: Arc<Self>, stream: TcpStream) -> std::io::Result<()> {
        stream.set_nodelay(true)?;
        let (read, write) = stream.into_split();
        self.connection(read, write).await
    }

    /// Serves one client on a byte stream until it hangs up.
    pub async fn connection(
        self: Arc<Self>,
        read: impl AsyncRead + Unpin + Send + 'static,
        mut write: impl AsyncWrite + Unpin + Send + 'static,
    ) -> std::io::Result<()> {
        let (out, mut outbox) = mpsc::channel::<DaemonMessage>(OUTBOX);
        let mut writer = tokio::spawn(async move {
            while let Some(message) = outbox.recv().await {
                let closing = matches!(message, DaemonMessage::Goodbye { .. });
                let line = encode(&message).map_err(std::io::Error::other)?;
                write.write_all(line.as_bytes()).await?;
                if closing {
                    break;
                }
            }
            write.shutdown().await
        });

        let mut lines = BufReader::new(read).lines();
        let mut greeted = false;
        let mut subscriptions = Subscriptions::default();
        let mut written = None;
        loop {
            // A failed write ends the connection too, not only a failed read.
            let line = tokio::select! {
                line = lines.next_line() => line?,
                result = &mut writer => {
                    written = Some(result);
                    break;
                }
            };
            let Some(line) = line else { break };
            let goodbye = |reason: String| DaemonMessage::Goodbye { reason };
            let message = match decode::<ClientMessage>(&line) {
                Ok(message) => message,
                Err(error) => {
                    let _ = out.send(goodbye(format!("unreadable message: {error}"))).await;
                    break;
                }
            };
            match message {
                ClientMessage::Hello { protocol, .. } if protocol != PROTOCOL_VERSION => {
                    let reason = format!(
                        "protocol {protocol} is not supported; this daemon speaks {PROTOCOL_VERSION}"
                    );
                    let _ = out.send(goodbye(reason)).await;
                    break;
                }
                ClientMessage::Hello { client, .. } => {
                    greeted = true;
                    tracing::info!(%client, "client connected");
                    let welcome = DaemonMessage::Welcome {
                        protocol: PROTOCOL_VERSION,
                        daemon: concat!("ftll ", env!("CARGO_PKG_VERSION")).to_string(),
                        machine: self.machine.clone(),
                        log: self.orchestrator.log().clone(),
                    };
                    if out.send(welcome).await.is_err() {
                        break;
                    }
                }
                _ if !greeted => {
                    let _ = out.send(goodbye("say hello first".into())).await;
                    break;
                }
                ClientMessage::Ping { nonce } => {
                    if out.send(DaemonMessage::Pong { nonce }).await.is_err() {
                        break;
                    }
                }
                ClientMessage::Request { id, request } => {
                    subscriptions.0.retain(|_, task| !task.is_finished());
                    self.request(id, request, &out, &mut subscriptions.0).await;
                }
            }
        }
        drop(subscriptions);
        drop(out);
        match written {
            Some(result) => result.map_err(std::io::Error::other)?,
            None => writer.await.map_err(std::io::Error::other)?,
        }
    }

    async fn request(
        &self,
        id: RequestId,
        request: Request,
        out: &mpsc::Sender<DaemonMessage>,
        subscriptions: &mut HashMap<RequestId, AbortHandle>,
    ) {
        let respond = |id: RequestId, result: Result<Reply, RpcError>| match result {
            Ok(reply) => DaemonMessage::Reply { id, reply },
            Err(error) => DaemonMessage::Error { id, error },
        };
        let (topic, after) = match request {
            Request::Command(command) => {
                // Commands can wait on the backend; don't hold up this connection's other requests.
                let orchestrator = self.orchestrator.clone();
                let out = out.clone();
                tokio::spawn(async move {
                    let result = orchestrator.handle(id.clone(), command).await;
                    let _ = out.send(respond(id, result)).await;
                });
                return;
            }
            Request::Unsubscribe { subscription } => {
                let result = match subscriptions.remove(&subscription) {
                    Some(task) => {
                        task.abort();
                        Ok(Reply::Accepted)
                    }
                    None => Err(RpcError::new(ErrorCode::NotFound, "no such subscription")),
                };
                let _ = out.send(respond(id, result)).await;
                return;
            }
            Request::SubscribeShell { after } => (Topic::Shell, after),
            Request::SubscribeThread { thread, after } => (Topic::Thread(thread), after),
        };
        if subscriptions.contains_key(&id) {
            let error = RpcError::new(
                ErrorCode::Conflict,
                "that request id already names a subscription",
            );
            let _ = out.send(respond(id, Err(error))).await;
            return;
        }
        let live = self.orchestrator.live();
        match subscriptions::start(&self.orchestrator, &topic, after).await {
            Err(error) => {
                let _ = out.send(respond(id, Err(error))).await;
            }
            Ok((initial, cursor)) => {
                if out
                    .send(respond(id.clone(), Ok(Reply::Subscribed)))
                    .await
                    .is_err()
                {
                    return;
                }
                let task = tokio::spawn(subscriptions::follow(
                    self.orchestrator.clone(),
                    live,
                    topic,
                    id.clone(),
                    initial,
                    cursor,
                    out.clone(),
                ));
                subscriptions.insert(id, task.abort_handle());
            }
        }
    }
}
