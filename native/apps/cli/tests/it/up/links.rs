//! Exercise control traffic while real daemons are moving (or waiting for) binary data.

use std::path::Path;
use std::time::Duration;

use ftll_link::{Lane, LinkError, Payload, PendingLane, PendingReply};
use ftll_protocol::lane::{BlobId, DATA_CHUNK, DEFAULT_WINDOW, LaneKind};
use ftll_protocol::{ClientRequest, Command, ErrorCode, Reply, Request};
use ftll_testkit::{Client, Fleet};
use tokio::time::timeout;

use super::{FTLL, WAIT, gateway_thread, gateway_turn};

fn offer(app: &mut Client, blob: &BlobId, size: u64, limit: Duration) -> (PendingLane, PendingReply) {
    let (ticket, lane) = app.link().open_lane(LaneKind::Blob, Some(size)).unwrap();
    let put = Request::BlobPut {
        blob: blob.clone(),
        size,
        ticket,
    };
    let body = Payload::json(&ClientRequest::new(app.id(), put)).unwrap();
    (lane, app.link().start_request(body, limit).unwrap())
}

async fn staged(dir: &Path, blob: &BlobId, present: bool) {
    timeout(WAIT, async {
        loop {
            let found = match std::fs::read_dir(dir.join("tmp")) {
                Ok(mut files) => files.any(|f| {
                    f.unwrap()
                        .file_name()
                        .to_string_lossy()
                        .starts_with(blob.as_str())
                }),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(e) => panic!("{e}"),
            };
            if found == present {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("staging state");
}

// Leave the download open, with more bytes to send than can fit in a credit window.
async fn transfer(app: &mut Client, dir: &Path, bytes: &[u8]) -> Lane {
    let link = app.link().clone();
    let limit = link.peer_max_frame();
    let oversized = Payload::new(vec![0; limit as usize]);
    assert!(
        matches!(link.start_request(oversized, WAIT), Err(LinkError::TooLarge { limit: actual, .. }) if actual == limit)
    );

    let blob = ftll_client::blob_id(bytes);
    let size = bytes.len() as u64;
    let get = || Request::BlobGet { blob: blob.clone() };
    let path = dir.join(blob.as_str());
    // A put cannot finish without bytes. An already expired deadline needs no timer race.
    let (pending, expired) = offer(app, &ftll_client::blob_id(b"expired"), size, Duration::ZERO);
    assert!(matches!(expired.reply().await, Err(LinkError::Timeout(_))));
    drop(pending);

    let (pending, stalled) = offer(app, &blob, size, WAIT);
    let mut upload = pending.accepted().await.unwrap();
    upload.send(&bytes[..DATA_CHUNK]).await.unwrap();
    staged(dir, &blob, true).await;
    assert!(!path.exists());
    // Two later requests complete before the pending put, each with its own answer.
    assert_eq!(app.request(get()).await.unwrap_err().code, ErrorCode::NotFound);
    assert!(matches!(
        app.command(Command::ProjectList).await,
        Ok(Reply::Projects { .. })
    ));
    drop(stalled);
    staged(dir, &blob, false).await;
    assert!(!path.exists());
    drop(upload);

    let (pending, corrupt) = offer(app, &blob, size, WAIT);
    let mut upload = pending.accepted().await.unwrap();
    upload.send(&[bytes[0] ^ 1]).await.unwrap();
    upload.send(&bytes[1..]).await.unwrap();
    upload.finish().unwrap();
    assert!(matches!(corrupt.reply().await, Err(LinkError::Remote(e)) if e.code == ErrorCode::BadRequest));
    staged(dir, &blob, false).await;
    assert!(!path.exists());

    let (pending, good) = offer(app, &blob, size, WAIT);
    let mut upload = pending.accepted().await.unwrap();
    upload.send(bytes).await.unwrap();
    upload.finish().unwrap();
    assert!(upload.recv().await.unwrap().is_none());
    assert_eq!(
        good.reply().await.unwrap().decode::<Reply>().unwrap(),
        Reply::Accepted
    );
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    staged(dir, &blob, false).await;
    let Reply::Blob { ticket, size: stored } = app.request(get()).await.unwrap() else {
        panic!("download ticket")
    };
    assert_eq!(stored, size);
    assert!(stored > u64::from(link.config().lane_window));
    let mut lane = link.accept_lane(&ticket).await.unwrap();
    assert!(matches!(
        link.accept_lane(&ticket).await,
        Err(LinkError::LaneReset(_))
    ));
    lane.finish().unwrap();
    lane
}

async fn drain(mut lane: Lane, bytes: &[u8]) {
    let mut offset = 0;
    while let Some(chunk) = lane.recv().await.unwrap() {
        assert!((1..=DATA_CHUNK).contains(&chunk.len()));
        let end = offset + chunk.len();
        assert_eq!(chunk, &bytes[offset..end]);
        offset = end;
    }
    assert_eq!(offset, bytes.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs OpenCode and the e2e gateway"]
async fn control_traffic_continues_during_blob_transfers() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, thread) = gateway_thread(root.path(), folder.path()).await;
    let bytes: Vec<_> = (0..=255).cycle().take(2 * DEFAULT_WINDOW as usize + 7).collect();
    let dir = root.path().join("commander/blobs");
    let download = timeout(WAIT, transfer(&mut app, &dir, &bytes)).await.unwrap();
    gateway_turn(&mut app, &thread.id, "Reply only with pong. No tools.").await;
    timeout(WAIT, drain(download, &bytes)).await.unwrap();
    println!("Construct delivered a complete gateway turn while a multi-window download was unread.");

    let mut fleet = Fleet::new(FTLL, root.path().join("fleet"));
    let index = fleet.add_satellite().unwrap();
    let satellite = fleet.satellite(index);
    let mut direct = satellite.client().await;
    let dir = satellite.data_dir.join(ftll_satellite::config::BLOBS);
    let download = timeout(WAIT, transfer(&mut direct, &dir, &bytes)).await.unwrap();
    assert!(
        matches!(direct.command(Command::ProjectList).await, Ok(Reply::Projects { projects }) if projects.is_empty())
    );
    timeout(WAIT, drain(download, &bytes)).await.unwrap();
    println!(
        "Both daemons discarded cancelled and corrupt uploads and returned {} verified bytes.",
        bytes.len()
    );
    drop(direct);
    fleet.stop().unwrap();
    up.stop();
}
