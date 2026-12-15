//! Publishing an artifact by upload (unit H5): an agent's `project_artifact publish` names a
//! file in its checkout (`path`). Before the call goes up, this satellite reads that file inside
//! the calling thread's checkout (confined through the folder's capability: no `..`, absolute
//! path or symlink out), checks its size, and puts it on the commander as a blob over a lane of
//! the uplink (`artifact.blob`). The call then names the blob ([`ToolCall::upload`]); the
//! commander never opens a path from the model.
//!
//! [`ToolCall::upload`]: ftll_protocol::tool::ToolCall::upload

use std::io::Read;
use std::time::Duration;

use ftll_backend::Backend;
use ftll_link::{LinkError, Payload};
use ftll_protocol::files::Scope;
use ftll_protocol::hub::artifact::MAX_UPLOAD;
use ftll_protocol::lane::{BlobId, LaneKind};
use ftll_protocol::machine::Uplink;
use ftll_protocol::tool::Upload;
use ftll_protocol::{RpcError, ThreadId};
use sha2::{Digest, Sha256};

use crate::files::fsops;
use crate::mcp::{UNREACHABLE, UplinkSlot};
use crate::orchestrator::Orchestrator;

/// How long an upload waits for its reply, on top of the time the bytes take at 1 MB/s.
const WAIT: Duration = Duration::from_secs(30);

/// Reads `path` in `thread`'s checkout, at most [`MAX_UPLOAD`] bytes. Blocking.
fn read(root: &std::path::Path, path: &str) -> Result<Vec<u8>, String> {
    let rel = fsops::relative(path).map_err(|e| e.message)?;
    let dir = fsops::open_root(root).map_err(|e| e.message)?;
    let file = dir.open(&rel).map_err(|e| fsops::io_error(path, &e).message)?;
    let metadata = file.metadata().map_err(|e| fsops::io_error(path, &e).message)?;
    if !metadata.is_file() {
        return Err(format!("`{path}` isn't a file."));
    }
    if metadata.len() > MAX_UPLOAD {
        return Err(format!(
            "`{path}` is {} bytes; an artifact upload is at most {MAX_UPLOAD} bytes ({} MB).",
            metadata.len(),
            MAX_UPLOAD / (1024 * 1024)
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.into_std()
        .take(MAX_UPLOAD + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| fsops::io_error(path, &e).message)?;
    if bytes.len() as u64 > MAX_UPLOAD {
        return Err(format!("`{path}` grew past the upload limit while it was read."));
    }
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Uploads `path` from `thread`'s checkout to the commander, returning what the call names.
/// The error is the text the agent reads.
pub async fn upload<B: Backend>(
    orchestrator: &Orchestrator<B>,
    uplink: &UplinkSlot,
    thread: &ThreadId,
    path: &str,
) -> Result<Upload, String> {
    let root = orchestrator
        .files_root(&Scope::Thread(thread.clone()))
        .await
        .map_err(|e: RpcError| format!("FTLL can't find this thread's checkout: {}", e.message))?;
    let owned = path.to_owned();
    let (bytes, blob) = tokio::task::spawn_blocking(move || {
        let bytes = read(&root, &owned)?;
        let blob = BlobId::parse(&hex(&Sha256::digest(&bytes))).expect("a sha-256 digest");
        Ok::<_, String>((bytes, blob))
    })
    .await
    .map_err(|e| e.to_string())??;
    let size = bytes.len() as u64;
    let Some((_, link)) = uplink.watch().borrow().clone().filter(|(_, l)| !l.is_closed()) else {
        return Err(UNREACHABLE.to_owned());
    };
    let (ticket, pending) = link
        .open_lane(LaneKind::Blob, Some(size))
        .map_err(|e| e.to_string())?;
    let payload = Payload::json(&Uplink::ArtifactBlob {
        blob: blob.clone(),
        size,
        ticket,
    })
    .map_err(|e| e.to_string())?;
    let wait = WAIT + Duration::from_secs(size / 1_000_000);
    let reply = link.start_request(payload, wait).map_err(|e| e.to_string())?;
    let send = async {
        let lane = pending.accepted().await?;
        let (mut tx, mut rx) = lane.split();
        tx.send(&bytes).await?;
        tx.finish()?;
        // Hold the lane until the commander ends its side, so dropping it doesn't reset it.
        while rx.recv().await?.is_some() {}
        Ok::<(), LinkError>(())
    };
    // The reply decides: the commander may answer without reading (it has the blob, or refuses).
    let replied = tokio::select! {
        replied = reply.reply() => replied,
        _ = async {
            if let Err(error) = send.await {
                tracing::debug!(%error, "an artifact upload's send ended early");
            }
            std::future::pending::<()>().await
        } => unreachable!(),
    };
    match replied {
        Ok(_) => Ok(Upload {
            blob,
            size,
            path: path.to_owned(),
        }),
        Err(LinkError::Remote(error)) => {
            Err(format!("FTLL's commander refused the upload: {}", error.message))
        }
        Err(error) => Err(format!(
            "The upload to FTLL's commander didn't finish ({error}). Publish again."
        )),
    }
}
