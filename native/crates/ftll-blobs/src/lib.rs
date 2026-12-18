//! Blobs: content-addressed files, `<dir>/<sha256>`, moved on lanes. The commander and every
//! satellite keep their blobs in one of these stores.
//!
//! `blob.get` opens a lane, answers with its ticket, and sends the file once the client accepts.
//! `blob.put` accepts the client's lane, writes the bytes to a temporary file while hashing them,
//! and moves it into place only when the size and SHA-256 match. Names are validated hex digests
//! ([`BlobId`]), so no client path ever reaches the filesystem. Files are read and written through
//! `tokio::fs`, which keeps blocking calls off the runtime's workers.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ftll_link::{IncomingRequest, Lane, LaneReceiver, Link, LinkError};
use ftll_protocol::lane::{BlobId, LaneKind, LaneTicket, MAX_BLOB};
use ftll_protocol::{ClientRequest, ErrorCode, Reply, Request, RequestId, RpcError};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Bytes read from a blob file per lane send.
const READ_CHUNK: usize = 256 * 1024;
/// How long a finished side waits for the other side to end its direction of the lane.
const LINGER: Duration = Duration::from_secs(10);
/// How long another machine gets to start answering a blob request, plus a second per megabyte.
const LINK_WAIT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct Blobs {
    dir: PathBuf,
}

fn from_link(error: LinkError) -> RpcError {
    match error {
        LinkError::Remote(error) => error,
        other => RpcError::internal(other),
    }
}

impl Blobs {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn path(&self, blob: &BlobId) -> PathBuf {
        self.dir.join(blob.as_str())
    }

    /// Removes staged uploads a crash left in `<dir>/tmp` (a finished one is renamed out of it,
    /// and a failed one removes itself). Blocking; called at start-up, before anything uploads.
    /// Returns how many were removed.
    pub fn sweep_staged(&self) -> std::io::Result<usize> {
        sweep(&self.dir.join("tmp"))
    }

    /// Whether the blob is here. Blocking.
    pub fn has(&self, blob: &BlobId) -> bool {
        self.path(blob).is_file()
    }

    /// Stores `bytes`, returning their id. Blocking; for tests and small local writes.
    pub fn store(&self, bytes: &[u8]) -> std::io::Result<BlobId> {
        let blob = BlobId::parse(&hex(&Sha256::digest(bytes))).expect("a sha-256 digest");
        if !self.has(&blob) {
            std::fs::create_dir_all(self.dir.join("tmp"))?;
            let temp = self.staging(blob.as_str());
            std::fs::write(&temp, bytes)?;
            std::fs::rename(&temp, self.path(&blob))?;
        }
        Ok(blob)
    }

    /// A file to fill and then [`Blobs::store_file`]: under the store's `tmp`, so a crash leaves
    /// nothing a sweep doesn't remove.
    pub fn staged_file(&self, what: &str) -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(self.dir.join("tmp"))?;
        Ok(self.staging(what))
    }

    /// Moves `file` (from [`Blobs::staged_file`]) into the store, hashing it as it reads, and
    /// returns its id and size. Blocking.
    pub fn store_file(&self, file: &Path) -> std::io::Result<(BlobId, u64)> {
        use std::io::Read;
        let mut reader = std::fs::File::open(file)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; READ_CHUNK];
        let mut size = 0u64;
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            size += read as u64;
            hasher.update(&buffer[..read]);
        }
        let blob = BlobId::parse(&hex(&hasher.finalize())).expect("a sha-256 digest");
        if self.has(&blob) {
            std::fs::remove_file(file)?;
        } else {
            std::fs::rename(file, self.path(&blob))?;
        }
        Ok((blob, size))
    }

    /// A unique name under the store's `tmp`, starting with `what`.
    fn staging(&self, what: &str) -> PathBuf {
        self.dir
            .join("tmp")
            .join(format!("{what}.{}", uuid::Uuid::new_v4().simple()))
    }

    // Loadouts
    /// Takes the blob on the lane of `ticket`, which the other side of `link` opened, and stores
    /// it once its size and SHA-256 match: how a satellite fetches a skill file its commander
    /// names.
    pub async fn fetch(
        &self,
        link: &Link,
        ticket: &LaneTicket,
        blob: &BlobId,
        size: u64,
    ) -> Result<(), RpcError> {
        if size > MAX_BLOB {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                format!("a blob may be at most {MAX_BLOB} bytes"),
            ));
        }
        let lane = link.accept_lane(ticket).await.map_err(from_link)?;
        self.receive(lane, blob, size).await
    }

    /// Takes `blob` from `lane`, which another side opened, and stores it once its size and hash
    /// match.
    pub async fn take(&self, lane: Lane, blob: &BlobId, size: u64) -> Result<(), RpcError> {
        self.receive(lane, blob, size).await
    }

    /// Fetches `blob` from the machine on `link` into this store, checking its size and hash.
    pub async fn fetch_from(&self, link: &Link, blob: &BlobId, size: u64) -> Result<(), RpcError> {
        let request = ClientRequest::new(
            RequestId(format!("blob-{}", uuid::Uuid::new_v4().simple())),
            Request::BlobGet { blob: blob.clone() },
        );
        let wait = LINK_WAIT + Duration::from_secs(size / 1_000_000);
        let reply: Reply = tokio::time::timeout(wait, link.request(&request))
            .await
            .map_err(|_| RpcError::new(ErrorCode::Unreachable, "the machine didn't answer in time"))?
            .map_err(from_link)?;
        let Reply::Blob { ticket, size: sent } = reply else {
            return Err(RpcError::internal(
                "the machine answered a blob request with something else",
            ));
        };
        if sent != size {
            return Err(RpcError::internal(format!(
                "blob {blob} is {sent} bytes, not {size}"
            )));
        }
        let lane = link.accept_lane(&ticket).await.map_err(from_link)?;
        tokio::time::timeout(wait, self.take(lane, blob, size))
            .await
            .map_err(|_| RpcError::new(ErrorCode::Unreachable, "the blob took too long"))?
    }

    /// Sends `blob` from this store to the machine on `link`.
    pub async fn push_to(&self, link: &Link, blob: &BlobId, size: u64) -> Result<(), RpcError> {
        let file = tokio::fs::File::open(self.path(blob))
            .await
            .map_err(RpcError::internal)?;
        let (ticket, pending) = link.open_lane(LaneKind::Blob, Some(size)).map_err(from_link)?;
        let request = ClientRequest::new(
            RequestId(format!("blob-{}", uuid::Uuid::new_v4().simple())),
            Request::BlobPut {
                blob: blob.clone(),
                size,
                ticket,
            },
        );
        let wait = LINK_WAIT + Duration::from_secs(size / 1_000_000);
        let reply = link.request::<_, Reply>(&request);
        let send = async {
            let lane = pending.accepted().await?;
            send_file(lane, file, size).await
        };
        // The reply decides: the machine may answer without reading (it has the blob already).
        let outcome = tokio::time::timeout(wait, async {
            tokio::select! {
                replied = reply => replied.map(|_| ()).map_err(from_link),
                _ = async {
                    if let Err(error) = send.await {
                        tracing::debug!(%error, "a blob's send ended early");
                    }
                    std::future::pending::<()>().await
                } => unreachable!(),
            }
        })
        .await;
        outcome.map_err(|_| RpcError::new(ErrorCode::Unreachable, "the blob took too long"))?
    }

    /// Answers `request` with a lane ticket, then sends the blob on it. Returns at once.
    pub fn get(&self, request: IncomingRequest, link: Link, blob: BlobId) {
        let path = self.path(&blob);
        tokio::spawn(async move {
            let file = match tokio::fs::File::open(&path).await {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    let _ = request.fail(RpcError::new(ErrorCode::NotFound, format!("no blob {blob}")));
                    return;
                }
                Err(error) => {
                    let _ = request.fail(RpcError::internal(error));
                    return;
                }
            };
            let size = match file.metadata().await {
                Ok(metadata) => metadata.len(),
                Err(error) => {
                    let _ = request.fail(RpcError::internal(error));
                    return;
                }
            };
            let (ticket, pending) = match link.open_lane(LaneKind::Blob, Some(size)) {
                Ok(opened) => opened,
                Err(error) => {
                    let _ = request.fail(from_link(error));
                    return;
                }
            };
            if request.reply(&Reply::Blob { ticket, size }).is_err() {
                return;
            }
            let sent = async {
                let lane = pending.accepted().await?;
                send_file(lane, file, size).await
            };
            if let Err(error) = sent.await {
                tracing::debug!(%blob, %error, "a blob was not sent in full");
            }
        });
    }

    /// Takes the blob from the client's lane, stores it, then answers `request`. Returns at once.
    pub fn put(&self, request: IncomingRequest, link: Link, blob: BlobId, size: u64, ticket: LaneTicket) {
        let blobs = self.clone();
        tokio::spawn(async move {
            let stored = async {
                if size > MAX_BLOB {
                    return Err(RpcError::new(
                        ErrorCode::BadRequest,
                        format!("a blob may be at most {MAX_BLOB} bytes"),
                    ));
                }
                let lane = link.accept_lane(&ticket).await.map_err(from_link)?;
                if tokio::fs::try_exists(blobs.path(&blob)).await.unwrap_or(false) {
                    // Already here: dropping the lane tells the client to stop sending.
                    drop(lane);
                    return Ok(());
                }
                blobs.receive(lane, &blob, size).await
            };
            let outcome = tokio::select! {
                outcome = stored => outcome,
                _ = request.cancelled() => return,
            };
            let _ = match outcome {
                Ok(()) => request.reply(&Reply::Accepted),
                Err(error) => request.fail(error),
            };
        });
    }

    async fn receive(&self, lane: Lane, blob: &BlobId, size: u64) -> Result<(), RpcError> {
        let (mut tx, mut rx) = lane.split();
        // Nothing goes back to the client on this lane.
        tx.finish().map_err(from_link)?;
        let staging = self.dir.join("tmp");
        tokio::fs::create_dir_all(&staging)
            .await
            .map_err(RpcError::internal)?;
        let temp = Staged(Some(self.staging(blob.as_str())));
        let path = temp.0.clone().expect("staged");
        write_verified(&mut rx, &path, blob, size).await?;
        tokio::fs::rename(&path, self.path(blob))
            .await
            .map_err(RpcError::internal)?;
        temp.keep();
        Ok(())
    }
}

/// Removes every file in `staging`, if it exists. Blocking.
fn sweep(staging: &std::path::Path) -> std::io::Result<usize> {
    let entries = match std::fs::read_dir(staging) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    let mut removed = 0;
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            std::fs::remove_file(entry.path())?;
            removed += 1;
        }
    }
    if removed > 0 {
        tracing::info!(removed, staging = %staging.display(), "removed uploads a crash left half done");
    }
    Ok(removed)
}

/// A temporary file removed when dropped, however the transfer ends (an error, a cancelled
/// request), unless kept.
struct Staged(Option<PathBuf>);

impl Staged {
    fn keep(mut self) {
        self.0 = None;
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if let Some(path) = self.0.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move {
                let _ = tokio::fs::remove_file(path).await;
            });
        }
    }
}

async fn write_verified(
    rx: &mut LaneReceiver,
    temp: &std::path::Path,
    blob: &BlobId,
    size: u64,
) -> Result<(), RpcError> {
    let mut file = tokio::fs::File::create(temp).await.map_err(RpcError::internal)?;
    let mut hasher = Sha256::new();
    let mut received = 0u64;
    while let Some(chunk) = rx.recv().await.map_err(from_link)? {
        received += chunk.len() as u64;
        if received > size {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                format!("the blob is longer than the {size} bytes announced"),
            ));
        }
        hasher.update(&chunk);
        file.write_all(&chunk).await.map_err(RpcError::internal)?;
    }
    if received != size {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            format!("the blob ended after {received} of {size} bytes"),
        ));
    }
    let digest = hex(&hasher.finalize());
    if digest != blob.as_str() {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            format!("the bytes hash to {digest}, not {blob}"),
        ));
    }
    file.flush().await.map_err(RpcError::internal)?;
    file.sync_all().await.map_err(RpcError::internal)?;
    Ok(())
}

/// Sends `size` bytes of `file` on `lane`, then waits briefly for the other side to end its
/// direction.
pub async fn send_file(lane: Lane, mut file: tokio::fs::File, size: u64) -> Result<(), LinkError> {
    let (mut tx, mut rx) = lane.split();
    let mut buffer = vec![0u8; READ_CHUNK];
    let mut left = size;
    while left > 0 {
        let want = READ_CHUNK.min(usize::try_from(left).unwrap_or(READ_CHUNK));
        let read = file
            .read(&mut buffer[..want])
            .await
            .map_err(|error| LinkError::lane_reset(format!("reading the blob: {error}")))?;
        if read == 0 {
            return Err(LinkError::lane_reset("the blob file is shorter than it was"));
        }
        tx.send(&buffer[..read]).await?;
        left -= read as u64;
    }
    tx.finish()?;
    // Dropping the lane before the client ends its direction would reset it.
    let _ = tokio::time::timeout(LINGER, async {
        while rx.recv().await?.is_some() {}
        Ok::<_, LinkError>(())
    })
    .await;
    Ok(())
}

/// Lowercase hex, as [`BlobId`]s are written.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)] as char);
        out.push(DIGITS[usize::from(byte & 0xf)] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    /// C2b: an upload a crash cut off leaves its staged file; start-up removes it and keeps the
    /// blobs stored.
    #[test]
    fn start_up_sweeps_uploads_a_crash_left() {
        let dir = tempfile::tempdir().unwrap();
        let blobs = super::Blobs::new(dir.path().to_owned());
        assert_eq!(blobs.sweep_staged().unwrap(), 0, "nothing staged yet");
        std::fs::create_dir_all(dir.path().join("tmp")).unwrap();
        std::fs::write(dir.path().join("tmp").join("abc.123"), b"half").unwrap();
        std::fs::write(dir.path().join("abc"), b"kept").unwrap();
        assert_eq!(blobs.sweep_staged().unwrap(), 1);
        assert_eq!(std::fs::read_dir(dir.path().join("tmp")).unwrap().count(), 0);
        assert!(dir.path().join("abc").is_file());
    }

    /// No name from a link reaches the filesystem outside the store. A request names its blob as a
    /// [`BlobId`](ftll_protocol::lane::BlobId), which only 64 lowercase hex digits decode to, so a
    /// request carrying anything else fails to decode before the store sees it; and every path
    /// the store builds is a direct child of its folder.
    #[test]
    fn no_name_from_a_link_reaches_the_filesystem_outside_the_store() {
        let requests = |blob: &str| {
            let ticket = serde_json::json!({"lane": 5, "kind": "blob", "size": 3, "route": "link"});
            [
                serde_json::json!({"kind": "blob_get", "blob": blob}),
                serde_json::json!({"kind": "blob_put", "blob": blob, "size": 3, "ticket": ticket}),
            ]
        };
        let good = "0f".repeat(32);
        for request in requests(&good) {
            assert!(
                serde_json::from_value::<ftll_protocol::Request>(request.clone()).is_ok(),
                "a valid name decodes: {request}"
            );
        }
        let hex63 = "a".repeat(63);
        let hostile = [
            "../../etc/passwd".to_owned(),
            "/etc/passwd".to_owned(),
            "..".to_owned(),
            ".".to_owned(),
            String::new(),
            "tmp".to_owned(),
            format!("../{}", "a".repeat(61)),
            format!("{hex63}/"),
            format!("{hex63}\\"),
            format!("{hex63}\0"),
            "A".repeat(64),
            "a".repeat(65),
            hex63,
        ];
        for name in &hostile {
            for request in requests(name) {
                assert!(
                    serde_json::from_value::<ftll_protocol::Request>(request.clone()).is_err(),
                    "a request naming {name:?} must not decode: {request}"
                );
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let blobs = super::Blobs::new(dir.path().to_owned());
        let blob = ftll_protocol::lane::BlobId::parse(&good).unwrap();
        let path = blobs.path(&blob);
        assert_eq!(path.parent(), Some(dir.path()));
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some(good.as_str())
        );
    }
}
