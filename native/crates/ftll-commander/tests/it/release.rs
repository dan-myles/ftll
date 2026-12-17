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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fleet_retries_only_the_failed_attempt_and_recovers_a_stalled_handover() {
    use wire::{Progress, Target as Who};

    let root = tempfile::tempdir().unwrap();
    let github = FakeGithub::start().await;
    let keys = Keys::generate();
    let (version, _) = ftll_release::fake::newer_versions();
    let asset = ftll_release::binary_asset().unwrap();
    let tag = format!("v{version}");
    let publish = || {
        github.publish(
            &keys,
            &tag,
            "Fleet",
            vec![(asset.clone(), tarball(root.path(), &version))],
        )
    };
    publish();
    github.tamper(&tag, &asset, b"damaged".to_vec());
    let dir = root.path().join("commander");
    let (hq, addr, _serve) = commander(&dir, Some("home")).await;
    let recorder = Arc::new(Recorder {
        target: root.path().join("bin/ftll"),
        applied: Mutex::new(Vec::new()),
    });
    hq.set_updater(recorder.clone());
    hq.set_update_source(
        Source::with_key(&github.api(), &keys.public()),
        Duration::from_millis(50),
    );
    let mut app = linked(&hq, addr).await;
    let mut other = linked(&hq, addr).await;
    let mut sat = Daemon::start(&prepared(root.path(), "sat")).await;
    let _uplink = sat.dial_commander("sat", local(&hq, addr), HEARTBEAT);
    online(&hq, "sat").await;
    app.command(Command::Update(wire::Command::Check)).await.unwrap();
    let fleet = Command::Update(wire::Command::Fleet {
        version: version.clone(),
    });
    app.command(fleet.clone()).await.unwrap();
    let failed = until("the fleet download failing verification", async || {
        let f = status(&mut app).await.fleet?;
        matches!(f.participants[0].progress, Progress::Failed { .. }).then_some(f)
    })
    .await;
    assert_eq!(failed.participants.len(), 2);
    assert_eq!(failed.participants[1].progress, Progress::Queued);
    assert!(recorder.applied.lock().unwrap().is_empty());

    // The Construct goes first. One local turn holds it back, but the
    // other machine's turn can finish while the Construct is restarting.
    let mut home = Daemon::start(&prepared(root.path(), "home")).await;
    let _local = home.dial_commander("home", local(&hq, addr), HEARTBEAT);
    online(&hq, "home").await;
    for machine in ["home", "sat"] {
        let project = add(
            &mut app,
            &folder(root.path(), &format!("app-{machine}")),
            machine,
            None,
        )
        .await;
        let thread = create(&mut app, &project, Place::Auto).await;
        app.command(Command::MessageSend {
            thread: thread.id,
            text: "hang".into(),
            attachments: Default::default(),
            delivery: Default::default(),
        })
        .await
        .unwrap();
    }
    until("both turns mirrored", async || {
        let shell = hq.read(|core| core.shell_snapshot()).await.ok()?;
        (shell
            .threads
            .iter()
            .filter(|t| t.status == ThreadStatus::Running)
            .count()
            == 2)
            .then_some(())
    })
    .await;
    publish();
    let retry = Command::Update(wire::Command::Retry {
        version: version.clone(),
        target: Who::Construct,
        attempt: 1,
    });
    let (a, b) = tokio::join!(app.command(retry.clone()), other.command(retry.clone()));
    a.unwrap();
    b.unwrap();
    until("only the local turn blocks handover", async || {
        let rollout = status(&mut app).await.fleet?;
        matches!(
            rollout.participants[0].progress,
            Progress::Waiting {
                threads: 1,
                builds: 0
            }
        )
        .then_some(())
    })
    .await;
    assert!(recorder.applied.lock().unwrap().is_empty());
    home.backend.complete(&home.backend.last_session());
    until("the verified handover", async || {
        (!recorder.applied.lock().unwrap().is_empty()).then_some(())
    })
    .await;
    let shell = hq.read(|core| core.shell_snapshot()).await.unwrap();
    assert!(
        shell
            .threads
            .iter()
            .any(|t| t.machine == Some("sat".into()) && t.status == ThreadStatus::Running)
    );
    assert_eq!(
        sat.backend.interrupts.load(std::sync::atomic::Ordering::SeqCst),
        0
    );
    sat.backend.complete(&sat.backend.last_session());
    app.command(fleet).await.unwrap();
    let logs = Command::Update(wire::Command::Logs {
        version: version.clone(),
        target: Who::Construct,
    });
    let Reply::Release(wire::Reply::Logs { entries }) = app.command(logs.clone()).await.unwrap() else {
        panic!()
    };
    assert!(
        entries.iter().any(|e| e.attempt == 1
            && matches!(&e.progress, Progress::Failed { reason } if reason.contains("signed")))
    );
    assert_eq!(entries.last().unwrap().progress, Progress::Restarting);
    assert_eq!(entries.last().unwrap().attempt, 2);
    assert_eq!(recorder.applied.lock().unwrap().len(), 1);

    // Simulate a process dying just after handing over. The old build boots again.
    let recovered = root.path().join("restarted");
    let updates = recovered.join(ftll_commander::release::FOLDER);
    std::fs::create_dir_all(&updates).unwrap();
    std::fs::copy(dir.join("updates/fleet.json"), updates.join("fleet.json")).unwrap();
    let (restarted, addr, _serve) = commander(&recovered, Some("home")).await;
    let mut after = linked(&restarted, addr).await;
    after.command(retry).await.unwrap();
    let recovered = status(&mut after).await.fleet.unwrap();
    assert_eq!(recovered.participants[0].attempt, 2);
    assert!(
        matches!(&recovered.participants[0].progress, Progress::Failed { reason } if reason.contains("previous version"))
    );
    assert_eq!(recovered.participants[1], failed.participants[1]);
    let Reply::Release(wire::Reply::Logs { entries: recovered }) = after.command(logs).await.unwrap() else {
        panic!()
    };
    assert!(recovered.starts_with(&entries));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paired_app_can_defer_restart_and_only_a_new_link_proves_it_updated() {
    use ftll_commander::auth::Identity;
    use ftll_link::pairing::{Join, new_token};
    use ftll_link::transport::tcp::TcpDialer;
    use ftll_link::{Dialer, Inbound, Link, LinkConfig};
    use ftll_protocol::link::Role;
    use ftll_protocol::machine::{Credential, Scope};
    use wire::{Progress, StageApp};

    let root = tempfile::tempdir().unwrap();
    let github = FakeGithub::start().await;
    let keys = Keys::generate();
    let version = ftll_link::build::version().to_owned();
    github.publish(&keys, &format!("v{version}"), "Signed release", vec![]);
    let (hq, addr, _serve) = commander(root.path(), None).await;
    hq.set_update_source(
        Source::with_key(&github.api(), &keys.public()),
        Duration::from_millis(50),
    );
    let mut owner = linked(&hq, addr).await;
    let pair = hq
        .trust()
        .pair_over(
            &Identity::Owner { role: Role::Client },
            Role::Client,
            vec![Scope::Read],
            None,
            None,
            Some("tcp"),
        )
        .unwrap();
    let Join::Link(pair) = pair.link.parse::<Join>().unwrap() else {
        panic!()
    };
    let token = new_token();
    let dial = async |software: String, credential: Credential| {
        let stream = TcpDialer::new(addr.to_string()).dial().await.unwrap();
        let mut config = LinkConfig::new(Role::Client, "Office Mac");
        config.auth = Some(credential.to_auth());
        config.software = Some(format!("ftll-client {software}"));
        Link::dial(stream, config).await.unwrap()
    };
    let (old, mut inbox, _) = dial(
        "0.0.1".into(),
        Credential::Code {
            code: pair.code,
            token: token.clone(),
        },
    )
    .await;
    let client = until("paired app visible", async || {
        status(&mut owner).await.clients.first().cloned()
    })
    .await;
    assert_eq!(client.current.as_deref(), Some("0.0.1"));
    owner
        .command(Command::Update(wire::Command::Fleet {
            version: version.clone(),
        }))
        .await
        .unwrap();
    let next = async |inbox: &mut ftll_link::Incoming| {
        let Some(Inbound::Request(request)) = tokio::time::timeout(Duration::from_secs(60), inbox.next())
            .await
            .unwrap()
        else {
            panic!()
        };
        request
    };
    let first = next(&mut inbox).await;
    assert_eq!(
        first.decode::<StageApp>().unwrap(),
        StageApp {
            version: version.clone(),
            attempt: 1
        }
    );
    first
        .reply(&Progress::Failed {
            reason: "No space on Office Mac".into(),
        })
        .unwrap();
    let progress = async |owner: &mut ftll_testkit::Client| {
        status(owner)
            .await
            .fleet
            .unwrap()
            .participants
            .into_iter()
            .find(|p| p.target == client.target)
            .unwrap()
            .progress
    };
    until("the app failed", async || {
        matches!(progress(&mut owner).await, Progress::Failed { .. }).then_some(())
    })
    .await;
    owner
        .command(Command::Update(wire::Command::Retry {
            target: client.target.clone(),
            version: version.clone(),
            attempt: 1,
        }))
        .await
        .unwrap();
    let retry = next(&mut inbox).await;
    assert_eq!(retry.decode::<StageApp>().unwrap().attempt, 2);
    retry.reply(&Progress::AwaitingConsent).unwrap();
    until("the app waits for consent", async || {
        (progress(&mut owner).await == Progress::AwaitingConsent).then_some(())
    })
    .await;
    let stale = next(&mut inbox).await;
    let (_new, _inbox, _) = dial(version, Credential::Token(token)).await;
    until("new app registered", async || {
        (progress(&mut owner).await == Progress::Current).then_some(())
    })
    .await;
    stale
        .reply(&Progress::Failed {
            reason: "late answer".into(),
        })
        .unwrap();
    old.close("old app quit");
    assert_eq!(progress(&mut owner).await, Progress::Current);
}
