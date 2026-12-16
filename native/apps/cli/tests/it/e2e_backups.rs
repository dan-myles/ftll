//! Save a selected backup in the desktop and restore it on its original Construct.
#![cfg(unix)]

use ftll_protocol::{Command, Reply, backup as wire, settings};
use serde_json::json;

use super::e2e_composer::{run_desktop_at_size, start};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop and opencode on PATH"]
async fn a_mac_saves_an_older_backup_and_cli_restores_it() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client) = start(data.path()).await;
    let Reply::Project { project } = client
        .command(Command::ProjectAdd {
            path: folder.path().canonicalize().unwrap().display().to_string(),
        })
        .await
        .unwrap()
    else {
        panic!("project")
    };
    let take = Command::Backup(wire::Command::Now);
    let Reply::Backup(wire::Reply::Status { status }) = client.command(take.clone()).await.unwrap() else {
        panic!("manual copy")
    };
    let first = status.last().unwrap().name.clone();
    let original_keep = status.keep;
    // Give the two archives distinct state to check after the Construct starts again.
    let changed_keep = if original_keep == 14 { 30 } else { 14 };
    client
        .command(Command::Settings(settings::Command::Set {
            key: "backups.keep".into(),
            level: settings::Level::Global,
            value: Some(json!(changed_keep)),
            expect: None,
        }))
        .await
        .unwrap();
    let Reply::Backup(wire::Reply::Status { status }) = client.command(take).await.unwrap() else {
        panic!("second copy")
    };
    assert_eq!(status.keep, changed_keep);
    assert_ne!(status.last().unwrap().name, first);
    assert!(status.backups.iter().skip(1).any(|backup| backup.name == first));
    let dest = data.path().join("selected.ftll-backup");
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.3,"key":"settings-all","wait_s":60},
        {"t":0.4,"key":"settings-go-backups","wait_s":60},
        {"t":0.6,"type":"move","key":format!("backup-export-{first}"),"wait_s":60},
        {"t":0.8,"type":"mark","name":"before"},
        {"t":1.0,"key":format!("backup-export-{first}"),"wait_s":60},
        {"t":1.3,"key":"backup-save-mac","wait_s":60},
        {"t":1.6,"type":"file-dialog","path":dest},
        {"t":1.9,"type":"move","key":"backup-saved","wait_s":60},
        {"t":2.3,"type":"mark","name":"after"}
    ]);
    let (before, after) = run_desktop_at_size(data.path(), up.1, script, "1440x1000").await;
    assert!(before.iter().any(|e| e["key"] == format!("backup-{first}")));
    assert!(after.iter().any(|e| e["text"] == "Saved to this Mac"));
    let construct = data.path().join("commander");
    let bytes = std::fs::read(&dest).unwrap();
    let source = construct
        .join("exports")
        .join(ftll_client::blob_id(&bytes).as_str());
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
    drop(client);
    drop(up);
    let restored = std::process::Command::new(env!("CARGO_BIN_EXE_ftll"))
        .args(["backup", "restore"])
        .arg(&dest)
        .arg("--data-dir")
        .arg(&construct)
        .output()
        .unwrap();
    assert!(
        restored.status.success(),
        "{}",
        String::from_utf8_lossy(&restored.stderr)
    );
    let response = String::from_utf8(restored.stdout).unwrap();
    assert!(
        response.starts_with(&format!("Restored {first}.")) && response.contains("before-restore"),
        "{response}"
    );
    let (_restarted, mut client) = start(data.path()).await;
    let Reply::Backup(wire::Reply::Status { status }) = client
        .command(Command::Backup(wire::Command::List))
        .await
        .unwrap()
    else {
        panic!("restored backup list")
    };
    assert_eq!(status.keep, original_keep);
    assert!(
        status
            .backups
            .iter()
            .any(|b| b.reason == wire::Reason::BeforeRestore)
    );
}
