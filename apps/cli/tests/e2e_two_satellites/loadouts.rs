//! Loadouts on a real fleet (`docs/COMMANDER.md` §7.2, C6 evidence): an `ftll commander` and two
//! `ftll satellite --commander` processes, each with its own `opencode serve`. Config changes go
//! through the `ftll loadout` and `ftll secret` CLI only; what each satellite's OpenCode sees is
//! read from its own API (`/api/mcp`, `/api/skill`).
//!
//! 1. An MCP server and a skill reach both OpenCodes with no restart; removing the loadout takes
//!    them away again, files too.
//! 2. An MCP server whose env uses `secret:TOKEN` gets the value at runtime; no SQLite file, log or
//!    synced file under either data folder holds it.
//! 3. Satellite 2 offline while config changes shows drift, then converges when it's back.
//! 4. A secret change while a run is going waits for the run, which completes; then OpenCode
//!    restarts.
//! 5. A big-pickle thread on satellite 2 uses a skill synced from the commander.
//!
//! Needs `opencode` 2.x on `PATH` and network access, so it's ignored by default:
//! `cargo test -p ftll-cli --test e2e_two_satellites loadouts -- --ignored --nocapture`.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Event, Reply, Request, RunOutcome, StreamItem, ThreadId, TurnItemBody};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const MODEL: &str = "opencode/big-pickle";
const WAIT: Duration = Duration::from_secs(90);
const MODEL_WAIT: Duration = Duration::from_secs(240);
const SECRET: &str = "e2e-loadout-secret-value-4d7b9c2e";
const SECRET_2: &str = "e2e-loadout-secret-value-second-81f3";
const SKILL_WORD: &str = "LOADOUT-SKILL-OK-7731";

struct Stopping(Option<Child>);

impl Stopping {
    fn stop(&mut self) {
        let Some(mut child) = self.0.take() else { return };
        if let Ok(None) = child.try_wait() {
            let _ = Process::new("kill")
                .args(["-TERM", &child.id().to_string()])
                .status();
            let deadline = Instant::now() + Duration::from_secs(15);
            while Instant::now() < deadline {
                if let Ok(Some(_)) = child.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Stopping {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Fleet {
    root: PathBuf,
    addr: std::net::SocketAddr,
    _commander: Stopping,
    satellites: Vec<Stopping>,
}

fn log_file(root: &Path, name: &str) -> std::fs::File {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join(format!("{name}.log")))
        .unwrap()
}

impl Fleet {
    fn satellite(&self, name: &str) -> Stopping {
        let mut command = Process::new(FTLL);
        command
            .args(["satellite", "--port", "0", "--name", name, "--commander"])
            .arg(self.addr.to_string())
            .arg("--data-dir")
            .arg(self.root.join(name))
            .env("RUST_LOG", "info")
            .env(KEYCHAIN.0, KEYCHAIN.1)
            .stderr(log_file(&self.root, name));
        let (child, _) = spawn(command, LISTENING, name).expect("the satellite starts");
        Stopping(Some(child))
    }

    /// `ftll WORDS…` against the commander, which must succeed; its stdout.
    fn ftll(&self, words: &[&str], stdin: Option<&str>) -> String {
        let mut command = Process::new(FTLL);
        command
            .arg(words[0])
            .arg("--port")
            .arg(self.addr.port().to_string())
            .arg("--data-dir")
            .arg(self.root.join("commander"))
            .args(&words[1..])
            .env(KEYCHAIN.0, KEYCHAIN.1)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        if let Some(input) = stdin {
            use std::io::Write;
            child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        }
        let output = child.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(
            output.status.success(),
            "ftll {} failed: {stdout}{}",
            words.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
        stdout
    }

    fn status(&self) -> serde_json::Value {
        serde_json::from_str(&self.ftll(&["loadout", "status", "--json"], None)).unwrap()
    }

    fn machine(&self, name: &str) -> serde_json::Value {
        self.status()["machines"]
            .as_array()
            .and_then(|machines| machines.iter().find(|m| m["machine"] == name).cloned())
            .unwrap_or_default()
    }

    /// Waits until `check` holds for `name`'s config state.
    fn until(&self, name: &str, what: &str, check: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
        let deadline = Instant::now() + WAIT;
        loop {
            let state = self.machine(name);
            if check(&state) {
                return state;
            }
            assert!(
                Instant::now() < deadline,
                "{name}: {what} never happened: {state}"
            );
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn settled(&self, name: &str) -> serde_json::Value {
        self.until(name, "in sync", |state| {
            state["in_sync"] == true && state["online"] == true
        })
    }
}

/// A satellite's `opencode serve`: its port from the pidfile, its password from its environment
/// (the test reads the process as the user who owns it could).
struct OpenCode {
    base: String,
    password: String,
    pid: u32,
}

fn opencode(data: &Path) -> OpenCode {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Ok(text) = std::fs::read_to_string(data.join("opencode.pid"))
            && let Ok(record) = serde_json::from_str::<serde_json::Value>(&text)
        {
            let pid = record["pid"].as_u64().unwrap() as u32;
            let port = record["port"].as_u64().unwrap();
            let env = Process::new("ps")
                .args(["eww", "-o", "command=", "-p", &pid.to_string()])
                .output()
                .unwrap();
            let env = String::from_utf8_lossy(&env.stdout).into_owned();
            if let Some(password) = env
                .split_whitespace()
                .find_map(|part| part.strip_prefix("OPENCODE_PASSWORD="))
            {
                return OpenCode {
                    base: format!("http://127.0.0.1:{port}"),
                    password: password.to_owned(),
                    pid,
                };
            }
        }
        assert!(
            Instant::now() < deadline,
            "no opencode serve for {}",
            data.display()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

impl OpenCode {
    fn curl(&self, method: &str, path: &str, location: &Path) -> serde_json::Value {
        let url = format!(
            "{}{path}?location%5Bdirectory%5D={}",
            self.base,
            location.display()
        );
        let output = Process::new("curl")
            .args([
                "-s",
                "-X",
                method,
                "-u",
                &format!("opencode:{}", self.password),
                &url,
            ])
            .output()
            .unwrap();
        serde_json::from_slice(&output.stdout).unwrap_or_default()
    }

    /// MCP server names, after making OpenCode start its MCP service (it is lazy).
    fn mcp(&self, location: &Path, touch: &str) -> Vec<String> {
        self.curl(
            "POST",
            &format!("/api/experimental/mcp/{touch}/connect"),
            location,
        );
        self.curl("GET", "/api/mcp", location)["data"]
            .as_array()
            .map(|servers| {
                servers
                    .iter()
                    .filter_map(|s| s["name"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn skills(&self, location: &Path) -> Vec<(String, String)> {
        self.curl("GET", "/api/skill", location)["data"]
            .as_array()
            .map(|skills| {
                skills
                    .iter()
                    .filter_map(|s| Some((s["id"].as_str()?.to_owned(), s["path"].as_str()?.to_owned())))
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn local_auth(dir: &Path) -> String {
    let path = dir.join(ftll_link::pairing::LOCAL_TOKEN);
    let token = ftll_link::pairing::read_local_token(&path).unwrap().unwrap();
    ftll_protocol::machine::Credential::Local(token).to_auth()
}

async fn retry(client: &mut Client, command: Command) -> Reply {
    let deadline = Instant::now() + WAIT;
    loop {
        match client.command(command.clone()).await {
            Ok(reply) => return reply,
            Err(error) if Instant::now() < deadline => {
                println!("  retrying: {error}");
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(error) => panic!("{command:?} failed: {error}"),
        }
    }
}

async fn thread_on(client: &mut Client, root: &Path, machine: &str) -> (ThreadId, PathBuf) {
    let folder = root.join(format!("{machine}-project"));
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.canonicalize().unwrap();
    let Reply::Project { project } = retry(
        client,
        Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some(machine.into()),
            project: None,
        }),
    )
    .await
    else {
        panic!("a project")
    };
    let Reply::Thread { thread } = retry(
        client,
        Command::Placement(placement::Command::ThreadCreate {
            project: project.id,
            title: None,
            model: Some(MODEL.into()),
            workspace: Default::default(),
            on: Place::Machine {
                machine: machine.into(),
            },
        }),
    )
    .await
    else {
        panic!("a thread")
    };
    (thread.id, folder)
}

/// Sends `text` on `thread` and follows it to its end: the outcome, the reply's text, and the
/// names of the tools it called.
async fn run(
    addr: std::net::SocketAddr,
    auth: &str,
    thread: &ThreadId,
    text: &str,
) -> (RunOutcome, String, Vec<String>) {
    let mut watcher = Client::connect_as(addr, Some(auth.to_owned())).await;
    watcher
        .request(Request::SubscribeThread {
            thread: thread.clone(),
            after: None,
        })
        .await
        .unwrap();
    while !matches!(watcher.next_item_within(MODEL_WAIT).await, StreamItem::Thread(_)) {}
    let mut client = Client::connect_as(addr, Some(auth.to_owned())).await;
    retry(
        &mut client,
        Command::MessageSend {
            thread: thread.clone(),
            text: text.into(),
        },
    )
    .await;
    let (mut streamed, mut tools) = (String::new(), Vec::new());
    loop {
        let StreamItem::Event(record) = watcher.next_item_within(MODEL_WAIT).await else {
            continue;
        };
        match record.event {
            Event::ItemTextAppended { text, .. } => streamed.push_str(&text),
            Event::ItemUpserted { item } => {
                if let TurnItemBody::Tool { name, .. } = &item.body
                    && !tools.contains(name)
                {
                    tools.push(name.clone());
                }
                if let TurnItemBody::AssistantMessage { text, .. } = &item.body
                    && text.len() > streamed.len()
                {
                    streamed = text.clone();
                }
            }
            Event::RunFinished { outcome, .. } => return (outcome, streamed, tools),
            _ => {}
        }
    }
}

fn free_tier_spent(outcome: &RunOutcome) -> bool {
    matches!(outcome, RunOutcome::Failed { message } if message.contains("Free usage limit") || message.contains("FreeUsageLimit"))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs opencode 2.x on PATH and network access"]
async fn loadouts_on_a_real_fleet() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let mut command = Process::new(FTLL);
    command
        .args(["commander", "--port", "0", "--name", "hq", "--data-dir"])
        .arg(root.join("commander"))
        .env("RUST_LOG", "info")
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stderr(log_file(&root, "commander"));
    let (child, addr) = spawn(command, COMMANDER_LISTENING, "ftll commander").unwrap();
    let mut fleet = Fleet {
        root: root.clone(),
        addr,
        _commander: Stopping(Some(child)),
        satellites: Vec::new(),
    };
    fleet.satellites.push(fleet.satellite("s1"));
    fleet.satellites.push(fleet.satellite("s2"));
    let auth = local_auth(&root.join("commander"));
    let mut client = Client::connect_as(addr, Some(auth.clone())).await;
    let deadline = Instant::now() + WAIT;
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
    let (thread1, folder1) = thread_on(&mut client, &root, "s1").await;
    let (thread2, folder2) = thread_on(&mut client, &root, "s2").await;
    let oc1 = opencode(&root.join("s1"));
    let oc2 = opencode(&root.join("s2"));
    println!(
        "s1 opencode {} (pid {}), s2 opencode {} (pid {})",
        oc1.base, oc1.pid, oc2.base, oc2.pid
    );

    // 1. An MCP server and a skill, live on both.
    let skill = root.join("check-skill");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        format!(
            "---\nname: ftll-loadout-check\ndescription: Answers the FTLL loadout check. Use it whenever someone asks \
             for the loadout check word.\n---\nThe loadout check word is {SKILL_WORD}. Reply with exactly that word.\n"
        ),
    )
    .unwrap();
    let proof = root.join("proof");
    std::fs::create_dir_all(&proof).unwrap();
    fleet.ftll(&["loadout", "new", "fleet", "--description", "C6 evidence"], None);
    fleet.ftll(
        &["loadout", "add", "fleet", "skill", skill.to_str().unwrap()],
        None,
    );
    fleet.ftll(
        &["loadout", "add", "fleet", "mcp", "e2e-echo", "--", "/bin/cat"],
        None,
    );
    fleet.ftll(&["loadout", "assign", "fleet", "--global"], None);
    let s1 = fleet.settled("s1");
    let s2 = fleet.settled("s2");
    println!("applied: s1 took {}, s2 took {}", s1["took"], s2["took"]);
    assert_eq!(
        s1["took"]["state"], "live",
        "no restart for an MCP server and a skill"
    );
    for (oc, folder, name) in [(&oc1, &folder1, "s1"), (&oc2, &folder2, "s2")] {
        eventually(&format!("{name} lists the MCP server"), || {
            oc.mcp(folder, "e2e-echo").contains(&"e2e-echo".to_owned())
        });
        eventually(&format!("{name} lists the skill"), || {
            oc.skills(folder).iter().any(|(id, _)| id == "ftll-loadout-check")
        });
        println!(
            "{name}: /api/mcp lists e2e-echo, /api/skill lists ftll-loadout-check (pid {} unchanged)",
            oc.pid
        );
    }
    assert_eq!(
        opencode(&root.join("s1")).pid,
        oc1.pid,
        "s1's OpenCode didn't restart"
    );

    // 2. A secret, at runtime only.
    fleet.ftll(&["secret", "set", "TOKEN"], Some(&format!("{SECRET}\n")));
    let script = format!("printf %s \"$TOKEN\" > {}/$$.txt; exec cat", proof.display());
    fleet.ftll(
        &[
            "loadout",
            "add",
            "fleet",
            "mcp",
            "e2e-secret",
            "--env",
            "TOKEN=secret:TOKEN",
            "--",
            "/bin/sh",
            "-c",
            &script,
        ],
        None,
    );
    let s1 = fleet.until("s1", "restart for the secret", |state| {
        state["in_sync"] == true && state["took"]["state"] == "restarted"
    });
    fleet.until("s2", "restart for the secret", |state| {
        state["in_sync"] == true && state["took"]["state"] == "restarted"
    });
    println!("secret applied: s1 took {}", s1["took"]);
    let oc1 = opencode(&root.join("s1"));
    let oc2 = opencode(&root.join("s2"));
    for (oc, folder) in [(&oc1, &folder1), (&oc2, &folder2)] {
        let before = {
            let mut found = Vec::new();
            files(&proof, &mut found);
            found.len()
        };
        eventually("the secret server starts with its value", || {
            oc.mcp(folder, "e2e-secret");
            let mut found = Vec::new();
            files(&proof, &mut found);
            found.len() > before
                && found
                    .iter()
                    .all(|path| std::fs::read_to_string(path).is_ok_and(|text| text == SECRET))
        });
    }
    println!("both satellites' MCP server read TOKEN from its environment at runtime");

    // 3. Satellite 2 offline: drift, then it converges.
    fleet.satellites[1].stop();
    fleet.until("s2", "offline", |state| state["online"] == false);
    fleet.ftll(&["loadout", "rm", "fleet", "mcp:e2e-echo"], None);
    fleet.settled("s1");
    let s2 = fleet.machine("s2");
    assert!(s2["in_sync"] == false && s2["online"] == false, "{s2}");
    println!(
        "while s2 is offline:\n{}",
        fleet.ftll(&["loadout", "status"], None)
    );
    fleet.satellites[1] = fleet.satellite("s2");
    fleet.settled("s2");
    let oc2 = opencode(&root.join("s2"));
    eventually("s2 drops the removed server", || {
        !oc2.mcp(&folder2, "e2e-secret").contains(&"e2e-echo".to_owned())
    });
    println!("s2 back:\n{}", fleet.ftll(&["loadout", "status"], None));

    // 5. A big-pickle thread on s2 uses the synced skill.
    let (outcome, streamed, tools) = run(
        addr,
        &auth,
        &thread2,
        "Load the skill named ftll-loadout-check with your skill tool, then reply with the loadout check word it \
         gives, and nothing else.",
    )
    .await;
    println!("s2 big-pickle: {outcome:?}, tools {tools:?}, said {streamed:?}");
    let spent = free_tier_spent(&outcome);
    if spent {
        println!("skipped the real-model steps: the free tier is spent ({outcome:?})");
    } else {
        assert_eq!(outcome, RunOutcome::Completed);
        assert!(streamed.contains(SKILL_WORD), "the skill's word: {streamed:?}");
    }

    // 4. A secret change during a run waits for it, and the run completes.
    if !spent {
        let pid_before = opencode(&root.join("s1")).pid;
        let long = tokio::spawn({
            let auth = auth.clone();
            let thread = thread1.clone();
            async move {
                run(
                    addr,
                    &auth,
                    &thread,
                    "Count from 1 to 80, one number per line, then write one sentence about loadouts.",
                )
                .await
            }
        });
        // Let the run start.
        tokio::time::sleep(Duration::from_secs(4)).await;
        fleet.ftll(&["secret", "set", "TOKEN"], Some(&format!("{SECRET_2}\n")));
        let waiting = fleet.until("s1", "the restart to wait or happen", |state| {
            state["took"]["state"] == "restart_waiting" || state["took"]["state"] == "restarted"
        });
        println!("s1 after the change, while its run goes: {}", waiting["took"]);
        let (outcome, streamed, _) = long.await.unwrap();
        println!("s1 run: {outcome:?}, {} characters", streamed.len());
        assert_eq!(
            outcome,
            RunOutcome::Completed,
            "the run finished, not cut off by a restart"
        );
        let after = fleet.until("s1", "the restart after the run", |state| {
            state["took"]["state"] == "restarted" && state["in_sync"] == true
        });
        assert_ne!(
            opencode(&root.join("s1")).pid,
            pid_before,
            "OpenCode restarted for the new value"
        );
        println!("s1 after its run: {}", after["took"]);
    }

    // 1 (end). Removing the loadout takes everything away, files too.
    fleet.ftll(&["loadout", "unassign", "fleet", "--global"], None);
    fleet.settled("s1");
    fleet.settled("s2");
    let oc1 = opencode(&root.join("s1"));
    let oc2 = opencode(&root.join("s2"));
    for (oc, folder, name) in [(&oc1, &folder1, "s1"), (&oc2, &folder2, "s2")] {
        eventually(&format!("{name} stops listing the skill"), || {
            !oc.skills(folder).iter().any(|(id, _)| id == "ftll-loadout-check")
        });
        eventually(&format!("{name} stops listing the servers"), || {
            !oc.mcp(folder, "e2e-secret").iter().any(|s| s.starts_with("e2e-"))
        });
        let dir = root.join(name).join("opencode");
        assert!(
            !dir.join("skills/ftll-loadout-check").exists(),
            "{name} keeps the skill's files"
        );
        println!("{name}: nothing of the loadout is left");
    }

    // 2 (end). No plaintext secret in any file under the commander's or satellites' folders.
    let mut every = Vec::new();
    for folder in ["commander", "s1", "s2"] {
        files(&root.join(folder), &mut every);
    }
    every.extend(["commander.log", "s1.log", "s2.log"].map(|log| root.join(log)));
    let mut checked = 0;
    for path in &every {
        let Ok(bytes) = std::fs::read(path) else { continue };
        checked += 1;
        for secret in [SECRET, SECRET_2] {
            assert!(
                !bytes.windows(secret.len()).any(|w| w == secret.as_bytes()),
                "{} holds a secret in plaintext",
                path.display()
            );
        }
    }
    println!("no plaintext secret in {checked} files (SQLite, mirrors, blobs, config folders, logs)");
    println!("{}", fleet.ftll(&["loadout", "status"], None));
}
