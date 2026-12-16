//! Loadouts through a commander, in this process: two satellites on the scripted backend dial it
//! over loopback, and a client changes config with `config.*` commands.
//!
//! - A loadout assigned globally reaches both satellites' config folders; deleting it removes
//!   exactly the files it put there.
//! - A project's loadout reaches only the machine holding a checkout.
//! - A satellite that's offline while config changes shows drift, and converges when it's back.
//! - A secret reaches the satellite's backend in memory only: no plaintext in any file under
//!   either data folder.
//! - New secret values restart the backend only when no run is going; runs sent meanwhile wait.
//! - Changes are idempotent by request id, and an edit can't silently overwrite another.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ftll_commander::Commander;
use ftll_protocol::config::{
    self, Assignment, Expect, Item, Loadout, McpServer, Rev, Rule, Scope, SecretValue, Skill, SkillFile,
    Took, Transport,
};
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, ErrorCode, Project, Reply, RequestId, RpcError, Thread};
use ftll_satellite::loadout::Runs;
use ftll_satellite::uplink::Target;
use ftll_testkit::{Client, Daemon};
use tokio::task::{AbortHandle, JoinHandle};

const WAIT: Duration = Duration::from_secs(60);
const HEARTBEAT: Duration = Duration::from_millis(50);

async fn commander(dir: &Path) -> (Arc<Commander>, SocketAddr, JoinHandle<()>) {
    let commander = Commander::open_with(dir, "hq", None).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let serve = tokio::spawn({
        let commander = commander.clone();
        async move {
            let _ = commander.serve(listener).await;
        }
    });
    (commander, addr, serve)
}

fn local(commander: &Commander, addr: SocketAddr) -> Target {
    Target {
        addr: addr.to_string(),
        pin: None,
        auth: Some(commander.trust().local_credential()),
        iroh: None,
    }
}

async fn until<T>(what: &str, mut check: impl AsyncFnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(found) = check().await {
            return found;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn online(commander: &Commander, id: &str, status: MachineStatus) {
    until(&format!("{id} {status:?}"), async || {
        let machines = commander.read(|core| core.machines()).await;
        machines
            .iter()
            .any(|m| m.id.as_str() == id && m.status == status)
            .then_some(())
    })
    .await;
}

struct World {
    _root: tempfile::TempDir,
    root: PathBuf,
    commander: Arc<Commander>,
    addr: SocketAddr,
    app: Client,
    satellites: Vec<(Daemon, PathBuf, AbortHandle)>,
    _serve: JoinHandle<()>,
}

impl World {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        let (commander, addr, serve) = commander(&path.join("hq")).await;
        // Tests never touch a real keychain.
        commander
            .loadouts()
            .set_keychain(ftll_keychain::Keychain::file(&path.join("hq")));
        let mut satellites = Vec::new();
        for name in ["s1", "s2"] {
            let data = path.join(name);
            std::fs::create_dir_all(&data).unwrap();
            let mut daemon = Daemon::start(&data).await;
            let uplink = daemon.dial_commander(name, local(&commander, addr), HEARTBEAT);
            satellites.push((daemon, data, uplink));
        }
        online(&commander, "s1", MachineStatus::Online).await;
        online(&commander, "s2", MachineStatus::Online).await;
        let app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
        Self {
            _root: root,
            root: path,
            commander,
            addr,
            app,
            satellites,
            _serve: serve,
        }
    }

    fn data(&self, index: usize) -> &Path {
        &self.satellites[index].1
    }

    fn config_dir(&self, index: usize) -> PathBuf {
        self.data(index).join(ftll_satellite::loadout::FOLDER)
    }

    fn opencode_json(&self, index: usize) -> serde_json::Value {
        std::fs::read(self.config_dir(index).join("opencode.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    async fn config(&mut self, command: config::Command) -> Result<config::Reply, RpcError> {
        match self.app.command(Command::Config(command)).await? {
            Reply::Config(reply) => Ok(reply),
            other => panic!("expected a config reply, got {other:?}"),
        }
    }

    async fn config_as(&mut self, id: &str, command: config::Command) -> Result<config::Reply, RpcError> {
        match self
            .app
            .command_with(RequestId(id.into()), Command::Config(command), Default::default())
            .await?
        {
            Reply::Config(reply) => Ok(reply),
            other => panic!("expected a config reply, got {other:?}"),
        }
    }

    async fn put(&mut self, loadout: Loadout) -> Rev {
        match self
            .config(config::Command::LoadoutPut {
                loadout,
                expect: Expect::Any,
            })
            .await
        {
            Ok(config::Reply::Changed { rev, .. }) => rev,
            other => panic!("expected a change, got {other:?}"),
        }
    }

    async fn assign(&mut self, loadout: &str, scope: Scope) {
        let assignment = Assignment {
            loadout: loadout.into(),
            scope,
        };
        let reply = self.config(config::Command::Assign { assignment }).await;
        assert!(matches!(reply, Ok(config::Reply::Changed { .. })), "{reply:?}");
    }

    async fn status(&mut self) -> Vec<config::MachineState> {
        match self.config(config::Command::Status).await {
            Ok(config::Reply::Status { machines, .. }) => machines,
            other => panic!("expected a status, got {other:?}"),
        }
    }

    /// Waits until every online machine runs its bundle.
    async fn settled(&mut self, machines: &[&str]) {
        let commander = self.commander.clone();
        let addr = self.addr;
        let mut app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
        until("config to settle", async || {
            let Ok(Reply::Config(config::Reply::Status { machines: states, .. })) =
                app.command(Command::Config(config::Command::Status)).await
            else {
                return None;
            };
            machines
                .iter()
                .all(|name| {
                    states
                        .iter()
                        .any(|state| state.machine.as_str() == *name && state.in_sync)
                })
                .then_some(())
        })
        .await;
    }
}

fn mcp(name: &str, env: &[(&str, &str)]) -> Item {
    Item::Mcp(McpServer {
        name: name.into(),
        transport: Transport::Local {
            command: vec!["/bin/cat".into()],
            env: env.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(),
            cwd: None,
        },
        disabled: false,
        broker: Vec::new(),
    })
}

fn rule(name: &str, text: &str) -> Item {
    Item::Rule(Rule {
        name: name.into(),
        text: text.into(),
    })
}

fn skill(commander: &Commander, name: &str, body: &str) -> Item {
    let manifest = format!("---\nname: {name}\ndescription: A test skill.\n---\n{body}\n");
    let script = b"#!/bin/sh\necho hi\n";
    let blobs = commander.loadouts().blobs();
    Item::Skill(Skill {
        name: name.into(),
        description: Some("A test skill.".into()),
        files: vec![
            SkillFile {
                path: "SKILL.md".into(),
                blob: blobs.store(manifest.as_bytes()).unwrap(),
                size: manifest.len() as u64,
                executable: false,
            },
            SkillFile {
                path: "scripts/run.sh".into(),
                blob: blobs.store(script).unwrap(),
                size: script.len() as u64,
                executable: true,
            },
        ],
    })
}

async fn thread_on(app: &mut Client, project: &Project, machine: &str) -> Thread {
    let command = Command::Placement(placement::Command::ThreadCreate {
        project: project.id.clone(),
        title: None,
        model: None,
        workspace: Default::default(),
        on: Place::Machine {
            machine: machine.into(),
        },
    });
    match app.command(command).await {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("{other:?}"),
    }
}

fn loadout(name: &str, items: Vec<Item>) -> Loadout {
    Loadout {
        items,
        ..Loadout::new(name)
    }
}

#[tokio::test]
async fn the_first_push_creates_a_missing_config_folder() {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("hq")).await;
    let mut sat = Daemon::start(&super::prepared(root.path(), "sat")).await;
    // The applier normally creates this at startup. Remove it before any push can arrive.
    std::fs::remove_dir(sat.loadout.dir()).unwrap();
    sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    until("the first config push", async || sat.loadout.applied().await).await;
    assert!(sat.loadout.dir().join("opencode.json").is_file());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_loadout_reaches_every_satellite_and_leaves_exactly_its_files() {
    let mut world = World::new().await;
    // Someone else's file in the folder must survive everything below.
    std::fs::create_dir_all(world.config_dir(0).join("rules")).unwrap();
    std::fs::write(world.config_dir(0).join("rules/hand-made.md"), "mine").unwrap();
    let base = loadout(
        "base",
        vec![
            mcp("files", &[("MODE", "read")]),
            rule("style", "Be brief."),
            skill(&world.commander, "hello", "Reply with exactly: loadout-ok"),
        ],
    );
    world.put(base).await;
    world.assign("base", Scope::Global).await;
    world.settled(&["s1", "s2"]).await;
    for index in 0..2 {
        let config = world.opencode_json(index);
        assert_eq!(
            config["mcp"]["servers"]["files"]["command"],
            serde_json::json!(["/bin/cat"])
        );
        assert_eq!(config["mcp"]["servers"]["files"]["environment"]["MODE"], "read");
        let dir = world.config_dir(index);
        assert_eq!(
            config["skills"],
            serde_json::json!([dir.join("skills").display().to_string()])
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("rules/style.md")).unwrap(),
            "Be brief."
        );
        let manifest = std::fs::read_to_string(dir.join("skills/hello/SKILL.md")).unwrap();
        assert!(manifest.contains("loadout-ok"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("skills/hello/scripts/run.sh"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111, "the script stays executable");
        }
    }
    let states = world.status().await;
    assert!(
        states
            .iter()
            .all(|state| state.in_sync && state.took == Some(Took::Live)),
        "{states:?}"
    );

    // Deleting the loadout unassigns it and takes away exactly what it put there.
    let reply = world
        .config(config::Command::LoadoutDelete { name: "base".into() })
        .await;
    assert!(
        matches!(reply, Ok(config::Reply::Changed { changed: true, .. })),
        "{reply:?}"
    );
    world.settled(&["s1", "s2"]).await;
    for index in 0..2 {
        let dir = world.config_dir(index);
        assert!(!dir.join("skills/hello").exists());
        assert!(!dir.join("rules/style.md").exists());
        assert!(world.opencode_json(index)["mcp"].is_null());
    }
    assert_eq!(
        std::fs::read_to_string(world.config_dir(0).join("rules/hand-made.md")).unwrap(),
        "mine"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_projects_loadout_reaches_only_machines_with_a_checkout_and_closer_scopes_win() {
    let mut world = World::new().await;
    let folder = world.root.join("repo");
    std::fs::create_dir_all(&folder).unwrap();
    let project = match world
        .app
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some("s2".into()),
            project: None,
        }))
        .await
    {
        Ok(Reply::Project { project }) => project,
        other => panic!("expected a project, got {other:?}"),
    };
    world
        .put(loadout(
            "everyone",
            vec![rule("style", "global"), rule("tests", "global")],
        ))
        .await;
    world.put(loadout("team", vec![rule("style", "project")])).await;
    world.put(loadout("laptop", vec![rule("tests", "machine")])).await;
    world.assign("everyone", Scope::Global).await;
    world
        .assign(
            "team",
            Scope::Project {
                project: project.id.clone(),
            },
        )
        .await;
    world
        .assign("laptop", Scope::Machine { machine: "s2".into() })
        .await;
    world.settled(&["s1", "s2"]).await;
    let read = |world: &World, index: usize, name: &str| {
        std::fs::read_to_string(world.config_dir(index).join(format!("rules/{name}.md"))).unwrap()
    };
    assert_eq!(read(&world, 0, "style"), "global");
    assert_eq!(read(&world, 0, "tests"), "global");
    assert_eq!(read(&world, 1, "style"), "project");
    assert_eq!(read(&world, 1, "tests"), "machine");
    // The preview says the same, and why.
    let reply = world
        .config(config::Command::Resolve {
            machine: Some("s2".into()),
            project: None,
        })
        .await;
    let Ok(config::Reply::Effective { effective }) = reply else {
        panic!("expected an effective set, got {reply:?}");
    };
    let from: Vec<(String, String)> = effective
        .items
        .iter()
        .map(|resolved| (resolved.item.reference(), resolved.loadout.clone()))
        .collect();
    assert_eq!(
        from,
        [
            ("rule:style".to_owned(), "team".to_owned()),
            ("rule:tests".to_owned(), "laptop".to_owned())
        ]
    );
    assert_eq!(effective.overridden.len(), 2, "{:?}", effective.overridden);
    // An assignment to something the commander doesn't know is refused.
    let unknown = world
        .config(config::Command::Assign {
            assignment: Assignment {
                loadout: "team".into(),
                scope: Scope::Machine {
                    machine: "nowhere".into(),
                },
            },
        })
        .await;
    assert_eq!(unknown.unwrap_err().code, ErrorCode::NotFound);
    let _: &Project = &project;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_offline_satellite_drifts_and_converges_when_back() {
    let mut world = World::new().await;
    world.put(loadout("base", vec![rule("style", "one")])).await;
    world.assign("base", Scope::Global).await;
    world.settled(&["s1", "s2"]).await;

    world.satellites[1].2.abort();
    online(&world.commander, "s2", MachineStatus::Offline).await;
    world.put(loadout("base", vec![rule("style", "two")])).await;
    world.settled(&["s1"]).await;
    let states = world.status().await;
    let s2 = states
        .iter()
        .find(|state| state.machine.as_str() == "s2")
        .unwrap();
    assert!(!s2.online && !s2.in_sync, "{s2:?}");
    assert_ne!(s2.applied_hash.as_deref(), Some(s2.wanted_hash.as_str()));
    assert_eq!(
        std::fs::read_to_string(world.config_dir(1).join("rules/style.md")).unwrap(),
        "one",
        "an offline machine keeps running what it had"
    );

    let target = local(&world.commander, world.addr);
    let uplink = world.satellites[1].0.dial_commander("s2", target, HEARTBEAT);
    world.satellites[1].2 = uplink;
    world.settled(&["s1", "s2"]).await;
    assert_eq!(
        std::fs::read_to_string(world.config_dir(1).join("rules/style.md")).unwrap(),
        "two"
    );
}

/// Every file under `dir`, recursively.
fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn secrets_reach_the_backend_in_memory_and_no_file_holds_them() {
    let mut world = World::new().await;
    const VALUE: &str = "hunter2-very-secret-token-value";
    let reply = world
        .config(config::Command::SecretSet {
            name: "TOKEN".into(),
            value: SecretValue(VALUE.into()),
        })
        .await;
    assert!(
        matches!(reply, Ok(config::Reply::Changed { changed: true, .. })),
        "{reply:?}"
    );
    world
        .put(loadout(
            "tools",
            vec![mcp("github", &[("GITHUB_TOKEN", "secret:TOKEN")])],
        ))
        .await;
    world.assign("tools", Scope::Global).await;
    world.settled(&["s1", "s2"]).await;
    for index in 0..2 {
        let restarts = &world.satellites[index].0.restarts;
        assert_eq!(
            restarts.count.load(Ordering::SeqCst),
            1,
            "one restart to take the secret"
        );
        assert_eq!(
            restarts
                .secrets
                .lock()
                .unwrap()
                .get("FTLL_SECRET_TOKEN")
                .map(String::as_str),
            Some(VALUE)
        );
        let config = world.opencode_json(index);
        let server = &config["mcp"]["servers"]["github"];
        assert_eq!(server["environment"]["GITHUB_TOKEN"], "{env:FTLL_SECRET_TOKEN}");
        assert!(
            server.get("disabled").is_none(),
            "enabled once the backend has the value"
        );
    }
    let states = world.status().await;
    assert!(
        states.iter().all(|state| state.took == Some(Took::Restarted)),
        "{states:?}"
    );
    // The same value again changes nothing and restarts nothing.
    let again = world
        .config(config::Command::SecretSet {
            name: "TOKEN".into(),
            value: SecretValue(VALUE.into()),
        })
        .await;
    assert!(
        matches!(again, Ok(config::Reply::Changed { changed: false, .. })),
        "{again:?}"
    );
    // Listing names it, never its value.
    let listed = world.config(config::Command::SecretList).await.unwrap();
    let config::Reply::Secrets { secrets } = &listed else {
        panic!("{listed:?}");
    };
    assert_eq!(secrets[0].name, "TOKEN");
    assert_eq!(secrets[0].used_by, ["tools"]);
    assert!(!format!("{listed:?}").contains(VALUE));

    // A shared server has a machine, but can't claim a particular project's or worker's scope.
    for restrict_kind in [false, true] {
        let ftll_protocol::Reply::Secret(ftll_protocol::secret::Reply::Policy {
            revision: Some(expect),
            ..
        }) = world
            .app
            .command(Command::Secret(ftll_protocol::secret::Command::Policy {
                name: "TOKEN".into(),
            }))
            .await
            .unwrap()
        else {
            panic!("active loadout secret")
        };
        world
            .app
            .command(Command::Secret(ftll_protocol::secret::Command::SetScope {
                name: "TOKEN".into(),
                expect,
                scope: ftll_protocol::secret::Scope {
                    machines: vec!["s1".into()],
                    kinds: if restrict_kind {
                        vec!["worker".into()]
                    } else {
                        vec![]
                    },
                    ..Default::default()
                },
            }))
            .await
            .unwrap();
        world.settled(&["s1", "s2"]).await;
        for (index, (daemon, _, _)) in world.satellites.iter().enumerate() {
            let allowed = index == 0 && !restrict_kind;
            assert_eq!(
                daemon
                    .restarts
                    .secrets
                    .lock()
                    .unwrap()
                    .contains_key("FTLL_SECRET_TOKEN"),
                allowed
            );
            assert_eq!(
                world.opencode_json(index)["mcp"]["servers"]["github"]["disabled"] == true,
                !allowed
            );
        }
    }

    // No file under the commander's or either satellite's data folder holds the value: SQLite
    // databases and their journals, mirrors, blobs, the config folders.
    let mut every = Vec::new();
    files(&world.root, &mut every);
    assert!(every.iter().any(|path| path.ends_with("commander.sqlite")));
    for path in every {
        // A temporary file (a journal, a staging file) may go between listing and reading.
        let Ok(bytes) = std::fs::read(&path) else { continue };
        assert!(
            !bytes
                .windows(VALUE.len())
                .any(|window| window == VALUE.as_bytes()),
            "{} holds the secret in plaintext",
            path.display()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn new_secret_values_wait_for_idle_and_runs_sent_meanwhile_wait_too() {
    let mut world = World::new().await;
    world
        .put(loadout(
            "tools",
            vec![mcp("github", &[("TOKEN", "secret:TOKEN")])],
        ))
        .await;
    world.assign("tools", Scope::Global).await;
    world.settled(&["s1", "s2"]).await;
    // A run is going on s1.
    let folder = world.root.join("work");
    std::fs::create_dir_all(&folder).unwrap();
    let project = match world
        .app
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some("s1".into()),
            project: None,
        }))
        .await
    {
        Ok(Reply::Project { project }) => project,
        other => panic!("{other:?}"),
    };
    let busy: Thread = thread_on(&mut world.app, &project, "s1").await;
    let later: Thread = thread_on(&mut world.app, &project, "s1").await;
    let sent = world
        .app
        .command(Command::MessageSend {
            thread: busy.id.clone(),
            text: "hang".into(),
            attachments: Default::default(),
            delivery: Default::default(),
        })
        .await;
    let Ok(Reply::MessageSent { run, .. }) = sent else {
        panic!("{sent:?}");
    };
    let restarts = world.satellites[0].0.restarts.clone();
    let before = restarts.count.load(Ordering::SeqCst);

    let reply = world
        .config(config::Command::SecretSet {
            name: "TOKEN".into(),
            value: SecretValue("v1".into()),
        })
        .await;
    assert!(reply.is_ok(), "{reply:?}");
    let waiting = until("s1 to wait for its run", async || {
        let states = world.status().await;
        let s1 = states
            .iter()
            .find(|state| state.machine.as_str() == "s1")?
            .clone();
        matches!(s1.took, Some(Took::RestartWaiting { runs: 1 })).then_some(s1)
    })
    .await;
    assert!(waiting.in_sync, "the files are in place: {waiting:?}");
    assert_eq!(
        restarts.count.load(Ordering::SeqCst),
        before,
        "no restart mid-run"
    );
    // s2 had no run going: it restarted at once.
    world.settled(&["s2"]).await;

    // A message sent now waits for the restart instead of starting on the old backend.
    let mut other = Client::connect_as(world.addr, Some(world.commander.trust().local_credential())).await;
    let later_id = later.id.clone();
    let mut pending = tokio::spawn(async move {
        other
            .command(Command::MessageSend {
                thread: later_id,
                text: "say after".into(),
                attachments: Default::default(),
                delivery: Default::default(),
            })
            .await
    });
    // Held at the gate: no new run starts on s1 while the restart waits.
    let held = tokio::time::timeout(Duration::from_millis(300), &mut pending).await;
    assert!(
        held.is_err(),
        "a run started while a restart was waiting: {held:?}"
    );
    assert_eq!(world.satellites[0].0.orchestrator.running().await, 1);

    // The run ends: the restart happens, then the waiting message goes.
    let stopped = world
        .app
        .command(Command::RunInterrupt {
            thread: busy.id.clone(),
            run,
        })
        .await;
    assert!(stopped.is_ok(), "{stopped:?}");
    let sent = tokio::time::timeout(WAIT, &mut pending).await.unwrap().unwrap();
    assert!(matches!(sent, Ok(Reply::MessageSent { .. })), "{sent:?}");
    assert_eq!(restarts.count.load(Ordering::SeqCst), before + 1);
    until("s1 to report its restart", async || {
        let states = world.status().await;
        let s1 = states
            .iter()
            .find(|state| state.machine.as_str() == "s1")?
            .clone();
        (s1.took == Some(Took::Restarted)).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_run_once_per_request_and_edits_cannot_overwrite_each_other() {
    let mut world = World::new().await;
    let put = |text: &str, expect| config::Command::LoadoutPut {
        loadout: loadout("base", vec![rule("style", text)]),
        expect,
    };
    let first = world.config_as("put-1", put("one", Expect::New)).await.unwrap();
    let again = world.config_as("put-1", put("one", Expect::New)).await.unwrap();
    assert_eq!(first, again, "a resend answers with the first outcome");
    let config::Reply::Changed { rev, changed: true } = first else {
        panic!("{first:?}");
    };
    // The same intent under another id changes nothing.
    let same = world.config(put("one", Expect::Any)).await.unwrap();
    assert_eq!(same, config::Reply::Changed { rev, changed: false });
    // Creating it again is refused; so is an edit based on a revision that moved on.
    assert_eq!(
        world.config(put("two", Expect::New)).await.unwrap_err().code,
        ErrorCode::Conflict
    );
    let edited = world
        .config(put("two", Expect::At { revision: rev }))
        .await
        .unwrap();
    assert!(matches!(edited, config::Reply::Changed { changed: true, .. }));
    let stale = world.config(put("three", Expect::At { revision: rev })).await;
    assert_eq!(stale.unwrap_err().code, ErrorCode::Conflict);
    // Cycles and missing parents are refused at once.
    let mut child = loadout("child", vec![]);
    child.extends = vec!["base".into()];
    world.put(child).await;
    let mut base = loadout("base", vec![]);
    base.extends = vec!["child".into()];
    let cycle = world
        .config(config::Command::LoadoutPut {
            loadout: base,
            expect: Expect::Any,
        })
        .await;
    assert!(cycle.unwrap_err().message.contains("circle"));
    let deleted = world
        .config(config::Command::LoadoutDelete { name: "base".into() })
        .await;
    assert_eq!(deleted.unwrap_err().code, ErrorCode::Conflict, "child extends it");
    // A skill whose files aren't on the commander is refused.
    let missing = Item::Skill(Skill {
        name: "ghost".into(),
        description: None,
        files: vec![SkillFile {
            path: "SKILL.md".into(),
            blob: ftll_protocol::lane::BlobId::parse(&"0".repeat(64)).unwrap(),
            size: 1,
            executable: false,
        }],
    });
    let refused = world
        .config(config::Command::LoadoutPut {
            loadout: loadout("ghost", vec![missing]),
            expect: Expect::Any,
        })
        .await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::BadRequest);
    // Only a commander sends config.apply.
    let apply = world
        .config(config::Command::Apply {
            bundle: config::Bundle {
                rev: Rev(1),
                hash: "x".into(),
                items: vec![],
                secrets: Default::default(),
                force: false,
                settings: Default::default(),
            },
        })
        .await;
    assert_eq!(apply.unwrap_err().code, ErrorCode::BadRequest);
}

// Deadbolt

/// A stand-in `deadbolt` in `dir`: `state` beside it says `locked` or `unlocked`; it knows three
/// items, and `run` puts their values in the command's environment as the real one does.
#[cfg(unix)]
fn fake_deadbolt(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let program = dir.join("deadbolt");
    std::fs::write(
        &program,
        r#"#!/bin/sh
here=$(dirname "$0")
state=$(cat "$here/state" 2>/dev/null || echo unlocked)
value() {
  case "$1" in
    deadbolt://work/db/password) printf 'db-pass-value-31337' ;;
    deadbolt://work/api/token) printf 'api-token-value-27182' ;;
    deadbolt://AI/OpenAI/key) printf 'sk-openai-fake-value-16180' ;;
    *) return 1 ;;
  esac
}
case "$1" in
  status) echo "vault: $state"; [ "$state" = unlocked ] || exit 3 ;;
  read)
    [ "$state" = locked ] && { echo "error: locked" >&2; exit 3; }
    value "$2" || { echo "error: no item matches $2" >&2; exit 2; } ;;
  run)
    [ "$state" = locked ] && { echo "error: locked" >&2; exit 3; }
    shift
    while [ "$1" != "--" ]; do
      case "$1" in
        --env) shift; v=$(value "${1#*=}") || { echo "error: no item matches ${1#*=}" >&2; exit 2; }; export "${1%%=*}=$v" ;;
        --broker) export DEADBOLT_BROKER_URL=http://127.0.0.1:1 ;;
        --route) shift ;;
      esac
      shift
    done
    shift
    exec "$@" ;;
esac
"#,
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn deadbolt_references_resolve_on_each_satellite_and_never_reach_the_commander() {
    use ftll_protocol::config::Route;
    use ftll_satellite::loadout::deadbolt::Deadbolt;
    let mut world = World::new().await;
    let mut fakes = Vec::new();
    for (index, (daemon, ..)) in world.satellites.iter().enumerate() {
        let fake = fake_deadbolt(&world.root.join(format!("bin{index}")));
        daemon.loadout.use_deadbolt(Deadbolt::at(&fake));
        fakes.push(fake);
    }
    let proof = world.root.join("proof.txt");
    let db = Item::Mcp(McpServer {
        name: "db".into(),
        transport: Transport::Local {
            command: vec![
                "/bin/sh".into(),
                "-c".into(),
                format!("printf %s \"$DB_PASSWORD\" > {}", proof.display()),
            ],
            env: [
                ("DB_PASSWORD".to_owned(), "deadbolt://work/db/password".to_owned()),
                ("LOG".to_owned(), "info".to_owned()),
            ]
            .into(),
            cwd: None,
        },
        disabled: false,
        broker: Vec::new(),
    });
    let api = Item::Mcp(McpServer {
        name: "api".into(),
        transport: Transport::Local {
            command: vec!["/bin/cat".into()],
            env: Default::default(),
            cwd: None,
        },
        disabled: false,
        broker: vec![
            Route::parse(
                "openai=https://api.openai.com/v1,bearer=deadbolt://AI/OpenAI/key,env=OPENAI_API_KEY,base-env=OPENAI_BASE_URL",
            )
            .unwrap(),
        ],
    });
    let docs = Item::Mcp(McpServer {
        name: "docs".into(),
        transport: Transport::Remote {
            url: "https://docs.example/mcp".into(),
            headers: [(
                "Authorization".to_owned(),
                "Bearer {deadbolt://work/api/token}".to_owned(),
            )]
            .into(),
        },
        disabled: false,
        broker: Vec::new(),
    });
    world.put(loadout("vault", vec![db, api, docs])).await;
    world.assign("vault", Scope::Global).await;
    world.settled(&["s1", "s2"]).await;

    let config = world.opencode_json(0);
    let command: Vec<String> =
        serde_json::from_value(config["mcp"]["servers"]["db"]["command"].clone()).unwrap();
    assert_eq!(
        command[..5],
        [
            fakes[0].display().to_string(),
            "run".into(),
            "--env".into(),
            "DB_PASSWORD=deadbolt://work/db/password".into(),
            "--".into()
        ]
    );
    // Started as OpenCode would start it, the server gets the value in its environment.
    let status = std::process::Command::new(&command[0])
        .args(&command[1..])
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(std::fs::read_to_string(&proof).unwrap(), "db-pass-value-31337");
    std::fs::remove_file(&proof).unwrap();
    let api: Vec<String> =
        serde_json::from_value(config["mcp"]["servers"]["api"]["command"].clone()).unwrap();
    assert_eq!(api[1..4], ["run".to_owned(), "--broker".into(), "--route".into()]);
    // A remote server's header is OpenCode's to send: its value is in OpenCode's environment, in
    // memory, and the file names only the variable.
    let header = config["mcp"]["servers"]["docs"]["headers"]["Authorization"]
        .as_str()
        .unwrap()
        .to_owned();
    let variable = header
        .strip_prefix("Bearer {env:")
        .and_then(|rest| rest.strip_suffix('}'))
        .unwrap()
        .to_owned();
    assert_eq!(
        world.satellites[0]
            .0
            .restarts
            .secrets
            .lock()
            .unwrap()
            .get(&variable)
            .map(String::as_str),
        Some("api-token-value-27182")
    );
    let states = world.status().await;
    for state in &states {
        assert_eq!(
            state.deadbolt.as_deref(),
            Some("deadbolt unlocked, 3 references resolve"),
            "{state:?}"
        );
    }

    // A locked vault on s2 is a clear error there, not a hang or a silent skip; s1 is unaffected.
    std::fs::write(fakes[1].with_file_name("state"), "locked").unwrap();
    let reply = world.config(config::Command::Sync { machine: None }).await;
    assert!(reply.is_ok(), "{reply:?}");
    let s2 = until("s2 to report its locked vault", async || {
        let states = world.status().await;
        let s2 = states.into_iter().find(|state| state.machine.as_str() == "s2")?;
        s2.error.as_ref()?.contains("locked").then_some(s2)
    })
    .await;
    let error = s2.error.unwrap();
    assert!(
        error.contains("deadbolt unlock") && error.contains("DEADBOLT_PASSPHRASE"),
        "{error}"
    );
    assert!(
        world
            .status()
            .await
            .iter()
            .any(|state| state.machine.as_str() == "s1" && state.error.is_none())
    );

    // The commander never had a value: no file under any data folder holds one.
    let mut every = Vec::new();
    files(&world.root.join("hq"), &mut every);
    files(world.data(0), &mut every);
    files(world.data(1), &mut every);
    for path in every {
        // A temporary file (a journal, a staging file) may go between listing and reading.
        let Ok(bytes) = std::fs::read(&path) else { continue };
        for value in [
            "db-pass-value-31337",
            "api-token-value-27182",
            "sk-openai-fake-value-16180",
        ] {
            assert!(
                !bytes
                    .windows(value.len())
                    .any(|window| window == value.as_bytes()),
                "{} holds a deadbolt value",
                path.display()
            );
        }
    }
}

// MCP catalog

#[tokio::test(flavor = "multi_thread")]
async fn a_catalog_entry_reaches_every_loadout_that_references_it() {
    let mut world = World::new().await;
    let server = |log: &str| match mcp("github", &[("LOG", log)]) {
        Item::Mcp(server) => server,
        _ => unreachable!(),
    };
    let put = ftll_commander::loadout::mcp::put(
        &world.commander,
        RequestId("mcp-1".into()),
        server("a"),
        Expect::New,
    )
    .await;
    assert!(
        matches!(put, Ok(config::Reply::Changed { changed: true, .. })),
        "{put:?}"
    );
    world
        .put(loadout(
            "base",
            vec![ftll_commander::loadout::mcp::reference("github")],
        ))
        .await;
    world
        .put(loadout(
            "extra",
            vec![ftll_commander::loadout::mcp::reference("github")],
        ))
        .await;
    world.assign("base", Scope::Global).await;
    world.settled(&["s1", "s2"]).await;
    assert_eq!(
        world.opencode_json(0)["mcp"]["servers"]["github"]["environment"]["LOG"],
        "a"
    );

    // Changing the entry reaches every machine through the loadouts that reference it.
    let changed = world
        .config(config::Command::McpPut {
            server: server("b"),
            expect: Expect::Any,
        })
        .await;
    assert!(
        matches!(changed, Ok(config::Reply::Changed { changed: true, .. })),
        "{changed:?}"
    );
    world.settled(&["s1", "s2"]).await;
    for index in 0..2 {
        assert_eq!(
            world.opencode_json(index)["mcp"]["servers"]["github"]["environment"]["LOG"],
            "b"
        );
    }
    let listed = ftll_commander::loadout::mcp::list(&world.commander)
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].used_by, ["base", "extra"]);
    // An entry a loadout references can't go, and a loadout can't reference what isn't there.
    let delete = world
        .config(config::Command::McpDelete {
            name: "github".into(),
        })
        .await;
    assert_eq!(delete.unwrap_err().code, ErrorCode::Conflict);
    let dangling = world
        .config(config::Command::LoadoutPut {
            loadout: loadout("ghost", vec![ftll_commander::loadout::mcp::reference("nope")]),
            expect: Expect::Any,
        })
        .await;
    assert_eq!(dangling.unwrap_err().code, ErrorCode::BadRequest);
    // Satellites only ever see definitions.
    let resolved = world
        .config(config::Command::Resolve {
            machine: Some("s1".into()),
            project: None,
        })
        .await
        .unwrap();
    let config::Reply::Effective { effective } = resolved else {
        panic!()
    };
    assert!(matches!(&effective.items[0].item, Item::Mcp(server) if server.name == "github"));
}

// Settings and providers

async fn setting(
    world: &mut World,
    id: &str,
    key: &str,
    level: ftll_protocol::settings::Level,
    value: Option<serde_json::Value>,
    expect: Option<u64>,
) -> Result<ftll_protocol::settings::Values, RpcError> {
    use ftll_protocol::settings;
    let command = Command::Settings(settings::Command::Set {
        key: key.into(),
        level,
        value,
        expect,
    });
    match world
        .app
        .command_with(RequestId(id.into()), command, Default::default())
        .await?
    {
        Reply::Settings(settings::Reply::Values { values }) => Ok(values),
        other => panic!("expected settings, got {other:?}"),
    }
}

/// A setting changed on the commander reaches each machine's OpenCode config file (the one
/// `OPENCODE_CONFIG` names, which OpenCode reloads live) without restarting anything; a machine's
/// override reaches only that machine, and the satellite takes its own share (branch prefixes,
/// a project's included). Changes are idempotent, refused against an old revision, and MCP
/// servers are assigned and taken away through the settings' own loadouts. Providers are asked
/// of the machine the command names, through the commander.
#[tokio::test(flavor = "multi_thread")]
async fn settings_reach_each_machines_opencode_config_live_and_overrides_stay_where_they_are_set() {
    use ftll_protocol::provider;
    use ftll_protocol::settings::{self, Level};
    let mut world = World::new().await;
    let restarts = |world: &World| {
        world
            .satellites
            .iter()
            .map(|(daemon, ..)| daemon.restarts.count.load(Ordering::SeqCst))
            .sum::<usize>()
    };
    let values = setting(
        &mut world,
        "set-1",
        "models.default",
        Level::Global,
        Some("opencode/big-pickle".into()),
        Some(0),
    )
    .await
    .unwrap();
    assert_eq!(values.rev, 1);
    // A resend answers from the receipt; an edit against the old revision is refused.
    let again = setting(
        &mut world,
        "set-1",
        "models.default",
        Level::Global,
        Some("opencode/big-pickle".into()),
        Some(0),
    )
    .await
    .unwrap();
    assert_eq!(again, values);
    let stale = setting(
        &mut world,
        "set-2",
        "models.text",
        Level::Global,
        Some("opencode/x".into()),
        Some(0),
    )
    .await;
    assert_eq!(stale.unwrap_err().code, ErrorCode::Conflict);
    // Two edits made against the same revision at once: exactly one lands.
    let race = |id: &'static str, value: &'static str| {
        let commander = world.commander.clone();
        async move {
            ftll_commander::settings::command(
                &commander,
                RequestId(id.into()),
                settings::Command::Set {
                    key: "threads.settle_days".into(),
                    level: Level::Global,
                    value: Some(value.parse::<serde_json::Value>().unwrap()),
                    expect: Some(1),
                },
            )
            .await
        }
    };
    let (a, b) = tokio::join!(race("race-a", "3"), race("race-b", "9"));
    assert_eq!(
        [a.is_ok(), b.is_ok()].iter().filter(|ok| **ok).count(),
        1,
        "one wins, the other is told to read again: {a:?} {b:?}"
    );
    let lost = if a.is_ok() { b } else { a };
    assert_eq!(lost.unwrap_err().code, ErrorCode::Conflict);
    let refused = setting(
        &mut world,
        "set-3",
        "appearance.theme",
        Level::Global,
        Some("dark".into()),
        None,
    )
    .await;
    assert_eq!(
        refused.unwrap_err().code,
        ErrorCode::BadRequest,
        "a device's own setting"
    );
    let s1 = Level::Machine { machine: "s1".into() };
    setting(
        &mut world,
        "set-4",
        "providers.disabled",
        s1.clone(),
        Some(serde_json::json!(["acme"])),
        None,
    )
    .await
    .unwrap();
    setting(
        &mut world,
        "set-5",
        "git.branch_prefix",
        s1.clone(),
        Some("studio/".into()),
        None,
    )
    .await
    .unwrap();
    world.settled(&["s1", "s2"]).await;
    for index in 0..2 {
        assert_eq!(world.opencode_json(index)["model"], "opencode/big-pickle");
    }
    let deny = serde_json::json!([{"action": "provider.use", "resource": "acme", "effect": "deny"}]);
    assert_eq!(world.opencode_json(0)["policies"], deny);
    assert!(
        world.opencode_json(1).get("policies").is_none(),
        "s2 has no override"
    );
    assert_eq!(restarts(&world), 0, "settings never restart OpenCode");
    assert!(
        world
            .status()
            .await
            .iter()
            .all(|state| state.took == Some(Took::Live)),
        "OpenCode took them live"
    );
    let git = world.satellites[0].0.orchestrator.git.config();
    assert_eq!(git.prefix, "studio/");
    assert_eq!(world.satellites[1].0.orchestrator.git.config().prefix, "ftll/");

    // Taking the override away falls back, on that machine only.
    setting(&mut world, "set-6", "providers.disabled", s1.clone(), None, None)
        .await
        .unwrap();
    world.settled(&["s1", "s2"]).await;
    assert!(
        world
            .opencode_json(0)
            .get("policies")
            .is_none_or(|p| p == &serde_json::json!([]))
    );

    // Providers, asked of the machine named, with the commander's settings marked.
    setting(
        &mut world,
        "set-7",
        "providers.disabled",
        s1.clone(),
        Some(serde_json::json!(["acme"])),
        None,
    )
    .await
    .unwrap();
    world.settled(&["s1"]).await;
    let listed = world
        .app
        .command(Command::Provider(provider::Command::List {
            machine: Some("s1".into()),
        }))
        .await
        .unwrap();
    let Reply::Provider(provider::Reply::Catalog { catalog }) = listed else {
        panic!("expected a catalog, got {listed:?}");
    };
    assert_eq!(catalog.machine.as_str(), "s1");
    assert!(catalog.providers.iter().any(|p| p.id == "acme" && p.disabled));
    assert!(
        catalog
            .providers
            .iter()
            .any(|p| p.id == "opencode" && p.ready && !p.disabled)
    );

    // MCP servers: assigned everywhere through the settings' loadout, then taken away.
    let server = match mcp("github", &[("LOG", "a")]) {
        Item::Mcp(server) => server,
        _ => unreachable!(),
    };
    world
        .config(config::Command::McpPut {
            server,
            expect: Expect::New,
        })
        .await
        .unwrap();
    let assign = |on: bool| {
        Command::Settings(settings::Command::McpAssign {
            server: "github".into(),
            level: Level::Global,
            on,
        })
    };
    let assigned = world.app.command(assign(true)).await.unwrap();
    let Reply::Settings(settings::Reply::Assignments { assignments }) = assigned else {
        panic!("expected assignments, got {assigned:?}");
    };
    assert_eq!(assignments["github"], [Level::Global]);
    world.settled(&["s1", "s2"]).await;
    assert!(world.opencode_json(1)["mcp"]["servers"]["github"].is_object());
    world.app.command(assign(false)).await.unwrap();
    world.settled(&["s1", "s2"]).await;
    assert!(world.opencode_json(1)["mcp"]["servers"].get("github").is_none());
    let removed = world
        .config(config::Command::McpDelete {
            name: "github".into(),
        })
        .await;
    assert!(removed.is_ok(), "nothing references it now: {removed:?}");
}

/// O2: a new thread starts on the default in effect when it is made, from whichever level set it,
/// even when the default changed a moment before and the machine hasn't applied the new settings:
/// the commander pins it at creation. Project beats machine beats global.
#[tokio::test(flavor = "multi_thread")]
async fn a_thread_made_just_after_the_default_changes_starts_on_the_new_default() {
    use ftll_protocol::settings::Level;
    let mut world = World::new().await;
    let folder = world.root.join("first-use");
    std::fs::create_dir_all(&folder).unwrap();
    let project = match world
        .app
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some("s1".into()),
            project: None,
        }))
        .await
    {
        Ok(Reply::Project { project }) => project,
        other => panic!("{other:?}"),
    };
    let unset = thread_on(&mut world.app, &project, "s1").await;
    assert_eq!(unset.model, None, "no default: the machine's OpenCode picks");

    let model = |v: &str| Some(serde_json::Value::from(v));
    setting(
        &mut world,
        "g",
        "models.default",
        Level::Global,
        model("gateway/new"),
        None,
    )
    .await
    .unwrap();
    let global = thread_on(&mut world.app, &project, "s1").await;
    assert_eq!(
        global.model.as_deref(),
        Some("gateway/new"),
        "made at once, on the new default"
    );

    let machine = Level::Machine { machine: "s1".into() };
    setting(
        &mut world,
        "m",
        "models.default",
        machine,
        model("gateway/s1"),
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        thread_on(&mut world.app, &project, "s1").await.model.as_deref(),
        Some("gateway/s1"),
        "the machine's default beats the global one"
    );
    let level = Level::Project {
        project: project.id.clone(),
    };
    // A saved workspace overrides the device fallback, but leaves an
    // explicit checkout choice alone.
    use ftll_protocol::{WorkspaceChoice, settings};
    let defaults = Some(serde_json::json!({"worktree":true,"base":"release/next"}));
    assert!(settings::check_set(settings::PROJECT_WORKSPACE, &Level::Global, defaults.as_ref()).is_err());
    assert!(
        settings::check_set(
            settings::PROJECT_WORKSPACE,
            &level,
            Some(&serde_json::json!({"worktree":true,"base":"--help"}))
        )
        .is_err()
    );
    setting(
        &mut world,
        "workspace",
        settings::PROJECT_WORKSPACE,
        level.clone(),
        defaults,
        None,
    )
    .await
    .unwrap();
    for (choice, expected) in [
        (
            WorkspaceChoice::ProjectDefault { worktree: false },
            WorkspaceChoice::NewWorktree {
                base: Some("release/next".into()),
            },
        ),
        (WorkspaceChoice::Local, WorkspaceChoice::Local),
    ] {
        let create = Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: None,
            workspace: choice,
        };
        let resolved = ftll_commander::settings::thread_create(&world.commander, create, &"s1".into())
            .await
            .unwrap();
        assert!(matches!(resolved, Command::ThreadCreate { workspace, .. } if workspace == expected));
    }
    setting(
        &mut world,
        "p",
        "models.default",
        level,
        model("gateway/project"),
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        thread_on(&mut world.app, &project, "s1").await.model.as_deref(),
        Some("gateway/project"),
        "the project's default beats both"
    );
}
