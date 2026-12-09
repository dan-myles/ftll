//! `ftlld`, the daemon that runs on every machine FTLL controls.
//!
//! It owns that machine's projects, threads, worktrees and agent backends, and serves them to any
//! number of clients over `ftll-protocol`. Clients never touch the machine directly.
//!
//! Today it listens on loopback and answers the handshake and pings. Planned, in order (see
//! `docs/PLAN.md`): the SQLite event log, the OpenCode backend, SSH and peer-to-peer transports.

use ftll_protocol::{ClientMessage, DaemonMessage, MachineId, PROTOCOL_VERSION, decode, encode};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

pub const DEFAULT_PORT: u16 = 7420;

#[derive(Debug, Clone)]
pub struct Daemon {
    pub machine: MachineId,
}

impl Daemon {
    pub fn new(machine: MachineId) -> Self {
        Self { machine }
    }

    /// Accepts clients until the listener fails.
    pub async fn serve(self, listener: TcpListener) -> std::io::Result<()> {
        loop {
            let (stream, peer) = listener.accept().await?;
            let daemon = self.clone();
            tokio::spawn(async move {
                if let Err(error) = daemon.client(stream).await {
                    tracing::warn!(%peer, %error, "client connection ended with an error");
                }
            });
        }
    }

    async fn client(&self, stream: TcpStream) -> std::io::Result<()> {
        let (read, mut write) = stream.into_split();
        let mut lines = BufReader::new(read).lines();
        let mut greeted = false;

        while let Some(line) = lines.next_line().await? {
            let reply = match decode::<ClientMessage>(&line) {
                Err(error) => DaemonMessage::Goodbye {
                    reason: format!("unreadable message: {error}"),
                },
                Ok(ClientMessage::Hello { protocol, .. }) if protocol != PROTOCOL_VERSION => {
                    DaemonMessage::Goodbye {
                        reason: format!(
                            "protocol {protocol} is not supported; this daemon speaks {PROTOCOL_VERSION}"
                        ),
                    }
                }
                Ok(ClientMessage::Hello { client, .. }) => {
                    greeted = true;
                    tracing::info!(%client, "client connected");
                    DaemonMessage::Welcome {
                        protocol: PROTOCOL_VERSION,
                        daemon: concat!("ftlld ", env!("CARGO_PKG_VERSION")).to_string(),
                        machine: self.machine.clone(),
                    }
                }
                Ok(_) if !greeted => DaemonMessage::Goodbye {
                    reason: "say hello first".into(),
                },
                Ok(ClientMessage::Ping { nonce }) => DaemonMessage::Pong { nonce },
                // The event log doesn't exist yet, so there is nothing to replay.
                Ok(ClientMessage::Subscribe { .. }) => continue,
            };
            let closing = matches!(reply, DaemonMessage::Goodbye { .. });
            write.write_all(encode(&reply)?.as_bytes()).await?;
            if closing {
                break;
            }
        }
        Ok(())
    }
}
