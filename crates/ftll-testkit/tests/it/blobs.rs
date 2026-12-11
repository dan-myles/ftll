//! Blobs on lanes: what a satellite stores, what it refuses, and what it leaves behind.

use std::path::Path;
use std::time::Duration;

use ftll_link::Payload;
use ftll_protocol::lane::{BlobId, LaneKind, MAX_BLOB};
use ftll_protocol::{ClientRequest, ErrorCode, Reply, Request, RpcError};
use ftll_testkit::{Client, Daemon};

const WAIT: Duration = Duration::from_secs(60);

fn blobs(data: &Path) -> std::path::PathBuf {
    data.join(ftll_satellite::config::BLOBS)
}

/// Files under the blob folder's staging area: nothing may linger after a transfer ends.
fn staged(data: &Path) -> usize {
    std::fs::read_dir(blobs(data).join("tmp"))
        .map(|entries| entries.count())
        .unwrap_or(0)
}

/// Waits until `check` holds, for up to 60 s: only a real hang fails, on a loaded machine.
async fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while !check() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Offers `sent` as blob `blob` of `size` bytes on a lane, and returns the satellite's answer.
async fn put_raw(client: &mut Client, blob: BlobId, size: u64, sent: &[u8]) -> Result<Reply, RpcError> {
    let link = client.link().clone();
    let (ticket, pending) = link.open_lane(LaneKind::Blob, Some(size)).unwrap();
    let id = client.id();
    let body = Payload::json(&ClientRequest {
        id,
        request: Request::BlobPut { blob, size, ticket },
        delivery: Default::default(),
    })
    .unwrap();
    let reply = link.start_request(body, WAIT).unwrap();
    let sent = sent.to_vec();
    let sending = tokio::spawn(async move {
        let lane = pending.accepted().await?;
        let (mut tx, mut rx) = lane.split();
        tx.send(&sent).await?;
        tx.finish()?;
        while rx.recv().await?.is_some() {}
        Ok::<_, ftll_link::LinkError>(())
    });
    let outcome = match reply.reply().await {
        Ok(payload) => Ok(payload.decode().unwrap()),
        Err(ftll_link::LinkError::Remote(error)) => Err(error),
        Err(other) => panic!("the put failed on the link: {other}"),
    };
    sending.abort();
    outcome
}

fn app(daemon: &Daemon) -> ftll_client::Client {
    ftll_client::Client::start(
        ftll_client::ClientConfig {
            addr: daemon.addr,
            launch: None,
            name: "blobs".into(),
            handshake_timeout: WAIT,
            auth: None,
            remote: None,
        },
        |_| {},
    )
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_blob_goes_up_and_comes_back_byte_for_byte() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let app = app(&daemon);
    let bytes = b"an attachment".to_vec();
    let blob = tokio::time::timeout(WAIT, app.put_blob(bytes.clone()))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(blob, ftll_client::blob_id(&bytes));
    assert_eq!(
        std::fs::read(blobs(data.path()).join(blob.as_str())).unwrap(),
        bytes
    );
    // Again: the satellite has it and says so without taking the bytes.
    let again = tokio::time::timeout(WAIT, app.put_blob(bytes.clone()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(again, Ok(blob.clone()));
    let got = tokio::time::timeout(WAIT, app.get_blob(blob))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got, Ok(bytes));
    // The empty blob is a blob too.
    let empty = tokio::time::timeout(WAIT, app.put_blob(Vec::new()))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let got = tokio::time::timeout(WAIT, app.get_blob(empty))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got, Ok(Vec::new()));
    assert_eq!(staged(data.path()), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_blob_is_not_found_and_a_huge_one_is_refused_before_it_moves() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let app = app(&daemon);
    let missing = ftll_client::blob_id(b"never stored");
    let got = tokio::time::timeout(WAIT, app.get_blob(missing.clone()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.unwrap_err().code, ErrorCode::NotFound);

    let mut client = Client::connect(daemon.addr).await;
    let refused = put_raw(&mut client, missing.clone(), MAX_BLOB + 1, b"").await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::BadRequest);
}

#[tokio::test]
async fn bytes_that_do_not_match_their_id_or_size_are_not_kept() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let claimed = ftll_client::blob_id(b"the real bytes");

    let wrong = put_raw(&mut client, claimed.clone(), 14, b"other bytes!!!").await;
    assert_eq!(
        wrong.unwrap_err().code,
        ErrorCode::BadRequest,
        "the hash is checked"
    );
    let short = put_raw(&mut client, claimed.clone(), 20, b"the real bytes").await;
    assert_eq!(
        short.unwrap_err().code,
        ErrorCode::BadRequest,
        "the size is checked"
    );
    let long = put_raw(&mut client, claimed.clone(), 4, b"the real bytes").await;
    assert_eq!(
        long.unwrap_err().code,
        ErrorCode::BadRequest,
        "and never exceeded"
    );

    assert!(!blobs(data.path()).join(claimed.as_str()).exists());
    eventually("staging files are removed", || staged(data.path()) == 0).await;

    let right = put_raw(&mut client, claimed.clone(), 14, b"the real bytes").await;
    assert_eq!(right, Ok(Reply::Accepted));
    assert!(blobs(data.path()).join(claimed.as_str()).exists());
}

#[tokio::test]
async fn an_upload_cut_off_by_a_lost_link_leaves_nothing_behind() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    let stream = socket.connect(daemon.addr).await.unwrap();
    let client = Client::from_stream(stream).await;
    let link = client.link().clone();
    let bytes = vec![7u8; 4 * 1024 * 1024];
    let blob = ftll_client::blob_id(&bytes);
    let (ticket, pending) = link.open_lane(LaneKind::Blob, Some(bytes.len() as u64)).unwrap();
    let body = Payload::json(&ClientRequest {
        id: "cut-off".into(),
        request: Request::BlobPut {
            blob: blob.clone(),
            size: bytes.len() as u64,
            ticket,
        },
        delivery: Default::default(),
    })
    .unwrap();
    let _reply = link.start_request(body, WAIT).unwrap();
    let mut lane = pending.accepted().await.unwrap();
    // Half the bytes, then the connection dies.
    lane.send(&bytes[..bytes.len() / 2]).await.unwrap();
    eventually("the upload is staged", || staged(data.path()) == 1).await;
    drop(lane);
    drop(link);
    client.reset();

    eventually("the staged half is removed", || staged(data.path()) == 0).await;
    assert!(!blobs(data.path()).join(blob.as_str()).exists());
}
