//! Reaching the commander from `ftll loadout` and `ftll secret`.
//!
//! 1. **This machine's commander**: loopback with its local token, read from its data folder
//!    (`--data-dir`, default `~/.ftll/commander`) on `--port` (default 7420).
//! 2. **A commander this machine paired with as a client** (`ftll join --role client`): TLS
//!    pinned to its certificate, with the device token from the keychain. Changing config needs
//!    the device to have the `admin` scope.
//!
//! Requests and replies, and blobs on lanes, go over one link per command.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use ftll_keychain::Keychain;
use ftll_link::pairing::{self, Joined};
use ftll_link::tls::TlsDialer;
use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Dialer, Link, LinkConfig, LinkError, Payload};
use ftll_protocol::config;
use ftll_protocol::lane::{BlobId, LaneKind, MAX_BLOB};
use ftll_protocol::link::Role;
use ftll_protocol::machine::Credential;
use ftll_protocol::{ClientRequest, Command, Reply, Request, RequestId};
use sha2::{Digest, Sha256};

use super::Failure;

const SOFTWARE: &str = concat!("ftll ", env!("CARGO_PKG_VERSION"));
const CONNECT: Duration = Duration::from_secs(10);
/// How long one command may take.
const WAIT: Duration = Duration::from_secs(60);

/// Where the commander is.
#[derive(Debug, Clone)]
pub struct Target {
    pub port: u16,
    /// The commander's data folder, for its local token.
    pub data_dir: PathBuf,
    /// A paired client's folder (`~/.ftll/client`), tried when there is no local commander.
    pub client_dir: Option<PathBuf>,
}

impl Target {
    pub fn defaults() -> Result<Self, Failure> {
        let port = match std::env::var("FTLL_PORT") {
            Ok(port) => port
                .parse()
                .map_err(|_| Failure::Usage("FTLL_PORT needs a number".into()))?,
            Err(_) => ftll_commander::DEFAULT_PORT,
        };
        let data_dir =
            ftll_commander::config::default_data_dir().map_err(|error| Failure::failed(error.to_string()))?;
        let client_dir = ftll_satellite::config::default_data_dir()
            .ok()
            .map(|root| root.join("client"));
        Ok(Self {
            port,
            data_dir,
            client_dir,
        })
    }

    /// Takes `--port` and `--data-dir` out of `args`, if this is one of them.
    pub fn take(&mut self, arg: &str, args: &mut impl Iterator<Item = String>) -> Result<bool, Failure> {
        match arg {
            "--port" => {
                self.port = args
                    .next()
                    .and_then(|port| port.parse().ok())
                    .ok_or_else(|| Failure::Usage("--port needs a number".into()))?;
                Ok(true)
            }
            "--data-dir" => {
                self.data_dir = args
                    .next()
                    .ok_or_else(|| Failure::Usage("--data-dir needs the commander's data folder".into()))?
                    .into();
                // An explicit commander folder means that commander, not a paired one.
                self.client_dir = None;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Links to the commander.
    pub async fn link(&self, name: &str) -> Result<Link, Failure> {
        let path = self.data_dir.join(pairing::LOCAL_TOKEN);
        let local = pairing::read_local_token(&path)
            .map_err(|error| Failure::failed(format!("could not read {}: {error}", path.display())))?;
        let mut config = LinkConfig::new(Role::Client, name);
        config.software = Some(SOFTWARE.into());
        config.handshake_timeout = CONNECT;
        let (stream, describe) = match local {
            Some(token) => {
                let addr = SocketAddr::from(([127, 0, 0, 1], self.port));
                config.auth = Some(Credential::Local(token).to_auth());
                let stream = tokio::time::timeout(CONNECT, TcpDialer::new(addr.to_string()).dial())
                    .await
                    .map_err(|_| Failure::failed(format!("the commander on {addr} didn't answer")))?
                    .map_err(|_| {
                        Failure::failed(format!(
                            "no commander is answering on {addr}. Start one with `ftll up`, or pass --port"
                        ))
                    })?;
                (stream, addr.to_string())
            }
            None => {
                let joined = self.client_dir.as_ref().and_then(|dir| {
                    Joined::load(dir)
                        .ok()
                        .flatten()
                        .map(|joined| (dir.clone(), joined))
                });
                let Some((dir, joined)) = joined.filter(|(_, joined)| joined.role == Role::Client) else {
                    return Err(Failure::failed(format!(
                        "no commander has run in {} (there is no local.token), and this machine isn't paired with \
                         one as a client. Start one with `ftll up`, pass --data-dir with its data folder, or pair \
                         with `ftll join <link> --role client`",
                        self.data_dir.display()
                    )));
                };
                let pin = joined.pin().ok_or_else(|| {
                    Failure::failed("the commander fingerprint this machine pinned is damaged")
                })?;
                let keychain = Keychain::open(&dir);
                let account = joined.account();
                let token = tokio::task::spawn_blocking(move || keychain.get(&account))
                    .await
                    .map_err(|error| Failure::failed(error.to_string()))?
                    .map_err(|error| Failure::failed(format!("reading the device token: {error}")))?
                    .ok_or_else(|| Failure::failed("this machine's device token is missing; join again"))?;
                config.auth = Some(Credential::Token(token).to_auth());
                let dialer = TlsDialer::new(
                    TcpDialer::new(joined.commander.clone()),
                    ftll_link::tls::Pin::Exact(pin),
                );
                let stream = tokio::time::timeout(CONNECT, dialer.dial())
                    .await
                    .map_err(|_| {
                        Failure::failed(format!("the commander at {} didn't answer", joined.commander))
                    })?
                    .map_err(|error| Failure::failed(format!("reaching {}: {error}", joined.commander)))?;
                (stream, joined.commander.clone())
            }
        };
        let (link, incoming, _) = Link::dial(stream, config)
            .await
            .map_err(|error| Failure::failed(format!("the commander at {describe} refused this: {error}")))?;
        // Nothing arrives unasked on this link.
        tokio::spawn(async move {
            let mut incoming = incoming;
            while incoming.next().await.is_some() {}
        });
        Ok(link)
    }
}

pub fn request_id() -> RequestId {
    RequestId(format!(
        "cli_{}",
        pairing::base32::encode(&pairing::random::<10>())
    ))
}

fn failure(error: LinkError) -> Failure {
    match error {
        LinkError::Remote(error) => Failure::failed(error.message),
        other => Failure::failed(format!("the commander didn't answer: {other}")),
    }
}

/// Sends any command and returns its reply, waiting up to `wait` (`ftll mcp`, whose tests and
/// registrations start servers).
pub async fn command(link: &Link, command: Command, wait: std::time::Duration) -> Result<Reply, Failure> {
    let request = ClientRequest::new(request_id(), Request::Command(command));
    link.request_within::<_, Reply>(&request, wait)
        .await
        .map_err(failure)
}

/// Sends one config command and returns its reply.
pub async fn call(link: &Link, command: config::Command) -> Result<config::Reply, Failure> {
    let request = ClientRequest::new(request_id(), Request::Command(Command::Config(command)));
    match link
        .request_within::<_, Reply>(&request, WAIT)
        .await
        .map_err(failure)?
    {
        Reply::Config(reply) => Ok(reply),
        other => Err(Failure::failed(format!("the commander answered {other:?}"))),
    }
}

pub fn blob_id(bytes: &[u8]) -> BlobId {
    let digest = Sha256::digest(bytes);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    BlobId::parse(&hex).expect("a sha-256 digest")
}

/// Stores `bytes` on the commander as a blob; returns its id.
pub async fn put_blob(link: &Link, bytes: Vec<u8>) -> Result<BlobId, Failure> {
    let blob = blob_id(&bytes);
    let size = bytes.len() as u64;
    let (ticket, pending) = link.open_lane(LaneKind::Blob, Some(size)).map_err(failure)?;
    let body = Request::BlobPut {
        blob: blob.clone(),
        size,
        ticket,
    };
    let payload = Payload::json(&ClientRequest::new(request_id(), body)).map_err(failure)?;
    let reply = link
        .start_request(payload, WAIT + Duration::from_secs(size / 1_000_000))
        .map_err(failure)?;
    let send = async {
        let lane = pending.accepted().await?;
        let (mut tx, mut rx) = lane.split();
        tx.send(&bytes).await?;
        tx.finish()?;
        while rx.recv().await?.is_some() {}
        Ok::<(), LinkError>(())
    };
    // The reply decides: the commander may answer without reading (it has the blob already).
    tokio::select! {
        replied = reply.reply() => replied.map(|_| blob).map_err(failure),
        _ = async {
            let _ = send.await;
            std::future::pending::<()>().await
        } => unreachable!(),
    }
}

/// Reads a blob from the commander.
pub async fn get_blob(link: &Link, blob: &BlobId) -> Result<Vec<u8>, Failure> {
    let request = ClientRequest::new(request_id(), Request::BlobGet { blob: blob.clone() });
    let Reply::Blob { ticket, size } = link
        .request_within::<_, Reply>(&request, WAIT)
        .await
        .map_err(failure)?
    else {
        return Err(Failure::failed(
            "the commander answered a blob request with something else",
        ));
    };
    if size > MAX_BLOB {
        return Err(Failure::failed(format!("blob {blob} is too large")));
    }
    let lane = link.accept_lane(&ticket).await.map_err(failure)?;
    let (mut tx, mut rx) = lane.split();
    tx.finish().map_err(failure)?;
    let mut bytes = Vec::new();
    while let Some(chunk) = rx.recv().await.map_err(failure)? {
        if (bytes.len() + chunk.len()) as u64 > size {
            return Err(Failure::failed(format!("blob {blob} is longer than announced")));
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.len() as u64 != size || blob_id(&bytes) != *blob {
        return Err(Failure::failed(format!("blob {blob} arrived damaged")));
    }
    Ok(bytes)
}
