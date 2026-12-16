//! The release a new machine installs, verified on the commander with U7's `ftll-release`: the
//! release's `SHA256SUMS` must carry a minisign signature from a trusted key, bound to its tag,
//! and the Linux tarball's SHA-256 is taken from it. The VM then refuses any other bytes
//! ([`crate::bootstrap`]).
//!
//! The release installed is this commander's own version, so a machine's satellite always matches
//! the commander that made it, which is what the ready check compares.

use crate::bootstrap::{Artifact, Check, Pins};
use crate::drive::Pinner;
use crate::provider::BoxFuture;

/// Boat machines are x86_64 Linux.
pub const TARGET: &str = "x86_64-unknown-linux-gnu";

/// OpenCode's Linux x64 package at the version FTLL supports, pinned by its npm registry integrity
/// (registry.npmjs.org/@opencode/cli-linux-x64/2.4.6, `dist.integrity`).
pub fn opencode() -> (String, Artifact) {
    (
        "2.4.6".into(),
        Artifact {
            url: "https://registry.npmjs.org/@opencode/cli-linux-x64/-/cli-linux-x64-2.4.6.tgz".into(),
            check: Check::Sha512Integrity(
                "sha512-yTgIhVV52NAgbbRQZ+p/Y7nhGIXLuqJQXjE6LpVXjll77YsjFdpOrx1wXWHfswXoZHnwpY4MEKf5Kz40eBBU6g=="
                    .into(),
            ),
        },
    )
}

pub struct ReleasePinner {
    pub source: ftll_release::Source,
    /// The tag to install: `v` and this commander's version.
    pub tag: String,
    pub opencode_version: String,
    pub opencode: Artifact,
    /// Lets a test's loopback release be fetched over plain HTTP. Off for real machines.
    pub allow_http: bool,
}

impl ReleasePinner {
    /// This commander's own release, on GitHub.
    pub fn github(version: &str) -> Self {
        let (opencode_version, opencode) = opencode();
        Self {
            source: ftll_release::Source::github(),
            tag: format!("v{}", version.trim_start_matches('v')),
            opencode_version,
            opencode,
            allow_http: false,
        }
    }
}

impl Pinner for ReleasePinner {
    fn pins(&self) -> BoxFuture<'_, Result<Pins, String>> {
        Box::pin(async move {
            let release = self.source.release(&self.tag).await.map_err(|error| match error {
                ftll_release::Error::NoRelease(_) => format!(
                    "This construct is FTLL {}, which has no published release to install on a new machine. \
                     Update the construct to a released version first.",
                    self.tag
                ),
                other => format!("Couldn't read FTLL release {}: {other}", self.tag),
            })?;
            let sums = self.source.sums(&release).await.map_err(|error| {
                if error.refused() {
                    format!(
                        "FTLL release {} isn't signed by a trusted key, so it won't be installed: {error}",
                        self.tag
                    )
                } else {
                    format!("Couldn't check FTLL release {}: {error}", self.tag)
                }
            })?;
            let name = ftll_release::binary_asset_for(TARGET);
            let sha256 = sums
                .get(&name)
                .ok_or_else(|| format!("FTLL release {} has no signed {name}.", self.tag))?;
            let asset = release
                .asset(&name)
                .ok_or_else(|| format!("FTLL release {} has no {name} to download.", self.tag))?;
            let https = asset.url.starts_with("https://");
            if !https && !(self.allow_http && asset.url.starts_with("http://")) {
                return Err(format!("FTLL release {} isn't served over HTTPS.", self.tag));
            }
            Ok(Pins {
                ftll_version: self.tag.clone(),
                ftll: Artifact {
                    url: asset.url.clone(),
                    check: Check::Sha256(sha256.to_owned()),
                },
                opencode_version: self.opencode_version.clone(),
                opencode: self.opencode.clone(),
                protocols: if https { "=https".into() } else { "=http".into() },
            })
        })
    }
}
