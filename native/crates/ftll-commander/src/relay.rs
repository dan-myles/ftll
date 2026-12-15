//! The commander's own iroh relay, run in this process (`--relay commander`, the default).
//!
//! iroh starts every connection through a relay and then moves it to a direct path when it can;
//! when it can't, traffic stays on the relay. Relays see only ciphertext. Running ours means no
//! third party is involved, and a self-hosted relay has no rate limits.
//!
//! - HTTPS on TCP `port` (the link port plus one unless `--relay-port`), and QUIC address discovery
//!   on UDP on the same number. The plain-HTTP captive-portal probe iroh also serves stays on
//!   loopback.
//! - TLS: a self-signed certificate around the commander's own Ed25519 key
//!   ([`ftll_link::iroh::relay_server_tls`]). Devices dial the relay by the commander's key
//!   ([`ftll_link::iroh::KeyPinned`]), so whatever address it's reached on, nobody else can pose
//!   as it, and no certificate authority, domain or ACME is needed.
//! - Access: only the commander itself, devices paired or waiting here, and devices presenting an
//!   open pairing code's hash (`ftll join` before it has paired). Anyone else is refused, so the
//!   relay can't be borrowed by strangers.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use ftll_link::iroh::RelayUrl;
use iroh_relay::server::{
    Access, AccessControl, CertConfig, ClientRequest, QuicConfig, RelayConfig, RelayUrls, Server,
    ServerConfig, SpawnError, TlsConfig,
};

use crate::auth::Trust;

/// The relay's port when `--relay-port` doesn't say: the link port plus this.
pub const PORT_OFFSET: u16 = 1;

/// The running relay. Dropping it stops it.
pub struct Relay {
    server: Server,
    url: RelayUrl,
}

impl std::fmt::Debug for Relay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Relay")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

/// Admits the commander's own devices only.
#[derive(Debug)]
struct Devices(Arc<Trust>);

impl AccessControl for Devices {
    async fn on_connect(&self, request: &ClientRequest) -> Access {
        let (trust, key, token) = (self.0.clone(), request.endpoint_id(), request.auth_token());
        let admitted =
            tokio::task::spawn_blocking(move || trust.relay_admits_blocking(&key, token.as_deref())).await;
        if admitted.unwrap_or(false) {
            Access::Allow
        } else {
            tracing::debug!(key = %request.endpoint_id().fmt_short(), "the relay refused a stranger");
            Access::Deny {
                reason: Some("this relay carries only its commander's own devices".into()),
            }
        }
    }
}

/// The kind of the first I/O error in `error`'s sources.
fn io_kind(error: &(dyn std::error::Error + 'static)) -> Option<io::ErrorKind> {
    let mut next = Some(error);
    while let Some(error) = next {
        if let Some(io) = error.downcast_ref::<io::Error>() {
            return Some(io.kind());
        }
        next = error.source();
    }
    None
}

/// `error` and its sources, as one sentence.
fn chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut next = error.source();
    while let Some(source) = next {
        text.push_str(": ");
        text.push_str(&source.to_string());
        next = source.source();
    }
    text
}

fn host(ip: IpAddr) -> String {
    match ip {
        IpAddr::V6(ip) => format!("[{ip}]"),
        IpAddr::V4(ip) => ip.to_string(),
    }
}

impl Relay {
    /// Starts the relay on `bind:port` (0 picks a port), naming itself `https://<advertise>:<port>`.
    pub async fn start(trust: Arc<Trust>, bind: IpAddr, port: u16, advertise: IpAddr) -> io::Result<Self> {
        if port != 0 {
            return Self::start_on(trust, bind, port, advertise).await;
        }
        // QUIC address discovery listens on UDP at the HTTPS port's number, bound by the relay
        // server itself after the TCP port is picked. That UDP port can be taken, before or while
        // the server starts (by another process's QUIC endpoint, say): start again on a new port.
        let mut tries = 0;
        loop {
            match Self::start_on(trust.clone(), bind, 0, advertise).await {
                Err(error) if error.kind() == io::ErrorKind::AddrInUse && tries < 20 => tries += 1,
                outcome => return outcome,
            }
        }
    }

    async fn start_on(trust: Arc<Trust>, bind: IpAddr, port: u16, advertise: IpAddr) -> io::Result<Self> {
        let https = std::net::TcpListener::bind(SocketAddr::new(bind, port)).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "the relay could not listen on TCP {}: {error}",
                    SocketAddr::new(bind, port)
                ),
            )
        })?;
        https.set_nonblocking(true)?;
        let port = https.local_addr()?.port();
        let probes = std::net::TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))?;
        probes.set_nonblocking(true)?;

        let url: RelayUrl = format!("https://{}:{port}", host(advertise))
            .parse()
            .map_err(io::Error::other)?;
        let mut urls = vec![url.clone()];
        let local: RelayUrl = format!("https://127.0.0.1:{port}")
            .parse()
            .map_err(io::Error::other)?;
        if local != url {
            urls.push(local);
        }

        let tls = ftll_link::iroh::relay_server_tls(trust.iroh_secret())?;
        let mut relay = RelayConfig::from_http_listener(probes)?;
        relay.tls = Some(TlsConfig::from_https_listener(
            https,
            CertConfig::Manual { server_config: tls },
        )?);
        relay.access = Arc::new(Devices(trust));
        relay.relay_urls = Some(RelayUrls::new(urls).map_err(io::Error::other)?);
        let mut config = ServerConfig::default();
        config.relay = Some(relay);
        config.quic = Some(QuicConfig::new(SocketAddr::new(bind, port)));
        let server = Server::spawn(config).await.map_err(|error| match error {
            // The one socket the server binds itself: QUIC address discovery's UDP port. Its
            // `AddrInUse` stays one, so [`Relay::start`] tries another port.
            SpawnError::QuicSpawn { .. } => {
                let kind = io_kind(&error).unwrap_or(io::ErrorKind::Other);
                io::Error::new(
                    kind,
                    format!(
                        "the relay could not listen on UDP {}: {}",
                        SocketAddr::new(bind, port),
                        chain(&error)
                    ),
                )
            }
            error => io::Error::other(format!("starting the relay: {}", chain(&error))),
        })?;
        tracing::info!(%url, "relay listening");
        Ok(Self { server, url })
    }

    /// The URL devices dial: `https://<address>:<port>`.
    pub fn url(&self) -> &RelayUrl {
        &self.url
    }

    /// Where HTTPS listens.
    pub fn https_addr(&self) -> Option<SocketAddr> {
        self.server.https_addr()
    }

    /// Where QUIC address discovery listens.
    pub fn quic_addr(&self) -> Option<SocketAddr> {
        self.server.quic_addr()
    }
}
