//! Only the child desktop sees this app bundle, file keychain, signing key and
//! replacement for Launch Services. No service or installed app participates.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command as Process;
use std::time::Duration;

use ftll_protocol::machine::{self, Scope};
use ftll_protocol::update::{self, Progress, Target};
use ftll_protocol::{Command, Reply, link::Role};
use ftll_release::{fake::FakeGithub, sign::Keys};
use ftll_testkit::{
    Client, Daemon,
    fleet::{COMMANDER_LISTENING, LISTENING, spawn},
};
use serde_json::json;
use tokio::time::timeout;

use super::{WAIT, macos::Desktop};
use crate::e2e_captain::{online, project};
use crate::release::{Stopping, build, release_assets, says};
use crate::update::{Restarts, ready_pid};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a macOS desktop, run scripts/e2e/settings-ui.sh signed"]
async fn signed_fleet_updates() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let github = FakeGithub::start().await;
    let keys = Keys::generate();
    let (next, _) = ftll_release::fake::newer_versions();
    let tag = format!("v{next}");
    let source = std::path::Path::new(env!("CARGO_BIN_EXE_ftll")).with_file_name("ftll-desktop");
    github.publish(
        &keys,
        &tag,
        "Fleet update",
        release_assets(&root, &next, Some(&source)),
    );

    let commander = root.join("commander");
    let home = root.join("home");
    let bin = root.join("hq/ftll");
    fs::create_dir_all(&home).unwrap();
    build(&bin, Some(&next));
    let configure = |command: &mut Process| {
        command
            .env(ftll_release::SOURCE_ENV, github.api())
            .env(ftll_release::KEY_ENV, keys.public())
            .env("HOME", &home)
            .env("FTLL_DATA_DIR", &root)
            .env("FTLL_KEYCHAIN", "file")
            .env("FTLL_UPDATE_FIRST_SECS", "3600")
            .env("FTLL_UPDATE_TICK_SECS", "0.2");
    };
    let mut hq = Process::new(&bin);
    configure(&mut hq);
    hq.args([
        "commander",
        "--port",
        "0",
        "--name",
        "Iris",
        "--transport",
        "tcp",
        "--data-dir",
    ])
    .arg(&commander);
    let (child, addr) = spawn(hq, COMMANDER_LISTENING, "disposable construct").unwrap();
    let _hq = Stopping(child);
    let token = ftll_link::pairing::read_local_token(&commander.join(ftll_link::pairing::LOCAL_TOKEN))
        .unwrap()
        .unwrap();
    let auth = machine::Credential::Local(token).to_auth();
    let mut owner = Client::connect_as(addr, Some(auth.clone())).await;
    let data = root.join("sat");
    fs::create_dir_all(&data).unwrap();
    let mut sat = Daemon::start(&data).await;
    sat.dial_commander(
        "sat-1",
        ftll_satellite::uplink::Target {
            addr: addr.to_string(),
            pin: None,
            auth: Some(auth),
            iroh: None,
        },
        Duration::from_millis(50),
    );
    online(&mut owner).await;
    let project = project(&mut owner, &root.join("work")).await;
    let Reply::Thread { thread } = owner
        .command(Command::ThreadCreate {
            project: project.id,
            title: Some("Keep running".into()),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    owner
        .command(Command::MessageSend {
            thread: thread.id,
            text: "hang".into(),
            attachments: Default::default(),
            delivery: Default::default(),
        })
        .await
        .unwrap();
    timeout(WAIT, async {
        loop {
            if let Reply::Machines { machines } = owner
                .command(Command::Machine(machine::Command::List))
                .await
                .unwrap()
                && machines
                    .iter()
                    .any(|m| m.load.is_some_and(|l| l.running_threads == 1))
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the scripted turn started");

    let laptop = root.join("laptop");
    let client = laptop.join("client");
    let Reply::Pairing { pairing } = owner
        .command(Command::Machine(machine::Command::DevicePair {
            role: Role::Client,
            scopes: Scope::ALL.to_vec(),
            ttl_secs: None,
            host: Some("127.0.0.1".into()),
            transport: Some("tcp".into()),
            fleet: None,
        }))
        .await
        .unwrap()
    else {
        panic!("pairing link")
    };
    let keychain = ftll_keychain::Keychain::file(&client);
    let (paired, _) = ftll_client::remote::join_in(&pairing.link, "ftll-desktop", &client, &keychain)
        .await
        .unwrap();
    ftll_client::role::choose(&laptop, ftll_client::role::Role::Client).unwrap();
    let bundle = root.join("Viewer.app");
    let contents = bundle.join("Contents/MacOS");
    let cli = contents.join("ftll");
    build(&cli, None);
    let desktop = contents.join("ftll-desktop");
    fs::copy(&source, &desktop).unwrap();
    let shim = root.join("shim");
    fs::create_dir(&shim).unwrap();
    let open = shim.join("open");
    fs::write(
        &open,
        r#"#!/bin/sh
set -eu
test "$1" = -n
test "$2" = "$EXPECTED_APP"
"$2/Contents/MacOS/ftll" --version > "$HOME/reopened"
"#,
    )
    .unwrap();
    fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
    let launch = |cmd: &mut tokio::process::Command| {
        cmd.env("HOME", &home)
            .env("EXPECTED_APP", &bundle)
            .env(
                "PATH",
                format!("{}:{}", shim.display(), std::env::var("PATH").unwrap()),
            )
            .env(ftll_release::SOURCE_ENV, github.api())
            .env(ftll_release::KEY_ENV, keys.public());
    };
    let args = ["--size", "1440x1050", "--theme", "dark"];
    let mut window = Desktop::open_binary(&laptop, addr, &args, &desktop, launch).await;
    window
        .call("input", json!({"window":"main","prefer":{"reduce_motion":true}}))
        .await;
    for key in ["rail-settings", "settings-all", "settings-go-updates"] {
        window.click("main", key).await;
    }
    window.wait("main", "updates-download").await;
    let tree = window.call("tree", json!({"window":"main"})).await;
    assert!(tree["tree"]["elements"].as_array().unwrap().iter().any(|e| {
        e["text"]
            .as_str()
            .is_some_and(|line| line.contains(&next) && line.contains("Update this app"))
    }));
    window.click("main", "update-all-machines").await;
    window.click("main", "update-start").await;
    // Wait for the live row. The preview alone can also show the busy count.
    window
        .wait("main", "update-satellite-sat-1-false-Waiting for idle · 1 thread")
        .await;
    let logs = Command::Update(update::Command::Logs {
        version: next.clone(),
        target: Target::Satellite {
            machine: "sat-1".into(),
        },
    });
    let progress = async |owner: &mut Client| {
        let Reply::Release(update::Reply::Logs { entries }) = owner.command(logs.clone()).await.unwrap()
        else {
            panic!("log")
        };
        entries
    };
    timeout(WAIT, async {
        loop {
            if progress(&mut owner).await.last().is_some_and(|e| {
                matches!(
                    e.progress,
                    Progress::Waiting {
                        threads: 1,
                        builds: 0
                    }
                )
            }) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("waiting for one thread");
    assert_eq!(
        sat.backend.interrupts.load(std::sync::atomic::Ordering::SeqCst),
        0
    );
    sat.backend.complete(&sat.backend.last_session());
    // The scripted satellite has no installer. Restore it from the same DB
    // as a real, updatable child for the retry.
    window.wait("main", "update-retry-satellite-sat-1").await;
    window.click("main", "update-logs-satellite-sat-1").await;
    window.wait("main", "update-log").await;
    let entries = progress(&mut owner).await;
    assert!(
        matches!(&entries.last().unwrap().progress,Progress::Failed{reason} if reason.contains("doesn't update itself"))
    );
    sat.stop_and_wait().await;
    let installed = root.join("worker/ftll");
    build(&installed, None);
    let _restarts = Restarts {
        installed: &installed,
        data: &data,
    };
    let mut worker = Process::new(&installed);
    configure(&mut worker);
    worker
        .args([
            "satellite",
            "--port",
            "0",
            "--no-opencode",
            "--name",
            "sat-1",
            "--commander",
        ])
        .arg(addr.to_string())
        .arg("--data-dir")
        .arg(&data);
    let (child, _) = spawn(worker, LISTENING, "updatable satellite").unwrap();
    let worker = Stopping(child);
    let first = ready_pid(&data).await;
    assert_eq!(first, worker.0.id());
    window.click("main", "update-retry-satellite-sat-1").await;
    timeout(WAIT, async {
        loop {
            let entries = progress(&mut owner).await;
            if let Some(last) = entries.last().filter(|e| e.attempt == 2) {
                assert!(!matches!(last.progress, Progress::Failed { .. }), "{entries:?}");
                if last.progress == Progress::Current {
                    assert!(
                        entries
                            .iter()
                            .any(|e| e.attempt == 2 && e.progress == Progress::Restarting),
                        "{entries:?}"
                    );
                    println!("Satellite history {entries:?}");
                    break;
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the satellite restarted and registered");
    assert_ne!(first, ready_pid(&data).await);
    assert_eq!(says(&installed), format!("ftll {next}"));
    window.click("main", "update-close").await;
    window.wait("main", "updates-restart").await;
    assert_eq!(says(&cli), format!("ftll {}", ftll_link::build::version()));
    assert!(!home.join("reopened").exists());
    window.click("main", "updates-restart").await;
    window.wait_for_restart().await;
    assert_eq!(
        fs::read_to_string(home.join("reopened")).unwrap().trim(),
        format!("ftll {next}")
    );
    assert_eq!(
        ftll_client::role::read(&laptop).unwrap(),
        Some(ftll_client::role::Role::Client)
    );
    assert!(
        ftll_client::remote::load_in(&client, &keychain)
            .unwrap()
            .unwrap()
            .auth()
            == paired.auth(),
        "pairing changed"
    );
    // The shim above replaces only Launch Services. Give the new desktop its
    // own inspector and child handle so it cannot outlive this test.
    let mut replacement = Desktop::open_binary(&laptop, addr, &args, &desktop, launch).await;
    replacement.wait("main", "rail-settings").await;
    timeout(WAIT, async {
        loop {
            let Reply::Release(update::Reply::Status { status }) = owner
                .command(Command::Update(update::Command::Status))
                .await
                .unwrap()
            else {
                panic!("fleet status")
            };
            let fleet = status.fleet.unwrap();
            if fleet.participants.iter().all(|p| p.progress == Progress::Current) {
                assert!(
                    fleet
                        .participants
                        .iter()
                        .any(|p| matches!(p.target, Target::Client { .. })
                            && p.current.as_ref() == Some(&next))
                );
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the signed replacement connected on the old pairing");
    replacement.quit().await;
    println!(
        "The old Mac downloaded {tag}. Only Restart swapped the signed bundle. The replacement desktop reconnected with the same pairing and role. All participants reported Current."
    );
}
