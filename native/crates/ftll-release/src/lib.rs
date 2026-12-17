//! FTLL's releases on GitHub (U7): which release a channel offers, whether a release is really
//! ours, and its assets downloaded and unpacked. See `docs/RELEASING.md` for the design and the
//! research behind it.
//!
//! - **Channels.** [`Channel::Stable`] is the newest `vX.Y.Z` release; [`Channel::Nightly`] is the
//!   newest of those and the `vX.Y.Z-nightly.…` prereleases the nightly workflow publishes.
//! - **Signatures.** Every release carries [`SUMS`] (sha256sum's format) and [`SIGNATURE`], a
//!   minisign Ed25519 signature of it whose trusted comment is `ftll <tag>`. The public key is
//!   compiled in ([`PUBLIC_KEYS`]). Nothing is installed unless the signature verifies, the trusted
//!   comment names the release it came with (so an old release's signed sums can't stand in for a
//!   newer one's), and the asset's SHA-256 is the one signed.
//! - **Transport.** The GitHub REST API for the list, and each asset's download URL. Every request
//!   has a deadline and every body a size limit.

pub mod install;
pub mod service;
mod source;
mod unpack;

#[cfg(feature = "sign")]
pub mod fake;
#[cfg(feature = "sign")]
pub mod sign;

use serde::{Deserialize, Serialize};

pub use semver::Version;
pub use source::Source;
pub use unpack::{unpack_app, unpack_binary};

/// Where FTLL is released.
pub const REPO: &str = "dan-myles/ftll";
/// The GitHub REST API for [`REPO`].
pub const GITHUB_API: &str = "https://api.github.com/repos/dan-myles/ftll";
/// The minisign public key (Ed25519, key id `47BE98E5D6A2EE08`) releases are signed with. Its
/// secret half is the `FTLL_UPDATE_KEY` Actions secret.
pub const PUBLIC_KEY: &str = "RWQI7qLW5Zi+R61gczpq803Cay00EtXpn1ecRTtAjjPrufGSu65uBpoV";
/// Every key a release's [`SIGNATURE`] may verify with. Two only while a key is rotated
/// (`docs/UPDATES.md`): builds trusting both ship first, then the secret changes.
pub const PUBLIC_KEYS: &[&str] = &[PUBLIC_KEY];
/// Every release's checksums, `sha256sum`'s format.
pub const SUMS: &str = "SHA256SUMS";
/// The minisign signature of [`SUMS`].
pub const SIGNATURE: &str = "SHA256SUMS.minisig";
/// The macOS app, zipped with `ditto -c -k --keepParent`.
pub const APP_ASSET: &str = "FTLL-macos-arm64.zip";
/// Another API base than [`GITHUB_API`]: a mirror, or a test's stand-in GitHub. Signatures are
/// checked the same, so a source is never trusted.
pub const SOURCE_ENV: &str = "FTLL_UPDATE_SOURCE";
/// Debug builds only: another public key, for tests that sign their own releases. Release builds
/// ignore it.
pub const KEY_ENV: &str = "FTLL_UPDATE_PUBKEY";

/// The version a link's `software` names (`ftll 0.1.0 (build 1a2b3c4d5e6f)`), if it names one.
pub fn version_of(software: &str) -> Option<Version> {
    let rest = software.strip_prefix("ftll ")?;
    Version::parse(rest.split_whitespace().next()?).ok()
}

/// The tag a version is released under.
pub fn tag_of(version: &Version) -> String {
    format!("v{version}")
}

/// The trusted comment a release's signature must carry.
pub fn trusted_comment(tag: &str) -> String {
    format!("ftll {tag}")
}

/// Which releases a machine follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// `vX.Y.Z` releases only.
    #[default]
    Stable,
    /// The nightly prereleases too: whichever is newest.
    Nightly,
}

impl Channel {
    pub const ALL: [Channel; 2] = [Channel::Stable, Channel::Nightly];

    pub fn name(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Nightly => "nightly",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|channel| channel.name() == text)
    }

    /// Whether this channel offers `version`.
    pub fn admits(self, version: &Version) -> bool {
        version.pre.is_empty() || (self == Channel::Nightly && version.pre.as_str().starts_with("nightly."))
    }
}

/// This machine's Rust target, as release assets name it, if FTLL is released for it.
pub fn target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-gnu"),
        _ => None,
    }
}

/// The `ftll` binary's asset for `target`: a gzipped tar holding `ftll` at its root.
pub fn binary_asset_for(target: &str) -> String {
    format!("ftll-{target}.tar.gz")
}

/// This machine's `ftll` asset, if FTLL is released for it.
pub fn binary_asset() -> Option<String> {
    target().map(binary_asset_for)
}

/// One release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub version: Version,
    /// Its notes, Markdown.
    pub notes: String,
    /// When it was published, RFC 3339.
    pub published: Option<String>,
    pub assets: Vec<Asset>,
}

impl Release {
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// The newest release `channel` offers.
pub fn newest(releases: &[Release], channel: Channel) -> Option<&Release> {
    releases
        .iter()
        .filter(|release| channel.admits(&release.version))
        .max_by(|a, b| a.version.cmp(&b.version))
}

/// A release's checksums, verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sums(Vec<(String, String)>);

impl Sums {
    /// The SHA-256 (hex) signed for `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(file, _)| file == name)
            .map(|(_, sum)| sum.as_str())
    }
}

/// Checks that `signature` signs `sums` with `key` for release `tag`, and reads them.
pub fn verify_sums(sums: &[u8], signature: &str, key: &str, tag: &str) -> Result<Sums, Error> {
    let key = minisign_verify::PublicKey::from_base64(key)
        .map_err(|error| Error::BadSignature(format!("the public key: {error}")))?;
    let signature = minisign_verify::Signature::decode(signature)
        .map_err(|error| Error::BadSignature(error.to_string()))?;
    key.verify(sums, &signature, false)
        .map_err(|error| Error::BadSignature(error.to_string()))?;
    let wanted = trusted_comment(tag);
    if signature.trusted_comment() != wanted {
        return Err(Error::WrongRelease {
            signed: signature.trusted_comment().to_owned(),
            wanted,
        });
    }
    let text = std::str::from_utf8(sums).map_err(|_| Error::BadSignature("SHA256SUMS isn't text".into()))?;
    let mut parsed = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let (sum, name) = line
            .split_once(char::is_whitespace)
            .ok_or_else(|| Error::BadSignature(format!("a line SHA256SUMS can't have: {line}")))?;
        let name = name.trim_start().trim_start_matches('*');
        if sum.len() != 64 || !sum.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::BadSignature(format!("not a SHA-256: {sum}")));
        }
        parsed.push((name.to_owned(), sum.to_ascii_lowercase()));
    }
    Ok(Sums(parsed))
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("couldn't reach {url}: {reason}")]
    Network { url: String, reason: String },
    #[error("{url} answered {status}")]
    Status { url: String, status: u16 },
    #[error("GitHub's answer wasn't a release list: {0}")]
    Unreadable(String),
    #[error("there's no release {0}")]
    NoRelease(String),
    #[error("release {tag} has no {asset}")]
    NoAsset { tag: String, asset: String },
    #[error("release {0} isn't signed, so it won't be installed")]
    Unsigned(String),
    #[error("the release's signature doesn't verify: {0}")]
    BadSignature(String),
    #[error("the signature is for another release ({signed:?}, not {wanted:?})")]
    WrongRelease { signed: String, wanted: String },
    #[error("{asset} isn't the file that was signed")]
    Tampered { asset: String },
    #[error("{what} is larger than {limit} bytes")]
    TooLarge { what: String, limit: u64 },
    #[error("unpacking: {0}")]
    Unpack(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl Error {
    /// Whether the release itself is wrong (unsigned, tampered, signed for another release) rather
    /// than unreachable: trying again won't help.
    pub fn refused(&self) -> bool {
        matches!(
            self,
            Error::Unsigned(_) | Error::BadSignature(_) | Error::WrongRelease { .. } | Error::Tampered { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> Release {
        Release {
            tag: tag.into(),
            version: Version::parse(&tag[1..]).unwrap(),
            notes: String::new(),
            published: None,
            assets: Vec::new(),
        }
    }

    #[test]
    fn stable_takes_the_newest_release_and_nightly_the_newest_of_either() {
        let releases = [
            release("v0.1.0"),
            release("v0.2.0-nightly.202612150300.g1a2b3c4"),
            release("v0.1.1"),
            release("v0.2.0-nightly.202612160300.g5d6e7f8"),
            release("v0.2.0-rc.1"),
        ];
        assert_eq!(newest(&releases, Channel::Stable).unwrap().tag, "v0.1.1");
        assert_eq!(
            newest(&releases, Channel::Nightly).unwrap().tag,
            "v0.2.0-nightly.202612160300.g5d6e7f8"
        );
        // Once 0.2.0 ships it passes every one of its nightlies.
        let shipped = [releases[3].clone(), release("v0.2.0")];
        assert_eq!(newest(&shipped, Channel::Nightly).unwrap().tag, "v0.2.0");
        assert_eq!(
            version_of("ftll 0.1.0 (build 1a2b3c4d5e6f)"),
            Some(Version::new(0, 1, 0))
        );
        assert_eq!(version_of("opencode 2.4.6"), None);
    }

    #[test]
    fn checksums_signed_by_the_minisign_cli_as_the_workflow_does_verify() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cli-signed");
        let read = |name: &str| std::fs::read_to_string(format!("{dir}/{name}")).unwrap();
        let (sums, signature, key) = (read("SHA256SUMS"), read("SHA256SUMS.minisig"), read("key.pub"));
        let verified = verify_sums(sums.as_bytes(), &signature, key.trim(), "v0.1.0").unwrap();
        assert!(verified.get("ftll-x.tar.gz").is_some());
        assert!(verify_sums(sums.as_bytes(), &signature, PUBLIC_KEY, "v0.1.0").is_err());
    }
}
