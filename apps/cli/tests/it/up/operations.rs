//! Move the commander, reconnect its satellite and use the restored thread through OpenCode.

use std::path::Path;
use std::process::Stdio;

use ftll_protocol::{Command, Reply};
use ftll_testkit::Client;
use tokio::io::AsyncWriteExt;

use super::{FTLL, Up, WAIT, gateway_turn, home_online, local_auth};
use crate::e2e_board::{add_gateway, gateway};
use crate::e2e_composer::snapshot;

fn start(dir: &Path) -> Up {
    Up::start_with(dir, |cmd| {
        cmd.env("FTLL_KEYCHAIN", "file");
    })
    .unwrap()
}

async fn transfer(dir: &Path, file: &Path, export: bool) -> std::process::Output {
    let mut cmd = tokio::process::Command::new(FTLL);
    cmd.arg(if export { "export" } else { "import" })
        .arg(file)
        .arg("--data-dir")
        .arg(dir)
        .env("FTLL_KEYCHAIN", "file");
    if export {
        cmd.arg("--move");
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"temporary test bundle only\n")
        .await
        .unwrap();
    tokio::time::timeout(WAIT, child.wait_with_output())
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs OpenCode and the e2e gateway"]
async fn a_commander_move_keeps_one_working_copy() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let source = root.join("source");
    let commander = source.join("commander");
    let up = start(&source);
    let mut app = Client::connect_as(up.addr, Some(local_auth(&commander))).await;
    home_online(&mut app).await;
    let log = app.welcome.log.clone().unwrap();
    let Reply::Thread { thread } = app.command(Command::ScratchCreate { model: None }).await.unwrap() else {
        panic!("scratch thread")
    };
    app.command(Command::ProjectPin {
        project: thread.project.clone(),
        pinned: true,
    })
    .await
    .unwrap();
    snapshot(&mut app, &thread.id).await;
    let file = root.join("move.ftll");
    let refused = transfer(&commander, &file, true).await;
    assert!(
        !refused.status.success() && String::from_utf8_lossy(&refused.stderr).contains("commander stopped")
    );
    assert!(!file.exists());
    drop(app);
    up.stop();
    let moved = transfer(&commander, &file, true).await;
    assert!(
        moved.status.success(),
        "{}",
        String::from_utf8_lossy(&moved.stderr)
    );
    let refused = tokio::time::timeout(
        WAIT,
        tokio::process::Command::new(FTLL)
            .args([
                "up",
                "--name",
                "home",
                "--port",
                "0",
                "--no-opencode",
                "--data-dir",
            ])
            .arg(&source)
            .env("FTLL_KEYCHAIN", "file")
            .kill_on_drop(true)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        !refused.status.success() && String::from_utf8_lossy(&refused.stderr).contains("commander was moved")
    );
    let target = root.join("target");
    std::fs::create_dir(&target).unwrap();
    let destination = target.join("commander");
    let imported = transfer(&destination, &file, false).await;
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    // Only commander state travels in the bundle. Reconnect the same home satellite
    // (including its scratch folder and checkout) at its original path.
    std::os::unix::fs::symlink(source.join("satellite"), target.join("satellite")).unwrap();
    let up = start(&target);
    let mut app = Client::connect_as(up.addr, Some(local_auth(&destination))).await;
    home_online(&mut app).await;
    assert_eq!(app.welcome.log.as_ref(), Some(&log));
    let Reply::Projects { projects } = app.command(Command::ProjectList).await.unwrap() else {
        panic!("project list")
    };
    assert!(
        projects
            .iter()
            .any(|p| p.id == thread.project && p.sidebar.pinned)
    );
    assert_eq!(
        snapshot(&mut app, &thread.id).await.thread.project,
        thread.project
    );
    println!(
        "The live move was refused. After the move only the destination started, with the same log and project."
    );
    // Install the gateway only after transfer, so its key never enters the bundle.
    let model = add_gateway(up.addr, &destination, &mut app, &gateway().expect("gateway")).await;
    app.command(Command::ThreadConfigure {
        thread: thread.id.clone(),
        model: Some(model),
        variant: None,
    })
    .await
    .unwrap();
    gateway_turn(&mut app, &thread.id, "Reply with just Juniper.").await;
    up.stop();
}
