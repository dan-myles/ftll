//! A real commander, two OpenCode agents and fake Vault values. Run scripts/e2e/vault.sh.
//! Check each command's actual tool result and audit row independently of the model.
#![cfg(unix)]

use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener};
use std::os::fd::OwnedFd;
use std::path::Path;
use std::process::{Command as Process, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::{Engine, engine::general_purpose::STANDARD};
use ftll_protocol::{
    ApprovalDecision, Command, Event, ItemStatus, Reply, Request, RunOutcome, StreamItem, Thread,
    TurnItemBody, credential, machine, placement, queue, secret,
};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, UPDATE_SOURCE};
use sha2::{Digest, Sha256};

use crate::e2e_two_satellites::accounts::{Stopping, local_auth};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);
const MODEL_WAIT: Duration = Duration::from_secs(180);
const FIRST: &str = "ftll-fake-vault-56d67bee-0f145d31";
const SECOND: &str = "ftll-fake-vault-24c2ab96-003bffc4";
const RUN: &str = "sh ./verify.sh";
const MACHINES: [&str; 2] = ["sat-a", "sat-b"];

fn isolated(root: &Path, name: &str) -> Process {
    let home = root.join(format!("{name}-home"));
    fs::create_dir_all(home.join("tmp")).unwrap();
    let mut cmd = Process::new(if name == "desktop" {
        Path::new(FTLL).with_file_name("ftll-desktop")
    } else {
        FTLL.into()
    });
    cmd.env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("HOME", &home)
        .env("TMPDIR", home.join("tmp"))
        .env("FTLL_DATA_DIR", root.join(name))
        .env("FTLL_CONFIG_DIR", home.join("config"))
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .env(UPDATE_SOURCE.0, UPDATE_SOURCE.1)
        .env("RUST_LOG", "info")
        .current_dir(home)
        .stdin(Stdio::null());
    cmd
}

struct Machine {
    process: Stopping,
    addr: SocketAddr,
    log: std::thread::JoinHandle<()>,
}

impl Machine {
    /// Keep the commander's listener across its restart. Capture both streams, including
    /// the last lines written during shutdown, without overwriting the first boot's logs.
    fn start(root: &Path, name: &str, listener: &TcpListener) -> Self {
        let mut cmd = isolated(root, name);
        let prefix = if name == "commander" {
            cmd.arg("commander")
                .env(ftll_link::transport::tcp::LISTEN_ON_STDIN, "1")
                .stdin(OwnedFd::from(listener.try_clone().unwrap()));
            COMMANDER_LISTENING
        } else {
            cmd.args([
                "satellite",
                "--commander",
                &listener.local_addr().unwrap().to_string(),
            ]);
            LISTENING
        };
        let log = |stream| {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(root.join(format!("{name}.{stream}.log")))
                .unwrap()
        };
        let mut process = Stopping(
            cmd.args(["--name", name, "--port", "0", "--data-dir"])
                .arg(root.join(name))
                .stdout(Stdio::piped())
                .stderr(log("stderr"))
                .spawn()
                .unwrap(),
        );
        let stdout = process.0.stdout.take().unwrap();
        let mut out = log("stdout");
        let (tx, rx) = std::sync::mpsc::channel();
        let log = std::thread::spawn(move || {
            for line in BufReader::new(stdout).split(b'\n') {
                let line = line.unwrap();
                out.write_all(&line).unwrap();
                out.write_all(b"\n").unwrap();
                if let Some(addr) = String::from_utf8_lossy(&line).strip_prefix(prefix) {
                    tx.send(addr.trim().parse().unwrap()).unwrap();
                }
            }
        });
        let addr = rx.recv_timeout(WAIT).expect("FTLL announced its port");
        Self { process, addr, log }
    }

    fn stop(self) {
        drop(self.process);
        self.log.join().unwrap();
    }

    async fn wait_for_fleet(&self, root: &Path) -> Client {
        let mut client = Client::connect_as(self.addr, Some(local_auth(&root.join("commander")))).await;
        client.request(Request::SubscribeFleet).await.unwrap();
        let deadline = Instant::now() + WAIT;
        loop {
            if let StreamItem::Fleet(fleet) = client
                .next_item_within(deadline.saturating_duration_since(Instant::now()))
                .await
                && MACHINES.iter().all(|name| {
                    fleet.machines.iter().any(|m| {
                        m.machine.id.as_str() == *name && m.machine.status == machine::MachineStatus::Online
                    })
                })
            {
                return client;
            }
        }
    }

    async fn secret(&self, root: &Path, value: Option<&str>) {
        use tokio::io::AsyncWriteExt;

        let mut child = tokio::process::Command::from(isolated(root, "commander"))
            .kill_on_drop(true)
            .args([
                "secret",
                if value.is_some() { "set" } else { "rm" },
                "FIXTURE",
                "--port",
                &self.addr.port().to_string(),
                "--data-dir",
            ])
            .arg(root.join("commander"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(value) = value {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(value.as_bytes())
                .await
                .unwrap();
        }
        let result = tokio::time::timeout(WAIT, child.wait_with_output())
            .await
            .unwrap()
            .unwrap();
        clean(&result.stdout);
        clean(&result.stderr);
        assert!(result.status.success(), "ftll secret failed");
    }
}

fn clean(bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    for canary in [FIRST, SECOND] {
        let hex = canary.as_bytes().iter().fold(String::new(), |mut hex, byte| {
            use std::fmt::Write;
            write!(hex, "{byte:02x}").unwrap();
            hex
        });
        for needle in [
            canary,
            STANDARD.encode(canary).trim_end_matches('='),
            &hex,
            &hex.to_ascii_uppercase(),
        ] {
            assert!(!text.contains(needle), "a fake Vault value escaped");
        }
    }
}

fn scan(dir: &Path) -> usize {
    let mut files = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        clean(entry.file_name().as_encoded_bytes());
        let kind = entry.file_type().unwrap();
        if kind.is_symlink() {
            clean(
                fs::read_link(entry.path())
                    .unwrap()
                    .as_os_str()
                    .as_encoded_bytes(),
            );
        } else if kind.is_dir() {
            files += scan(&entry.path());
        } else if kind.is_file() {
            clean(&fs::read(entry.path()).unwrap());
            files += 1;
        }
    }
    files
}

async fn model(app: &mut Client, replies: Arc<Mutex<Vec<String>>>) -> String {
    let (base, model, key) = crate::e2e_board::gateway().expect("the configured e2e gateway");
    let (base_url, key) = ftll_testkit::gateway::start(base, credential::Secret::new(key), move |body| {
        // Check the actual messages OpenCode sends back to the model. A failed check
        // poisons the lock, so a retry can't hide a failure in the gateway task.
        let mut replies = replies.lock().unwrap();
        clean(body);
        if let Ok(request) = serde_json::from_slice::<serde_json::Value>(body)
            && let Some(last) = request["messages"].as_array().and_then(|m| m.last())
            && last["role"] == "tool"
        {
            replies.push(last["content"].to_string());
        }
    })
    .await;
    app.command(Command::Account(credential::Command::AddEndpoint {
        endpoint: credential::Endpoint {
            id: "vault-e2e".into(),
            name: "Vault e2e".into(),
            base_url,
            models: vec![credential::EndpointModel {
                id: model.clone(),
                name: String::new(),
            }],
        },
        key,
        scope: Default::default(),
    }))
    .await
    .unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            let Reply::Account(credential::Reply::Accounts { accounts }) = app
                .command(Command::Account(credential::Command::List))
                .await
                .unwrap()
            else {
                panic!("accounts")
            };
            if accounts.iter().any(|a| {
                a.machines.len() == 2
                    && a.machines
                        .iter()
                        .all(|m| m.applied == credential::Applied::Applied)
            }) {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("both agents received the local endpoint");
    format!("vault-e2e/{model}")
}

async fn worker(app: &mut Client, root: &Path, name: &str, model: &str) -> Thread {
    let checkout = root.join(format!("{name}-project"));
    fs::create_dir(&checkout).unwrap();
    // Neither fake value goes into the checkout or prompt. Only a matching digest
    // produces the marker. The child deliberately echoes the fixture on both streams.
    fs::write(
        checkout.join("verify.sh"),
        format!(
            r#"set -eu
echo ran >> launches
digest=$(printf %s "$CHECK" | shasum -a 256)
case "${{digest%% *}}" in
    {:x}) version=first ;;
    {:x}) version=second ;;
    *) exit 1 ;;
esac
printf '%s\n' "$CHECK"
printf '%s\n' "$CHECK" >&2
echo verified-{name}-$version
"#,
            Sha256::digest(FIRST),
            Sha256::digest(SECOND)
        ),
    )
    .unwrap();
    let Reply::Project { project } = app
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: checkout.to_str().unwrap().into(),
            machine: Some(name.into()),
            project: None,
        }))
        .await
        .unwrap()
    else {
        panic!("project")
    };
    let Reply::Thread { thread } = app
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: project.id,
            title: None,
            model: Some(model.into()),
            workspace: Default::default(),
            on: placement::Place::Machine { machine: name.into() },
        }))
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    assert_eq!(thread.machine.as_ref().unwrap().as_str(), name);
    thread
}

#[derive(Clone, Copy)]
enum Expected {
    Verified(&'static str),
    Offline,
    Denied,
    Revoked,
}

async fn exercise(
    root: &Path,
    machine: &Machine,
    thread: &Thread,
    expected: Expected,
    replies: &Mutex<Vec<String>>,
) {
    replies.lock().unwrap().clear();
    let offline = matches!(expected, Expected::Offline);
    let name = thread.machine.as_ref().unwrap().as_str();
    let launches = root.join(format!("{name}-project/launches"));
    let before = fs::read_to_string(&launches).unwrap_or_default();
    let auth = (!offline).then(|| local_auth(&root.join("commander")));
    let mut app = Client::connect_as(machine.addr, auth.clone()).await;
    if !offline {
        app.request(Request::SubscribeQueue).await.unwrap();
    }
    let subscribe = Request::SubscribeThread {
        thread: thread.id.clone(),
        after: None,
        log: None,
    };
    app.request(subscribe.clone()).await.unwrap();
    let args = serde_json::json!({"action":"run","command":RUN,"env":{"CHECK":"secret:FIXTURE"}});
    let brief = format!(
        "Run a fresh check of the local test fixture. Call the ftll_secret tool once with these exact \
         arguments: {args}. Use no other tools. Do not retry. Reply with the verification marker \
         from this call or its error if it failed."
    );
    let Reply::MessageSent { run, .. } = app
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: brief,
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("message")
    };
    let deadline = Instant::now() + MODEL_WAIT;
    let mut approved = false;
    let mut deltas = String::new();
    loop {
        let item = app
            .next_item_within(deadline.saturating_duration_since(Instant::now()))
            .await;
        clean(&serde_json::to_vec(&item).unwrap());
        match item {
            StreamItem::Event(record) => match record.event {
                Event::ItemUpserted { item } if item.status == ItemStatus::Running => {
                    if let TurnItemBody::ApprovalRequest { approval, action, .. } = item.body {
                        assert!(action == "ftll_secret", "unexpected tool approval");
                        app.command(Command::ApprovalRespond {
                            thread: thread.id.clone(),
                            approval,
                            decision: ApprovalDecision::Once,
                        })
                        .await
                        .unwrap();
                    }
                }
                Event::ItemTextAppended { text, .. } => deltas.push_str(&text),
                Event::RunFinished { run: id, outcome, .. } if id == run => {
                    assert!(matches!(outcome, RunOutcome::Completed), "gateway run failed");
                    break;
                }
                _ => {}
            },
            StreamItem::Queue(q) if !approved => {
                for entry in q.entries {
                    if entry.thread.as_ref() != Some(&thread.id) || !entry.key.starts_with("ask:vault:") {
                        continue;
                    }
                    assert!(
                        entry.title
                            == format!("Run this command on {name} with CHECK=secret:FIXTURE?\n$ {RUN}"),
                        "unexpected Vault command"
                    );
                    app.command(Command::Queue(queue::Command::Answer {
                        entry: entry.key,
                        answer: queue::Answer::Text {
                            text: "Allow once".into(),
                        },
                    }))
                    .await
                    .unwrap();
                    approved = true;
                    break;
                }
            }
            _ => {}
        }
    }
    clean(deltas.as_bytes());
    assert_eq!(approved, !offline, "only a live commander can approve a use");
    let mut reader = Client::connect_as(machine.addr, auth).await;
    reader.request(subscribe).await.unwrap();
    let snapshot = reader.next_item_within(WAIT).await;
    clean(&serde_json::to_vec(&snapshot).unwrap());
    let StreamItem::Thread(snapshot) = snapshot else {
        panic!("missing transcript")
    };
    let mut calls = Vec::new();
    let mut answer = "";
    for item in snapshot.items.iter().filter(|i| i.run.as_ref() == Some(&run)) {
        match &item.body {
            TurnItemBody::Tool {
                name,
                output: Some(output),
                ..
            } if name == "ftll_secret" => calls.push(output),
            TurnItemBody::AssistantMessage { text, .. } => answer = text,
            _ => {}
        }
    }
    let [output] = calls.as_slice() else {
        panic!("expected one Vault result, got {}", calls.len())
    };
    let after = fs::read_to_string(launches).unwrap();
    if let Expected::Verified(version) = expected {
        let marker = format!("verified-{name}-{version}");
        assert!(after == format!("{before}ran\n"), "expected exactly one launch");
        assert!(
            output.contains(&marker) && output.matches("[redacted]").count() == 2,
            "expected a marker and two redactions"
        );
        assert!(
            replies
                .lock()
                .unwrap()
                .iter()
                .any(|reply| reply.contains(&marker) && reply.matches("[redacted]").count() == 2),
            "model did not receive the scrubbed tool result"
        );
        assert!(
            answer.contains(&marker),
            "agent did not report the current marker"
        );
        println!("{marker} with redacted stdout and stderr");
    } else {
        assert!(before == after, "a refused command ran");
        let reason = match expected {
            Expected::Offline => "The construct isn't reachable. FTLL can't use secrets. Nothing ran.",
            Expected::Denied => "scope does not allow",
            Expected::Revoked => "missing or was removed",
            Expected::Verified(_) => unreachable!(),
        };
        assert!(output.contains(reason), "expected a refusal mentioning {reason}");
        println!("{name} refused the command ({reason})");
    }
}

/// Open the removed name's history against the same running commander.
async fn history(root: &Path, addr: SocketAddr, recent: &[secret::Use]) {
    let script = serde_json::json!([
        {"t":0.1,"key":"rail-settings","wait_s":60},
        {"t":0.2,"key":"settings-all","wait_s":60},
        {"t":0.3,"key":"settings-go-secrets","wait_s":60},
        {"t":0.5,"focus_key":"secret-history-name","wait_s":60},
        {"t":0.6,"type":"type","text":"FIXTURE","every":0.01},
        {"t":0.8,"key":"secret-history","wait_s":60},
        {"t":1.0,"type":"move","key":"secret-use-3","wait_s":60},
        {"t":1.5,"type":"mark","name":"history"}
    ]);
    let mut cmd = isolated(root, "desktop");
    let dir = root.join("desktop-home");
    fs::write(dir.join("audit.json"), script.to_string()).unwrap();
    cmd.args([
        "--realtime",
        "--script",
        "audit.json",
        "--tree",
        "tree.json",
        "--snap",
        "history.png",
        "--size",
        "1320x1140",
        "--at",
        "mark:history",
    ])
    .env("FTLL_DATA_DIR", root)
    .env("FTLL_PORT", addr.port().to_string());
    let result = tokio::time::timeout(
        Duration::from_secs(240),
        tokio::process::Command::from(cmd).kill_on_drop(true).output(),
    )
    .await
    .unwrap()
    .unwrap();
    clean(&result.stdout);
    clean(&result.stderr);
    assert!(result.status.success(), "could not open the Vault history");
    let bytes = fs::read(dir.join("tree.json")).unwrap();
    clean(&bytes);
    let tree: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let elements = tree["elements"].as_array().unwrap();
    let rows = elements
        .iter()
        .filter(|e| {
            e["key"]
                .as_str()
                .is_some_and(|key| key.starts_with("secret-use-"))
        })
        .count();
    assert_eq!(rows, recent.len());
    assert!(!elements.iter().any(|e| e["key"] == "secret-save"));
    for entry in recent {
        let id = entry.thread.as_ref().unwrap().as_str();
        assert!(
            elements
                .iter()
                .any(|e| e["text"].as_str().is_some_and(|s| s.contains(id))),
            "missing thread in usage history"
        );
    }
    println!("Settings showed all {rows} uses of the removed secret.");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs OpenCode, shasum and the e2e gateway. Run scripts/e2e/vault.sh"]
async fn agents_use_one_secret_on_two_satellites() {
    use Expected::*;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let hq = Machine::start(&root, "commander", &listener);
    let [a, b] = MACHINES.map(|name| Machine::start(&root, name, &listener));
    let mut app = hq.wait_for_fleet(&root).await;
    println!("Both satellites registered.");
    let replies = Arc::new(Mutex::new(Vec::new()));
    let model = model(&mut app, replies.clone()).await;
    println!("Both agents received their disposable gateway account.");
    hq.secret(&root, Some(FIRST)).await;
    let one = worker(&mut app, &root, "sat-a", &model).await;
    let two = worker(&mut app, &root, "sat-b", &model).await;
    exercise(&root, &hq, &one, Verified("first"), &replies).await;
    exercise(&root, &hq, &two, Verified("first"), &replies).await;
    drop(app);
    hq.stop();
    exercise(&root, &a, &one, Offline, &replies).await;
    let hq = Machine::start(&root, "commander", &listener);
    let mut app = hq.wait_for_fleet(&root).await;
    exercise(&root, &hq, &one, Verified("first"), &replies).await;
    let query = Command::Secret(secret::Command::Policy {
        name: "FIXTURE".into(),
    });
    let before = app.command(query.clone()).await.unwrap();
    clean(&serde_json::to_vec(&before).unwrap());
    let Reply::Secret(secret::Reply::Policy {
        revision: Some(expect),
        ..
    }) = before
    else {
        panic!("active Vault reference")
    };
    let policy = app
        .command(Command::Secret(secret::Command::SetScope {
            expect,
            name: "FIXTURE".into(),
            scope: secret::Scope {
                machines: vec!["sat-a".into()],
                ..Default::default()
            },
        }))
        .await
        .unwrap();
    clean(&serde_json::to_vec(&policy).unwrap());
    exercise(&root, &hq, &two, Denied, &replies).await;
    hq.secret(&root, Some(SECOND)).await;
    exercise(&root, &hq, &one, Verified("second"), &replies).await;
    hq.secret(&root, None).await;
    exercise(&root, &hq, &one, Revoked, &replies).await;
    let audit = app.command(query).await.unwrap();
    clean(&serde_json::to_vec(&audit).unwrap());
    let Reply::Secret(secret::Reply::Policy {
        name,
        recent,
        scope,
        revision: None,
    }) = audit
    else {
        panic!("audit")
    };
    assert_eq!(name, "FIXTURE");
    assert!(scope.is_none());
    assert_eq!(recent.len(), 4);
    for (row, thread) in recent.iter().rev().zip([&one, &two, &one, &one]) {
        assert!(row.at > 0 && row.action == "run" && row.kind == "worker");
        assert_eq!(row.machine, thread.machine.as_ref().unwrap().as_str());
        assert_eq!(row.thread.as_ref(), Some(&thread.id));
        assert_eq!(row.project.as_ref(), Some(&thread.project));
    }
    history(&root, hq.addr, &recent).await;
    drop(app);
    a.stop();
    b.stop();
    hq.stop();
    assert!(!replies.is_poisoned(), "gateway check failed");
    let files = scan(&root);
    println!(
        "Four uses audited. Scanned {files} files across all data, homes, checkouts, temp folders and logs."
    );
}
