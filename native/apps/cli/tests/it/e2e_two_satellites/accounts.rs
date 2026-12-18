//! Accounts on a real fleet (`docs/BYOK.md` §5): an `ftll commander` and two
//! `ftll satellite --commander` processes, each with its own `opencode serve`. A custom
//! OpenAI-compatible endpoint is added once, on the commander, with `ftll accounts add-endpoint`
//! (its key on stdin); a thread on the second satellite then answers through it. No file or log
//! under any of the three data folders holds the key.
//!
//! The endpoint is the one named in `~/.ftll-coord/secrets/e2e-gateway.env` (`BASE_URL`, `MODEL`,
//! and `API_KEY_CMD`, a command whose output is the key; a test convenience, read only here, at
//! run time). Without that file, a stand-in OpenAI-compatible server in this test takes its place
//! and checks it is sent the key, and the run says the gateway run is owed.
//!
//! Needs `opencode` 2.x on `PATH`, so it's ignored by default:
//! `cargo test -p ftll-cli --test it e2e_two_satellites::accounts -- --ignored --nocapture`.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ftll_protocol::credential;
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Event, Reply, Request, RunOutcome, StreamItem};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const MODEL_WAIT: Duration = Duration::from_secs(240);
const PROMPT: &str = "Reply with exactly: pong";
pub(crate) const STAND_IN_KEY: &str = "sk-e2e-standin-k1-7f3a9c21";

pub(crate) struct Stopping(pub(crate) Child);

impl Drop for Stopping {
    fn drop(&mut self) {
        if let Ok(None) = self.0.try_wait() {
            let _ = Process::new("kill")
                .args(["-TERM", &self.0.id().to_string()])
                .status();
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                if let Ok(Some(_)) = self.0.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(crate) fn log_file(root: &Path, name: &str) -> std::fs::File {
    std::fs::File::create(root.join(format!("{name}.log"))).unwrap()
}

pub(crate) fn local_auth(dir: &Path) -> String {
    let path = dir.join(ftll_link::pairing::LOCAL_TOKEN);
    let token = ftll_link::pairing::read_local_token(&path).unwrap().unwrap();
    machine::Credential::Local(token).to_auth()
}

/// The endpoint to use: (base URL, model, key, whether it is the stand-in).
pub(crate) struct Endpoint {
    pub(crate) base_url: String,
    pub(crate) model: String,
    pub(crate) key: String,
    stand_in: bool,
}

/// The coordinator's gateway, if its file is there and its key command answers. Nothing of it is
/// printed.
pub(crate) fn gateway() -> Option<Endpoint> {
    let home = std::env::var_os("HOME")?;
    let file = PathBuf::from(home).join(".ftll-coord/secrets/e2e-gateway.env");
    let text = std::fs::read_to_string(file).ok()?;
    let mut values = std::collections::BTreeMap::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches("export ").trim();
        if let Some((name, value)) = line.split_once('=') {
            let value = value.trim().trim_matches('"').trim_matches('\'');
            values.insert(name.trim().to_owned(), value.to_owned());
        }
    }
    let command = values.get("API_KEY_CMD")?;
    let output = Process::new("sh")
        .args(["-c", command])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let key = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    if !output.status.success() || key.is_empty() {
        return None;
    }
    Some(Endpoint {
        base_url: values.get("BASE_URL")?.trim_end_matches('/').to_owned(),
        model: values.get("MODEL")?.clone(),
        key,
        stand_in: false,
    })
}

/// A stand-in OpenAI-compatible server: lists one model, and answers every chat completion with
/// "pong", streamed, only when sent `STAND_IN_KEY`. Returns its base URL and the Authorization
/// headers it was sent.
pub(crate) async fn stand_in(reasoning: bool) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let log = log.clone();
            tokio::spawn(async move {
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 8192];
                // The head, then as much body as Content-Length says.
                let (head, body_start) = loop {
                    let Ok(n) = stream.read(&mut chunk).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    buffer.extend_from_slice(&chunk[..n]);
                    if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                        break (String::from_utf8_lossy(&buffer[..at]).into_owned(), at + 4);
                    }
                };
                let length: usize = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().to_owned())
                    })
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                while buffer.len() - body_start < length {
                    let Ok(n) = stream.read(&mut chunk).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..n]);
                }
                let auth = head
                    .lines()
                    .find_map(|l| {
                        l.split_once(':')
                            .filter(|(k, _)| k.eq_ignore_ascii_case("authorization"))
                            .map(|(_, v)| v.trim().to_owned())
                    })
                    .unwrap_or_default();
                log.lock().unwrap().push(auth.clone());
                let response = if auth != format!("Bearer {STAND_IN_KEY}") {
                    let body = "{\"error\":{\"message\":\"no\"}}\n";
                    format!(
                        "HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                } else if head.starts_with("GET") {
                    let body = r#"{"object":"list","data":[{"id":"stand-in","object":"model"}]}"#;
                    format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                } else {
                    let chunk = |delta: &str, finish: &str| {
                        format!(
                            "data: {{\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"stand-in\",\"choices\":[{{\"index\":0,\"delta\":{delta},\"finish_reason\":{finish}}}]}}\n\n"
                        )
                    };
                    let thought = if reasoning {
                        chunk(
                            r#"{"role":"assistant","reasoning_content":"Reviewing **Juniper**."}"#,
                            "null",
                        )
                    } else {
                        String::new()
                    };
                    format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{thought}{}{}data: [DONE]\n\n",
                        chunk(r#"{"role":"assistant","content":"pong"}"#, "null"),
                        chunk("{}", "\"stop\"")
                    )
                };
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (format!("http://{addr}/v1"), seen)
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn an_endpoint_added_once_on_the_commander_answers_a_thread_on_another_satellite() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let (endpoint, seen) = match gateway() {
        Some(endpoint) => {
            println!("endpoint: the coordinator's gateway, model {}", endpoint.model);
            (endpoint, None)
        }
        None => {
            let (base_url, seen) = stand_in(false).await;
            println!("endpoint: a stand-in at {base_url} (the gateway run is owed: no gateway file)");
            (
                Endpoint {
                    base_url,
                    model: "stand-in".into(),
                    key: STAND_IN_KEY.into(),
                    stand_in: true,
                },
                Some(seen),
            )
        }
    };

    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.join("commander"))
        .env("RUST_LOG", "info")
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stderr(log_file(&root, "commander"));
    let (commander, addr) = spawn(commander, COMMANDER_LISTENING, "ftll commander").unwrap();
    let _commander = Stopping(commander);
    let mut satellites = Vec::new();
    for name in ["sat-a", "sat-b"] {
        let mut command = Process::new(FTLL);
        command
            .args(["satellite", "--port", "0", "--name", name, "--commander"])
            .arg(addr.to_string())
            .arg("--data-dir")
            .arg(root.join(name))
            .env("RUST_LOG", "info")
            .env(KEYCHAIN.0, KEYCHAIN.1)
            .stderr(log_file(&root, name));
        let (child, _) = spawn(command, LISTENING, name).expect("the satellite starts");
        satellites.push(Stopping(child));
    }
    let auth = local_auth(&root.join("commander"));
    let mut client = Client::connect_as(addr, Some(auth.clone())).await;
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("machines")
        };
        if machines
            .iter()
            .filter(|m| m.status == MachineStatus::Online)
            .count()
            == 2
        {
            break;
        }
        assert!(Instant::now() < deadline, "both satellites register");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!("commander {addr}: sat-a and sat-b online");

    // Added once, on the commander, with the key on stdin.
    let started = Instant::now();
    let mut add = Process::new(FTLL)
        .args(["accounts", "--port", &addr.port().to_string(), "--data-dir"])
        .arg(root.join("commander"))
        .args([
            "add-endpoint",
            "E2E gateway",
            "--base-url",
            &endpoint.base_url,
            "--models",
            &endpoint.model,
        ])
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        add.stdin
            .take()
            .unwrap()
            .write_all(endpoint.key.as_bytes())
            .unwrap();
    }
    let output = add.wait_with_output().unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.status.success(),
        "ftll accounts add-endpoint failed: {said}"
    );
    assert!(!said.contains(&endpoint.key));
    print!(
        "ftll accounts add-endpoint ({} ms): {said}",
        started.elapsed().as_millis()
    );
    let listed = Process::new(FTLL)
        .args(["accounts", "--port", &addr.port().to_string(), "--data-dir"])
        .arg(root.join("commander"))
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .output()
        .unwrap();
    print!("ftll accounts:\n{}", String::from_utf8_lossy(&listed.stdout));

    // Both machines take it, at once.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let Ok(Reply::Account(credential::Reply::Accounts { accounts })) =
            client.command(Command::Account(credential::Command::List)).await
        else {
            panic!("accounts")
        };
        let applied = accounts.iter().all(|a| {
            a.machines.len() == 2
                && a.machines
                    .iter()
                    .all(|m| m.applied == credential::Applied::Applied)
        });
        if applied {
            println!("on both machines after {} ms", started.elapsed().as_millis());
            break;
        }
        if Instant::now() > deadline {
            for name in ["sat-a", "sat-b", "commander"] {
                let log = std::fs::read_to_string(root.join(format!("{name}.log"))).unwrap_or_default();
                let lines: Vec<&str> = log.lines().collect();
                for line in &lines[lines.len().saturating_sub(15)..] {
                    println!("{name}: {line}");
                }
            }
            let states: Vec<String> = accounts
                .iter()
                .flat_map(|a| {
                    a.machines
                        .iter()
                        .map(|m| format!("{}: {:?}", m.machine, m.applied))
                })
                .collect();
            panic!("the machines never took the account: {states:?}");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // A thread on sat-b, on the endpoint's model, answers through it.
    let folder = root.join("sat-b-project");
    std::fs::create_dir_all(&folder).unwrap();
    let Ok(Reply::Project { project }) = client
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some("sat-b".into()),
            project: None,
        }))
        .await
    else {
        panic!("a project")
    };
    let model = format!("e2e-gateway/{}", endpoint.model);
    let Ok(Reply::Thread { thread }) = client
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: Some(model.clone()),
            workspace: Default::default(),
            on: Place::Machine {
                machine: "sat-b".into(),
            },
        }))
        .await
    else {
        panic!("a thread")
    };
    let mut watcher = Client::connect_as(addr, Some(auth)).await;
    watcher
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: PROMPT.into(),
            attachments: Default::default(),
            delivery: Default::default(),
        })
        .await
        .unwrap();
    let asked = Instant::now();
    let mut streamed = String::new();
    let outcome = loop {
        let StreamItem::Event(record) = watcher.next_item_within(MODEL_WAIT).await else {
            continue;
        };
        match record.event {
            Event::ItemTextAppended { text, .. } => streamed.push_str(&text),
            Event::RunFinished { outcome, .. } => break outcome,
            _ => {}
        }
    };
    println!(
        "sat-b, {model}: run.finished {outcome:?} after {} ms, streamed {streamed:?}",
        asked.elapsed().as_millis()
    );
    assert_eq!(outcome, RunOutcome::Completed);
    assert!(streamed.to_lowercase().contains("pong"), "streamed {streamed:?}");
    if let Some(seen) = seen {
        let seen = seen.lock().unwrap();
        assert!(
            seen.iter().any(|auth| auth == &format!("Bearer {STAND_IN_KEY}")),
            "the stand-in was sent the key"
        );
        println!(
            "the stand-in was sent the account's key on {} requests",
            seen.len()
        );
    }

    // S5: sat-b reports the run with its next scan (every 30 s), and `ftll doctor` on the
    // commander lists the account by name and state.
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let Ok(Reply::Account(credential::Reply::Accounts { accounts })) =
            client.command(Command::Account(credential::Command::List)).await
        else {
            panic!("accounts")
        };
        if let Some(used) = accounts.iter().find_map(|a| a.last_used_at) {
            println!("last_used_at reported: {used}");
            break;
        }
        assert!(Instant::now() < deadline, "sat-b never reported the account used");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let install = crate::doctor::Installation::new(&root);
    let doctor = install
        .command()
        .args(["--port", &addr.port().to_string(), "--data-dir"])
        .arg(root.join("commander"))
        .output()
        .unwrap();
    install.check();
    let report = String::from_utf8_lossy(&doctor.stdout).into_owned();
    let line = report
        .lines()
        .find(|line| line.contains("endpoint E2E gateway"))
        .unwrap_or_else(|| panic!("doctor lists the account: {report}"));
    println!("ftll doctor: {line}");
    assert!(line.contains("is fine, on 2 machines"), "{line}");
    assert!(!report.contains(&endpoint.key));

    // No file or log under the commander's or either satellite's folder holds the key.
    drop(satellites);
    let mut every = Vec::new();
    files(&root, &mut every);
    let mut scanned = 0;
    for path in every {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        scanned += 1;
        // OpenCode's own store (its XDG data and state under `<satellite>/opencode`) is where the
        // copy lives, by design.
        let opencode_store = ["sat-a", "sat-b"].iter().any(|sat| {
            let home = root.join(sat).join("opencode");
            path.starts_with(home.join("data")) || path.starts_with(home.join("state"))
        });
        if opencode_store {
            continue;
        }
        assert!(
            !bytes
                .windows(endpoint.key.len())
                .any(|w| w == endpoint.key.as_bytes()),
            "{} holds the key",
            path.display()
        );
    }
    println!(
        "{scanned} files and logs scanned: none outside OpenCode's own store holds the key{}",
        if endpoint.stand_in { " (stand-in run)" } else { "" }
    );
}
