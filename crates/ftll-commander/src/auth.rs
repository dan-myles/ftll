//! Who may link to the commander, and what each link may do. `docs/COMMANDER.md` §2.2.
//!
//! | Link | Encryption | Admitted with |
//! | --- | --- | --- |
//! | In this process (`ftll up`) | none needed | nothing: the owner |
//! | Loopback, plaintext | none | the token in `local.token` (mode 0600): the owner |
//! | Any address, TLS 1.3 | a self-signed certificate devices pin | a device token, a pairing code, or a request a person approves |
//! | Another machine, plaintext | | refused |
//!
//! One port takes them all: [`Trust::secure`] reads the first byte to tell TLS from a plaintext
//! link. The certificate's SHA-256 is the commander's identity; pairing links carry it.
//!
//! - [`devices`]: the devices and pairing codes, in the commander's database. Only hashes of
//!   tokens and codes are stored.
//! - [`scopes`]: which [`Scope`] each request needs; checked on every request a client sends.
//!
//! A link is [attached](Trust::attach) to its device once admitted, and [`Trust::revoke`] deletes
//! the device and closes its links under one lock, which attaching also takes, so a link admitted
//! just before a revocation is closed as it attaches.

mod devices;
pub mod scopes;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ftll_link::pairing::{self, Endpoint, Fingerprint};
use ftll_link::tls::{self, Acceptor, ServerIdentity, Sniffed};
use ftll_link::{Authenticator, Link, Stream};
use ftll_protocol::link::{Hello, Refusal, RefusalCode, Role};
use ftll_protocol::machine::{self, Credential, Device, DeviceId, Pairing, Scope};
use ftll_protocol::{ErrorCode, Millis, Reply, RpcError};
use ftll_store::Subject;

pub use scopes::required;

/// The local token, in the commander's data folder.
pub use ftll_link::pairing::LOCAL_TOKEN;
/// The commander's certificate and key, in this folder under the data folder.
pub const TLS: &str = "tls";
/// How long a dialer has to start talking and finish TLS.
const OPENING: Duration = Duration::from_secs(10);

/// The trust tables, a subject of the commander's database. A step on main never changes.
pub const TRUST: Subject = Subject {
    name: "trust",
    steps: &[
        // 1: paired and pending devices, by the hash of their token; and pairing codes, by the
        // hash of the code, kept a while after use or expiry to say which it was.
        "
    CREATE TABLE devices (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        role TEXT NOT NULL,
        scopes TEXT NOT NULL,
        status TEXT NOT NULL,
        token_hash BLOB NOT NULL UNIQUE,
        created INTEGER NOT NULL,
        last_seen INTEGER
    );
    CREATE TABLE pairing_codes (
        hash BLOB PRIMARY KEY,
        role TEXT NOT NULL,
        scopes TEXT NOT NULL,
        created INTEGER NOT NULL,
        expires INTEGER NOT NULL,
        used_at INTEGER,
        device TEXT
    );
    ",
    ],
    legacy: &[],
};

/// Where a link comes from, as far as trust goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// In this process (`ftll up`'s satellite, tests).
    Memory,
    /// This machine's loopback.
    Loopback,
    /// Another machine.
    Remote,
}

impl Origin {
    /// From a transport's peer description: an address for TCP, `memory` in process.
    pub fn of(peer: &str) -> Self {
        if peer == "memory" {
            return Origin::Memory;
        }
        match peer.parse::<std::net::SocketAddr>() {
            Ok(addr) if addr.ip().is_loopback() => Origin::Loopback,
            _ => Origin::Remote,
        }
    }
}

/// Who an admitted link is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    /// This machine's owner: in process, or holding the local token. Any role, every scope.
    Owner { role: Role },
    /// A paired device.
    Device {
        id: DeviceId,
        name: String,
        role: Role,
        /// A client's scopes; empty for a satellite.
        scopes: Vec<Scope>,
    },
}

impl Identity {
    pub fn role(&self) -> Role {
        match self {
            Identity::Owner { role } | Identity::Device { role, .. } => *role,
        }
    }

    pub fn has(&self, scope: Scope) -> bool {
        match self {
            Identity::Owner { .. } => true,
            Identity::Device { scopes, .. } => scopes.contains(&scope),
        }
    }

    /// Fails with [`ErrorCode::Forbidden`] when this identity's scopes don't cover `request`.
    pub fn allow(&self, request: &ftll_protocol::Request) -> Result<(), RpcError> {
        let needed = required(request);
        if self.has(needed) {
            return Ok(());
        }
        let what = scopes::describe(request);
        let held: Vec<&str> = match self {
            Identity::Device { scopes, .. } => scopes.iter().map(|scope| scope.name()).collect(),
            Identity::Owner { .. } => Vec::new(),
        };
        Err(RpcError::new(
            ErrorCode::Forbidden,
            format!(
                "this device may not {what}: that needs the {needed} scope, and it has {}",
                held.join(" and ")
            ),
        ))
    }

    /// The machine a satellite paired as, which is the only one it may register.
    pub fn machine(&self) -> Option<&str> {
        match self {
            Identity::Device {
                name,
                role: Role::Satellite,
                ..
            } => Some(name),
            _ => None,
        }
    }

    fn device(&self) -> Option<&DeviceId> {
        match self {
            Identity::Device { id, .. } => Some(id),
            Identity::Owner { .. } => None,
        }
    }
}

/// Where pairing links point, and whether another machine can reach it.
#[derive(Debug, Clone)]
struct Advertised {
    endpoint: Endpoint,
    /// Set when the commander listens only on loopback.
    warning: Option<String>,
}

/// A clock, for tests of expiry.
pub type Clock = Arc<dyn Fn() -> Millis + Send + Sync>;

struct State {
    devices: devices::Devices,
    /// Live links per device, by attachment number.
    links: HashMap<DeviceId, HashMap<u64, Link>>,
    next_link: u64,
}

/// The commander's identity, its local token and its devices.
pub struct Trust {
    identity: ServerIdentity,
    acceptor: Acceptor,
    local_token: String,
    local_path: PathBuf,
    state: Mutex<State>,
    advertised: Mutex<Option<Advertised>>,
    clock: Clock,
}

impl std::fmt::Debug for Trust {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Trust")
            .field("fingerprint", &self.identity.fingerprint())
            .finish_non_exhaustive()
    }
}

/// Reads the local token in `dir`, or makes one (mode 0600).
pub fn local_token(dir: &Path) -> io::Result<String> {
    let path = dir.join(LOCAL_TOKEN);
    match std::fs::read_to_string(&path) {
        Ok(token) if pairing::is_token(token.trim()) => return Ok(token.trim().to_owned()),
        Ok(_) => tracing::warn!(path = %path.display(), "the local token was damaged; making a new one"),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    std::fs::create_dir_all(dir)?;
    let token = pairing::new_token();
    tls::write_private(&path, token.as_bytes())?;
    Ok(token)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Trust {
    /// Opens the trust state in the commander's data folder `dir`: its certificate (made on first
    /// run), its local token, and its devices in `database`, whose trust tables
    /// [`crate::Core::open`] already migrated.
    pub fn open(dir: &Path, database: &Path) -> io::Result<Arc<Self>> {
        Self::open_with_clock(dir, database, Arc::new(ftll_store::now))
    }

    pub fn open_with_clock(dir: &Path, database: &Path, clock: Clock) -> io::Result<Arc<Self>> {
        let identity = ServerIdentity::load_or_create(&dir.join(TLS))?;
        let acceptor = identity.acceptor()?;
        let local_token = local_token(dir)?;
        let devices = devices::Devices::open(database).map_err(io::Error::other)?;
        Ok(Arc::new(Self {
            identity,
            acceptor,
            local_token,
            local_path: dir.join(LOCAL_TOKEN),
            state: Mutex::new(State {
                devices,
                links: HashMap::new(),
                next_link: 0,
            }),
            advertised: Mutex::new(None),
            clock,
        }))
    }

    pub fn fingerprint(&self) -> Fingerprint {
        self.identity.fingerprint()
    }

    /// `Hello.auth` for a link from this machine: the local token.
    pub fn local_credential(&self) -> String {
        Credential::Local(self.local_token.clone()).to_auth()
    }

    /// Where pairing links point. `warning` says why other machines may not reach it.
    pub fn advertise(&self, endpoint: Endpoint, warning: Option<String>) {
        *lock(&self.advertised) = Some(Advertised { endpoint, warning });
    }

    /// Where pairing links point, if set.
    pub fn advertised(&self) -> Option<Endpoint> {
        lock(&self.advertised)
            .as_ref()
            .map(|advertised| advertised.endpoint.clone())
    }

    /// Readies an accepted stream: TLS when the dialer starts TLS, as is when it speaks the link
    /// in plaintext. Returns the stream and the admission that decides who it is.
    pub async fn secure(self: &Arc<Self>, stream: Stream) -> io::Result<(Stream, Admission)> {
        let origin = Origin::of(&stream.peer);
        if origin == Origin::Memory {
            return Ok((stream, self.admission(origin, false)));
        }
        let (kind, stream) = tls::sniff(stream, OPENING).await?;
        match kind {
            Sniffed::Plain => Ok((stream, self.admission(origin, false))),
            Sniffed::Tls => {
                let stream = tokio::time::timeout(OPENING, self.acceptor.accept(stream))
                    .await
                    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "TLS took too long"))??;
                Ok((stream, self.admission(origin, true)))
            }
        }
    }

    fn admission(self: &Arc<Self>, origin: Origin, secure: bool) -> Admission {
        Admission {
            trust: self.clone(),
            origin,
            secure,
        }
    }

    /// Admits `hello`, arriving from `origin` (over TLS when `secure`). Blocking: SQLite.
    pub fn admit_blocking(&self, origin: Origin, secure: bool, hello: &Hello) -> Result<Identity, Refusal> {
        if hello.role == Role::Commander {
            return Err(Refusal::new(
                RefusalCode::Role,
                "this is a commander, and a fleet has only one",
            ));
        }
        let credential = match hello.auth.as_deref() {
            None if origin == Origin::Memory => return Ok(Identity::Owner { role: hello.role }),
            None => return Err(missing(origin)),
            Some(auth) => Credential::parse(auth).map_err(|error| Refusal::new(RefusalCode::Auth, error))?,
        };
        if origin == Origin::Remote && !secure {
            return Err(Refusal::new(
                RefusalCode::Auth,
                "links from other machines must use TLS; pair with `ftll pair` on the commander and `ftll join` here",
            ));
        }
        let now = (self.clock)();
        match credential {
            Credential::Local(token) => {
                if origin == Origin::Remote {
                    return Err(Refusal::new(
                        RefusalCode::Auth,
                        "the local token is accepted only from the commander's own machine",
                    ));
                }
                // Equal hashes, so the comparison's timing says nothing about the token.
                if pairing::hash(&token) == pairing::hash(&self.local_token) {
                    Ok(Identity::Owner { role: hello.role })
                } else {
                    Err(Refusal::new(
                        RefusalCode::Auth,
                        format!(
                            "that is not this commander's local token; read it from {}",
                            self.local_path.display()
                        ),
                    ))
                }
            }
            Credential::Token(token) => {
                let state = lock(&self.state);
                state.devices.login(&token, hello.role, now, &self.fingerprint())
            }
            Credential::Code { code, token } => {
                let name = device_name(&hello.name)?;
                let mut state = lock(&self.state);
                state
                    .devices
                    .redeem(&code, &token, hello.role, &name, now, &self.fingerprint())
            }
            Credential::Ask(token) => {
                let name = device_name(&hello.name)?;
                let mut state = lock(&self.state);
                state
                    .devices
                    .ask(&token, hello.role, &name, now, &self.fingerprint())
            }
        }
    }

    /// Keeps `link` with its device until it ends, so a revocation can close it. Closes the link
    /// and returns `None` when the device was revoked since it was admitted. Blocking: SQLite.
    pub fn attach_blocking(self: &Arc<Self>, identity: &Identity, link: &Link) -> Option<Attached> {
        let Some(device) = identity.device() else {
            return Some(Attached { trust: None });
        };
        let mut state = lock(&self.state);
        if !state.devices.is_active(device) {
            link.close("this device was revoked");
            return None;
        }
        let number = state.next_link;
        state.next_link += 1;
        state
            .links
            .entry(device.clone())
            .or_default()
            .insert(number, link.clone());
        Some(Attached {
            trust: Some((self.clone(), device.clone(), number)),
        })
    }

    /// As [`Trust::attach_blocking`], on the blocking pool.
    pub async fn attach(self: &Arc<Self>, identity: &Identity, link: &Link) -> Option<Attached> {
        let (trust, identity, link) = (self.clone(), identity.clone(), link.clone());
        tokio::task::spawn_blocking(move || trust.attach_blocking(&identity, &link))
            .await
            .unwrap_or(None)
    }

    fn live(state: &State, device: &DeviceId) -> u32 {
        state
            .links
            .get(device)
            .map_or(0, |links| u32::try_from(links.len()).unwrap_or(u32::MAX))
    }

    /// Every device, pending first, then by name.
    pub fn list(&self) -> Result<Vec<Device>, RpcError> {
        let state = lock(&self.state);
        let mut devices = state.devices.list(&self.fingerprint()).map_err(internal)?;
        for device in &mut devices {
            device.links = Self::live(&state, &device.id);
        }
        Ok(devices)
    }

    /// A one-time pairing link. `issuer` can't hand out scopes it doesn't have.
    pub fn pair(
        &self,
        issuer: &Identity,
        role: Role,
        scopes: Vec<Scope>,
        ttl_secs: Option<u32>,
        host: Option<String>,
    ) -> Result<Pairing, RpcError> {
        let scopes = match role {
            Role::Client => scopes::normalize(if scopes.is_empty() {
                scopes::DEFAULT.to_vec()
            } else {
                scopes
            }),
            Role::Satellite if scopes.is_empty() => Vec::new(),
            Role::Satellite => {
                return Err(bad(
                    "satellites have one fixed set of abilities; scopes are for clients",
                ));
            }
            Role::Commander => return Err(bad("a fleet has only one commander")),
        };
        if let Some(scope) = scopes.iter().find(|scope| !issuer.has(**scope)) {
            return Err(RpcError::new(
                ErrorCode::Forbidden,
                format!("this device can't hand out the {scope} scope, which it doesn't have"),
            ));
        }
        let ttl = Duration::from_secs(u64::from(ttl_secs.unwrap_or(devices::DEFAULT_TTL_SECS)));
        if ttl.is_zero() || ttl > devices::MAX_TTL {
            return Err(bad("a pairing link lasts between 1 second and 1 day"));
        }
        let advertised = lock(&self.advertised).clone().ok_or_else(|| {
            RpcError::new(
                ErrorCode::Unsupported,
                "this commander isn't listening on a port, so nothing could use a pairing link",
            )
        })?;
        let mut endpoint = advertised.endpoint;
        let mut warning = advertised.warning;
        if let Some(host) = host {
            endpoint = Endpoint::parse(&format!("{host}:{}", endpoint.port))
                .map_err(|error| bad(error.to_string()))?;
            warning = None;
        }
        let now = (self.clock)();
        let expires = now.saturating_add(i64::try_from(ttl.as_millis()).unwrap_or(i64::MAX));
        let code = {
            let mut state = lock(&self.state);
            state
                .devices
                .issue(role, &scopes, now, expires)
                .map_err(|error| match error {
                    devices::Error::Refused(message) => RpcError::new(ErrorCode::Conflict, message),
                    other => internal(other),
                })?
        };
        let link = pairing::PairingLink {
            endpoint,
            code,
            fingerprint: self.fingerprint(),
        };
        Ok(Pairing {
            link: link.to_string(),
            role,
            scopes,
            expires,
            fingerprint: self.fingerprint().to_string(),
            warning,
        })
    }

    /// Admits a pending device. A client gets `scopes`, or `read` and `operate`.
    pub fn approve(&self, device: &DeviceId, scopes: Option<Vec<Scope>>) -> Result<Device, RpcError> {
        let mut state = lock(&self.state);
        let id = state.devices.resolve(device).map_err(rpc)?;
        let mut device = state
            .devices
            .approve(&id, scopes.map(scopes::normalize))
            .map_err(rpc)?;
        device.links = Self::live(&state, &device.id);
        Ok(device)
    }

    /// Deletes the device, its token hash with it, and closes its live links, under one lock.
    /// Returns it as it was and how many links closed.
    pub fn revoke(&self, device: &DeviceId) -> Result<(Device, u32), RpcError> {
        let mut state = lock(&self.state);
        let id = state.devices.resolve(device).map_err(rpc)?;
        let mut device = state.devices.revoke(&id, &self.fingerprint()).map_err(rpc)?;
        let links = state.links.remove(&id).unwrap_or_default();
        device.links = 0;
        for link in links.values() {
            link.close("this device was revoked");
        }
        tracing::info!(device = %id, name = %device.name, closed = links.len(), "revoked a device");
        Ok((device, u32::try_from(links.len()).unwrap_or(u32::MAX)))
    }
}

/// A link's place in its device's live links; leaving drops it.
pub struct Attached {
    trust: Option<(Arc<Trust>, DeviceId, u64)>,
}

impl Drop for Attached {
    fn drop(&mut self) {
        if let Some((trust, device, number)) = self.trust.take() {
            let mut state = lock(&trust.state);
            if let Some(links) = state.links.get_mut(&device) {
                links.remove(&number);
                if links.is_empty() {
                    state.links.remove(&device);
                }
            }
        }
    }
}

fn missing(origin: Origin) -> Refusal {
    let reason = match origin {
        Origin::Loopback => {
            "this commander needs a credential: links from this machine send the token in its data folder's local.token"
        }
        _ => {
            "this commander needs a credential: pair with a link from `ftll pair` (`ftll join <link>`), or ask to join with `ftll join <host>:<port>`"
        }
    };
    Refusal::new(RefusalCode::Auth, reason)
}

/// A device's name from its `Hello`: trimmed, 1 to 64 characters, no control characters.
fn device_name(name: &str) -> Result<String, Refusal> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(Refusal::new(
            RefusalCode::Auth,
            "a device's name must be 1 to 64 printable characters",
        ));
    }
    Ok(name.to_owned())
}

fn bad(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, message)
}

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

fn rpc(error: devices::Error) -> RpcError {
    match error {
        devices::Error::NotFound(message) => RpcError::new(ErrorCode::NotFound, message),
        devices::Error::Refused(message) => RpcError::new(ErrorCode::Conflict, message),
        other => internal(other),
    }
}

/// Admits links for one accepted stream: [`Trust::admit_blocking`] on the blocking pool.
#[derive(Clone)]
pub struct Admission {
    trust: Arc<Trust>,
    origin: Origin,
    secure: bool,
}

impl Authenticator for Admission {
    type Identity = Identity;

    async fn admit(&self, hello: &Hello) -> Result<Identity, Refusal> {
        let (trust, origin, secure, hello) = (self.trust.clone(), self.origin, self.secure, hello.clone());
        let admitted =
            tokio::task::spawn_blocking(move || trust.admit_blocking(origin, secure, &hello)).await;
        match admitted {
            Ok(outcome) => {
                if let Err(refusal) = &outcome {
                    tracing::info!(?origin, code = ?refusal.code, reason = %refusal.reason, "refused a link");
                }
                outcome
            }
            Err(error) => Err(Refusal::new(
                RefusalCode::Auth,
                format!("the commander failed to check the credential: {error}"),
            )),
        }
    }
}

/// The `device.*` commands, for a client admitted as `identity` (scopes already checked).
/// `None` for any other machine command.
pub async fn command(
    trust: &Arc<Trust>,
    identity: &Identity,
    command: &machine::Command,
) -> Option<Result<Reply, RpcError>> {
    let (trust, identity, command) = (trust.clone(), identity.clone(), command.clone());
    let outcome = tokio::task::spawn_blocking(move || match command {
        machine::Command::List => None,
        machine::Command::DeviceList => Some(trust.list().map(|devices| Reply::Devices { devices })),
        machine::Command::DevicePair {
            role,
            scopes,
            ttl_secs,
            host,
        } => Some(
            trust
                .pair(&identity, role, scopes, ttl_secs, host)
                .map(|pairing| Reply::Pairing { pairing }),
        ),
        machine::Command::DeviceApprove { device, scopes } => Some(
            trust
                .approve(&device, scopes)
                .map(|device| Reply::Device { device }),
        ),
        machine::Command::DeviceRevoke { device } => Some(
            trust
                .revoke(&device)
                .map(|(device, closed)| Reply::Revoked { device, closed }),
        ),
    })
    .await;
    outcome.unwrap_or_else(|error| Some(Err(internal(error))))
}

#[cfg(test)]
mod tests;
