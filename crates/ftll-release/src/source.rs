//! Where releases come from: the GitHub REST API (or a stand-in at [`crate::SOURCE_ENV`]), each
//! request with a deadline and each body with a size limit.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::{Channel, Error, Release, Sums};

/// A whole answer from the API: the release list, the checksums, the signature.
const API_DEADLINE: Duration = Duration::from_secs(30);
/// The longest a download may go without a byte.
const STALL: Duration = Duration::from_secs(60);
const MAX_LIST: u64 = 8 << 20;
const MAX_SUMS: u64 = 64 << 10;
const MAX_SIGNATURE: u64 = 4 << 10;
/// The largest asset FTLL downloads.
pub const MAX_ASSET: u64 = 1 << 30;
/// Releases read from the list, newest first: plenty for the newest of each channel while the
/// nightly workflow keeps only its last seven.
const PER_PAGE: u32 = 50;

/// FTLL's releases, from one API base, checked against the keys it trusts.
#[derive(Debug, Clone)]
pub struct Source {
    api: String,
    keys: Vec<String>,
    client: reqwest::Client,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    size: u64,
    browser_download_url: String,
}

impl GhRelease {
    /// A published release whose tag is `v` and a version. A stable-looking version GitHub marks
    /// as a prerelease is no release of any channel.
    fn into_release(self) -> Option<Release> {
        if self.draft {
            return None;
        }
        let version = semver::Version::parse(self.tag_name.strip_prefix('v')?).ok()?;
        if self.prerelease && version.pre.is_empty() {
            return None;
        }
        Some(Release {
            tag: self.tag_name,
            version,
            notes: self.body.unwrap_or_default(),
            published: self.published_at,
            assets: self
                .assets
                .into_iter()
                .map(|asset| crate::Asset {
                    name: asset.name,
                    url: asset.browser_download_url,
                    size: asset.size,
                })
                .collect(),
        })
    }
}

impl Source {
    /// FTLL's own releases: [`crate::GITHUB_API`], or [`crate::SOURCE_ENV`]'s; [`crate::PUBLIC_KEYS`],
    /// or in a debug build [`crate::KEY_ENV`]'s.
    pub fn github() -> Self {
        Self::at(&std::env::var(crate::SOURCE_ENV).unwrap_or_else(|_| crate::GITHUB_API.to_owned()))
    }

    /// The releases at API base `api` (`https://api.github.com/repos/OWNER/NAME` or a stand-in),
    /// checked against FTLL's key.
    pub fn at(api: &str) -> Self {
        let mut source = Self::with_key(api, crate::PUBLIC_KEY);
        source.keys = crate::PUBLIC_KEYS.iter().map(|key| (*key).to_owned()).collect();
        if cfg!(debug_assertions)
            && let Ok(key) = std::env::var(crate::KEY_ENV)
        {
            source.keys = vec![key];
        }
        source
    }

    /// The releases at `api`, checked against `key` (minisign's base64).
    pub fn with_key(api: &str, key: &str) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(concat!("ftll-updater/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(20))
            .build()
            .expect("an HTTP client");
        Self {
            api: api.trim_end_matches('/').to_owned(),
            keys: vec![key.to_owned()],
            client,
        }
    }

    /// The API base.
    pub fn api(&self) -> &str {
        &self.api
    }

    async fn get(&self, url: &str, limit: u64, what: &str) -> Result<Vec<u8>, Error> {
        let network = |error: reqwest::Error| Error::Network {
            url: url.to_owned(),
            reason: error.to_string(),
        };
        let fetch = async {
            let mut response = self
                .client
                .get(url)
                .header("Accept", "application/vnd.github+json")
                .send()
                .await
                .map_err(network)?;
            if !response.status().is_success() {
                return Err(Error::Status {
                    url: url.to_owned(),
                    status: response.status().as_u16(),
                });
            }
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(network)? {
                if body.len() as u64 + chunk.len() as u64 > limit {
                    return Err(Error::TooLarge {
                        what: what.to_owned(),
                        limit,
                    });
                }
                body.extend_from_slice(&chunk);
            }
            Ok(body)
        };
        tokio::time::timeout(API_DEADLINE, fetch)
            .await
            .map_err(|_| Error::Network {
                url: url.to_owned(),
                reason: format!("no answer within {} s", API_DEADLINE.as_secs()),
            })?
    }

    /// The published releases, newest first as GitHub lists them.
    pub async fn releases(&self) -> Result<Vec<Release>, Error> {
        let url = format!("{}/releases?per_page={PER_PAGE}", self.api);
        let body = self.get(&url, MAX_LIST, "the release list").await?;
        let list: Vec<GhRelease> =
            serde_json::from_slice(&body).map_err(|error| Error::Unreadable(error.to_string()))?;
        Ok(list.into_iter().filter_map(GhRelease::into_release).collect())
    }

    /// The newest release `channel` offers, if there is one.
    pub async fn latest(&self, channel: Channel) -> Result<Option<Release>, Error> {
        let releases = self.releases().await?;
        Ok(crate::newest(&releases, channel).cloned())
    }

    /// The release tagged `tag`.
    pub async fn release(&self, tag: &str) -> Result<Release, Error> {
        let url = format!("{}/releases/tags/{tag}", self.api);
        let body = match self.get(&url, MAX_LIST, "the release").await {
            Err(Error::Status { status: 404, .. }) => return Err(Error::NoRelease(tag.to_owned())),
            other => other?,
        };
        let release: GhRelease =
            serde_json::from_slice(&body).map_err(|error| Error::Unreadable(error.to_string()))?;
        release
            .into_release()
            .ok_or_else(|| Error::NoRelease(tag.to_owned()))
    }

    /// `release`'s checksums, once its signature verifies.
    pub async fn sums(&self, release: &Release) -> Result<Sums, Error> {
        let (Some(sums), Some(signature)) = (release.asset(crate::SUMS), release.asset(crate::SIGNATURE))
        else {
            return Err(Error::Unsigned(release.tag.clone()));
        };
        let body = self.get(&sums.url, MAX_SUMS, crate::SUMS).await?;
        let signature = self.get(&signature.url, MAX_SIGNATURE, crate::SIGNATURE).await?;
        let signature = String::from_utf8(signature).map_err(|_| Error::BadSignature("not text".into()))?;
        let mut refusal = None;
        for key in &self.keys {
            match crate::verify_sums(&body, &signature, key, &release.tag) {
                Ok(sums) => return Ok(sums),
                Err(error) => refusal = refusal.or(Some(error)),
            }
        }
        Err(refusal.unwrap_or_else(|| Error::BadSignature("no key to check it with".into())))
    }

    /// Downloads `release`'s asset `name` to `dest`, checked against `sums`. A file that isn't the
    /// one signed is removed and refused.
    pub async fn download(
        &self,
        release: &Release,
        sums: &Sums,
        name: &str,
        dest: &Path,
    ) -> Result<(), Error> {
        let missing = || Error::NoAsset {
            tag: release.tag.clone(),
            asset: name.to_owned(),
        };
        let expected = sums.get(name).ok_or_else(missing)?.to_owned();
        let asset = release.asset(name).ok_or_else(missing)?;
        if asset.size > MAX_ASSET {
            return Err(Error::TooLarge {
                what: name.to_owned(),
                limit: MAX_ASSET,
            });
        }
        let partial = dest.with_extension("partial");
        let result = self.stream(&asset.url, name, &partial).await;
        let sum = match result {
            Ok(sum) => sum,
            Err(error) => {
                let _ = tokio::fs::remove_file(&partial).await;
                return Err(error);
            }
        };
        if sum != expected {
            let _ = tokio::fs::remove_file(&partial).await;
            return Err(Error::Tampered {
                asset: name.to_owned(),
            });
        }
        tokio::fs::rename(&partial, dest).await?;
        Ok(())
    }

    /// Streams `url` into `to`, returning its SHA-256.
    async fn stream(&self, url: &str, name: &str, to: &Path) -> Result<String, Error> {
        let network = |reason: String| Error::Network {
            url: url.to_owned(),
            reason,
        };
        let mut response = tokio::time::timeout(API_DEADLINE, self.client.get(url).send())
            .await
            .map_err(|_| network("no answer".into()))?
            .map_err(|error| network(error.to_string()))?;
        if !response.status().is_success() {
            return Err(Error::Status {
                url: url.to_owned(),
                status: response.status().as_u16(),
            });
        }
        let mut file = tokio::fs::File::create(to).await?;
        let mut hasher = Sha256::new();
        let mut written = 0u64;
        loop {
            let chunk = tokio::time::timeout(STALL, response.chunk())
                .await
                .map_err(|_| network(format!("stalled for {} s", STALL.as_secs())))?
                .map_err(|error| network(error.to_string()))?;
            let Some(chunk) = chunk else { break };
            written += chunk.len() as u64;
            if written > MAX_ASSET {
                return Err(Error::TooLarge {
                    what: name.to_owned(),
                    limit: MAX_ASSET,
                });
            }
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
        }
        file.sync_all().await?;
        Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }

    /// Verifies `release` and downloads its asset `name` into `dir`, returning the file.
    pub async fn fetch(&self, release: &Release, name: &str, dir: &Path) -> Result<PathBuf, Error> {
        let sums = self.sums(release).await?;
        let dest = dir.join(name);
        self.download(release, &sums, name, &dest).await?;
        Ok(dest)
    }
}
