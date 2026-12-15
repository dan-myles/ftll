//! The commander's blobs: content-addressed files, `<data>/blobs/<sha256>`, moved on lanes. Skill
//! files live here (a client stores them with `blob.put`, a satellite fetches the ones its bundle
//! names with `config.blob`); artifacts and transfer bundles will too.
//!
//! As on a satellite: `blob.get` opens a lane, answers with its ticket and sends the file once
//! the other side accepts; `blob.put` accepts the client's lane, writes to a temporary file while
//! hashing, and moves it into place only when the size and SHA-256 match. Names are validated
//! digests ([`BlobId`]), so no path from a link reaches the filesystem.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ftll_link::{IncomingRequest, Lane, LaneReceiver, Link, LinkError};
use ftll_protocol::lane::{BlobId, LaneKind, LaneTicket, MAX_BLOB};
use ftll_protocol::{ErrorCode, Reply, RpcError};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Under the commander's data folder.
pub const FOLDER: &str = "blobs";
/// Bytes read from a blob file per lane send.
const READ_CHUNK: usize = 256 * 1024;
/// How long a finished side waits for the other to end its direction of the lane.
const LINGER: Duration = Duration::from_secs(10);

static STAGED: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct Blobs {
    dir: PathBuf,
}

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

fn from_link(error: LinkError) -> RpcError {
    match error {
        LinkError::Remote(error) => error,
        other => internal(other),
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
    /// and a failed one removes itself). Blocking; called when the commander opens, before
    /// anything uploads. Returns how many were removed.
    pub fn sweep_staged(&self) -> std::io::Result<usize> {
        let staging = self.dir.join("tmp");
        let entries = match std::fs::read_dir(&staging) {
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
            tracing::info!(removed, "removed uploads a crash left half done");
        }
        Ok(removed)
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
            let temp = self.staging(&blob);
            std::fs::write(&temp, bytes)?;
            std::fs::rename(&temp, self.path(&blob))?;
        }
        Ok(blob)
    }

    // Repos, not folders (G1)
    /// A file to fill and then [`Blobs::store_file`]: under the store's `tmp`, so a crash leaves
    /// nothing a sweep doesn't remove.
    pub fn staged_file(&self, what: &str) -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(self.dir.join("tmp"))?;
        let n = STAGED.fetch_add(1, Ordering::Relaxed);
        Ok(self
            .dir
            .join("tmp")
            .join(format!("{what}.{}.{n}", std::process::id())))
    }

    /// Moves `file` (from [`Blobs::staged_file`]) into the store, hashing it as it reads, and
    /// returns its id and size. Blocking.
    pub fn store_file(&self, file: &Path) -> std::io::Result<(BlobId, u64)> {
        use std::io::Read;
        let mut reader = std::fs::File::open(file)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 256 * 1024];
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

    fn staging(&self, blob: &BlobId) -> PathBuf {
        let n = STAGED.fetch_add(1, Ordering::Relaxed);
        self.dir
            .join("tmp")
            .join(format!("{blob}.{}.{n}", std::process::id()))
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
                    let _ = request.fail(internal(error));
                    return;
                }
            };
            let size = match file.metadata().await {
                Ok(metadata) => metadata.len(),
                Err(error) => {
                    let _ = request.fail(internal(error));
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

    // Thread transfer (H9)
    /// Takes `blob` from `lane`, which another side opened, and stores it once its size and hash
    /// match.
    pub(crate) async fn take(&self, lane: Lane, blob: &BlobId, size: u64) -> Result<(), RpcError> {
        self.receive(lane, blob, size).await
    }

    async fn receive(&self, lane: Lane, blob: &BlobId, size: u64) -> Result<(), RpcError> {
        let (mut tx, mut rx) = lane.split();
        // Nothing goes back to the client on this lane.
        tx.finish().map_err(from_link)?;
        tokio::fs::create_dir_all(self.dir.join("tmp"))
            .await
            .map_err(internal)?;
        let temp = Staged(Some(self.staging(blob)));
        let path = temp.0.clone().expect("staged");
        write_verified(&mut rx, &path, blob, size).await?;
        tokio::fs::rename(&path, self.path(blob))
            .await
            .map_err(internal)?;
        temp.keep();
        Ok(())
    }
}

/// A temporary file removed when dropped, however the transfer ends, unless kept.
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
    temp: &Path,
    blob: &BlobId,
    size: u64,
) -> Result<(), RpcError> {
    let mut file = tokio::fs::File::create(temp).await.map_err(internal)?;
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
        file.write_all(&chunk).await.map_err(internal)?;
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
    file.flush().await.map_err(internal)?;
    file.sync_all().await.map_err(internal)?;
    Ok(())
}

pub(crate) async fn send_file(lane: Lane, mut file: tokio::fs::File, size: u64) -> Result<(), LinkError> {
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
    // Dropping the lane before the other side ends its direction would reset it.
    let _ = tokio::time::timeout(LINGER, async {
        while rx.recv().await?.is_some() {}
        Ok::<_, LinkError>(())
    })
    .await;
    Ok(())
}

/// Lowercase hex, as [`BlobId`]s are written.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
