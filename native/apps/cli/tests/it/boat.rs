//! Boat machines (V1, `docs/BOAT.md`) end to end. The commander is real and in process, and the
//! satellite is a real `ftll` process. Only Boat is a stand-in: the mock provider. Its `exec`
//! runs the commander's real setup script with bash in a throwaway home, against a signed
//! release on U7's stand-in GitHub, and then starts `ftll satellite` as the VM's systemd unit
//! would.
//!
//! Ignored by default because it needs OpenCode 2.4.6 on `PATH` (a ready machine's OpenCode
//! must answer):
//! `cargo test -p ftll-cli --test it boat:: -- --ignored --nocapture`

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use ftll_protocol::credential::Secret;
use ftll_protocol::link::Role;
use ftll_protocol::provision::{Command, Rented, Reply};
use ftll_protocol::{Command as Any, Reply as AnyReply, Request};
use ftll_provision::boat::KeySource;
use ftll_provision::bootstrap::{Artifact, Check, Layout};
use ftll_provision::mock::MockProvider;
use ftll_provision::pin::{ReleasePinner, TARGET};
use ftll_provision::provider::{ExecOutcome, MachineProvider};
use ftll_release::fake::FakeGithub;
use ftll_release::sign::Keys;
use ftll_testkit::Client;
use ftll_testkit::fleet::KEYCHAIN;
use sha2::{Digest, Sha512};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const CANARY: &str = "boat_CANARYe2e0123456789abcdefLEAK";
/// Only a hang reaches it.
const WAIT: Duration = Duration::from_secs(120);

fn tarball(dir: &Path, name: &str, path: &str, body: &str) -> Vec<u8> {
    let root = dir.join(format!("{name}-src"));
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, body).unwrap();
    assert!(
        Process::new("chmod")
            .arg("755")
            .arg(&file)
            .status()
            .unwrap()
            .success()
    );
    let out = dir.join(format!("{name}.tgz"));
    assert!(
        Process::new("tar")
            .arg("-czf")
            .arg(&out)
            .arg("-C")
            .arg(&root)
            .arg(path)
            .status()
            .unwrap()
            .success()
    );
    std::fs::read(out).unwrap()
}

/// The stand-in VM: a home folder, and the satellite its "systemd" runs.
struct Vm {
    home: PathBuf,
    layout: Layout,
    satellite: Mutex<Option<Child>>,
}

impl Vm {
    fn path(&self) -> String {
        format!(
            "{}:{}",
            self.layout.bin_dir,
            std::env::var("PATH").unwrap_or_default()
        )
    }

    /// What the service unit does: `ftll satellite` in the data folder, as the name it joined.
    fn start(&self) {
        let child = Process::new(Path::new(&self.layout.bin_dir).join("ftll"))
            .args(["satellite", "--port", "0"])
            .env("FTLL_DATA_DIR", &self.layout.data_dir)
            .env("HOME", &self.home)
            .env("PATH", self.path())
            .env(KEYCHAIN.0, KEYCHAIN.1)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        *self.satellite.lock().unwrap() = Some(child);
    }

    /// The VM stopping.
    fn stop(&self) {
        if let Some(mut child) = self.satellite.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// The provider's exec: the script on stdin, run by bash, then the service.
    fn exec(&self, script: &str) -> ExecOutcome {
        use std::io::Write;
        let mut child = Process::new("bash")
            .arg("-s")
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env(KEYCHAIN.0, KEYCHAIN.1)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        let output = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let exit_code = out.status.code().unwrap_or(-1);
        if exit_code == 0 {
            self.start();
        }
        ExecOutcome { exit_code, output }
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn ask(client: &mut Client, command: Command) -> Reply {
    match client.request(Request::Command(Any::Provision(command))).await {
        Ok(AnyReply::Provision(reply)) => reply,
        other => panic!("{other:?}"),
    }
}

async fn wait_for(client: &mut Client, id: &str, what: &str, done: impl Fn(&Rented) -> bool) -> Rented {
    let deadline = Instant::now() + WAIT;
    loop {
        let Reply::Status { machines, .. } = ask(client, Command::Status).await else {
            panic!()
        };
        if let Some(machine) = machines.into_iter().find(|m| m.id == id) {
            if done(&machine) {
                return machine;
            }
            assert!(Instant::now() < deadline, "never {what}: {machine:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs OpenCode 2.4.6 on PATH: cargo test -p ftll-cli --test it boat:: -- --ignored"]
async fn a_boat_machine_joins_as_a_satellite_and_is_ready_only_when_healthy() {
    let opencode = String::from_utf8(
        Process::new("sh")
            .args(["-c", "command -v opencode"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    assert!(!opencode.is_empty(), "OpenCode isn't on PATH");
    let root = tempfile::tempdir().unwrap();
    let root = root.path();

    // A signed release of this version, whose `ftll` is this build and whose OpenCode is the one
    // on PATH, each behind a small wrapper.
    let tag = format!("v{}", env!("CARGO_PKG_VERSION"));
    let keys = Keys::generate();
    let github = FakeGithub::start().await;
    let ftll = tarball(
        root,
        "ftll",
        "ftll",
        &format!("#!/bin/sh\nexec '{FTLL}' \"$@\"\n"),
    );
    let oc = tarball(
        root,
        "oc",
        "package/bin/opencode",
        &format!("#!/bin/sh\nexec '{opencode}' \"$@\"\n"),
    );
    github.publish(
        &keys,
        &tag,
        "",
        vec![
            (ftll_release::binary_asset_for(TARGET), ftll),
            ("opencode-linux-x64.tgz".into(), oc.clone()),
        ],
    );
    let source = ftll_release::Source::with_key(&github.api(), &keys.public());
    let release = source.release(&tag).await.unwrap();
    let pinner = ReleasePinner {
        source,
        tag: tag.clone(),
        opencode_version: "2.4.6".into(),
        opencode: Artifact {
            url: release.asset("opencode-linux-x64.tgz").unwrap().url.clone(),
            check: Check::Sha512Integrity(format!(
                "sha512-{}",
                base64::engine::general_purpose::STANDARD.encode(Sha512::digest(&oc))
            )),
        },
        allow_http: true,
    };

    let home = root.join("vm");
    std::fs::create_dir_all(&home).unwrap();
    let vm = Arc::new(Vm {
        layout: Layout {
            user: "user".into(),
            data_dir: home.join(".ftll").to_str().unwrap().into(),
            bin_dir: home.join(".local/bin").to_str().unwrap().into(),
            service: false,
        },
        home,
        satellite: Mutex::new(None),
    });
    let at_vm = vm.clone();
    let mock = MockProvider::new().with_exec(Arc::new(move |_id, exec| at_vm.exec(&exec.stdin)));

    // The commander, in process, listening on loopback.
    let dir = root.join("commander");
    let commander = ftll_commander::Commander::open_with(&dir, "hq", None)
        .await
        .unwrap();
    commander.set_secrets(Arc::new(ftll_secrets::memory::MemoryStore::new()));
    let provider = mock.clone();
    commander
        .provision()
        .set_provider(Arc::new(move |_key: KeySource| {
            Arc::new(provider.clone()) as Arc<dyn MachineProvider>
        }));
    commander.provision().set_pinner(Arc::new(pinner));
    commander.provision().set_layout(vm.layout.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn({
        let commander = commander.clone();
        async move {
            let _ = commander.serve(listener).await;
        }
    });
    let mut client = Client::connect_as(addr, Some(commander.trust().local_credential())).await;

    ask(
        &mut client,
        Command::Connect {
            provider: "boat".into(),
            key: Secret::new(CANARY),
        },
    )
    .await;
    let Reply::Machine { machine } = ask(
        &mut client,
        Command::Add {
            name: Some("boat-4".into()),
            provider: "boat".into(),
            size: "small".into(),
            ttl_secs: None,
            duties: vec!["builds".into()],
        },
    )
    .await
    else {
        panic!()
    };
    let started = Instant::now();

    // A script without explicit confirmation leaves setup running.
    let declined = tokio::process::Command::new(FTLL)
        .args([
            "machines",
            "boat",
            "cancel",
            &machine.id,
            "--port",
            &addr.port().to_string(),
            "--data-dir",
        ])
        .arg(&dir)
        .env("HOME", root)
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stdin(Stdio::null())
        .output()
        .await
        .unwrap();
    assert!(!declined.status.success());
    assert!(String::from_utf8_lossy(&declined.stderr).contains("pass --yes"));

    // Ready: running at the provider, and its satellite registered, linked and healthy.
    let ready = wait_for(&mut client, &machine.id, "ready", |m| m.ready).await;
    println!("ready in {:.1} s: {ready:?}", started.elapsed().as_secs_f64());
    assert_eq!(
        (ready.provider_state.as_str(), ready.health.as_str()),
        ("running", "healthy")
    );
    assert_eq!(ready.name, "boat-4");
    let joined = ready.machine.clone().unwrap();
    assert_ne!(joined.0, ready.name);
    let wanted = joined.clone();
    let registered = commander
        .read(move |core| core.machines().into_iter().find(|m| m.id == wanted))
        .await
        .unwrap();
    assert_eq!(registered.display_name(), "boat-4");
    assert!(commander.is_online(&joined));
    let satellites = || {
        commander
            .trust()
            .list()
            .unwrap()
            .into_iter()
            .filter(|d| d.role == Role::Satellite && d.name == joined.0)
            .count()
    };
    assert_eq!(satellites(), 1);

    // The role chosen rode the pairing: the machine's own setting says Builds, nothing else.
    let values = match client
        .request(Request::Command(Any::Settings(
            ftll_protocol::settings::Command::Get,
        )))
        .await
    {
        Ok(AnyReply::Settings(ftll_protocol::settings::Reply::Values { values })) => values,
        other => panic!("{other:?}"),
    };
    let level = ftll_protocol::settings::Level::Machine {
        machine: joined.clone(),
    };
    assert_eq!(
        values.get(ftll_protocol::fleet::BUILD, &level),
        Some(&serde_json::Value::Bool(true))
    );
    assert_ne!(
        values.get(ftll_protocol::fleet::THREADS, &level),
        Some(&serde_json::Value::Bool(true))
    );

    // Stop: the VM goes, and with it the satellite. The two states say so.
    ask(
        &mut client,
        Command::Stop {
            id: machine.id.clone(),
        },
    )
    .await;
    let stopped = wait_for(&mut client, &machine.id, "stopped", |m| {
        m.provider_state == "stopped"
    })
    .await;
    vm.stop();
    assert_eq!(stopped.health, "offline");
    assert!(!stopped.ready);

    // Resume: the VM's service starts the same satellite again; no new pairing.
    ask(
        &mut client,
        Command::Resume {
            id: machine.id.clone(),
        },
    )
    .await;
    let deadline = Instant::now() + WAIT;
    loop {
        let Reply::Status { machines, .. } = ask(&mut client, Command::Status).await else {
            panic!()
        };
        let m = machines.into_iter().find(|m| m.id == machine.id).unwrap();
        if m.provider_state == "running" {
            break;
        }
        assert!(Instant::now() < deadline, "never resumed: {m:?}");
    }
    vm.start();
    let again = wait_for(&mut client, &machine.id, "ready again", |m| m.ready).await;
    assert_eq!(again.machine.as_ref(), Some(&joined));
    assert_eq!(satellites(), 1, "resumed without pairing again");

    // Drain: cordoned (F1's `fleet.cordon`), nothing running, so it stops; its error stays empty.
    ask(
        &mut client,
        Command::Drain {
            id: machine.id.clone(),
            then: ftll_protocol::provision::After::Stop,
        },
    )
    .await;
    let drained = wait_for(&mut client, &machine.id, "drained", |m| {
        m.provider_state == "stopped" && m.op.is_none()
    })
    .await;
    assert_eq!(drained.error, None, "{drained:?}");
    vm.stop();
    ask(
        &mut client,
        Command::Resume {
            id: machine.id.clone(),
        },
    )
    .await;
    wait_for(&mut client, &machine.id, "resumed after drain", |m| {
        m.provider_state == "running"
    })
    .await;
    vm.start();
    wait_for(&mut client, &machine.id, "ready after drain", |m| m.ready).await;

    // Delete: gone at the provider, and its satellite revoked.
    ask(
        &mut client,
        Command::Delete {
            id: machine.id.clone(),
        },
    )
    .await;
    let deadline = Instant::now() + WAIT;
    loop {
        let Reply::Status { machines, .. } = ask(&mut client, Command::Status).await else {
            panic!()
        };
        if !machines.iter().any(|m| m.id == machine.id) {
            break;
        }
        assert!(Instant::now() < deadline, "never deleted");
    }
    vm.stop();
    assert!(mock.vms().is_empty());
    assert_eq!(satellites(), 0, "the deleted machine's satellite is revoked");

    // The key is nowhere but the vault: not in the script the VM ran, the commander's folder or
    // the VM's home.
    assert!(mock.stdins().iter().all(|stdin| !stdin.contains(CANARY)));
    drop(client);
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(bytes) = std::fs::read(&path) {
                assert!(
                    !bytes.windows(CANARY.len()).any(|w| w == CANARY.as_bytes()),
                    "{} holds the key",
                    path.display()
                );
            }
        }
    }
}
