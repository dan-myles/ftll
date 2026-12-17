//! Another machine's commander: pairing this app with one from a link, and dialing it pinned.
//!
//! A pairing link names the commander by its iroh key (`ftll://<key>?relay=…#<code>`) or by
//! address and certificate fingerprint (`ftll://host:port/#<code>.<fingerprint>`). Joining dials
//! it with that identity pinned, presents the code with a token this app made, and on success
//! keeps the token (and, over iroh, this app's own key) in the keychain and the commander's
//! identity in `commander.json` in the app's data folder (`~/.ftll/client`). From then on
//! [`crate::app_config`] dials that commander instead of this machine's, pinned the same way.
//!
//! Only links with a code are taken: asking to be approved without one is `ftll join`'s.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ftll_keychain::Keychain;
use ftll_link::iroh::{Endpoint, IrohDialer, SecretKey};
use ftll_link::pairing::{self, IrohTarget, Join, Joined};
use ftll_link::tls::Pinned;
use ftll_link::{Dialer, Link, LinkConfig, LinkError, Stream};
use ftll_protocol::link::Role;
use ftll_protocol::machine::Credential;

/// How long pairing may take to reach the commander and hear back.
const CONNECT: Duration = Duration::from_secs(10);
/// This build, as the handshake names it.
const SOFTWARE: &str = concat!("ftll-client ", env!("CARGO_PKG_VERSION"));

/// A commander on another machine this app paired with.
#[derive(Clone)]
pub struct Remote {
    /// How it is shown: its short key, or `host:port`.
    pub commander: String,
    via: Via,
    token: String,
    /// Test hook: where this app's iroh endpoint binds UDP ([`Remote::bind_iroh`]).
    bind: Option<std::net::SocketAddr>,
}

#[derive(Clone)]
enum Via {
    Tls(Pinned),
    Iroh {
        target: Box<IrohTarget>,
        secret: SecretKey,
    },
}

/// The token and key are secrets: debug output leaves them out.
impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Remote")
            .field("commander", &self.commander)
            .finish_non_exhaustive()
    }
}

impl Remote {
    /// Connection lamp (O2): the commander's key, short, as the lamp's card shows it: its iroh key,
    /// or its certificate's pinned fingerprint.
    pub fn key(&self) -> String {
        match &self.via {
            Via::Iroh { target, .. } => target.id.fmt_short().to_string(),
            Via::Tls(pinned) => pinned.fingerprint().to_string().chars().take(10).collect(),
        }
    }

    /// `Hello.auth` for every link to it.
    pub fn auth(&self) -> String {
        Credential::Token(self.token.clone()).to_auth()
    }

    /// Test hook: binds this app's iroh endpoint to `addr` only (T1's failover test binds IPv6
    /// loopback, so its one direct path to an IPv4 commander is a proxy it can cut).
    pub fn bind_iroh(&mut self, addr: std::net::SocketAddr) {
        self.bind = Some(addr);
    }

    /// A dialer that reaches it with its identity pinned.
    pub(crate) fn dialer(&self) -> RemoteDialer {
        match &self.via {
            Via::Tls(routes) => RemoteDialer::Tls(routes.clone()),
            Via::Iroh { target, secret } => RemoteDialer::Iroh(Arc::new(IrohDial {
                target: (**target).clone(),
                secret: secret.clone(),
                bind: self.bind,
                endpoint: tokio::sync::Mutex::new(None),
            })),
        }
    }
}

/// Dials a paired commander: TLS pinned to its certificate, or iroh by its key over one endpoint
/// that lives as long as the connection.
#[derive(Clone)]
pub(crate) enum RemoteDialer {
    Tls(Pinned),
    Iroh(Arc<IrohDial>),
}

pub(crate) struct IrohDial {
    target: IrohTarget,
    secret: SecretKey,
    bind: Option<std::net::SocketAddr>,
    endpoint: tokio::sync::Mutex<Option<Endpoint>>,
}

impl Dialer for RemoteDialer {
    async fn dial(&self) -> io::Result<Stream> {
        match self {
            RemoteDialer::Tls(tls) => tls.dial().await,
            RemoteDialer::Iroh(iroh) => {
                let endpoint = {
                    let mut slot = iroh.endpoint.lock().await;
                    match slot.as_ref().filter(|e| !e.is_closed()) {
                        Some(endpoint) => endpoint.clone(),
                        None => {
                            let mut options = iroh.target.options(iroh.secret.clone());
                            options.bind = iroh.bind.or(options.bind);
                            let endpoint = ftll_link::iroh::bind(options).await?;
                            *slot = Some(endpoint.clone());
                            endpoint
                        }
                    }
                };
                IrohDialer::new(endpoint, iroh.target.addr()).dial().await
            }
        }
    }

    fn describe(&self) -> String {
        match self {
            RemoteDialer::Tls(tls) => tls.describe(),
            RemoteDialer::Iroh(iroh) => format!("the construct {}", iroh.target.id.fmt_short()),
        }
    }
}

/// The app's data folder: `$FTLL_DATA_DIR/client`, else `~/.ftll/client`.
pub fn data_dir() -> Option<PathBuf> {
    Some(crate::role::root()?.join("client"))
}

fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    let mut out: String = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    };
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}

/// Whether `link` is a pairing link this app can join with, and why not.
pub fn check(link: &str) -> Result<(), String> {
    match link.trim().parse::<Join>() {
        Ok(Join::Link(_) | Join::Iroh(_)) => Ok(()),
        Ok(Join::Ask(_) | Join::IrohAsk(_)) => Err(
            "That link has no pairing code. On the construct, open Machines, choose Pair a machine, then App, and copy that link."
                .into(),
        ),
        Err(error) => Err(sentence(&error.0)),
    }
}

/// The commander this app paired with, from `dir`, with its token from the keychain. `None`
/// when it paired with none. Blocking: it may ask the OS keychain.
pub fn load(dir: &Path) -> io::Result<Option<Remote>> {
    load_in(dir, &Keychain::open(dir))
}

/// As [`load`], reading `keychain`.
pub fn load_in(dir: &Path, keychain: &Keychain) -> io::Result<Option<Remote>> {
    let Some(joined) = Joined::load(dir)? else {
        return Ok(None);
    };
    if joined.role != Role::Client {
        return Ok(None);
    }
    let missing = |what: &str| {
        io::Error::other(format!(
            "the {what} for {} is missing; connect again",
            joined.commander
        ))
    };
    let token = keychain.get(&joined.account())?.ok_or_else(|| missing("token"))?;
    if let Some(target) = joined.iroh() {
        let target = target.map_err(|error| io::Error::other(error.0))?;
        let secret = keychain
            .get(&joined.key_account())?
            .and_then(|text| ftll_link::iroh::parse_secret(&text))
            .ok_or_else(|| missing("key"))?;
        return Ok(Some(Remote {
            commander: target.id.fmt_short().to_string(),
            via: Via::Iroh {
                target: Box::new(target),
                secret,
            },
            token,
            bind: None,
        }));
    }
    let pin = joined
        .pin()
        .ok_or_else(|| io::Error::other("the construct's fingerprint is damaged; connect again"))?;
    Ok(Some(Remote {
        commander: joined.commander.clone(),
        via: Via::Tls(Pinned::new(joined.commander, pin)),
        token,
        bind: None,
    }))
}

/// Forgets the paired commander: its record and its secrets. Blocking.
pub fn forget(dir: &Path) -> io::Result<()> {
    let keychain = Keychain::open(dir);
    if let Some(joined) = Joined::load(dir)? {
        let _ = keychain.delete(&joined.account());
        let _ = keychain.delete(&joined.key_account());
    }
    match std::fs::remove_file(dir.join(pairing::JOINED)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// A refusal while pairing belongs to this attempt, even when the window
/// already has a working connection to a different Construct.
#[derive(Debug)]
pub enum JoinError {
    Message(String),
    Version(crate::app_update::Skew),
}

impl From<String> for JoinError {
    fn from(message: String) -> Self {
        Self::Message(message)
    }
}

impl From<&str> for JoinError {
    fn from(message: &str) -> Self {
        Self::Message(message.to_owned())
    }
}

impl std::fmt::Display for JoinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use crate::app_update::Skew;
        match self {
            Self::Message(message) => f.write_str(message),
            Self::Version(Skew::App(version)) => {
                write!(f, "Update this app to FTLL {version} to join your construct.")
            }
            Self::Version(Skew::Construct(version)) => {
                write!(f, "Your construct runs FTLL {version}. Update it before joining.")
            }
        }
    }
}

fn reason(error: &LinkError) -> JoinError {
    match error {
        LinkError::Refused(refusal) => {
            if let Some(skew) = crate::app_update::Skew::from_refusal(refusal) {
                return JoinError::Version(skew);
            }
            if refusal.code == ftll_protocol::link::RefusalCode::Version {
                return "Install matching versions of FTLL on this Mac and your construct, then try again."
                    .into();
            }
            sentence(&refusal.reason)
        }
        LinkError::Closed(reason) => sentence(reason.strip_prefix("handshake: ").unwrap_or(reason)),
        other => sentence(&other.to_string()),
    }
    .into()
}

async fn handshake(stream: Stream, name: &str, credential: &Credential) -> Result<String, LinkError> {
    let mut config = LinkConfig::new(Role::Client, name);
    config.auth = Some(credential.to_auth());
    config.software = Some(SOFTWARE.into());
    config.handshake_timeout = CONNECT;
    let (link, incoming, welcome) = Link::dial(stream, config).await?;
    drop(incoming);
    link.close("paired");
    Ok(welcome.name)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or_default()
}

/// Pairs this app, as `name`, with the commander `link` names, and keeps what it needs to connect
/// again in `dir` and the keychain. Returns the commander and its name. The token (and key) are
/// kept before they are sent, so pairing again with the same link after a lost answer is
/// admitted as the same app.
pub async fn join(link: &str, name: &str, dir: &Path) -> Result<(Remote, String), String> {
    join_in(link, name, dir, &Keychain::open(dir)).await
}

/// As [`join`], keeping the secrets in `keychain`.
pub async fn join_in(
    link: &str,
    name: &str,
    dir: &Path,
    keychain: &Keychain,
) -> Result<(Remote, String), String> {
    pair_in(link, name, dir, keychain)
        .await
        .map_err(|error| error.to_string())
}

async fn pair_in(
    link: &str,
    name: &str,
    dir: &Path,
    keychain: &Keychain,
) -> Result<(Remote, String), JoinError> {
    std::fs::create_dir_all(dir).map_err(|error| format!("Could not make {}: {error}.", dir.display()))?;
    let keep = |account: &str, secret: &str| {
        keychain
            .set(account, secret)
            .map(|_| ())
            .map_err(|error| format!("Could not keep the app's token: {error}."))
    };
    match link.trim().parse::<Join>().map_err(|error| sentence(&error.0))? {
        Join::Link(link) => {
            let account = pairing::account(&link.fingerprint.to_string(), Role::Client, name);
            let token = match keychain.get(&account) {
                Ok(Some(token)) if pairing::is_token(&token) => token,
                _ => pairing::new_token(),
            };
            keep(&account, &token)?;
            let credential = Credential::Code {
                code: link.code.clone(),
                token: token.clone(),
            };
            let dialer = Pinned::new(link.endpoint.addr(), link.fingerprint);
            let stream = tokio::time::timeout(CONNECT, dialer.dial())
                .await
                .map_err(|_| format!("{} didn't answer within {}s.", link.endpoint, CONNECT.as_secs()))?
                .map_err(|error| sentence(&error.to_string()))?;
            let commander = handshake(stream, name, &credential)
                .await
                .map_err(|error| reason(&error))?;
            let record = Joined {
                commander: link.endpoint.addr(),
                fingerprint: link.fingerprint.to_string(),
                name: name.to_owned(),
                role: Role::Client,
                joined: now(),
                endpoint: None,
                relay: None,
                addrs: Vec::new(),
                fleet: None,
            };
            record
                .save(dir)
                .map_err(|error| format!("Paired, but could not save it: {error}."))?;
            Ok((
                Remote {
                    commander: link.endpoint.addr(),
                    via: Via::Tls(dialer),
                    token,
                    bind: None,
                },
                commander,
            ))
        }
        Join::Iroh(link) => {
            let target = link.target.clone();
            let record = Joined {
                commander: target.id.to_string(),
                fingerprint: String::new(),
                name: name.to_owned(),
                role: Role::Client,
                joined: now(),
                endpoint: Some(target.id.to_string()),
                relay: Some(target.relay.to_string()),
                addrs: target.addrs.iter().map(ToString::to_string).collect(),
                fleet: None,
            };
            let (account, key_account) = (record.account(), record.key_account());
            let token = match keychain.get(&account) {
                Ok(Some(token)) if pairing::is_token(&token) => token,
                _ => pairing::new_token(),
            };
            let secret = match keychain.get(&key_account) {
                Ok(Some(text)) => ftll_link::iroh::parse_secret(&text).unwrap_or_else(SecretKey::generate),
                _ => SecretKey::generate(),
            };
            keep(&account, &token)?;
            keep(&key_account, &ftll_link::iroh::secret_text(&secret))?;
            let mut options = target.options(secret.clone());
            options.relay_token = Some(pairing::relay_token(&link.code));
            let endpoint = ftll_link::iroh::bind(options)
                .await
                .map_err(|error| sentence(&error.to_string()))?;
            let credential = Credential::Code {
                code: link.code.clone(),
                token: token.clone(),
            };
            let attempt = async {
                let dial = IrohDialer::new(endpoint.clone(), target.addr());
                let stream = tokio::time::timeout(3 * CONNECT, dial.dial())
                    .await
                    .map_err(|_| {
                        format!(
                            "The construct {} didn't answer within {}s.",
                            target.id.fmt_short(),
                            3 * CONNECT.as_secs()
                        )
                    })?
                    .map_err(|error| match ftll_link::iroh::refused(&error) {
                        Some(refusal) => reason(&LinkError::Refused(refusal)),
                        None => sentence(&error.to_string()).into(),
                    })?;
                handshake(stream, name, &credential)
                    .await
                    .map_err(|error| reason(&error))
            };
            let outcome = attempt.await;
            endpoint.close().await;
            let commander = outcome?;
            record
                .save(dir)
                .map_err(|error| format!("Paired, but could not save it: {error}."))?;
            Ok((
                Remote {
                    commander: target.id.fmt_short().to_string(),
                    via: Via::Iroh {
                        target: Box::new(target),
                        secret,
                    },
                    token,
                    bind: None,
                },
                commander,
            ))
        }
        Join::Ask(_) | Join::IrohAsk(_) => Err(check(link).err().unwrap_or_default().into()),
    }
}

// Roles (O2)
/// How often a device waiting for approval asks again.
const ASK_EVERY: Duration = Duration::from_secs(1);
/// How long a device waits for someone to approve it on the commander.
pub const ASK_PATIENCE: Duration = Duration::from_secs(15 * 60);

/// Asks the commander at `target` (found on the LAN) to let this app, as `name`, join, with no
/// pairing code. The commander holds it as pending until someone there approves it, after
/// comparing the six words `phrase` is given once. Waits for that while `cancelled` stays
/// false, for at most [`ASK_PATIENCE`]. A fresh token and key every time: a refused or
/// revoked device's key stays refused.
pub async fn ask_in(
    target: &IrohTarget,
    name: &str,
    dir: &Path,
    keychain: &Keychain,
    phrase: impl Fn(String),
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<(Remote, String), String> {
    ask_to_pair(target, name, dir, keychain, phrase, cancelled)
        .await
        .map_err(|error| error.to_string())
}

async fn ask_to_pair(
    target: &IrohTarget,
    name: &str,
    dir: &Path,
    keychain: &Keychain,
    phrase: impl Fn(String),
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<(Remote, String), JoinError> {
    use std::sync::atomic::Ordering;
    std::fs::create_dir_all(dir).map_err(|error| format!("Could not make {}: {error}.", dir.display()))?;
    let record = Joined {
        commander: target.id.to_string(),
        fingerprint: String::new(),
        name: name.to_owned(),
        role: Role::Client,
        joined: now(),
        endpoint: Some(target.id.to_string()),
        relay: Some(target.relay.to_string()),
        addrs: target.addrs.iter().map(ToString::to_string).collect(),
        fleet: None,
    };
    let token = pairing::new_token();
    let secret = SecretKey::generate();
    let keep = |account: &str, secret: &str| {
        keychain
            .set(account, secret)
            .map(|_| ())
            .map_err(|error| format!("Could not keep the app's token: {error}."))
    };
    let device = *secret.public().as_bytes();
    let endpoint = ftll_link::iroh::bind(target.options(secret.clone()))
        .await
        .map_err(|error| sentence(&error.to_string()))?;
    let dialer = IrohDialer::new(endpoint.clone(), target.addr());
    let mut credential = Credential::Ask(token.clone());
    let mut announced = false;
    let deadline = tokio::time::Instant::now() + ASK_PATIENCE;
    let outcome = loop {
        if cancelled.load(Ordering::SeqCst) {
            break Err("Stopped asking.".into());
        }
        if tokio::time::Instant::now() >= deadline {
            break Err(format!(
                "No one approved this Mac on the construct within {} minutes.",
                ASK_PATIENCE.as_secs() / 60
            )
            .into());
        }
        let attempt = async {
            let stream = tokio::time::timeout(3 * CONNECT, dialer.dial())
                .await
                .map_err(|_| {
                    LinkError::closed(format!(
                        "the construct on {} didn't answer within {}s",
                        target.id.fmt_short(),
                        3 * CONNECT.as_secs()
                    ))
                })?
                .map_err(|error| match ftll_link::iroh::refused(&error) {
                    Some(refusal) => LinkError::Refused(refusal),
                    None => LinkError::closed(error.to_string()),
                })?;
            handshake(stream, name, &credential).await
        };
        match attempt.await {
            Ok(commander) => break Ok(commander),
            Err(LinkError::Refused(refusal)) if refusal.code == ftll_protocol::link::RefusalCode::Pending => {
                if !announced {
                    phrase(pairing::phrase_keys(target.id.as_bytes(), &device));
                    announced = true;
                    credential = Credential::Token(token.clone());
                }
                tokio::time::sleep(ASK_EVERY).await;
            }
            Err(error) => break Err(reason(&error)),
        }
    };
    endpoint.close().await;
    // Unlike a pasted code, every nearby request uses a fresh identity.
    // A refusal must leave an existing pairing's key and token intact.
    let commander = outcome?;
    keep(&record.account(), &token)?;
    keep(&record.key_account(), &ftll_link::iroh::secret_text(&secret))?;
    record
        .save(dir)
        .map_err(|error| format!("Joined, but could not save it: {error}."))?;
    Ok((
        Remote {
            commander: target.id.fmt_short().to_string(),
            via: Via::Iroh {
                target: Box::new(target.clone()),
                secret,
            },
            token,
            bind: None,
        },
        commander,
    ))
}

/// [`ask_in`] with the app's keychain, on a runtime of its own, for a host's background thread.
pub fn ask_blocking(
    nearby: &ftll_link::nearby::Nearby,
    name: &str,
    dir: &Path,
    phrase: impl Fn(String),
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<(Remote, String), JoinError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("Could not start: {error}."))?;
    let keychain = Keychain::open(dir);
    runtime.block_on(ask_to_pair(
        &nearby.target(),
        name,
        dir,
        &keychain,
        phrase,
        cancelled,
    ))
}

/// Roles (O2): watches the LAN for commanders on a thread of its own, telling `seen` each
/// change, until `stop` is set (checked twice a second). Nothing is announced.
pub fn watch_nearby(
    seen: impl Fn(ftll_link::nearby::Seen) + Send + 'static,
    stop: Arc<std::sync::atomic::AtomicBool>,
) -> io::Result<()> {
    use std::sync::atomic::Ordering;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    std::thread::Builder::new()
        .name("ftll-nearby".into())
        .spawn(move || {
            runtime.block_on(async move {
                let mut browser = match ftll_link::nearby::Browser::start().await {
                    Ok(browser) => browser,
                    Err(error) => {
                        tracing::warn!(%error, "could not look for constructs on the LAN");
                        return;
                    }
                };
                while !stop.load(Ordering::SeqCst) {
                    match tokio::time::timeout(Duration::from_millis(500), browser.next()).await {
                        Ok(Some(change)) => seen(change),
                        Ok(None) => return,
                        Err(_) => {}
                    }
                }
            });
        })?;
    Ok(())
}

/// [`join`] on a runtime of its own, for a host's background thread.
pub fn join_blocking(link: &str, name: &str, dir: &Path) -> Result<(Remote, String), JoinError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("Could not start: {error}."))?;
    runtime.block_on(pair_in(link, name, dir, &Keychain::open(dir)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_links_with_a_code_are_taken_and_the_reason_reads_as_a_sentence() {
        let link = format!(
            "ftll://10.0.0.2:7420/#{}.{}",
            pairing::new_code(),
            pairing::Fingerprint([7; 32])
        );
        assert!(check(&link).is_ok(), "{:?}", check(&link));
        let ask = check("ftll://10.0.0.2:7420").unwrap_err();
        assert!(ask.starts_with("That link has no pairing code"), "{ask}");
        let bad = check("ftll://nonsense").unwrap_err();
        assert!(
            !bad.starts_with(char::is_lowercase) && bad.ends_with('.'),
            "{bad}"
        );
    }

    #[tokio::test]
    async fn a_pinned_pairing_returns_the_matching_release_before_trust() {
        use crate::app_update::Skew;
        use ftll_link::{Authenticator, tls::ServerIdentity, transport::tcp::TcpListener};
        use ftll_protocol::link::{Hello, Refusal, RefusalCode, VersionMismatch};

        struct Newer(String);
        impl Authenticator for Newer {
            type Identity = ();
            async fn admit(&self, hello: &Hello) -> Result<(), Refusal> {
                let mut refusal = Refusal::new(RefusalCode::Version, "protocol mismatch");
                refusal.mismatch = Some(VersionMismatch {
                    dialer: hello.protocol,
                    acceptor: hello.protocol + 1,
                    release: self.0.clone(),
                });
                Err(refusal)
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let keys = Keychain::file(dir.path());
        let identity = ServerIdentity::generate().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let link = pairing::PairingLink {
            endpoint: pairing::Endpoint {
                host: "127.0.0.1".into(),
                port: listener.local_addr().unwrap().port(),
            },
            code: pairing::new_code(),
            fingerprint: identity.fingerprint(),
        }
        .to_string();
        let wanted = ftll_release::fake::newer_versions().0;
        let accept = async {
            let stream = listener.accept().await.unwrap();
            let stream = identity.acceptor().unwrap().accept(stream).await.unwrap();
            Link::accept(
                stream,
                LinkConfig::new(Role::Commander, "studio"),
                &Newer(wanted.clone()),
            )
            .await
        };
        let (server, client) = tokio::time::timeout(Duration::from_secs(60), async {
            tokio::join!(accept, pair_in(&link, "laptop", dir.path(), &keys))
        })
        .await
        .unwrap();
        assert!(matches!(server, Err(LinkError::Refused(_))));
        assert!(matches!(client, Err(JoinError::Version(Skew::App(v))) if v == wanted));
        assert!(load_in(dir.path(), &keys).unwrap().is_none());
    }

    #[test]
    fn a_paired_commander_loads_with_its_token_and_forgetting_it_leaves_none() {
        let dir = tempfile::tempdir().unwrap();
        let keychain = Keychain::file(dir.path());
        let fingerprint = pairing::Fingerprint([7; 32]);
        let record = Joined {
            commander: "10.0.0.2:7420".into(),
            fingerprint: fingerprint.to_string(),
            name: "laptop".into(),
            role: Role::Client,
            joined: 1,
            endpoint: None,
            relay: None,
            addrs: Vec::new(),
            fleet: None,
        };
        record.save(dir.path()).unwrap();
        assert!(load_in(dir.path(), &keychain).is_err(), "no token: connect again");
        let token = pairing::new_token();
        keychain.set(&record.account(), &token).unwrap();
        let remote = load_in(dir.path(), &keychain).unwrap().expect("paired");
        assert_eq!(remote.auth(), format!("token:{token}"));
        assert!(
            !format!("{remote:?}").contains(&token),
            "the token stays out of logs"
        );
        assert!(matches!(remote.via, Via::Tls(routes) if routes.fingerprint() == fingerprint));
        std::fs::remove_file(dir.path().join(pairing::JOINED)).unwrap();
        assert!(load_in(dir.path(), &keychain).unwrap().is_none());
    }
}
