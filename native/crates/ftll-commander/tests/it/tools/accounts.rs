//! Accounts through a commander, in this process (`docs/BYOK.md`): satellites on the scripted
//! backend, whose credential store behaves as OpenCode 2.4.6's does, dial it over loopback, and a
//! client adds, signs in, activates, limits and removes accounts with `account.*`.
//!
//! - A key added once reaches every machine; making another active, limiting one to a machine
//!   and removing one reach every machine; a sign-in on one machine reaches the other and leaves
//!   no local copy behind; a key the provider refuses is refused; nothing is ever queued. No
//!   file under either data folder, no log line and no reply holds a value.
//! - Two machines refreshing one login at once end on the same token set.
//! - A login handed up just before its machine dies is kept once and released after.
//! - A satellite its commander no longer takes forgets every account FTLL gave it.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use ftll_commander::Commander;
use ftll_protocol::credential::{self, Account, Applied, Kind, Scope, Secret, State, Value, Where};
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::provider::{self, SignInState};
use ftll_protocol::{Command, ErrorCode, MachineId, Reply, RequestId, RpcError};
use ftll_satellite::uplink::Target;
use ftll_testkit::{BAD_KEY, Client, Daemon};
use tokio::task::{AbortHandle, JoinHandle};

const WAIT: Duration = Duration::from_secs(60);
const HEARTBEAT: Duration = Duration::from_millis(50);

/// Every log line any test in this binary writes while one of these tests captures.
static LOGS: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static CAPTURE: AtomicBool = AtomicBool::new(false);

struct Capture;

impl std::io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if CAPTURE.load(Ordering::SeqCst) {
            LOGS.lock().unwrap().extend_from_slice(bytes);
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Starts capturing FTLL's log lines, at debug, from every thread.
fn capture_logs() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let subscriber = tracing_subscriber::fmt()
            .with_env_filter("ftll_commander=debug,ftll_satellite=debug,ftll_opencode=debug,ftll_link=debug")
            .with_writer(|| Capture)
            .with_ansi(false)
            .finish();
        let _ = tracing::subscriber::set_global_default(subscriber);
    });
    CAPTURE.store(true, Ordering::SeqCst);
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

fn local(commander: &Commander, addr: SocketAddr) -> Target {
    Target {
        addr: addr.to_string(),
        pin: None,
        auth: Some(commander.trust().local_credential()),
        iroh: None,
    }
}

struct World {
    _root: tempfile::TempDir,
    root: PathBuf,
    commander: Arc<Commander>,
    addr: SocketAddr,
    app: Client,
    satellites: Vec<(Daemon, AbortHandle)>,
    _serve: JoinHandle<()>,
}

impl World {
    async fn new(names: &[&str]) -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        let commander = Commander::open_with(&path.join("hq"), "hq", None).await.unwrap();
        // Tests never touch a real keychain.
        commander
            .loadouts()
            .set_keychain(ftll_keychain::Keychain::file(&path.join("hq")));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let serve = tokio::spawn({
            let commander = commander.clone();
            async move {
                let _ = commander.serve(listener).await;
            }
        });
        let mut satellites = Vec::new();
        for name in names {
            let data = path.join(name);
            std::fs::create_dir_all(&data).unwrap();
            let mut daemon = Daemon::start(&data).await;
            let uplink = daemon.dial_commander(name, local(&commander, addr), HEARTBEAT);
            satellites.push((daemon, uplink));
        }
        for name in names {
            let wanted = MachineId((*name).into());
            until(&format!("{name} online"), async || {
                let machines = commander.read(|core| core.machines()).await;
                machines
                    .iter()
                    .any(|m| m.id == wanted && m.status == MachineStatus::Online)
                    .then_some(())
            })
            .await;
        }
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

    fn backend(&self, index: usize) -> &ftll_testkit::Scripted {
        &self.satellites[index].0.backend
    }

    async fn account(&mut self, id: &str, command: credential::Command) -> Result<Reply, RpcError> {
        self.app
            .command_with(
                RequestId(id.into()),
                Command::Account(command),
                Default::default(),
            )
            .await
    }

    async fn list(&mut self) -> Vec<Account> {
        let id = format!("list-{}", ftll_store::now());
        match self.account(&id, credential::Command::List).await {
            Ok(Reply::Account(credential::Reply::Accounts { accounts })) => accounts,
            other => panic!("expected accounts, got {other:?}"),
        }
    }

    /// The FTLL copies on satellite `index`: (local id, provider, value, active).
    fn copies(&self, index: usize) -> Vec<(String, String, String, bool)> {
        self.backend(index)
            .credentials
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.id.starts_with(credential::MANAGED))
            .map(|c| {
                (
                    c.id.clone(),
                    c.integration.clone(),
                    c.value.expose().to_owned(),
                    c.active,
                )
            })
            .collect()
    }

    /// Waits until satellite `index` holds exactly `want` among its FTLL copies: (provider, a
    /// fragment of the value, active), in any order.
    async fn holds(&self, index: usize, want: &[(&str, &str, bool)]) {
        let what = format!("satellite {index} to hold {want:?}");
        let mut wanted: Vec<(String, bool)> = want.iter().map(|(_, f, a)| ((*f).to_owned(), *a)).collect();
        wanted.sort();
        until(&what, async || {
            let copies = self.copies(index);
            let mut have: Vec<(String, bool)> = copies
                .iter()
                .filter_map(|(_, integration, value, active)| {
                    want.iter()
                        .find(|(i, fragment, _)| i == integration && value.contains(fragment))
                        .map(|(_, fragment, _)| ((*fragment).to_owned(), *active))
                })
                .collect();
            have.sort();
            (have == wanted && copies.len() == want.len()).then_some(())
        })
        .await;
    }
}

fn added(reply: Result<Reply, RpcError>) -> Account {
    match reply {
        Ok(Reply::Account(credential::Reply::Account { account })) => *account,
        other => panic!("expected an account, got {other:?}"),
    }
}

fn add_key(integration: &str, label: &str, key: &str) -> credential::Command {
    credential::Command::AddKey {
        integration: integration.into(),
        label: label.into(),
        key: Secret::new(key),
        scope: Scope::All,
    }
}

fn sign_in_acme(label: Option<&str>) -> credential::Command {
    credential::Command::SignIn {
        integration: "acme".into(),
        method: "device".into(),
        machine: Some("s1".into()),
        answers: Default::default(),
        label: label.map(str::to_owned),
        scope: Scope::All,
        account: None,
    }
}

/// Signs in to the scripted "acme" on s1 for an account, through the commander.
async fn sign_in(world: &mut World, label: Option<&str>) {
    let started = world.account("sign-in", sign_in_acme(label)).await;
    let Ok(Reply::Provider(provider::Reply::SignIn { sign_in })) = started else {
        panic!("expected a sign-in, got {started:?}");
    };
    let state = world
        .app
        .command(Command::Provider(provider::Command::SignInWait {
            machine: Some("s1".into()),
            provider: "acme".into(),
            attempt: sign_in.attempt,
        }))
        .await;
    assert_eq!(
        state,
        Ok(Reply::Provider(provider::Reply::SignInState {
            state: SignInState::Complete
        }))
    );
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

/// Fails if any file under `root` holds any of `values`.
fn no_file_holds(root: &Path, values: &[&str]) {
    let mut every = Vec::new();
    files(root, &mut every);
    assert!(every.iter().any(|path| path.ends_with("commander.sqlite")));
    for path in every {
        // A temporary file (a journal, a staging file) may go between listing and reading.
        let Ok(bytes) = std::fs::read(&path) else { continue };
        for value in values {
            assert!(
                !bytes
                    .windows(value.len())
                    .any(|window| window == value.as_bytes()),
                "{} holds a credential value in plaintext",
                path.display()
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_given_once_reaches_every_machine_and_its_value_stays_out_of_every_record() {
    capture_logs();
    let mut world = World::new(&["s1", "s2"]).await;
    const WORK: &str = "sk-ant-k1-work-UNIQUEVALUE-0001";
    const HOME: &str = "sk-ant-k1-home-UNIQUEVALUE-0002";

    // A key added once is on both machines at once, active where it's the only one.
    let work = added(
        world
            .account("add-work", add_key("anthropic", "Work", WORK))
            .await,
    );
    assert_eq!((work.kind, work.version, work.active), (Kind::Key, 1, true));
    world.holds(0, &[("anthropic", WORK, true)]).await;
    world.holds(1, &[("anthropic", WORK, true)]).await;
    // A repeat of the request is its first answer, not a second account.
    let again = added(
        world
            .account("add-work", add_key("anthropic", "Work", WORK))
            .await,
    );
    assert_eq!(again.id, work.id);
    assert_eq!(world.list().await.len(), 1);

    // A key the provider refuses is refused and kept nowhere.
    let bad = format!("{BAD_KEY}-k1");
    let refused = world
        .account("add-bad", add_key("openai", "Typo", &bad))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::BadRequest);
    assert!(refused.message.contains("refused"), "{refused:?}");
    // Never queued: a command that would wait for a machine is refused.
    let queued = world
        .app
        .command_with(
            RequestId("add-queued".into()),
            Command::Account(add_key("anthropic", "Later", "sk-ant-k1-queued-UNIQUEVALUE-0003")),
            ftll_protocol::Delivery::WhenOnline { ttl: 60_000 },
        )
        .await
        .unwrap_err();
    assert_eq!(queued.code, ErrorCode::BadRequest);
    assert_eq!(world.list().await.len(), 1);

    // A second account; making it active everywhere moves the flag on both machines, and a
    // machine's own choice stands over that.
    let home = added(
        world
            .account("add-home", add_key("anthropic", "Home", HOME))
            .await,
    );
    assert!(!home.active, "the first account stays the one in use");
    world
        .holds(0, &[("anthropic", WORK, true), ("anthropic", HOME, false)])
        .await;
    world
        .account(
            "home-everywhere",
            credential::Command::Activate {
                id: home.id.clone(),
                on: Where::Everywhere,
            },
        )
        .await
        .unwrap();
    world
        .account(
            "work-on-s2",
            credential::Command::Activate {
                id: work.id.clone(),
                on: Where::Machine { machine: "s2".into() },
            },
        )
        .await
        .unwrap();
    world
        .holds(0, &[("anthropic", WORK, false), ("anthropic", HOME, true)])
        .await;
    world
        .holds(1, &[("anthropic", WORK, true), ("anthropic", HOME, false)])
        .await;
    assert!(world.list().await.iter().any(|a| a.id == home.id && a.active));
    until("both copies applied", async || {
        let listed = world.list().await;
        listed
            .iter()
            .all(|a| a.machines.len() == 2 && a.machines.iter().all(|m| m.applied == Applied::Applied))
            .then_some(())
    })
    .await;

    // Limited to s1, Work leaves s2, where Home is the one left.
    world
        .account(
            "work-s1",
            credential::Command::SetMachines {
                id: work.id.clone(),
                scope: Scope::Machines {
                    machines: vec!["s1".into()],
                },
            },
        )
        .await
        .unwrap();
    world.holds(1, &[("anthropic", HOME, true)]).await;
    world
        .holds(0, &[("anthropic", WORK, false), ("anthropic", HOME, true)])
        .await;

    // A sign-in on s1 reaches s2, and s1 keeps no local copy of its own.
    sign_in(&mut world, Some("Acme team")).await;
    world
        .holds(1, &[("anthropic", HOME, true), ("acme", "rt-acme-1", true)])
        .await;
    world
        .holds(
            0,
            &[
                ("anthropic", WORK, false),
                ("anthropic", HOME, true),
                ("acme", "rt-acme-1", true),
            ],
        )
        .await;
    until("s1's own copy released", async || {
        (!world
            .backend(0)
            .credential_ids()
            .contains(&"cred_acme".to_owned()))
        .then_some(())
    })
    .await;
    let acme = world
        .list()
        .await
        .into_iter()
        .find(|a| a.integration == "acme")
        .unwrap();
    assert_eq!(
        (acme.kind, acme.label.as_str(), acme.origin.as_ref()),
        (Kind::Oauth, "Acme team", Some(&"s1".into()))
    );

    // Removing an account removes it everywhere.
    let removed = world
        .account("remove-home", credential::Command::Remove { id: home.id.clone() })
        .await;
    assert_eq!(removed, Ok(Reply::Accepted));
    world.holds(1, &[("acme", "rt-acme-1", true)]).await;
    world
        .holds(0, &[("anthropic", WORK, true), ("acme", "rt-acme-1", true)])
        .await;

    // No value anywhere it shouldn't be: replies, every file of the commander and both
    // satellites (SQLite databases and journals, mirrors, config folders), and the log.
    let listed = world.list().await;
    let shown = format!("{listed:?} {}", serde_json::to_string(&listed).unwrap());
    let values = [WORK, HOME, "rt-acme-1", "at-acme-1"];
    for value in values {
        assert!(!shown.contains(value), "a listing shows a value");
    }
    no_file_holds(&world.root, &values);
    let logs = String::from_utf8_lossy(&LOGS.lock().unwrap()).into_owned();
    assert!(logs.contains("account applied"), "the log was captured");
    for value in values {
        assert!(!logs.contains(value), "a log line holds a value");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_machines_refreshing_one_login_at_once_end_on_the_same_token_set() {
    let mut world = World::new(&["s1", "s2"]).await;
    // A subscription login, signed in on s1 and given to s2.
    sign_in(&mut world, None).await;
    world.holds(0, &[("acme", "rt-acme-1", true)]).await;
    world.holds(1, &[("acme", "rt-acme-1", true)]).await;

    // Both machines' OpenCode refresh it at the same moment, each to its own token set, and
    // both send theirs up against version 1.
    let token = |n: &str| {
        let json = serde_json::json!({
            "type": "oauth", "methodID": "device", "refresh": format!("rt-{n}"), "access": format!("at-{n}"), "expires": 2
        });
        Value(Secret::new(json.to_string()))
    };
    for (index, n) in [(0, "s1-fresh"), (1, "s2-fresh")] {
        let (id, ..) = world.copies(index).remove(0);
        world.backend(index).refresh(&id, token(n));
    }
    let (sent1, sent2) = tokio::join!(
        world.satellites[0].0.credentials.scan(),
        world.satellites[1].0.credentials.scan()
    );
    assert_eq!((sent1, sent2), (1, 1));
    // One refresh won, version 2; both machines end on its token set.
    let account = until("version 2", async || {
        world.list().await.into_iter().find(|a| a.version == 2)
    })
    .await;
    assert_eq!(account.state, State::Ok);
    let settled = until("both machines on one token set", async || {
        let (one, two) = (world.copies(0), world.copies(1));
        (one.len() == 1 && two.len() == 1 && one[0].2 == two[0].2).then(|| one[0].2.clone())
    })
    .await;
    assert!(settled.contains("rt-s1-fresh") || settled.contains("rt-s2-fresh"));
    // Settled: another scan on either machine sends nothing.
    assert_eq!(world.satellites[0].0.credentials.scan().await, 0);
    assert_eq!(world.satellites[1].0.credentials.scan().await, 0);
    assert_eq!(world.list().await[0].version, 2);

    // OpenCode says the login is broken on both: the account needs a person, and the Inbox has
    // one alert for it.
    for index in 0..2 {
        let (id, ..) = world.copies(index).remove(0);
        world
            .backend(index)
            .broken
            .lock()
            .unwrap()
            .insert(id, "refresh refused".into());
        world.satellites[index].0.credentials.scan().await;
    }
    let needs = until("needs sign-in", async || {
        world
            .list()
            .await
            .into_iter()
            .find(|a| matches!(a.state, State::NeedsSignIn { .. }))
    })
    .await;
    let alerts = world
        .commander
        .read(ftll_commander::credentials::alerts)
        .await
        .unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].account, needs.id);
    assert!(alerts[0].title.starts_with("Sign in to"), "{alerts:?}");
    // It waits in the Inbox, the decision queue, and counts toward what waits on the user, until
    // dismissed there.
    let queued = |world: &World| {
        let commander = world.commander.clone();
        async move {
            commander
                .read(|core| ftll_commander::queue::snapshot(core, ftll_store::now()))
                .await
                .unwrap()
                .0
        }
    };
    let queue = queued(&world).await;
    let entry = queue
        .entries
        .iter()
        .find(|e| e.key == alerts[0].key)
        .expect("the account's alert is in the Inbox");
    assert_eq!(entry.kind, ftll_protocol::queue::Kind::Alert);
    assert!(entry.title.starts_with("Sign in to") && entry.detail.contains("refresh refused"));
    assert!(queue.total >= 1);
    world
        .app
        .command(Command::Queue(ftll_protocol::queue::Command::Answer {
            entry: alerts[0].key.clone(),
            answer: ftll_protocol::queue::Answer::Dismiss,
        }))
        .await
        .unwrap();
    assert!(
        !queued(&world)
            .await
            .entries
            .iter()
            .any(|e| e.key == alerts[0].key),
        "dismissed"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_handed_up_before_its_machine_dies_is_kept_once_and_released_after() {
    let mut world = World::new(&["s1", "s2"]).await;
    // A login of s1's own, as `opencode auth login` would leave it.
    let json = serde_json::json!({
        "type": "oauth", "methodID": "chatgpt", "refresh": "rt-local-1", "access": "at-local-1", "expires": 3
    });
    world
        .backend(0)
        .credentials
        .lock()
        .unwrap()
        .push(ftll_backend::StoredCredential {
            id: "cred_local".into(),
            integration: "openai".into(),
            label: "ChatGPT".into(),
            active: true,
            value: Value(Secret::new(json.to_string())),
        });
    // s1 can't delete anything: in effect it dies between handing the login up and removing its
    // own copy.
    world.backend(0).refuse_deletes.store(true, Ordering::SeqCst);
    let listed = world
        .account("local", credential::Command::Local { machine: "s1".into() })
        .await;
    let Ok(Reply::Account(credential::Reply::Local { credentials, .. })) = listed else {
        panic!("{listed:?}");
    };
    assert_eq!((credentials.len(), credentials[0].kind), (1, Kind::Oauth));
    let import = |id: &str| credential::Command::Import {
        machine: "s1".into(),
        credentials: vec![id.into()],
        scope: Scope::All,
    };
    let imported = world.account("import", import("cred_local")).await;
    let Ok(Reply::Account(credential::Reply::Accounts { accounts })) = imported else {
        panic!("{imported:?}");
    };
    assert_eq!(accounts.len(), 1);
    world.holds(1, &[("openai", "rt-local-1", true)]).await;
    // The satellite dies; its OpenCode store survives, its memory doesn't.
    world.satellites[0].1.abort();
    {
        let (daemon, _) = &mut world.satellites[0];
        daemon.credentials = ftll_satellite::credentials::Credentials::new(
            "s1".into(),
            daemon.orchestrator.clone(),
            Some(daemon.loadout.clone()),
            daemon.uplink.clone(),
            daemon.orchestrator.logins.clone(),
        );
    }
    assert!(
        world
            .backend(0)
            .credential_ids()
            .contains(&"cred_local".to_owned()),
        "the login isn't lost"
    );
    world.backend(0).refuse_deletes.store(false, Ordering::SeqCst);
    let target = local(&world.commander, world.addr);
    {
        let (daemon, uplink) = &mut world.satellites[0];
        *uplink = daemon.dial_commander("s1", target, HEARTBEAT);
    }
    // Back, it takes the vault's copy and then removes its own.
    world.holds(0, &[("openai", "rt-local-1", true)]).await;
    until("s1's own copy released", async || {
        (!world
            .backend(0)
            .credential_ids()
            .contains(&"cred_local".to_owned()))
        .then_some(())
    })
    .await;
    // The same login handed up again (a retry from before the crash) is the same account.
    assert_eq!(world.list().await.len(), 1, "kept once");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_satellite_its_commander_no_longer_takes_forgets_every_account() {
    let mut world = World::new(&["s1"]).await;
    world
        .account(
            "add",
            add_key("anthropic", "Work", "sk-ant-k1-revoke-UNIQUEVALUE-0004"),
        )
        .await
        .unwrap();
    world.holds(0, &[("anthropic", "revoke-UNIQUEVALUE", true)]).await;
    world
        .backend(0)
        .credentials
        .lock()
        .unwrap()
        .push(ftll_backend::StoredCredential {
            id: "cred_theirs".into(),
            integration: "openai".into(),
            label: "Not FTLL's".into(),
            active: true,
            value: Value::key("sk-theirs"),
        });
    // Its credential is no longer good (as after `device.revoke`): the commander refuses it.
    world.satellites[0].1.abort();
    let target = Target {
        auth: Some("token:revoked-device-token".into()),
        ..local(&world.commander, world.addr)
    };
    {
        let (daemon, uplink) = &mut world.satellites[0];
        *uplink = daemon.dial_commander("s1", target, HEARTBEAT);
    }
    until("every FTLL copy gone", async || {
        world.copies(0).is_empty().then_some(())
    })
    .await;
    assert_eq!(
        world.backend(0).credential_ids(),
        ["cred_theirs"],
        "what isn't FTLL's stays"
    );
}

/// S5: a run that fails on a refused key says so in the account's words, not the provider's;
/// once OpenCode says the login is broken, with its reason. Each run marks its account used,
/// which the machine reports with its next scan.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_failing_on_its_login_names_the_account_and_every_run_marks_it_used() {
    use ftll_protocol::{ThreadId, TurnItemBody};
    let mut world = World::new(&["s1"]).await;
    let work = added(
        world
            .account("add", add_key("openai", "Work", "sk-openai-s5-UNIQUEVALUE-0005"))
            .await,
    );
    world.holds(0, &[("openai", "s5-UNIQUEVALUE", true)]).await;
    assert_eq!(work.last_used_at, None);

    let (orchestrator, credentials) = {
        let daemon = &world.satellites[0].0;
        (daemon.orchestrator.clone(), daemon.credentials.clone())
    };
    let mut client = Client::connect(world.satellites[0].0.addr).await;
    let folder = world.root.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
        })
        .await
    else {
        panic!("a project")
    };
    let Ok(Reply::Thread { thread }) = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: Some("openai/gpt-5".into()),
            workspace: Default::default(),
        })
        .await
    else {
        panic!("a thread")
    };
    // The error items of `thread`'s run number `runs`, once it has ended.
    let errors_after = async |client: &mut Client, thread: &ThreadId, runs: usize| -> Vec<String> {
        client
            .command(Command::MessageSend {
                thread: thread.clone(),
                text: "refused login".into(),
                attachments: Vec::new(),
                delivery: Default::default(),
            })
            .await
            .unwrap();
        until("the run to fail", async || {
            let id = thread.clone();
            let snapshot = orchestrator
                .read(move |store| store.thread_snapshot(&id))
                .await
                .unwrap()
                .unwrap();
            (snapshot.runs.len() == runs && snapshot.runs.iter().all(|r| r.ended_at.is_some())).then(|| {
                snapshot
                    .items
                    .iter()
                    .filter_map(|item| match &item.body {
                        TurnItemBody::Error { message } => Some(message.clone()),
                        _ => None,
                    })
                    .collect()
            })
        })
        .await
    };

    let errors = errors_after(&mut client, &thread.id, 1).await;
    assert_eq!(
        errors,
        ["OpenAI refused the key Work. Replace it in Accounts."],
        "the account's words, not {:?}",
        ftll_testkit::REFUSED_LOGIN
    );
    // The scan reports the use; the commander shows it.
    credentials.scan().await;
    let used = world.list().await[0].last_used_at;
    assert!(used.is_some(), "a run on it marks it used");

    // OpenCode says the login is broken: the next failure gives its reason.
    let local = world.copies(0)[0].0.clone();
    world
        .backend(0)
        .broken
        .lock()
        .unwrap()
        .insert(local, "the key was revoked".into());
    credentials.scan().await;
    let errors = errors_after(&mut client, &thread.id, 2).await;
    assert_eq!(
        errors.last().map(String::as_str),
        Some("OpenAI refused the key Work (the key was revoked). Replace it in Accounts.")
    );
}

#[tokio::test]
async fn usage_belongs_to_each_installed_login_and_never_switches_accounts() {
    use credential::{Meter, Usage, Window};
    let mut world = World::new(&["s1"]).await;
    let work = added(
        world
            .account("work", add_key("acme", "Work", "work-test-key"))
            .await,
    );
    let home = added(
        world
            .account("home", add_key("acme", "Personal", "home-test-key"))
            .await,
    );
    until("both accounts applied", async || {
        let list = world.list().await;
        (list.len() == 2
            && list
                .iter()
                .all(|a| a.machines.iter().any(|m| m.applied == Applied::Applied)))
        .then_some(())
    })
    .await;
    let meter = Meter {
        window: Window::Requests,
        reading: credential::Reading::Allowance {
            percent: 100,
            limited: true,
        },
        resets_at: Some(123456),
    };
    world
        .backend(0)
        .allowances
        .lock()
        .unwrap()
        .insert(work.id.local(work.version), vec![meter.clone()]);
    // OpenCode is still checking the logins. The first usage request must reach
    // the provider before that scan finishes, even on a cold launch.
    let pause = Arc::new(tokio::sync::Barrier::new(2));
    *world.backend(0).pause_problems.lock().unwrap() = Some(pause.clone());
    let credentials = world.satellites[0].0.credentials.clone();
    let scan = tokio::spawn(async move { credentials.scan().await });
    let reports = tokio::time::timeout(WAIT, async {
        pause.wait().await;
        let reply = world.account("read-usage", credential::Command::Usage).await;
        pause.wait().await;
        scan.await.unwrap();
        reply.unwrap()
    })
    .await
    .expect("usage while the login scan is paused");
    assert_eq!(
        reports,
        Reply::Account(credential::Reply::Usage {
            reports: vec![Usage {
                id: work.id.clone(),
                version: work.version,
                meters: vec![meter]
            }]
        })
    );
    let list = world.list().await;
    assert!(list.iter().any(|a| a.id == work.id && a.active));
    assert!(list.iter().any(|a| a.id == home.id && !a.active));
    world
        .holds(
            0,
            &[("acme", "work-test-key", true), ("acme", "home-test-key", false)],
        )
        .await;
}
