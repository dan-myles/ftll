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
//! Over iroh (QUIC dialed by key) the commander's identity is its iroh key instead, kept in
//! `iroh.key`. QUIC proves both sides' keys, so a link from iroh is as secure as TLS, and a device
//! is bound to its key: its token works over iroh only from that key, and revoking it keeps the
//! key in `revoked_keys`, which the [`Trust`]'s [`Gate`] refuses right after the QUIC handshake.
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

use ftll_link::iroh::{EndpointId, Gate, SecretKey};
use ftll_link::pairing::{self, Endpoint, Fingerprint, IrohTarget};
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
/// The commander's iroh secret key, in the data folder (mode 0600).
pub const IROH_KEY: &str = "iroh.key";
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
        // 2: iroh. A device's key once it links over iroh (QUIC proves it), and the keys of revoked
        // devices, refused right after the QUIC handshake.
        "
    ALTER TABLE devices ADD COLUMN endpoint BLOB;
    CREATE UNIQUE INDEX devices_endpoint ON devices (endpoint) WHERE endpoint IS NOT NULL;
    CREATE TABLE revoked_keys (
        endpoint BLOB PRIMARY KEY,
        device TEXT NOT NULL,
        revoked INTEGER NOT NULL
    );
    ",
        // 3 (N3/S5): who let a device in when no person did. Nothing writes it since T1 removed
        // Tailscale vouching; the step stays, as every step on main does.
        "ALTER TABLE devices ADD COLUMN approved_by TEXT;",
        // 4 (F1, fleet roles): the roles a satellite's pairing grants (`threads,builds`), carried
        // from its code to its device and applied as it first registers.
        "
    ALTER TABLE pairing_codes ADD COLUMN fleet TEXT;
    ALTER TABLE devices ADD COLUMN fleet TEXT;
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

    pub(crate) fn device(&self) -> Option<&DeviceId> {
        match self {
            Identity::Device { id, .. } => Some(id),
            Identity::Owner { .. } => None,
        }
    }
}

/// Where pairing links point, and whether another machine can reach it.
#[derive(Debug, Clone)]
struct Advertised<T> {
    endpoint: T,
    /// Set when the commander listens only on loopback.
    warning: Option<String>,
}

/// A clock, for tests of expiry.
pub type Clock = Arc<dyn Fn() -> Millis + Send + Sync>;

struct State {
    devices: devices::Devices,
    /// Keys of revoked devices, refused before any link starts.
    revoked: std::collections::HashSet<devices::Key>,
    /// Live links per device, by attachment number.
    links: HashMap<DeviceId, HashMap<u64, Link>>,
    next_link: u64,
}

/// The commander's identity, its local token and its devices.
pub struct Trust {
    identity: ServerIdentity,
    iroh_secret: SecretKey,
    /// How pairing links over iroh reach this commander, once its endpoint is up.
    iroh: Mutex<Option<Advertised<IrohTarget>>>,
    /// What pairing links name when the request doesn't say: `iroh` (when it runs) or `tcp`.
    prefer_iroh: std::sync::atomic::AtomicBool,
    acceptor: Acceptor,
    local_token: String,
    local_path: PathBuf,
    state: Mutex<State>,
    advertised: Mutex<Option<Advertised<Endpoint>>>,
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
    crate::private_dir(dir)?;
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
        let iroh_secret = ftll_link::iroh::load_or_create_secret(&dir.join(IROH_KEY))?;
        let devices = devices::Devices::open(database, Some(*iroh_secret.public().as_bytes()))
            .map_err(io::Error::other)?;
        let revoked = devices
            .revoked_keys()
            .map_err(io::Error::other)?
            .into_iter()
            .collect();
        Ok(Arc::new(Self {
            identity,
            acceptor,
            iroh_secret,
            iroh: Mutex::new(None),
            prefer_iroh: std::sync::atomic::AtomicBool::new(true),
            local_token,
            local_path: dir.join(LOCAL_TOKEN),
            state: Mutex::new(State {
                devices,
                revoked,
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

    // iroh
    /// The commander's iroh secret key: its endpoint's, and its relay's TLS key.
    pub fn iroh_secret(&self) -> &SecretKey {
        &self.iroh_secret
    }

    /// The commander's iroh key: its identity over iroh.
    pub fn iroh_id(&self) -> EndpointId {
        self.iroh_secret.public()
    }

    /// Where iroh pairing links point. `warning` says why other machines may not reach it.
    pub fn advertise_iroh(&self, target: IrohTarget, warning: Option<String>) {
        *lock(&self.iroh) = Some(Advertised {
            endpoint: target,
            warning,
        });
    }

    /// Where iroh pairing links point, once the endpoint is up.
    pub fn iroh_advertised(&self) -> Option<(IrohTarget, Option<String>)> {
        lock(&self.iroh)
            .as_ref()
            .map(|advertised| (advertised.endpoint.clone(), advertised.warning.clone()))
    }

    /// Whether pairing links name iroh (when it runs) unless asked otherwise.
    pub fn prefer_iroh(&self, iroh: bool) {
        self.prefer_iroh.store(iroh, std::sync::atomic::Ordering::SeqCst);
    }

    /// Whether the commander's relay should carry `key`'s traffic: its own, a device paired or
    /// waiting here, or a device about to pair whose relay token is an open pairing code's hash.
    /// Blocking: SQLite.
    pub fn relay_admits_blocking(&self, key: &EndpointId, token: Option<&str>) -> bool {
        if *key == self.iroh_id() {
            return true;
        }
        let state = lock(&self.state);
        if state.revoked.contains(key.as_bytes()) {
            return false;
        }
        if state.devices.knows_key(key.as_bytes()) {
            return true;
        }
        let Some(hash) = token.and_then(relay_token_hash) else {
            return false;
        };
        state.devices.is_open_code(&hash, (self.clock)())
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
            key: None,
        }
    }

    /// The admission for a link over iroh from `remote`, whose key QUIC proved.
    pub fn admission_iroh(self: &Arc<Self>, remote: EndpointId) -> Admission {
        Admission {
            trust: self.clone(),
            origin: Origin::Remote,
            secure: true,
            key: Some(*remote.as_bytes()),
        }
    }

    /// Admits `hello`, arriving from `origin` (over TLS when `secure`). Blocking: SQLite.
    pub fn admit_blocking(&self, origin: Origin, secure: bool, hello: &Hello) -> Result<Identity, Refusal> {
        self.admit_key_blocking(origin, secure, None, hello)
    }

    /// As [`Trust::admit_blocking`], for a link over iroh from the device key `key`.
    pub fn admit_key_blocking(
        &self,
        origin: Origin,
        secure: bool,
        key: Option<&devices::Key>,
        hello: &Hello,
    ) -> Result<Identity, Refusal> {
        if hello.role == Role::Commander {
            return Err(Refusal::new(
                RefusalCode::Role,
                "this is a construct, and a fleet has only one",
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
                "links from other machines must use TLS; pair with `ftll pair` on the construct and `ftll join` here",
            ));
        }
        let now = (self.clock)();
        let identity = match credential {
            Credential::Local(token) => {
                if origin == Origin::Remote {
                    return Err(Refusal::new(
                        RefusalCode::Auth,
                        "the local token is accepted only from the machine running the construct",
                    ));
                }
                // Equal hashes, so the comparison's timing says nothing about the token.
                if pairing::hash(&token) == pairing::hash(&self.local_token) {
                    Ok(Identity::Owner { role: hello.role })
                } else {
                    Err(Refusal::new(
                        RefusalCode::Auth,
                        format!(
                            "that is not this construct's local token; read it from {}",
                            self.local_path.display()
                        ),
                    ))
                }
            }
            Credential::Token(token) => {
                let state = lock(&self.state);
                state
                    .devices
                    .login(&token, hello.role, now, &self.fingerprint(), key)
            }
            Credential::Code { code, token } => {
                let name = device_name(&hello.name)?;
                let mut state = lock(&self.state);
                state
                    .devices
                    .redeem(&code, &token, hello.role, &name, now, &self.fingerprint(), key)
            }
            Credential::Ask(token) => {
                let name = device_name(&hello.name)?;
                let mut state = lock(&self.state);
                state
                    .devices
                    .ask(&token, hello.role, &name, now, &self.fingerprint(), key)
            }
        }?;
        if let (Some(paired), Some(dialing)) = (identity.machine(), &hello.machine)
            && paired != dialing.as_str()
        {
            return Err(Refusal::new(
                RefusalCode::Machine,
                format!(
                    "this satellite paired as {paired}, so it can't link as {dialing}; pair {dialing} with \
                     `ftll pair` on the construct and `ftll join` there"
                ),
            ));
        }
        Ok(identity)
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

    /// Every paired device's live links.
    pub fn live_links(&self) -> Vec<Link> {
        lock(&self.state)
            .links
            .values()
            .flat_map(|links| links.values().cloned())
            .collect()
    }

    // The fleet map (V2)
    /// Each paired app's live links, by its device.
    pub(crate) fn client_links(&self) -> Vec<(DeviceId, u64, Link)> {
        lock(&self.state)
            .links
            .iter()
            .flat_map(|(device, links)| {
                links
                    .iter()
                    .map(move |(&id, link)| (device.clone(), id, link.clone()))
            })
            .filter(|(_, _, link)| link.remote().role == Role::Client && !link.is_closed())
            .collect()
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
        let mut devices = state
            .devices
            .list(&self.fingerprint())
            .map_err(RpcError::internal)?;
        for device in &mut devices {
            device.links = Self::live(&state, &device.id);
        }
        Ok(devices)
    }

    /// The roles the pairing of satellite `name` granted (fleet roles), if any. Unknown or
    /// unreadable reads as none.
    pub fn fleet_of(&self, name: &str) -> Option<Vec<ftll_protocol::fleet::Duty>> {
        lock(&self.state).devices.fleet_of(name).ok().flatten()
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
        self.pair_over(issuer, role, scopes, ttl_secs, host, None)
    }

    /// As [`Trust::pair`], naming `transport` (`iroh` or `tcp`), or the commander's choice.
    pub fn pair_over(
        &self,
        issuer: &Identity,
        role: Role,
        scopes: Vec<Scope>,
        ttl_secs: Option<u32>,
        host: Option<String>,
        transport: Option<&str>,
    ) -> Result<Pairing, RpcError> {
        self.pair_with(issuer, role, scopes, ttl_secs, host, transport, None)
    }

    /// As [`Trust::pair_over`], for a satellite that starts with `fleet`'s roles (fleet roles).
    #[expect(
        clippy::too_many_arguments,
        reason = "a pairing's issuer, role, scopes, lifetime, host, transport and fleet roles, each its own choice"
    )]
    pub fn pair_with(
        &self,
        issuer: &Identity,
        role: Role,
        scopes: Vec<Scope>,
        ttl_secs: Option<u32>,
        host: Option<String>,
        transport: Option<&str>,
        fleet: Option<Vec<ftll_protocol::fleet::Duty>>,
    ) -> Result<Pairing, RpcError> {
        if fleet.is_some() && role != Role::Satellite {
            return Err(RpcError::bad_request(
                "roles are for a satellite's pairing, not a client's",
            ));
        }
        let iroh = match transport {
            None => {
                self.prefer_iroh.load(std::sync::atomic::Ordering::SeqCst) && self.iroh_advertised().is_some()
            }
            Some("iroh") => {
                if self.iroh_advertised().is_none() {
                    return Err(RpcError::new(
                        ErrorCode::Unsupported,
                        "this construct isn't running iroh; start it with `--transport iroh`",
                    ));
                }
                true
            }
            Some("tcp") => false,
            Some(other) => {
                return Err(RpcError::bad_request(format!(
                    "a pairing link is over iroh or tcp, not {other:?}"
                )));
            }
        };
        let scopes = match role {
            Role::Client => scopes::normalize(if scopes.is_empty() {
                scopes::DEFAULT.to_vec()
            } else {
                scopes
            }),
            Role::Satellite if scopes.is_empty() => Vec::new(),
            Role::Satellite => {
                return Err(RpcError::bad_request(
                    "satellites have one fixed set of abilities; scopes are for clients",
                ));
            }
            Role::Commander => return Err(RpcError::bad_request("a fleet has only one construct")),
        };
        if let Some(scope) = scopes.iter().find(|scope| !issuer.has(**scope)) {
            return Err(RpcError::new(
                ErrorCode::Forbidden,
                format!("this device can't hand out the {scope} scope, which it doesn't have"),
            ));
        }
        let ttl = Duration::from_secs(u64::from(ttl_secs.unwrap_or(devices::DEFAULT_TTL_SECS)));
        if ttl.is_zero() || ttl > devices::MAX_TTL {
            return Err(RpcError::bad_request(
                "a pairing link lasts between 1 second and 1 day",
            ));
        }
        let iroh_target = if iroh { self.iroh_advertised() } else { None };
        let advertised = lock(&self.advertised).clone();
        if iroh_target.is_none() && advertised.is_none() {
            return Err(RpcError::new(
                ErrorCode::Unsupported,
                "this construct isn't listening on a port, so nothing could use a pairing link",
            ));
        }
        let (endpoint, mut warning) = match (&iroh_target, advertised) {
            (None, Some(advertised)) => (Some(advertised.endpoint), advertised.warning),
            (Some((_, warning)), _) => (None, warning.clone()),
            (None, None) => unreachable!("checked above"),
        };
        let mut endpoint = endpoint;
        let mut iroh_target = iroh_target.map(|(target, _)| target);
        if let Some(host) = host {
            if let Some(endpoint) = &mut endpoint {
                *endpoint = Endpoint::parse(&format!("{host}:{}", endpoint.port))
                    .map_err(|error| RpcError::bad_request(error.to_string()))?;
            }
            if let Some(target) = &mut iroh_target {
                // The direct address and the relay's host both become `host`.
                let ip: std::net::IpAddr = host
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .parse()
                    .map_err(|_| {
                        RpcError::bad_request(format!("over iroh --host takes an IP address, not {host:?}"))
                    })?;
                for addr in &mut target.addrs {
                    addr.set_ip(ip);
                }
                if let pairing::RelayHint::Commander(url) = &target.relay {
                    let port = url.port_or_known_default().unwrap_or(443);
                    let shown = if ip.is_ipv6() {
                        format!("[{ip}]")
                    } else {
                        ip.to_string()
                    };
                    let moved = format!("{}://{shown}:{port}", url.scheme())
                        .parse()
                        .map_err(|error| {
                            RpcError::bad_request(format!("{host:?} can't be a relay's host: {error}"))
                        })?;
                    target.relay = pairing::RelayHint::Commander(moved);
                }
            }
            warning = None;
        }
        let now = (self.clock)();
        let expires = now.saturating_add(i64::try_from(ttl.as_millis()).unwrap_or(i64::MAX));
        let code = {
            let mut state = lock(&self.state);
            state
                .devices
                .issue(role, &scopes, now, expires, fleet.as_deref())
                .map_err(|error| match error {
                    devices::Error::Refused(message) => RpcError::new(ErrorCode::Conflict, message),
                    other => RpcError::internal(other),
                })?
        };
        let (link, fingerprint) = match (iroh_target, endpoint) {
            (Some(target), _) => (
                pairing::IrohLink { target, code }.to_string(),
                self.iroh_id().to_string(),
            ),
            (None, Some(endpoint)) => (
                pairing::PairingLink {
                    endpoint,
                    code,
                    fingerprint: self.fingerprint(),
                }
                .to_string(),
                self.fingerprint().to_string(),
            ),
            (None, None) => unreachable!("one of the two is advertised"),
        };
        Ok(Pairing {
            link,
            role,
            scopes,
            expires,
            fingerprint,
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
        let (mut device, key) = state
            .devices
            .revoke(&id, &self.fingerprint(), (self.clock)())
            .map_err(rpc)?;
        if let Some(key) = key {
            state.revoked.insert(key);
        }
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
            "this construct needs a credential: links from this machine send the token in its data folder's local.token"
        }
        _ => {
            "this construct needs a credential: pair with a link from `ftll pair` (`ftll join <link>`), or ask to join with `ftll join <host>:<port>`"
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

fn rpc(error: devices::Error) -> RpcError {
    match error {
        devices::Error::NotFound(message) => RpcError::new(ErrorCode::NotFound, message),
        devices::Error::Refused(message) => RpcError::new(ErrorCode::Conflict, message),
        other => RpcError::internal(other),
    }
}

pub use pairing::relay_token;

fn relay_token_hash(token: &str) -> Option<[u8; 32]> {
    pairing::base32::decode(token.trim())?.try_into().ok()
}

impl Gate for Trust {
    fn check(&self, remote: &EndpointId) -> Result<(), Refusal> {
        if lock(&self.state).revoked.contains(remote.as_bytes()) {
            return Err(Refusal::new(
                RefusalCode::Auth,
                "this device was revoked on the construct; pair it again with `ftll pair` there and `ftll join` here",
            ));
        }
        Ok(())
    }
}

/// Admits links for one accepted stream: [`Trust::admit_blocking`] on the blocking pool.
#[derive(Clone)]
pub struct Admission {
    trust: Arc<Trust>,
    origin: Origin,
    secure: bool,
    /// The device's iroh key, proven by QUIC, for a link over iroh.
    key: Option<devices::Key>,
}

// MCP for everything
impl Admission {
    /// Whether the connection came over TLS (or never left this process).
    pub fn secure(&self) -> bool {
        self.secure || self.origin == Origin::Memory
    }
}

impl Authenticator for Admission {
    type Identity = Identity;

    async fn admit(&self, hello: &Hello) -> Result<Identity, Refusal> {
        let (trust, origin, secure, key, hello) = (
            self.trust.clone(),
            self.origin,
            self.secure,
            self.key,
            hello.clone(),
        );
        let admitted = tokio::task::spawn_blocking(move || {
            trust.admit_key_blocking(origin, secure, key.as_ref(), &hello)
        })
        .await;
        match admitted {
            Ok(outcome) => {
                if let Err(refusal) = &outcome {
                    tracing::info!(?origin, code = ?refusal.code, reason = %refusal.reason, "refused a link");
                }
                outcome
            }
            Err(error) => Err(Refusal::new(
                RefusalCode::Auth,
                format!("the construct failed to check the credential: {error}"),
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
        machine::Command::List
        | machine::Command::Network
        | machine::Command::Rename { .. }
        | machine::Command::Remirror { .. }
        // Dogfood follow-ups (F3)
        | machine::Command::Reach { .. }
        // SSH bootstrap (P2)
        | machine::Command::SshAdd(_)
        | machine::Command::SshRemove { .. }
        // Diagnostics (N3/S5)
        | machine::Command::Diagnose { .. } => None,
        machine::Command::DeviceList => Some(trust.list().map(|devices| Reply::Devices { devices })),
        machine::Command::DevicePair {
            role,
            scopes,
            ttl_secs,
            host,
            transport,
            fleet,
        } => Some(
            trust
                .pair_with(&identity, role, scopes, ttl_secs, host, transport.as_deref(), fleet)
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
    outcome.unwrap_or_else(|error| Some(Err(RpcError::internal(error))))
}

#[cfg(test)]
mod tests;
