//! Loadouts through a commander, in this process: two satellites on the scripted backend dial it
//! over loopback, and a client changes config with `config.*` commands.
//!
//! - A secret reaches the satellite's backend in memory only: no plaintext in any file under
//!   either data folder.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ftll_commander::Commander;
use ftll_protocol::config::{
    self, Assignment, Expect, Item, Loadout, McpServer, Rev, Scope, SecretValue, Took, Transport,
};
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::{Command, Reply, RpcError};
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

fn loadout(name: &str, items: Vec<Item>) -> Loadout {
    Loadout {
        items,
        ..Loadout::new(name)
    }
}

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
