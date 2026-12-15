//! A stand-in GitHub for tests: the parts of the REST API [`crate::Source`] reads, and the
//! assets, on loopback. Releases are published to it signed with a throwaway [`Keys`], as the
//! release workflow publishes them.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};

use bytes::Bytes;
use http_body_util::Full;
use hyper::{Request, Response, StatusCode};
use serde_json::json;

use crate::sign::{Keys, sums};

/// Versions newer than this build, for tests that publish a release it should take: the next patch
/// and a nightly of the next minor. Derived from the workspace version, so a version bump never
/// leaves a test offering a release that isn't newer.
pub fn newer_versions() -> (String, String) {
    let current = crate::Version::parse(env!("CARGO_PKG_VERSION")).expect("the workspace version is semver");
    let next = format!("{}.{}.{}", current.major, current.minor, current.patch + 1);
    let nightly = format!(
        "{}.{}.0-nightly.202612150300.gabcdef0",
        current.major,
        current.minor + 1
    );
    (next, nightly)
}

struct Published {
    tag: String,
    prerelease: bool,
    notes: String,
    files: Vec<(String, Vec<u8>)>,
}

#[derive(Default)]
struct State {
    /// Oldest first.
    releases: Vec<Published>,
    /// Requests for the release list, for tests that count checks.
    listed: u64,
}

/// A stand-in GitHub serving releases on loopback until dropped.
pub struct FakeGithub {
    addr: SocketAddr,
    state: Arc<Mutex<State>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeGithub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeGithub {
    /// Starts one on a free loopback port. Needs a Tokio runtime.
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binding loopback");
        let addr = listener.local_addr().expect("an address");
        let state = Arc::new(Mutex::new(State::default()));
        let served = state.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                let state = served.clone();
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |request| {
                        let state = state.clone();
                        async move { Ok::<_, Infallible>(answer(&state, addr, &request)) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Self { addr, state, task }
    }

    /// The API base to point [`crate::Source`] (or [`crate::SOURCE_ENV`]) at.
    pub fn api(&self) -> String {
        format!("http://{}/repos/{}", self.addr, crate::REPO)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Publishes release `tag` with `files`, adding [`crate::SUMS`] signed by `keys` for `tag`.
    pub fn publish(&self, keys: &Keys, tag: &str, notes: &str, files: Vec<(String, Vec<u8>)>) {
        let body = sums(&files);
        let signature = keys.sign(&body, &crate::trusted_comment(tag));
        let mut files = files;
        files.push((crate::SUMS.into(), body));
        files.push((crate::SIGNATURE.into(), signature.into_bytes()));
        self.publish_raw(tag, notes, files);
    }

    /// Publishes release `tag` with exactly `files`: no checksums or signature are added.
    pub fn publish_raw(&self, tag: &str, notes: &str, files: Vec<(String, Vec<u8>)>) {
        let prerelease = tag.contains('-');
        let mut state = self.state();
        state.releases.retain(|release| release.tag != tag);
        state.releases.push(Published {
            tag: tag.into(),
            prerelease,
            notes: notes.into(),
            files,
        });
    }

    /// Replaces file `name` of release `tag` after it was signed.
    pub fn tamper(&self, tag: &str, name: &str, body: Vec<u8>) {
        let mut state = self.state();
        let release = state
            .releases
            .iter_mut()
            .find(|release| release.tag == tag)
            .expect("a published release");
        let file = release
            .files
            .iter_mut()
            .find(|(file, _)| file == name)
            .expect("a published file");
        file.1 = body;
    }

    /// How many times the release list was read.
    pub fn listed(&self) -> u64 {
        self.state().listed
    }
}

fn json_of(addr: SocketAddr, release: &Published) -> serde_json::Value {
    json!({
        "tag_name": release.tag,
        "draft": false,
        "prerelease": release.prerelease,
        "body": release.notes,
        "published_at": "2026-12-15T03:00:00Z",
        "assets": release.files.iter().map(|(name, body)| json!({
            "name": name,
            "size": body.len(),
            "browser_download_url": format!("http://{addr}/download/{}/{name}", release.tag),
        })).collect::<Vec<_>>(),
    })
}

fn answer(
    state: &Mutex<State>,
    addr: SocketAddr,
    request: &Request<hyper::body::Incoming>,
) -> Response<Full<Bytes>> {
    let respond = |status: StatusCode, body: Vec<u8>| {
        Response::builder()
            .status(status)
            .body(Full::new(Bytes::from(body)))
            .expect("a response")
    };
    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
    let path = request.uri().path().to_owned();
    let api = format!("/repos/{}", crate::REPO);
    if path == format!("{api}/releases") {
        state.listed += 1;
        let list: Vec<_> = state.releases.iter().rev().map(|r| json_of(addr, r)).collect();
        return respond(StatusCode::OK, serde_json::to_vec(&list).expect("json"));
    }
    if let Some(tag) = path.strip_prefix(&format!("{api}/releases/tags/")) {
        return match state.releases.iter().find(|release| release.tag == tag) {
            Some(release) => respond(
                StatusCode::OK,
                serde_json::to_vec(&json_of(addr, release)).expect("json"),
            ),
            None => respond(StatusCode::NOT_FOUND, b"{}".to_vec()),
        };
    }
    if let Some((tag, name)) = path
        .strip_prefix("/download/")
        .and_then(|rest| rest.split_once('/'))
    {
        let file = state
            .releases
            .iter()
            .find(|release| release.tag == tag)
            .and_then(|release| release.files.iter().find(|(file, _)| file == name));
        if let Some((_, body)) = file {
            return respond(StatusCode::OK, body.clone());
        }
    }
    respond(StatusCode::NOT_FOUND, b"{}".to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Channel, Error, Source};

    #[tokio::test]
    async fn a_channel_downloads_only_a_signed_untampered_release() {
        let github = FakeGithub::start().await;
        let keys = Keys::generate();
        let source = Source::with_key(&github.api(), &keys.public());
        let asset = || ("ftll-x.tar.gz".to_owned(), b"0.1.1".to_vec());
        github.publish(&keys, "v0.1.1", "Fixes.", vec![asset()]);
        github.publish(
            &keys,
            "v0.2.0-nightly.202612150300.g1a2b3c4",
            "",
            vec![("ftll-x.tar.gz".into(), b"nightly".to_vec())],
        );
        let dir = tempfile::tempdir().unwrap();

        let stable = source.latest(Channel::Stable).await.unwrap().unwrap();
        assert_eq!((stable.tag.as_str(), stable.notes.as_str()), ("v0.1.1", "Fixes."));
        let file = source.fetch(&stable, "ftll-x.tar.gz", dir.path()).await.unwrap();
        assert_eq!(std::fs::read(file).unwrap(), b"0.1.1");
        let nightly = source.latest(Channel::Nightly).await.unwrap().unwrap();
        assert!(nightly.tag.contains("nightly"));

        // A swapped asset is refused and nothing is left behind.
        github.tamper("v0.1.1", "ftll-x.tar.gz", b"evil".to_vec());
        let stable = source.release("v0.1.1").await.unwrap();
        let empty = tempfile::tempdir().unwrap();
        let error = source
            .fetch(&stable, "ftll-x.tar.gz", empty.path())
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Tampered { .. }), "{error}");
        assert_eq!(std::fs::read_dir(empty.path()).unwrap().count(), 0);

        // So is a release signed by someone else, and one with no signature at all.
        github.publish(&Keys::generate(), "v0.1.2", "", vec![asset()]);
        let error = source
            .fetch(
                &source.release("v0.1.2").await.unwrap(),
                "ftll-x.tar.gz",
                dir.path(),
            )
            .await;
        assert!(matches!(error, Err(Error::BadSignature(_))), "{error:?}");
        github.publish_raw("v0.1.3", "", vec![asset()]);
        let error = source
            .fetch(
                &source.release("v0.1.3").await.unwrap(),
                "ftll-x.tar.gz",
                dir.path(),
            )
            .await;
        assert!(matches!(error, Err(Error::Unsigned(_))), "{error:?}");
        assert!(matches!(source.release("v9.9.9").await, Err(Error::NoRelease(_))));
    }
}
