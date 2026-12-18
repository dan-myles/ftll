use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_an_admin_can_export_and_stream_a_saved_backup_and_a_bad_download_keeps_the_old_file() {
    use ftll_client::Outbox as _;
    use ftll_protocol::backup as wire;
    use ftll_protocol::machine::Scope;
    use ftll_protocol::{ErrorCode, Request};

    let Fleet {
        _root: root,
        commander,
        addr,
        mut app,
        ..
    } = fleet().await;
    let stored = commander
        .loadouts()
        .blobs()
        .store(&vec![9; 2 * 1024 * 1024])
        .unwrap();
    let Reply::Backup(wire::Reply::Status { status }) =
        app.command(Command::Backup(wire::Command::Now)).await.unwrap()
    else {
        panic!("expected a saved backup")
    };
    assert!(!status.running && status.progress.is_none());
    let name = status.last().unwrap().name.clone();
    let export = Command::Backup(wire::Command::Export { name });
    let (mut operator, _) =
        super::agents::device(&commander, addr, "operator", vec![Scope::Read, Scope::Operate]).await;
    assert_eq!(
        operator.command(export.clone()).await.unwrap_err().code,
        ErrorCode::Forbidden
    );
    let Reply::Backup(wire::Reply::Exported { archive }) = app.command(export).await.unwrap() else {
        panic!("expected an archive")
    };
    let blob = archive.blob.clone();
    assert_eq!(
        operator
            .request(Request::BackupGet { blob: blob.clone() })
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    assert_eq!(
        app.request(Request::BlobGet { blob }).await.unwrap_err().code,
        ErrorCode::NotFound
    );

    let client = ftll_client::Client::start(
        ftll_client::ClientConfig {
            addr,
            launch: None,
            name: "MacBook".into(),
            handshake_timeout: WAIT,
            auth: Some(commander.trust().local_credential()),
            remote: None,
        },
        |_| {},
    )
    .unwrap();
    // Wait for the client link by reading a regular blob.
    tokio::time::timeout(WAIT, client.get_blob(stored))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let dest = root.path().join("saved.ftll-backup");
    let save = || client.save_backup(archive.clone(), dest.clone()).unwrap();
    tokio::time::timeout(WAIT, save())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let mut bytes = std::fs::read(&archive.path).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), bytes);
    bytes[0] ^= 1;
    std::fs::write(&archive.path, bytes).unwrap();
    std::fs::write(&dest, b"keep this file").unwrap();
    let error = tokio::time::timeout(WAIT, save())
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert!(error.message.contains("checksum"), "{error:?}");
    assert_eq!(std::fs::read(dest).unwrap(), b"keep this file");
}
