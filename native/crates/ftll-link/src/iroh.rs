//! Links over iroh: QUIC, dialed by the other side's public key, direct or through a relay.
//!
//! A machine's identity on iroh is an Ed25519 key; its public half is its [`EndpointId`], and
//! QUIC's TLS 1.3 handshake proves the other side holds the key it was dialed by. So a dialer that
//! knows the commander's id can't reach anyone else, and nothing on the wire is readable to a
//! relay or the network in between.
//!
//! - One QUIC connection per link, on [`ALPN`] `ftll/1`. The dialer's first stream is the control
//!   stream and carries the link's frames as on any transport; each lane is a stream of its own
//!   through the [`Mux`], so lanes never block control frames or each other.
//! - [`Relay`] picks the relay: the commander's own (the default; no third party), n0's public
//!   relays and DNS (an explicit opt-in), a relay the user runs, or none (LAN only, by mDNS).
//! - The commander's relay serves TLS with the commander's own key ([`relay_server_tls`]), and
//!   dialers accept only that key ([`KeyPinned`]), so the endpoint id pins the relay too.
//! - A [`Gate`] on the accepting side refuses keys (revoked devices) right after the QUIC
//!   handshake, before any stream is read; the dialer learns why as a [`Refusal`].

use std::fmt;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::str::FromStr;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

pub use ::iroh::dns::DnsResolver;
pub use ::iroh::endpoint::Connection;
use ::iroh::endpoint::{
    AfterHandshakeOutcome, ConnectionError, EndpointHooks, RecvStream, SendStream, Side, VarInt, presets,
};
use ::iroh::tls::CaTlsConfig;
pub use ::iroh::{Endpoint, EndpointAddr, EndpointId, RelayUrl, SecretKey, TransportAddr, Watcher};
use ::iroh::{RelayConfig, RelayMap, RelayMode};
use ftll_protocol::link::{Refusal, RefusalCode};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use tokio::io::{AsyncRead, ReadBuf};

use crate::transport::{BoxFuture, BoxRead, BoxWrite, Dialer, Mux, Route, Stream};

/// The ALPN every FTLL link speaks over iroh.
pub const ALPN: &[u8] = b"ftll/1";

/// The QUIC close code for a connection a [`Gate`] refused. The reason is the [`Refusal`] as
/// JSON.
pub const REFUSED: u32 = 0x4654_0001;

/// The control stream outranks lane streams when the connection's sending is the bottleneck.
const CONTROL_PRIORITY: i32 = 16;

/// The longest close reason sent with a refusal.
const MAX_REASON: usize = 900;

/// How long a link has to open its control stream after connecting.
const OPENING: Duration = Duration::from_secs(10);

/// The service name FTLL endpoints announce on the LAN, so they find each other and nothing else.
pub const MDNS_SERVICE: &str = "ftll";

/// Which relay an endpoint uses to start connections and to fall back on when no direct path
/// works. Relays see only ciphertext.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Relay {
    /// The commander's embedded relay at `url`, whose TLS key is the commander's own key
    /// `owner`. No third party is involved: no n0 relay and no n0 DNS.
    Commander { url: RelayUrl, owner: EndpointId },
    /// n0's public relays and their DNS lookup (`iroh.link`): free, rate-limited, meant for hobby
    /// use. For a commander nothing outside its network can reach.
    N0,
    /// A relay the user runs elsewhere, with a certificate from a public authority.
    Url(RelayUrl),
    /// No relay: direct paths only, with peers found on the LAN by mDNS.
    Off,
}

/// What `--relay` takes, before the commander's own relay URL is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayChoice {
    /// The default: the commander's own relay when other machines can reach it, n0's otherwise.
    Auto,
    Commander,
    N0,
    Url(RelayUrl),
    Off,
}

impl RelayChoice {
    pub fn name(&self) -> String {
        match self {
            RelayChoice::Auto => "auto".into(),
            RelayChoice::Commander => "commander".into(),
            RelayChoice::N0 => "n0".into(),
            RelayChoice::Url(url) => url.to_string(),
            RelayChoice::Off => "off".into(),
        }
    }
}

impl FromStr for RelayChoice {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        match text {
            "auto" => Ok(RelayChoice::Auto),
            "commander" => Ok(RelayChoice::Commander),
            "n0" => Ok(RelayChoice::N0),
            "off" | "none" => Ok(RelayChoice::Off),
            url if url.starts_with("https://") || url.starts_with("http://") => url
                .parse::<RelayUrl>()
                .map(RelayChoice::Url)
                .map_err(|error| format!("{url:?} is not a relay URL: {error}")),
            other => Err(format!(
                "--relay takes auto, commander, n0, off or a relay's https:// URL, not {other:?}"
            )),
        }
    }
}

impl fmt::Display for RelayChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}

/// What to say about n0's relays wherever a person picks them.
pub const N0_LIMITS: &str = "n0's public relays and DNS are free, rate-limited and meant for hobby use; \
     traffic stays end-to-end encrypted, but n0 sees which keys talk to which";

/// Decides, right after the QUIC handshake, whether to take a connection from a key.
pub trait Gate: Send + Sync + 'static {
    /// `Err` closes the connection with [`REFUSED`] and the refusal, before any stream is read.
    fn check(&self, remote: &EndpointId) -> Result<(), Refusal>;
}

/// How to set up an endpoint.
pub struct Options {
    pub secret: SecretKey,
    pub relay: Relay,
    /// Where to bind UDP; the OS picks when `None`.
    pub bind: Option<SocketAddr>,
    /// Announce and find FTLL endpoints on the LAN by mDNS.
    pub mdns: bool,
    /// Take incoming `ftll/1` connections.
    pub accept: bool,
    /// Refuses keys on incoming connections.
    pub gate: Option<Arc<dyn Gate>>,
    /// Test hook: with `false` the endpoint has no UDP paths of its own, so every byte goes
    /// through the relay.
    pub direct: bool,
    /// Test hook: resolve names with this instead of the system's resolver.
    pub dns: Option<::iroh::dns::DnsResolver>,
    /// Sent to the commander's relay, which carries only its own devices: a device about to pair
    /// presents its pairing code's hash here.
    pub relay_token: Option<String>,
    /// Test hook: [`Relay::N0`] uses this relay (plain HTTP) instead of n0's, and no n0 DNS, so
    /// tests never touch the internet. `FTLL_N0_RELAY` sets it too.
    pub n0_standin: Option<RelayUrl>,
    /// The commander's key, when this endpoint talks to its relay: its relay's TLS is pinned to
    /// that key, and every other relay's checked against public roots.
    pub commander: Option<EndpointId>,
}

/// `FTLL_N0_RELAY`: a relay standing in for n0's, for tests and offline development.
pub fn n0_standin_from_env() -> Option<RelayUrl> {
    std::env::var("FTLL_N0_RELAY").ok()?.parse().ok()
}

impl Options {
    pub fn new(secret: SecretKey, relay: Relay) -> Self {
        Self {
            secret,
            relay,
            bind: None,
            mdns: true,
            accept: false,
            gate: None,
            direct: true,
            dns: None,
            relay_token: None,
            n0_standin: n0_standin_from_env(),
            commander: None,
        }
    }
}

impl fmt::Debug for Options {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Options")
            .field("id", &self.secret.public())
            .field("relay", &self.relay)
            .field("bind", &self.bind)
            .field("mdns", &self.mdns)
            .field("accept", &self.accept)
            .field("direct", &self.direct)
            .finish_non_exhaustive()
    }
}

/// The relay map for the commander's relay at `url`, with QUIC address discovery on the same
/// port as HTTPS.
fn relay_map(url: &RelayUrl, token: Option<String>) -> RelayMap {
    let port = url.port_or_known_default().unwrap_or(443);
    let mut config = RelayConfig::new(url.clone(), Some(iroh_relay_quic(port)));
    if let Some(token) = token {
        config = config.with_auth_token(token);
    }
    RelayMap::from_iter([config])
}

fn iroh_relay_quic(port: u16) -> iroh_relay::RelayQuicConfig {
    iroh_relay::RelayQuicConfig::new(port)
}

/// Binds an endpoint as `options` say.
pub async fn bind(options: Options) -> io::Result<Endpoint> {
    let mut builder = Endpoint::builder(presets::Minimal).secret_key(options.secret);
    let owner = match &options.relay {
        Relay::Commander { owner, .. } => Some(*owner),
        _ => options.commander,
    };
    if let Some(owner) = owner {
        builder = builder.ca_tls_config(CaTlsConfig::custom_server_cert_verifier(Arc::new(
            move |provider| {
                let public = CaTlsConfig::embedded().server_cert_verifier(provider.clone())?;
                Ok(Arc::new(KeyPinned::new(owner, provider).or(public)) as Arc<dyn ServerCertVerifier>)
            },
        )));
    }
    match &options.relay {
        Relay::Commander { url, .. } => {
            builder = builder.relay_mode(RelayMode::Custom(relay_map(url, options.relay_token.clone())));
        }
        Relay::N0 => match &options.n0_standin {
            Some(url) => {
                builder = builder.relay_mode(RelayMode::Custom(RelayMap::from_iter([RelayConfig::new(
                    url.clone(),
                    None,
                )])))
            }
            None => builder = builder.preset(presets::N0),
        },
        Relay::Url(url) => builder = builder.relay_mode(RelayMode::Custom(RelayMap::from(url.clone()))),
        Relay::Off => builder = builder.relay_mode(RelayMode::Disabled),
    }
    if options.mdns {
        builder = builder.address_lookup(
            iroh_mdns_address_lookup::MdnsAddressLookup::builder().service_name(MDNS_SERVICE),
        );
    }
    if options.accept {
        builder = builder.alpns(vec![ALPN.to_vec()]);
    }
    if let Some(gate) = options.gate {
        builder = builder.hooks(GateHook(gate));
    }
    if let Some(dns) = options.dns {
        builder = builder.dns_resolver(dns);
    }
    if let Some(addr) = options.bind {
        builder = builder
            .clear_ip_transports()
            .bind_addr(addr)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.to_string()))?;
    }
    if !options.direct {
        builder = builder.clear_ip_transports();
    }
    builder
        .bind()
        .await
        .map_err(|error| io::Error::other(format!("starting the iroh endpoint: {error}")))
}

#[derive(Clone)]
struct GateHook(Arc<dyn Gate>);

impl fmt::Debug for GateHook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GateHook")
    }
}

impl EndpointHooks for GateHook {
    async fn after_handshake<'a>(&'a self, conn: &'a Connection) -> AfterHandshakeOutcome {
        if conn.side() != Side::Server || conn.alpn() != ALPN {
            return AfterHandshakeOutcome::accept();
        }
        match self.0.check(&conn.remote_id()) {
            Ok(()) => AfterHandshakeOutcome::accept(),
            Err(refusal) => {
                tracing::info!(remote = %conn.remote_id().fmt_short(), reason = %refusal.reason, "refused a key");
                AfterHandshakeOutcome::Reject {
                    error_code: VarInt::from_u32(REFUSED),
                    reason: refusal_reason(&refusal),
                }
            }
        }
    }
}

fn refusal_reason(refusal: &Refusal) -> Vec<u8> {
    let mut refusal = refusal.clone();
    loop {
        let bytes = serde_json::to_vec(&refusal).unwrap_or_default();
        if bytes.len() <= MAX_REASON || refusal.reason.is_empty() {
            return bytes;
        }
        let keep = refusal.reason.len() / 2;
        let cut = (0..=keep)
            .rev()
            .find(|index| refusal.reason.is_char_boundary(*index))
            .unwrap_or(0);
        refusal.reason.truncate(cut);
    }
}

/// The refusal a connection closed with, if a [`Gate`] closed it.
pub fn refusal_of(error: &ConnectionError) -> Option<Refusal> {
    match error {
        ConnectionError::ApplicationClosed(close) if close.error_code == VarInt::from_u32(REFUSED) => {
            Some(serde_json::from_slice(&close.reason).unwrap_or_else(|_| {
                Refusal::new(
                    RefusalCode::Auth,
                    String::from_utf8_lossy(&close.reason).into_owned(),
                )
            }))
        }
        _ => None,
    }
}

/// An I/O error that carries the other side's refusal, so the handshake reports it as one.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{0}")]
pub struct Refused(pub Refusal);

/// The refusal inside `error`, if the other side refused this key.
pub fn refused(error: &io::Error) -> Option<Refusal> {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Refused>())
        .map(|refused| refused.0.clone())
}

fn io_error(conn: &Connection, error: impl fmt::Display) -> io::Error {
    match conn.close_reason().as_ref().and_then(refusal_of) {
        Some(refusal) => io::Error::new(io::ErrorKind::PermissionDenied, Refused(refusal)),
        None => io::Error::other(error.to_string()),
    }
}

/// The receive half of a stream; reports a refused connection as [`Refused`].
struct Recv {
    inner: RecvStream,
    conn: Connection,
}

impl AsyncRead for Recv {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match AsyncRead::poll_read(Pin::new(&mut self.inner), cx, buf) {
            Poll::Ready(Err(error)) => Poll::Ready(Err(io_error(&self.conn, error))),
            other => other,
        }
    }
}

/// The send half of a stream; reports a refused connection as [`Refused`].
struct Sender {
    inner: SendStream,
    conn: Connection,
}

impl tokio::io::AsyncWrite for Sender {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<io::Result<usize>> {
        match tokio::io::AsyncWrite::poll_write(Pin::new(&mut self.inner), cx, data) {
            Poll::Ready(Err(error)) => Poll::Ready(Err(io_error(&self.conn, error))),
            other => other,
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match tokio::io::AsyncWrite::poll_flush(Pin::new(&mut self.inner), cx) {
            Poll::Ready(Err(error)) => Poll::Ready(Err(io_error(&self.conn, error))),
            other => other,
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        tokio::io::AsyncWrite::poll_shutdown(Pin::new(&mut self.inner), cx)
    }
}

/// A connection's streams, for lanes, and what its path watcher saw.
struct Quic {
    conn: Connection,
    relayed: Arc<std::sync::Mutex<Option<std::time::Instant>>>,
}

impl Mux for Quic {
    fn open(&self) -> BoxFuture<'_, io::Result<(BoxRead, BoxWrite)>> {
        Box::pin(async move {
            let (send, recv) = self
                .conn
                .open_bi()
                .await
                .map_err(|error| io_error(&self.conn, error))?;
            Ok(halves(&self.conn, send, recv))
        })
    }

    fn accept(&self) -> BoxFuture<'_, Option<(BoxRead, BoxWrite)>> {
        Box::pin(async move {
            let (send, recv) = self.conn.accept_bi().await.ok()?;
            Some(halves(&self.conn, send, recv))
        })
    }

    fn route(&self) -> Option<Route> {
        route_of(&self.conn)
    }

    fn rtt(&self) -> Option<Duration> {
        let paths = self.conn.paths();
        let selected = paths.iter().find(|path| path.is_selected())?;
        Some(selected.rtt())
    }

    fn route_info(&self) -> Option<crate::transport::RouteInfo> {
        let route = route_of(&self.conn)?;
        let relay = relay_of(&self.conn);
        let since = *self.relayed.lock().expect("relayed lock");
        Some(crate::transport::RouteInfo {
            route,
            relay,
            relayed_for: since
                .filter(|_| route == Route::Relayed)
                .map(|since| since.elapsed()),
        })
    }
}

/// Notes when a connection's selected path became relayed, checking once a second until it
/// closes, so `ftll doctor` can tell a link stuck on a relay from one passing through.
fn watch_paths(conn: &Connection) -> Arc<std::sync::Mutex<Option<std::time::Instant>>> {
    let relayed = Arc::new(std::sync::Mutex::new(None));
    let weak = conn.weak_handle();
    let seen = relayed.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            let Some(conn) = weak.upgrade() else { return };
            if conn.close_reason().is_some() {
                return;
            }
            let route = route_of(&conn);
            let mut since = seen.lock().expect("relayed lock");
            match route {
                Some(Route::Relayed) => {
                    since.get_or_insert_with(std::time::Instant::now);
                }
                _ => *since = None,
            }
        }
    });
    relayed
}

/// The relay URL a connection's selected path goes through, if it is relayed.
pub fn relay_of(conn: &Connection) -> Option<String> {
    let paths = conn.paths();
    let selected = paths.iter().find(|path| path.is_selected())?;
    match selected.remote_addr() {
        TransportAddr::Relay(url) => Some(url.to_string()),
        _ => None,
    }
}

fn halves(conn: &Connection, send: SendStream, recv: RecvStream) -> (BoxRead, BoxWrite) {
    (
        Box::new(Recv {
            inner: recv,
            conn: conn.clone(),
        }),
        Box::new(Sender {
            inner: send,
            conn: conn.clone(),
        }),
    )
}

/// Closes the connection once the link is done with it, after giving the other side a moment to
/// read a goodbye. Holds the dialing endpoint, which must outlive its connections.
struct Closer {
    conn: Option<Connection>,
    _endpoint: Option<Endpoint>,
}

impl Drop for Closer {
    fn drop(&mut self) {
        let Some(conn) = self.conn.take() else { return };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn(async move {
                    let _ = tokio::time::timeout(Duration::from_secs(2), conn.closed()).await;
                    conn.close(VarInt::from_u32(0), b"link closed");
                });
            }
            Err(_) => conn.close(VarInt::from_u32(0), b"link closed"),
        }
    }
}

/// A link [`Stream`] over `conn`: its control stream, with the connection as the lanes' mux.
fn stream_of(conn: Connection, send: SendStream, recv: RecvStream, endpoint: Option<Endpoint>) -> Stream {
    let _ = send.set_priority(CONTROL_PRIORITY);
    let peer = format!("iroh:{}", conn.remote_id().fmt_short());
    let (reader, writer) = halves(&conn, send, recv);
    let mux: Arc<dyn Mux> = Arc::new(Quic {
        conn: conn.clone(),
        relayed: watch_paths(&conn),
    });
    Stream::new(reader, writer, peer)
        .with_mux(mux)
        .keep_alive(Closer {
            conn: Some(conn),
            _endpoint: endpoint,
        })
}

/// Dials an endpoint by id, at the addresses and relay `target` carries (or that address lookup
/// finds), over `endpoint`. Reconnecting dials again through the same endpoint, which follows the
/// other side across network changes.
#[derive(Clone)]
pub struct IrohDialer {
    pub endpoint: Endpoint,
    pub target: EndpointAddr,
}

impl fmt::Debug for IrohDialer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IrohDialer")
            .field("target", &self.target.id.fmt_short().to_string())
            .finish_non_exhaustive()
    }
}

impl IrohDialer {
    pub fn new(endpoint: Endpoint, target: EndpointAddr) -> Self {
        Self { endpoint, target }
    }
}

impl Dialer for IrohDialer {
    async fn dial(&self) -> io::Result<Stream> {
        let conn = self
            .endpoint
            .connect(self.target.clone(), ALPN)
            .await
            .map_err(|error| io::Error::new(io::ErrorKind::ConnectionRefused, error.to_string()))?;
        let (send, recv) = conn.open_bi().await.map_err(|error| io_error(&conn, error))?;
        Ok(stream_of(conn, send, recv, Some(self.endpoint.clone())))
    }

    fn describe(&self) -> String {
        format!("iroh:{}", self.target.id.fmt_short())
    }
}

/// An incoming connection's link stream and who dialed. Waits up to ten seconds for the dialer
/// to open its control stream.
pub async fn accept(incoming: ::iroh::endpoint::Incoming) -> io::Result<(Stream, EndpointId)> {
    let accepting = incoming
        .accept()
        .map_err(|error| io::Error::other(error.to_string()))?;
    let conn = tokio::time::timeout(OPENING, accepting)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "the QUIC handshake took too long"))?
        .map_err(|error| io::Error::other(error.to_string()))?;
    let remote = conn.remote_id();
    let (send, recv) = tokio::time::timeout(OPENING, conn.accept_bi())
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "the dialer opened no stream"))?
        .map_err(|error| io::Error::other(error.to_string()))?;
    Ok((stream_of(conn, send, recv, None), remote))
}

/// Whether an address is on this network: private, link-local, loopback or unique-local.
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        IpAddr::V6(ip) => {
            ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00 || (ip.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// The path `conn` sends on now: direct, on the LAN, or relayed.
pub fn route_of(conn: &Connection) -> Option<Route> {
    let paths = conn.paths();
    let selected = paths.iter().find(|path| path.is_selected())?;
    match selected.remote_addr() {
        TransportAddr::Relay(_) => Some(Route::Relayed),
        TransportAddr::Ip(addr) if is_local(addr.ip()) => Some(Route::Lan),
        TransportAddr::Ip(_) => Some(Route::Direct),
        _ => None,
    }
}

/// Where to reach an endpoint: its id, a relay, and direct addresses.
pub fn endpoint_addr(id: EndpointId, relay: Option<RelayUrl>, addrs: &[SocketAddr]) -> EndpointAddr {
    EndpointAddr::from_parts(
        id,
        relay
            .into_iter()
            .map(TransportAddr::Relay)
            .chain(addrs.iter().copied().map(TransportAddr::Ip)),
    )
}

/// A secret key as text, for a keychain or a 0600 file.
pub fn secret_text(secret: &SecretKey) -> String {
    crate::pairing::base32::encode(&secret.to_bytes())
}

/// Reads [`secret_text`].
pub fn parse_secret(text: &str) -> Option<SecretKey> {
    let bytes: [u8; 32] = crate::pairing::base32::decode(text.trim())?.try_into().ok()?;
    Some(SecretKey::from_bytes(&bytes))
}

/// Reads an endpoint id: 64 hex characters, as iroh prints them.
pub fn parse_id(text: &str) -> Option<EndpointId> {
    let text = text.trim();
    if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    text.to_ascii_lowercase().parse().ok()
}

/// Reads the secret key in the file at `path`, or makes one there (mode 0600).
pub fn load_or_create_secret(path: &std::path::Path) -> io::Result<SecretKey> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            if let Some(secret) = parse_secret(&text) {
                return Ok(secret);
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "{} is damaged; it holds this machine's iroh key, so move it aside only if you mean to \
                     pair every device again",
                    path.display()
                ),
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let secret = SecretKey::generate();
    crate::tls::write_private(path, secret_text(&secret).as_bytes())?;
    Ok(secret)
}

/// A TLS server config whose certificate carries `secret`'s own Ed25519 key, for the commander's
/// relay: dialers who know the commander's id pin it with [`KeyPinned`] and need nothing else.
pub fn relay_server_tls(secret: &SecretKey) -> io::Result<rustls::ServerConfig> {
    // PKCS#8 v1 for an Ed25519 seed (RFC 8410): a fixed prefix, then the 32 bytes.
    const PREFIX: [u8; 16] = [
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
    ];
    let mut pkcs8 = PREFIX.to_vec();
    pkcs8.extend_from_slice(&secret.to_bytes());
    let der = PrivatePkcs8KeyDer::from(pkcs8);
    let key =
        rcgen::KeyPair::from_pkcs8_der_and_sign_algo(&der, &rcgen::PKCS_ED25519).map_err(io::Error::other)?;
    let params = rcgen::CertificateParams::new(vec!["ftll-relay".to_owned()]).map_err(io::Error::other)?;
    let certificate = params.self_signed(&key).map_err(io::Error::other)?;
    let mut config = rustls::ServerConfig::builder_with_provider(::iroh::tls::default_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(io::Error::other)?
        .with_no_client_auth()
        .with_single_cert(
            vec![certificate.der().clone()],
            PrivateKeyDer::Pkcs8(der.clone_key()),
        )
        .map_err(io::Error::other)?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

/// Accepts a relay's TLS when its certificate carries `owner`'s Ed25519 key and its handshake is
/// signed by that key: the commander's own relay, whatever address it's reached on. Any other
/// certificate goes to `public` (n0's relays, a relay the user runs), or is refused without one.
#[derive(Debug)]
pub struct KeyPinned {
    owner: EndpointId,
    provider: Arc<rustls::crypto::CryptoProvider>,
    public: Option<Arc<dyn ServerCertVerifier>>,
}

impl KeyPinned {
    pub fn new(owner: EndpointId, provider: Arc<rustls::crypto::CryptoProvider>) -> Self {
        Self {
            owner,
            provider,
            public: None,
        }
    }

    /// Checks certificates that don't carry the commander's key with `public`.
    pub fn or(mut self, public: Arc<dyn ServerCertVerifier>) -> Self {
        self.public = Some(public);
        self
    }

    /// Whether `cert` holds the owner's key as its subject public key: an Ed25519 SPKI is a fixed
    /// 12-byte prefix and the 32-byte key.
    fn carries_owner(&self, cert: &CertificateDer<'_>) -> bool {
        const SPKI: [u8; 12] = [
            0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
        ];
        let mut wanted = SPKI.to_vec();
        wanted.extend_from_slice(self.owner.as_bytes());
        cert.as_ref()
            .windows(wanted.len())
            .any(|window| window == wanted.as_slice())
    }

    fn public(&self) -> Result<&Arc<dyn ServerCertVerifier>, rustls::Error> {
        self.public.as_ref().ok_or_else(|| {
            rustls::Error::General(format!(
                "this relay is not the commander {}: its key differs",
                self.owner.fmt_short()
            ))
        })
    }
}

impl ServerCertVerifier for KeyPinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if self.carries_owner(end_entity) {
            // Not proof by itself: the handshake signature, checked against the pinned key in
            // `verify_tls13_signature`, is.
            return Ok(ServerCertVerified::assertion());
        }
        self.public()?
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        if self.carries_owner(cert) {
            return Err(rustls::Error::General(
                "the commander's relay speaks TLS 1.3 only".into(),
            ));
        }
        self.public()?.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        if !self.carries_owner(cert) {
            return self.public()?.verify_tls13_signature(message, cert, dss);
        }
        if dss.scheme != SignatureScheme::ED25519 {
            return Err(rustls::Error::General(
                "the relay did not sign with the commander's Ed25519 key".into(),
            ));
        }
        let signature: [u8; 64] = dss
            .signature()
            .try_into()
            .map_err(|_| rustls::Error::General("a malformed Ed25519 signature".into()))?;
        self.owner
            .verify(message, &::iroh::Signature::from_bytes(&signature))
            .map(|()| HandshakeSignatureValid::assertion())
            .map_err(|_| {
                rustls::Error::General(format!(
                    "this relay is not the commander {}: its key differs",
                    self.owner.fmt_short()
                ))
            })
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        let mut schemes = match &self.public {
            Some(public) => public.supported_verify_schemes(),
            None => self
                .provider
                .signature_verification_algorithms
                .supported_schemes(),
        };
        if !schemes.contains(&SignatureScheme::ED25519) {
            schemes.push(SignatureScheme::ED25519);
        }
        schemes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_choices_parse() {
        assert_eq!("commander".parse::<RelayChoice>(), Ok(RelayChoice::Commander));
        assert_eq!("n0".parse::<RelayChoice>(), Ok(RelayChoice::N0));
        assert_eq!("off".parse::<RelayChoice>(), Ok(RelayChoice::Off));
        assert!(matches!(
            "https://relay.example.com".parse::<RelayChoice>(),
            Ok(RelayChoice::Url(_))
        ));
        assert!(
            "somewhere"
                .parse::<RelayChoice>()
                .unwrap_err()
                .contains("auto, commander, n0, off")
        );
        assert_eq!("auto".parse::<RelayChoice>(), Ok(RelayChoice::Auto));
    }

    #[test]
    fn secrets_and_ids_round_trip() {
        let secret = SecretKey::generate();
        let text = secret_text(&secret);
        assert_eq!(parse_secret(&text).unwrap().public(), secret.public());
        assert!(parse_secret("nope").is_none());
        let id = secret.public();
        assert_eq!(parse_id(&id.to_string()), Some(id));
        assert_eq!(parse_id(&id.to_string().to_uppercase()), Some(id));
        assert!(parse_id("abc").is_none());
    }

    #[test]
    fn local_addresses_are_local() {
        for ip in [
            "192.168.1.4",
            "10.0.0.1",
            "172.16.3.3",
            "127.0.0.1",
            "169.254.1.1",
            "fd00::1",
            "fe80::1",
            "::1",
        ] {
            assert!(is_local(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "100.100.1.1", "2001:db8::1"] {
            assert!(!is_local(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn long_refusals_fit_a_close_frame() {
        let refusal = Refusal::new(RefusalCode::Auth, "é".repeat(4000));
        let bytes = refusal_reason(&refusal);
        assert!(bytes.len() <= MAX_REASON);
        let back: Refusal = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(back.code, RefusalCode::Auth);
    }
}
