//! Auto-updates (U7): the commander downloads and verifies its channel's release, and applies it
//! during a quiet window or, for an explicit rollout, once its own work finishes.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ftll_protocol::placement::Place;
use ftll_protocol::update::{self as wire, Phase};
use ftll_protocol::{Command, Reply, ThreadStatus};
use ftll_release::fake::FakeGithub;
use ftll_release::install::Target;
use ftll_release::sign::Keys;
use ftll_release::{Source, Version};
use ftll_testkit::Daemon;

use crate::routing::{HEARTBEAT, add, commander, create, folder, linked, local, online, prepared, until};

/// Records what it was asked to put in place instead of restarting anything.
struct Recorder {
    target: PathBuf,
    applied: Mutex<Vec<(PathBuf, Version)>>,
}

impl ftll_commander::release::Apply for Recorder {
    fn target(&self) -> Result<Target, String> {
        Ok(Target::Binary(self.target.clone()))
    }

    fn apply(&self, new: &Path, version: &Version) -> Result<(), String> {
        self.applied
            .lock()
            .unwrap()
            .push((new.to_owned(), version.clone()));
        Ok(())
    }
}

/// A release's tarball holding an `ftll` that says it is `version`.
fn tarball(dir: &Path, version: &str) -> Vec<u8> {
    let folder = dir.join(format!("asset-{version}"));
    std::fs::create_dir_all(&folder).unwrap();
    let ftll = folder.join("ftll");
    std::fs::write(&ftll, format!("#!/bin/sh\necho 'ftll {version}'\n")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&ftll, std::fs::Permissions::from_mode(0o755)).unwrap();
    let out = std::process::Command::new("tar")
        .arg("-czf")
        .arg("-")
        .arg("-C")
        .arg(&folder)
        .arg("ftll")
        .output()
        .unwrap();
    assert!(out.status.success());
    out.stdout
}

async fn status(app: &mut ftll_testkit::Client) -> wire::Status {
    match app.command(Command::Update(wire::Command::Status)).await.unwrap() {
        Reply::Release(wire::Reply::Status { status }) => *status,
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_verified_release_waits_for_the_running_turn_and_a_tampered_one_is_never_applied() {
    let root = tempfile::tempdir().unwrap();
    let github = FakeGithub::start().await;
    let keys = Keys::generate();
    let (next, _) = ftll_release::fake::newer_versions();
    let next = next.as_str();
    let asset = ftll_release::binary_asset().expect("a released platform");
    github.publish(
        &keys,
        &format!("v{next}"),
        "Fixes.",
        vec![(asset.clone(), tarball(root.path(), next))],
    );
    github.tamper(&format!("v{next}"), &asset, b"not ftll".to_vec());

    let (commander, addr, _serve) = commander(&root.path().join("commander"), None).await;
    let recorder = Arc::new(Recorder {
        target: root.path().join("bin/ftll"),
        applied: Mutex::new(Vec::new()),
    });
    commander.set_updater(recorder.clone());
    commander.set_update_source(
        Source::with_key(&github.api(), &keys.public()),
        Duration::from_millis(50),
    );
    // The recorder hands over like a service's updater that never restarts this commander.
    commander.set_update_handover(Duration::from_millis(300));
    let mut sat = Daemon::start(&prepared(root.path(), "sat")).await;
    let _uplink = sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    online(&commander, "sat").await;
    let mut app = linked(&commander, addr).await;

    // Tampered: refused, nothing staged, nothing applied, even when asked to update now.
    let checked = app.command(Command::Update(wire::Command::Check)).await.unwrap();
    let Reply::Release(wire::Reply::Status { status: checked }) = checked else {
        panic!()
    };
    assert!(
        matches!(&checked.phase, Phase::Failed { error } if error.contains("isn't the file that was signed")),
        "{:?}",
        checked.phase
    );
    assert_eq!(checked.available.as_ref().map(|a| a.version.as_str()), Some(next));

    // A turn runs on the satellite.
    let project = add(&mut app, &folder(root.path(), "app"), "sat", None).await;
    let thread = create(&mut app, &project, Place::Auto).await;
    app.command(Command::MessageSend {
        thread: thread.id.clone(),
        text: "drip 4000".into(),
        attachments: Default::default(),
        delivery: Default::default(),
    })
    .await
    .unwrap();
    until("the turn running", async || {
        let shell = commander.read(|core| core.shell_snapshot()).await.ok()?;
        shell
            .threads
            .iter()
            .any(|t| t.id == thread.id && t.status == ThreadStatus::Running)
            .then_some(())
    })
    .await;

    // Published whole: downloaded and verified, then held for the turn.
    github.publish(
        &keys,
        &format!("v{next}"),
        "Fixes.",
        vec![(asset.clone(), tarball(root.path(), next))],
    );
    app.command(Command::Update(wire::Command::Now)).await.unwrap();
    until("the update waiting for the turn", async || {
        matches!(status(&mut app).await.phase, Phase::Waiting { running: 1, .. }).then_some(())
    })
    .await;
    assert!(
        recorder.applied.lock().unwrap().is_empty(),
        "never under a running turn"
    );

    // The turn ends: the update goes in, as the verified next patch.
    let applied = until("the update applied after the turn", async || {
        recorder.applied.lock().unwrap().first().cloned()
    })
    .await;
    assert_eq!(applied.1, Version::parse(next).unwrap());
    let says = std::process::Command::new(&applied.0)
        .arg("--version")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&says.stdout).trim(),
        format!("ftll {next}")
    );
    let shell = commander.read(|core| core.shell_snapshot()).await.unwrap();
    assert!(shell.threads.iter().all(|t| t.status != ThreadStatus::Running));

    // Handed over, and this commander is still here: the update failed, and says so once, instead
    // of "Updating" for good. It isn't applied a second time.
    let error = until("the hand-over to fail", async || {
        match status(&mut app).await.phase {
            Phase::Failed { error } => Some(error),
            _ => None,
        }
    })
    .await;
    assert!(error.contains("didn't restart FTLL"), "{error}");
    assert_eq!(recorder.applied.lock().unwrap().len(), 1, "applied once");
}
