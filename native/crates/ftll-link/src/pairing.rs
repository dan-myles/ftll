//! Pairing: what a commander hands a new machine or app, and what both ends derive from it.
//!
//! - A commander's identity is the SHA-256 [`Fingerprint`] of its self-signed certificate
//!   ([`crate::tls`]). A device pins it when it pairs.
//! - A [`PairingLink`] (`ftll://<host>:<port>/#<code>.<fingerprint>`) carries where the commander
//!   is, a one-time code, and the fingerprint to pin. `ftll pair` prints one; `ftll join` takes it.
//! - Secrets (pairing codes, device tokens, the local token) are random bytes in lowercase
//!   [`base32`]. Commanders store only their [`hash`].
//! - A device that asks to join without a code is approved by a person, after both screens show
//!   the same six-word [`phrase`], derived from the commander's fingerprint and the device's key
//!   (the hash of the token it will use). A machine in between would present another fingerprint,
//!   so the phrases would differ.
//! - Over iroh the commander's identity is its [`EndpointId`](crate::iroh::EndpointId) instead, and
//!   an [`IrohLink`] (`ftll://<endpoint-id>?relay=…&addr=…#<code>`) carries it, how to reach it,
//!   and the code. QUIC proves the key, so there is no fingerprint; the comparison phrase comes
//!   from both sides' keys ([`phrase_keys`]).

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use ftll_protocol::link::Role;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// How pairing links start.
pub const SCHEME: &str = "ftll://";
/// Random bytes in a pairing code: 128 bits.
pub const CODE_BYTES: usize = 16;
/// Random bytes in a device token or the local token: 256 bits.
pub const TOKEN_BYTES: usize = 32;
/// Characters of a code in base32.
pub const CODE_CHARS: usize = base32::len(CODE_BYTES);
/// Characters of a token in base32.
pub const TOKEN_CHARS: usize = base32::len(TOKEN_BYTES);
/// Words in a comparison phrase.
pub const PHRASE_WORDS: usize = 6;

/// Lowercase RFC 4648 base32 without padding: compact in a link or QR code, and easy to read
/// aloud, with no `0`/`o` or `1`/`l` to confuse.
pub mod base32 {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

    /// Characters needed for `bytes` bytes.
    pub const fn len(bytes: usize) -> usize {
        (bytes * 8).div_ceil(5)
    }

    pub fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(len(bytes.len()));
        let (mut buffer, mut bits) = (0u32, 0u32);
        for &byte in bytes {
            buffer = (buffer << 8) | u32::from(byte);
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                out.push(ALPHABET[((buffer >> bits) & 31) as usize] as char);
            }
        }
        if bits > 0 {
            out.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
        }
        out
    }

    /// Decodes exactly what [`encode`] makes: lowercase, no padding, no leftover bits set.
    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(text.len() * 5 / 8);
        let (mut buffer, mut bits) = (0u32, 0u32);
        for byte in text.bytes() {
            let value = match byte {
                b'a'..=b'z' => byte - b'a',
                b'2'..=b'7' => byte - b'2' + 26,
                _ => return None,
            };
            buffer = (buffer << 5) | u32::from(value);
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                out.push((buffer >> bits) as u8);
            }
            buffer &= (1 << bits) - 1;
        }
        // Leftover bits are padding: fewer than 5, all zero, so each byte string has one spelling.
        (bits < 5 && buffer == 0).then_some(out)
    }
}

/// Fills `N` bytes from the operating system's secure random source.
pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    // Without a working OS random source no secret this module makes would be safe; there is
    // nothing sensible to fall back to.
    getrandom::fill(&mut bytes).expect("the operating system's random source failed");
    bytes
}

/// A fresh one-time pairing code: 128 random bits.
pub fn new_code() -> String {
    base32::encode(&random::<CODE_BYTES>())
}

/// A fresh device or local token: 256 random bits.
pub fn new_token() -> String {
    base32::encode(&random::<TOKEN_BYTES>())
}

/// Whether `text` has the shape of a token: [`TOKEN_CHARS`] base32 characters.
pub fn is_token(text: &str) -> bool {
    text.len() == TOKEN_CHARS && base32::decode(text).is_some_and(|bytes| bytes.len() == TOKEN_BYTES)
}

/// Whether `text` has the shape of a pairing code: [`CODE_CHARS`] base32 characters.
pub fn is_code(text: &str) -> bool {
    text.len() == CODE_CHARS && base32::decode(text).is_some_and(|bytes| bytes.len() == CODE_BYTES)
}

/// What a commander stores for a secret (a code or a token) instead of the secret itself.
///
/// Secrets are 128 or 256 random bits, so a plain SHA-256 is enough: there is no dictionary to
/// try, and a slow hash would only slow down every connect. The prefix keeps these hashes apart
/// from any other SHA-256 of the same bytes.
pub fn hash(secret: &str) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"ftll-secret-v1\0");
    digest.update(secret.as_bytes());
    digest.finalize().into()
}

/// A device's key for the comparison phrase: the hash of the token it will use, which is also
/// what the commander stores for it.
pub fn device_key(token: &str) -> [u8; 32] {
    hash(token)
}

/// The SHA-256 of a commander's certificate: its identity.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    /// The fingerprint of a DER-encoded certificate.
    pub fn of(certificate: &[u8]) -> Self {
        Self(Sha256::digest(certificate).into())
    }

    /// Reads a fingerprint in base32 (as in links) or hex, with or without `:` separators.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some(bytes) = base32::decode(text) {
            return bytes.try_into().ok().map(Self);
        }
        let hex: String = text.chars().filter(|c| *c != ':').collect();
        if hex.len() != 64 || !hex.is_ascii() {
            return None;
        }
        let mut bytes = [0u8; 32];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).ok()?;
        }
        Some(Self(bytes))
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&base32::encode(&self.0))
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({self})")
    }
}

/// The six words both screens show before a person approves a device that asked to join.
pub fn phrase(commander: &Fingerprint, device_key: &[u8; 32]) -> [&'static str; PHRASE_WORDS] {
    let mut digest = Sha256::new();
    digest.update(b"ftll-compare-v1\0");
    digest.update(commander.0);
    digest.update(device_key);
    let digest = digest.finalize();
    std::array::from_fn(|index| WORDS[usize::from(digest[index])])
}

/// [`phrase`] as one line, words separated by spaces.
pub fn phrase_text(commander: &Fingerprint, device_key: &[u8; 32]) -> String {
    phrase(commander, device_key).join(" ")
}

/// What a device about to pair presents to the commander's relay, which carries only the
/// commander's own devices: the hash of its pairing code, so the relay can tell it from a
/// stranger without the code crossing to it.
pub fn relay_token(code: &str) -> String {
    base32::encode(&hash(code))
}

/// The six words for a device that asked to join over iroh: from the commander's key and the
/// device's, each proven to the other by QUIC's handshake.
pub fn phrase_keys(commander: &[u8; 32], device: &[u8; 32]) -> String {
    let mut digest = Sha256::new();
    digest.update(b"ftll-compare-v2\0");
    digest.update(commander);
    digest.update(device);
    let digest = digest.finalize();
    let words: [&str; PHRASE_WORDS] = std::array::from_fn(|index| WORDS[usize::from(digest[index])]);
    words.join(" ")
}

/// How a device reaches a commander over iroh, as a pairing link says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrohTarget {
    pub id: crate::iroh::EndpointId,
    /// The relay, in the link's words: `None` for none, or a [`RelayHint`].
    pub relay: RelayHint,
    /// Direct addresses to try first.
    pub addrs: Vec<std::net::SocketAddr>,
}

/// Which relay a link says to use, and how to trust it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayHint {
    /// No relay: direct addresses and the LAN only (`relay=off`, or no `relay`).
    Off,
    /// The commander's own relay at this URL, whose TLS key is the commander's (`relay=<url>`).
    Commander(crate::iroh::RelayUrl),
    /// n0's public relays and DNS (`relay=n0`).
    N0,
    /// A relay the user runs, with a public certificate (`relay=pub:<url>`).
    Public(crate::iroh::RelayUrl),
}

impl RelayHint {
    /// The [`crate::iroh::Relay`] a device uses to reach the commander `owner`.
    pub fn relay(&self, owner: crate::iroh::EndpointId) -> crate::iroh::Relay {
        match self {
            RelayHint::Off => crate::iroh::Relay::Off,
            RelayHint::Commander(url) => crate::iroh::Relay::Commander {
                url: url.clone(),
                owner,
            },
            RelayHint::N0 => crate::iroh::Relay::N0,
            RelayHint::Public(url) => crate::iroh::Relay::Url(url.clone()),
        }
    }

    /// The commander's own relay URL, if that is the hint.
    pub fn url(&self) -> Option<crate::iroh::RelayUrl> {
        match self {
            RelayHint::Commander(url) | RelayHint::Public(url) => Some(url.clone()),
            _ => None,
        }
    }

    pub fn parse(text: &str) -> Result<Self, BadLink> {
        let bad = |what: &str| {
            BadLink(format!(
                "the relay in the link ({what:?}) is damaged; copy the whole link again"
            ))
        };
        match text {
            "" | "off" => Ok(RelayHint::Off),
            "n0" => Ok(RelayHint::N0),
            other => {
                let (public, url) = match other.strip_prefix("pub:") {
                    Some(url) => (true, url),
                    None => (false, other),
                };
                if !url.starts_with("https://") && !url.starts_with("http://") {
                    return Err(bad(other));
                }
                let url: crate::iroh::RelayUrl = url.parse().map_err(|_| bad(other))?;
                Ok(if public {
                    RelayHint::Public(url)
                } else {
                    RelayHint::Commander(url)
                })
            }
        }
    }
}

impl fmt::Display for RelayHint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RelayHint::Off => f.write_str("off"),
            RelayHint::N0 => f.write_str("n0"),
            RelayHint::Commander(url) => f.write_str(url.as_str().trim_end_matches('/')),
            RelayHint::Public(url) => write!(f, "pub:{}", url.as_str().trim_end_matches('/')),
        }
    }
}

/// A pairing link over iroh: `ftll://<endpoint-id>?relay=<url>&addr=<ip:port>#<code>`. The code
/// sits in the fragment, as in [`PairingLink`].
#[derive(Clone, PartialEq, Eq)]
pub struct IrohLink {
    pub target: IrohTarget,
    pub code: String,
}

/// The code is a secret: debug output never shows it.
impl fmt::Debug for IrohLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IrohLink")
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

/// Percent-encodes what would end a query value.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'%' | b'&' | b'#' | b'=' | b'?' | b' ' | b'+' => out.push_str(&format!("%{byte:02X}")),
            _ => out.push(byte as char),
        }
    }
    out
}

fn unescape(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = text.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

impl IrohTarget {
    /// The link's text before the fragment.
    fn base(&self) -> String {
        let mut text = format!("{SCHEME}{}", self.id);
        let mut params = Vec::new();
        if self.relay != RelayHint::Off {
            params.push(format!("relay={}", escape(&self.relay.to_string())));
        }
        for addr in &self.addrs {
            params.push(format!("addr={}", escape(&addr.to_string())));
        }
        if !params.is_empty() {
            text.push('?');
            text.push_str(&params.join("&"));
        }
        text
    }

    /// How a device with `secret` sets up its endpoint to reach this commander: its relay, pinned
    /// to the commander's key when it is the commander's own, and mDNS for the LAN.
    pub fn options(&self, secret: crate::iroh::SecretKey) -> crate::iroh::Options {
        let mut options = crate::iroh::Options::new(secret, self.relay.relay(self.id));
        options.commander = Some(self.id);
        options
    }

    /// Where to dial: the id, the relay URL, and the direct addresses.
    pub fn addr(&self) -> crate::iroh::EndpointAddr {
        crate::iroh::endpoint_addr(self.id, self.relay.url(), &self.addrs)
    }

    fn parse(authority: &str, query: Option<&str>) -> Result<Self, BadLink> {
        let id = crate::iroh::parse_id(authority.trim_end_matches('/')).ok_or_else(|| {
            BadLink("the construct's key in the link is damaged; copy the whole link again".into())
        })?;
        let mut relay = RelayHint::Off;
        let mut addrs = Vec::new();
        for pair in query.unwrap_or("").split('&').filter(|pair| !pair.is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = unescape(value).ok_or_else(|| BadLink(format!("{pair:?} in the link is damaged")))?;
            match key {
                "relay" => relay = RelayHint::parse(&value)?,
                "addr" if addrs.len() < MAX_ADDRS => addrs.push(
                    value
                        .parse()
                        .map_err(|_| BadLink(format!("{value:?} in the link is not an address and port")))?,
                ),
                "addr" => {}
                // Hints a later FTLL adds are skipped.
                _ => {}
            }
        }
        Ok(Self { id, relay, addrs })
    }
}

/// `ftll://<key>?relay=…&addr=…`: how to reach the commander, with no code.
impl fmt::Display for IrohTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.base())
    }
}

/// The most direct addresses a link carries.
pub const MAX_ADDRS: usize = 8;

impl fmt::Display for IrohLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.target.base(), self.code)
    }
}

impl FromStr for IrohLink {
    type Err = BadLink;

    fn from_str(text: &str) -> Result<Self, BadLink> {
        match Join::from_str(text)? {
            Join::Iroh(link) => Ok(link),
            _ => Err(BadLink(
                "that is not an iroh pairing link (ftll://<key>…#<code>)".into(),
            )),
        }
    }
}

/// Why a pairing link didn't read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct BadLink(pub String);

/// Where a commander listens: a host (name, IPv4 or IPv6) and a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
}

impl Endpoint {
    /// `host:port`, with an IPv6 host in brackets, ready to dial.
    pub fn addr(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// Reads `host:port` or `[v6]:port`.
    pub fn parse(text: &str) -> Result<Self, BadLink> {
        let (host, port) = if let Some(rest) = text.strip_prefix('[') {
            let (host, rest) = rest
                .split_once(']')
                .ok_or_else(|| BadLink(format!("{text:?} opens a [ without closing it")))?;
            let port = rest
                .strip_prefix(':')
                .ok_or_else(|| BadLink(format!("{text:?} has no port after the address")))?;
            (host, port)
        } else {
            text.rsplit_once(':')
                .ok_or_else(|| BadLink(format!("{text:?} has no port; write it as host:port")))?
        };
        let valid_host = !host.is_empty()
            && host.len() <= 253
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_' | '%'));
        if !valid_host {
            return Err(BadLink(format!("{host:?} is not a host name or address")));
        }
        let port = port
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .ok_or_else(|| BadLink(format!("{port:?} is not a port")))?;
        Ok(Self {
            host: host.to_owned(),
            port,
        })
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.addr())
    }
}

/// `ftll://<host>:<port>/#<code>.<fingerprint>`: everything a device needs to pair.
///
/// The code and fingerprint sit in the fragment, which a browser that's handed the link never
/// sends anywhere.
#[derive(Clone, PartialEq, Eq)]
pub struct PairingLink {
    pub endpoint: Endpoint,
    pub code: String,
    pub fingerprint: Fingerprint,
}

impl fmt::Display for PairingLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{SCHEME}{}/#{}.{}", self.endpoint, self.code, self.fingerprint)
    }
}

/// The code is a secret: debug output never shows it.
impl fmt::Debug for PairingLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairingLink")
            .field("endpoint", &self.endpoint)
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

impl FromStr for PairingLink {
    type Err = BadLink;

    fn from_str(text: &str) -> Result<Self, BadLink> {
        match Join::from_str(text)? {
            Join::Link(link) => Ok(link),
            Join::Ask(_) | Join::IrohAsk(_) => Err(BadLink(
                "the link has no code and fingerprint after #; copy the whole link `ftll pair` printed"
                    .into(),
            )),
            Join::Iroh(_) => Err(BadLink("that is an iroh pairing link, not a TCP one".into())),
        }
    }
}

/// What `ftll join` was given: a whole pairing link, or only where a commander is, to ask a
/// person there to approve this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Join {
    Link(PairingLink),
    Ask(Endpoint),
    /// An iroh pairing link: the commander's key, how to reach it, and a code.
    Iroh(IrohLink),
    /// Only the commander's key and how to reach it: ask a person there to approve this device.
    IrohAsk(IrohTarget),
}

impl FromStr for Join {
    type Err = BadLink;

    fn from_str(text: &str) -> Result<Self, BadLink> {
        let text = text.trim();
        if text.len() > 1024 {
            return Err(BadLink("that is far too long to be a pairing link".into()));
        }
        let rest = text.strip_prefix(SCHEME).unwrap_or(text);
        let (authority, fragment) = match rest.split_once('#') {
            Some((authority, fragment)) => (authority, Some(fragment)),
            None => (rest, None),
        };
        // `<64 hex>` before any `?` is a commander's iroh key.
        let (key, query) = match authority.split_once('?') {
            Some((key, query)) => (key, Some(query)),
            None => (authority, None),
        };
        let key = key.trim_end_matches('/');
        if key.len() == 64 && key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            let target = IrohTarget::parse(key, query)?;
            return match fragment.filter(|fragment| !fragment.is_empty()) {
                None => Ok(Join::IrohAsk(target)),
                Some(code) if is_code(code) => Ok(Join::Iroh(IrohLink {
                    target,
                    code: code.to_owned(),
                })),
                Some(_) => Err(BadLink(
                    "the pairing code in the link is damaged; copy the whole link again".into(),
                )),
            };
        }
        let endpoint = Endpoint::parse(authority.trim_end_matches('/'))?;
        let Some(fragment) = fragment.filter(|fragment| !fragment.is_empty()) else {
            return Ok(Join::Ask(endpoint));
        };
        let (code, fingerprint) = fragment.split_once('.').ok_or_else(|| {
            BadLink("the part after # should be <code>.<fingerprint>; copy the whole link".into())
        })?;
        if !is_code(code) {
            return Err(BadLink(
                "the pairing code in the link is damaged; copy the whole link again".into(),
            ));
        }
        let fingerprint = Fingerprint::parse(fingerprint).ok_or_else(|| {
            BadLink("the fingerprint in the link is damaged; copy the whole link again".into())
        })?;
        Ok(Join::Link(PairingLink {
            endpoint,
            code: code.to_owned(),
            fingerprint,
        }))
    }
}

/// The commander's data folder, under FTLL's data folder (`~/.ftll`).
pub const COMMANDER_FOLDER: &str = "commander";
/// The local token, in the commander's data folder. Only this machine's user can read it.
pub const LOCAL_TOKEN: &str = "local.token";

/// Where this machine's commander may keep its local token, seen from another data folder `dir`:
/// inside it (a satellite in `~/.ftll` finds `~/.ftll/commander`), then beside it (a satellite in
/// `<root>/sat-1` finds `<root>/commander`).
pub fn local_token_near(dir: &Path) -> Vec<PathBuf> {
    let mut paths = vec![dir.join(COMMANDER_FOLDER).join(LOCAL_TOKEN)];
    if let Some(parent) = dir.parent() {
        paths.push(parent.join(COMMANDER_FOLDER).join(LOCAL_TOKEN));
    }
    paths
}

/// Reads a local token file, if it holds one.
pub fn read_local_token(path: &Path) -> io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(token) if is_token(token.trim()) => Ok(Some(token.trim().to_owned())),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The record a device keeps of the commander it joined, as `commander.json` in its data
/// folder. The token is not here: it is in the keychain, under [`Joined::account`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joined {
    /// Where to dial: `host:port`.
    pub commander: String,
    /// The commander's certificate fingerprint, pinned.
    pub fingerprint: String,
    /// The name this device paired with; a satellite must register as it.
    pub name: String,
    pub role: Role,
    /// When it joined, in Unix milliseconds.
    pub joined: i64,
    // iroh
    /// The commander's iroh key, when this device joined over iroh. `fingerprint` is then empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    /// The relay, as the pairing link named it ([`RelayHint`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
    /// Over iroh, direct addresses refreshed on each connection. Over pinned TCP, ordered
    /// fallback addresses after `commander`, supplied locally at join time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addrs: Vec<String>,
    // Fleet roles (F1)
    /// A satellite's roles from `ftll join --as`/`--roles`, sent as it registers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fleet: Option<Vec<ftll_protocol::fleet::Duty>>,
}

/// The joined record's file name.
pub const JOINED: &str = "commander.json";

impl Joined {
    pub fn load(dir: &Path) -> io::Result<Option<Self>> {
        let path = dir.join(JOINED);
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "{} is damaged ({error}); join the construct again",
                        path.display()
                    ),
                )
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, dir: &Path) -> io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        crate::tls::write_private(&dir.join(JOINED), &json)
    }

    /// The keychain account holding this device's token for this commander.
    pub fn account(&self) -> String {
        let commander = self.endpoint.as_deref().unwrap_or(&self.fingerprint);
        account(commander, self.role, &self.name)
    }

    /// The keychain account holding this device's iroh secret key for this commander.
    pub fn key_account(&self) -> String {
        format!("{}.iroh", self.account())
    }

    /// How to reach the commander over iroh, when this device joined that way.
    pub fn iroh(&self) -> Option<Result<IrohTarget, BadLink>> {
        let endpoint = self.endpoint.as_deref()?;
        Some((|| {
            let id = crate::iroh::parse_id(endpoint)
                .ok_or_else(|| BadLink(format!("the construct key {endpoint:?} is damaged")))?;
            let relay = RelayHint::parse(self.relay.as_deref().unwrap_or("off"))?;
            let addrs = self.addrs.iter().filter_map(|addr| addr.parse().ok()).collect();
            Ok(IrohTarget { id, relay, addrs })
        })())
    }

    pub fn pin(&self) -> Option<Fingerprint> {
        Fingerprint::parse(&self.fingerprint)
    }
}

/// The keychain account for a device `name` in `role` paired with the commander `fingerprint`.
pub fn account(fingerprint: &str, role: Role, name: &str) -> String {
    let role = match role {
        Role::Client => "client",
        Role::Satellite => "satellite",
        Role::Commander => "commander",
    };
    format!("{fingerprint}.{role}.{name}")
}

/// 256 short, distinct words, one per byte value.
#[rustfmt::skip]
pub const WORDS: [&str; 256] = [
    "acorn", "actor", "alarm", "album", "alpha", "amber", "angle", "apple", "arena", "arrow", "atlas", "audio", "autumn", "bacon", "badge", "bamboo",
    "banjo", "barge", "basil", "basin", "beach", "beacon", "berry", "bison", "blade", "blaze", "bloom", "board", "bottle", "brain", "brass", "bread",
    "brick", "bridge", "broom", "brush", "bucket", "cabin", "cable", "cactus", "camel", "candle", "canoe", "canyon", "carbon", "cargo", "carpet", "castle",
    "cedar", "cello", "chalk", "charm", "cherry", "chess", "chief", "cider", "cinema", "circus", "citrus", "clay", "cliff", "clock", "cloud", "clover",
    "coast", "cobra", "cocoa", "comet", "coral", "cotton", "cougar", "crane", "crater", "crayon", "creek", "cricket", "crown", "cumin", "daisy", "dance",
    "delta", "denim", "desert", "diamond", "dolphin", "donkey", "dragon", "drum", "eagle", "easel", "echo", "eclipse", "elbow", "ember", "empire", "engine",
    "falcon", "fern", "ferry", "fiddle", "field", "finch", "flame", "flute", "focus", "forest", "fossil", "fox", "frost", "fudge", "galaxy", "garden",
    "garlic", "gecko", "ginger", "glacier", "globe", "goose", "grape", "gravel", "guitar", "hammer", "harbor", "hazel", "helmet", "heron", "hollow", "honey",
    "hornet", "husky", "igloo", "iris", "island", "ivory", "jacket", "jaguar", "jelly", "jungle", "kayak", "kettle", "kiwi", "koala", "ladder", "lagoon",
    "lamp", "lantern", "laser", "lemon", "lilac", "lion", "lizard", "llama", "lobster", "lotus", "lunar", "magnet", "mango", "maple", "marble", "meadow",
    "melon", "meteor", "mint", "mirror", "monkey", "mosaic", "moss", "muffin", "nectar", "needle", "nickel", "noodle", "nutmeg", "oasis", "ocean", "olive",
    "onion", "opal", "orbit", "orchid", "otter", "owl", "paddle", "palm", "panda", "paper", "parrot", "pasta", "peach", "pebble", "pepper", "piano",
    "pickle", "pilot", "planet", "plum", "pocket", "polar", "pony", "poppy", "prism", "pumpkin", "puzzle", "quartz", "quill", "rabbit", "radar", "radio",
    "raven", "reef", "ribbon", "river", "robin", "rocket", "rose", "ruby", "saddle", "salmon", "sandal", "satin", "scarf", "shadow", "shell", "silver",
    "sketch", "sloth", "snow", "sonar", "spice", "spider", "spruce", "squid", "stamp", "stone", "storm", "sugar", "summit", "sunset", "swan", "tango",
    "tiger", "timber", "toast", "topaz", "torch", "tulip", "tundra", "turtle", "velvet", "violet", "walnut", "walrus", "willow", "wizard", "yogurt", "zebra",
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn base32_round_trips_every_length_and_rejects_other_spellings() {
        for len in 0..40 {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            let text = base32::encode(&bytes);
            assert_eq!(text.len(), base32::len(len));
            assert_eq!(base32::decode(&text), Some(bytes));
        }
        assert_eq!(base32::encode(b"f"), "my");
        assert_eq!(base32::encode(b"foobar"), "mzxw6ytboi");
        // Uppercase, padding, digits outside 2-7, and set leftover bits are all refused.
        assert_eq!(base32::decode("MY"), None);
        assert_eq!(base32::decode("my======"), None);
        assert_eq!(base32::decode("m1"), None);
        assert_eq!(base32::decode("mz"), None);
    }

    #[test]
    fn secrets_have_their_lengths_and_differ() {
        let (a, b) = (new_token(), new_token());
        assert!(is_token(&a) && is_token(&b) && a != b);
        assert_eq!(a.len(), TOKEN_CHARS);
        let code = new_code();
        assert!(is_code(&code) && !is_token(&code) && !is_code(&a));
        assert_eq!(code.len(), CODE_CHARS);
    }

    #[test]
    fn hashes_are_stable_and_never_the_secret() {
        let token = "a".repeat(TOKEN_CHARS);
        assert_eq!(hash(&token), hash(&token));
        assert_ne!(hash(&token), hash(&"b".repeat(TOKEN_CHARS)));
        // Domain-separated: not the bare SHA-256 of the secret.
        let bare: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        assert_ne!(hash(&token), bare);
        assert_eq!(device_key(&token), hash(&token));
    }

    #[test]
    fn the_phrase_depends_on_both_keys_and_has_six_known_words() {
        assert_eq!(WORDS.len(), 256);
        assert_eq!(
            WORDS.iter().collect::<HashSet<_>>().len(),
            256,
            "words are distinct"
        );
        assert!(
            WORDS
                .iter()
                .all(|word| word.len() <= 7 && word.chars().all(|c| c.is_ascii_lowercase()))
        );

        let commander = Fingerprint([7; 32]);
        let device = device_key(&"c".repeat(TOKEN_CHARS));
        let phrase = phrase(&commander, &device);
        assert_eq!(phrase, super::phrase(&commander, &device), "deterministic");
        assert_eq!(phrase.len(), PHRASE_WORDS);
        // Another commander (one in the middle) or another device gives another phrase.
        assert_ne!(phrase, super::phrase(&Fingerprint([8; 32]), &device));
        assert_ne!(
            phrase,
            super::phrase(&commander, &device_key(&"d".repeat(TOKEN_CHARS)))
        );
        // A fixed vector, so a change to the derivation is a deliberate one.
        assert_eq!(
            phrase_text(&Fingerprint([0; 32]), &[0; 32]),
            "cliff glacier empire polar bacon forest"
        );
        assert_eq!(phrase_text(&commander, &device).split(' ').count(), 6);
    }

    #[test]
    fn fingerprints_read_back_from_base32_and_hex() {
        let fingerprint = Fingerprint::of(b"certificate");
        assert_eq!(Fingerprint::parse(&fingerprint.to_string()), Some(fingerprint));
        let hex: String = fingerprint.0.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(Fingerprint::parse(&hex), Some(fingerprint));
        let colons: Vec<String> = fingerprint.0.iter().map(|b| format!("{b:02X}")).collect();
        assert_eq!(Fingerprint::parse(&colons.join(":")), Some(fingerprint));
        assert_eq!(Fingerprint::parse("abc"), None);
        assert_eq!(Fingerprint::parse(&"é".repeat(32)), None);
    }

    #[test]
    fn links_round_trip_and_explain_what_is_wrong() {
        let link = PairingLink {
            endpoint: Endpoint {
                host: "192.168.1.4".into(),
                port: 7420,
            },
            code: new_code(),
            fingerprint: Fingerprint::of(b"cert"),
        };
        let text = link.to_string();
        assert!(text.starts_with("ftll://192.168.1.4:7420/#"));
        assert_eq!(text.parse::<PairingLink>(), Ok(link.clone()));
        assert!(
            !format!("{link:?}").contains(&link.code),
            "debug output hides the code"
        );

        let v6 = PairingLink {
            endpoint: Endpoint {
                host: "fd7a:115c::1".into(),
                port: 9,
            },
            ..link.clone()
        };
        assert!(v6.to_string().starts_with("ftll://[fd7a:115c::1]:9/#"));
        assert_eq!(v6.to_string().parse::<PairingLink>(), Ok(v6));

        // Without the fragment it's a request to be approved.
        assert_eq!(
            "ftll://studio.example.lan:7420".parse::<Join>(),
            Ok(Join::Ask(Endpoint {
                host: "studio.example.lan".into(),
                port: 7420
            }))
        );
        assert_eq!(
            "10.0.0.2:7420/".parse::<Join>(),
            Ok(Join::Ask(Endpoint {
                host: "10.0.0.2".into(),
                port: 7420
            }))
        );

        let fingerprint = link.fingerprint.to_string();
        for (bad, says) in [
            ("ftll://host/#x.y".to_owned(), "no port"),
            ("ftll://host:0/".to_owned(), "not a port"),
            ("ftll://ho st:1/".to_owned(), "not a host"),
            (format!("ftll://h:1/#{}", link.code), "<code>.<fingerprint>"),
            (
                format!("ftll://h:1/#short.{fingerprint}"),
                "code in the link is damaged",
            ),
            (
                format!("ftll://h:1/#{}.zz", link.code),
                "fingerprint in the link is damaged",
            ),
            ("x".repeat(1100), "too long"),
        ] {
            let error = bad.parse::<Join>().unwrap_err();
            assert!(error.0.contains(says), "{bad:?}: {error}");
        }
        assert!(
            "ftll://h:1/"
                .parse::<PairingLink>()
                .unwrap_err()
                .0
                .contains("no code")
        );
    }

    #[test]
    fn iroh_links_round_trip_with_their_hints() {
        let id = crate::iroh::SecretKey::generate().public();
        let link = IrohLink {
            target: IrohTarget {
                id,
                relay: RelayHint::Commander("https://192.168.1.4:7421".parse().unwrap()),
                addrs: vec![
                    "192.168.1.4:7420".parse().unwrap(),
                    "[fd7a::1]:7420".parse().unwrap(),
                ],
            },
            code: new_code(),
        };
        let text = link.to_string();
        assert!(
            text.starts_with(&format!("ftll://{id}?relay=https://192.168.1.4:7421")),
            "{text}"
        );
        assert!(text.ends_with(&format!("#{}", link.code)));
        assert_eq!(text.parse::<IrohLink>(), Ok(link.clone()));
        assert!(!format!("{link:?}").contains(&link.code));

        for relay in [
            RelayHint::Off,
            RelayHint::N0,
            RelayHint::Public("https://relay.example.com".parse().unwrap()),
        ] {
            let link = IrohLink {
                target: IrohTarget {
                    relay,
                    ..link.target.clone()
                },
                ..link.clone()
            };
            assert_eq!(link.to_string().parse::<IrohLink>(), Ok(link));
        }

        // The key alone asks to be approved.
        assert_eq!(
            format!("ftll://{id}").parse::<Join>(),
            Ok(Join::IrohAsk(IrohTarget {
                id,
                relay: RelayHint::Off,
                addrs: Vec::new()
            }))
        );
        let damaged = format!("ftll://{id}#nope").parse::<Join>().unwrap_err();
        assert!(damaged.0.contains("code"), "{damaged}");
        let bad_relay = format!("ftll://{id}?relay=gopher://x#{}", link.code)
            .parse::<Join>()
            .unwrap_err();
        assert!(bad_relay.0.contains("relay"), "{bad_relay}");
    }

    #[test]
    fn key_phrases_depend_on_both_keys() {
        let (a, b, c) = ([1u8; 32], [2u8; 32], [3u8; 32]);
        assert_eq!(phrase_keys(&a, &b), phrase_keys(&a, &b));
        assert_ne!(phrase_keys(&a, &b), phrase_keys(&a, &c));
        assert_ne!(phrase_keys(&a, &b), phrase_keys(&c, &b));
        assert_eq!(phrase_keys(&a, &b).split(' ').count(), PHRASE_WORDS);
    }
}
