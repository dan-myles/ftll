//! Pairing, scopes, approval and revocation with every piece a separate process: `ftll commander`,
//! `ftll pair`, `ftll join`, `ftll devices` and `ftll satellite`, each on its own data folder, with
//! TLS on loopback standing in for the LAN. The keychain is the file store (`FTLL_KEYCHAIN=file`),
//! so a test never touches a real one, and the token can be read back to check what crossed the
//! wire. Links are TCP and TLS here (`ftll pair --transport tcp`); `tests/iroh.rs` pairs over iroh.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Child, Command as Process, Output, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use ftll_keychain::Keychain;
use ftll_link::pairing::{Fingerprint, Joined, PairingLink};
use ftll_link::tls::{Pin, TlsDialer};
use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Dialer, Link, LinkConfig, LinkError};
use ftll_protocol::link::{RefusalCode, Role};
use ftll_protocol::machine::{self, Credential, MachineStatus};
use ftll_protocol::{Command, ErrorCode, Reply, Request};
use ftll_testkit::fleet::{KEYCHAIN, Launcher, Satellite};
use ftll_testkit::{Client, Fleet};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);

/// `ftll args…` with the file keychain, to completion.
fn ftll(args: &[&str]) -> Output {
    Process::new(FTLL)
        .args(args)
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .env("RUST_LOG", "warn")
        .stdin(Stdio::null())
        .output()
        .expect("ftll runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

struct Trial {
    root: tempfile::TempDir,
    fleet: Fleet,
}

impl Trial {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let fleet = Fleet::with_commander(FTLL, root.path()).unwrap();
        Self { root, fleet }
    }

    fn addr(&self) -> SocketAddr {
        self.fleet.commander().addr
    }

    fn dir(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// `ftll <command> --port P --data-dir <commander> args…` on the commander's machine.
    fn local(&self, command: &str, args: &[&str]) -> Output {
        let port = self.addr().port().to_string();
        let data = self.fleet.commander().data_dir.display().to_string();
        let mut all = vec![command, "--port", &port, "--data-dir", &data];
        all.extend_from_slice(args);
        ftll(&all)
    }

    /// A TCP pairing link from `ftll pair --transport tcp args…`: these tests hold the TCP and
    /// TLS path to its word; `tests/iroh.rs` covers iroh, the default.
    fn pair(&self, args: &[&str]) -> PairingLink {
        let mut all = vec!["--transport", "tcp"];
        all.extend_from_slice(args);
        let output = self.local("pair", &all);
        assert!(
            output.status.success(),
            "ftll pair failed: {}",
            text(&output.stderr)
        );
        let stdout = text(&output.stdout);
        let line = stdout
            .lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix("ftll://")
                    .map(|rest| format!("ftll://{rest}"))
            })
            .unwrap_or_else(|| panic!("no link in:\n{stdout}"));
        line.parse().unwrap()
    }

    /// `ftll join <link> --name N --data-dir <root>/N args…`.
    fn join(&self, link: &str, name: &str, args: &[&str]) -> Output {
        let dir = self.dir(name).display().to_string();
        let mut all = vec!["join", link, "--name", name, "--data-dir", &dir];
        all.extend_from_slice(args);
        ftll(&all)
    }

    async fn paired_client(&self, name: &str, scopes: &str) -> Client {
        let link = self.pair(&["--role", "client", "--scopes", scopes]);
        let joined = self.join(&link.to_string(), name, &["--role", "client"]);
        assert!(joined.status.success(), "{}", text(&joined.stderr));

        let stream = TlsDialer::new(
            TcpDialer::new(self.addr().to_string()),
            Pin::Exact(link.fingerprint),
        )
        .dial()
        .await
        .unwrap();
        let mut config = ftll_testkit::client_config();
        config.auth = Some(Credential::Token(self.token(name)).to_auth());
        Client::over(stream, config).await.unwrap()
    }

    /// The token `name` joined with, from its file keychain.
    fn token(&self, name: &str) -> String {
        let dir = self.dir(name);
        let joined = Joined::load(&dir).unwrap().expect("joined");
        Keychain::file(&dir)
            .get(&joined.account())
            .unwrap()
            .expect("a token")
    }

    /// `ftll satellite --name N --data-dir <root>/N`, with no `--commander`: it dials the one it
    /// joined.
    fn satellite(&self, name: &str) -> Satellite {
        Satellite::launch(&Launcher::Ftll(FTLL.into()), &self.dir(name), name, 0, None).unwrap()
    }

    async fn machine(&self, name: &str, status: MachineStatus) -> Duration {
        let started = Instant::now();
        let mut client = self.fleet.commander().client().await;
        loop {
            let Ok(Reply::Machines { machines }) =
                client.command(Command::Machine(machine::Command::List)).await
            else {
                panic!("the construct lists machines")
            };
            if machines
                .iter()
                .any(|m| m.id.as_str() == name && m.status == status)
            {
                return started.elapsed();
            }
            assert!(
                started.elapsed() < WAIT,
                "{name} never went {status:?}: {machines:?}"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

/// Dials the commander with TLS pinned to `fingerprint`, as `role` presenting `credential`.
async fn dial(
    addr: SocketAddr,
    fingerprint: Fingerprint,
    role: Role,
    credential: Credential,
) -> Result<(Link, ftll_link::Incoming), LinkError> {
    let stream = TlsDialer::new(TcpDialer::new(addr.to_string()), Pin::Exact(fingerprint))
        .dial()
        .await
        .map_err(|error| LinkError::closed(error.to_string()))?;
    let mut config = LinkConfig::new(role, "probe");
    config.auth = Some(credential.to_auth());
    Link::dial(stream, config)
        .await
        .map(|(link, incoming, _)| (link, incoming))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_code_joins_once_and_reused_expired_and_misdirected_codes_say_why() {
    let trial = Trial::new();

    // Join with a fresh code; the satellite then dials the commander it joined, over TLS.
    let link = trial.pair(&["--role", "satellite"]);
    let joined = trial.join(&link.to_string(), "sat-a", &[]);
    assert!(joined.status.success(), "join failed: {}", text(&joined.stderr));
    let said = text(&joined.stdout);
    assert!(
        said.contains("Joined the construct") && said.contains("sat-a"),
        "{said}"
    );
    let _satellite = trial.satellite("sat-a");
    trial.machine("sat-a", MachineStatus::Online).await;

    // The same link again: used.
    let reused = trial.join(&link.to_string(), "sat-b", &[]);
    assert!(!reused.status.success());
    assert!(
        text(&reused.stderr).contains("already used"),
        "{}",
        text(&reused.stderr)
    );

    // A link past its time: expired.
    let short = trial.pair(&["--ttl", "1s"]);
    std::thread::sleep(Duration::from_millis(1_200));
    let expired = trial.join(&short.to_string(), "sat-c", &[]);
    assert!(!expired.status.success());
    assert!(
        text(&expired.stderr).contains("expired"),
        "{}",
        text(&expired.stderr)
    );

    // A link naming another commander's fingerprint: refused by TLS before the code is sent,
    // so the code still works with the right link.
    let good = trial.pair(&[]);
    let misdirected = PairingLink {
        fingerprint: Fingerprint::of(b"another commander"),
        ..good.clone()
    };
    let wrong = trial.join(&misdirected.to_string(), "sat-d", &[]);
    assert!(!wrong.status.success());
    let stderr = text(&wrong.stderr);
    assert!(
        stderr.contains("presented certificate fingerprint")
            && stderr.contains(&good.fingerprint.to_string()),
        "{stderr}"
    );
    let right = trial.join(&good.to_string(), "sat-d", &[]);
    assert!(right.status.success(), "{}", text(&right.stderr));

    // A link for a client can't pair a satellite.
    let for_client = trial.pair(&["--role", "client"]);
    let as_satellite = trial.join(&for_client.to_string(), "sat-e", &[]);
    assert!(
        text(&as_satellite.stderr).contains("--role client"),
        "{}",
        text(&as_satellite.stderr)
    );

    let listed = text(&trial.local("devices", &[]).stdout);
    assert!(
        listed.contains("sat-a") && listed.contains("sat-d") && !listed.contains("sat-b"),
        "{listed}"
    );
    trial.fleet.stop().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_client_follows_but_is_refused_message_send() {
    let trial = Trial::new();
    let mut viewer = trial.paired_client("viewer", "read").await;
    assert_eq!(
        viewer.request(Request::SubscribeShell { after: None }).await,
        Ok(Reply::Subscribed)
    );
    let refused = viewer
        .command(Command::MessageSend {
            thread: "any".into(),
            text: "hello".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Forbidden);
    assert!(
        refused.message.contains("message.send") && refused.message.contains("operate"),
        "{}",
        refused.message
    );
    let pair = viewer
        .command(Command::Machine(machine::Command::DevicePair {
            role: Role::Client,
            scopes: vec![],
            ttl_secs: None,
            host: None,
            transport: None,
            fleet: None,
        }))
        .await
        .unwrap_err();
    assert_eq!(pair.code, ErrorCode::Forbidden);
    trial.fleet.stop().unwrap();
}

/// A paired app sees its own ID on each snapshot. Only admins can see the other apps.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_fleet_identifies_each_app_on_its_own_link() {
    use ftll_protocol::flows::{Flows, Peer};

    async fn next(client: &mut Client) -> Box<machine::Fleet> {
        let ftll_protocol::StreamItem::Fleet(fleet) = client.next_item_within(WAIT).await else {
            panic!("expected the fleet");
        };
        fleet
    }

    async fn flows(client: &mut Client) -> Box<Flows> {
        client.request(Request::SubscribeFlows).await.unwrap();
        let deadline = Instant::now() + WAIT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(!remaining.is_zero(), "no link sample arrived");
            if let ftll_protocol::StreamItem::Flows(sample) = client.next_item_within(remaining).await {
                return sample;
            }
        }
    }

    let trial = Trial::new();
    let mut admin = trial.paired_client("laptop", "read,admin").await;
    admin.request(Request::SubscribeFleet).await.unwrap();
    let first = next(&mut admin).await;
    let laptop = first.you.expect("a paired app");
    assert!(first.devices.iter().any(|d| d.id == laptop && d.name == "laptop"));

    let mut viewer = trial.paired_client("tablet", "read").await;
    viewer.request(Request::SubscribeFleet).await.unwrap();
    let seen = next(&mut viewer).await;
    assert!(seen.devices.is_empty());
    let tablet = seen.you.expect("even a read-only app knows its own ID");
    assert_ne!(laptop, tablet);

    let deadline = Instant::now() + WAIT;
    loop {
        let update = next(&mut admin).await;
        assert_eq!(update.you.as_ref(), Some(&laptop));
        if update
            .devices
            .iter()
            .any(|d| d.id == tablet && d.name == "tablet")
        {
            break;
        }
        assert!(Instant::now() < deadline, "the tablet never appeared");
    }

    // The map follows the same visibility rules as the fleet, with one link for this app.
    let read_only = flows(&mut viewer).await;
    assert!(read_only.link(&Peer::Viewer).is_some());
    assert!(
        !read_only
            .links
            .iter()
            .any(|link| matches!(link.peer, Peer::App(_)))
    );
    let visible = flows(&mut admin).await;
    assert!(visible.link(&Peer::Viewer).is_some());
    assert!(visible.link(&Peer::App(tablet)).is_some());
    assert!(visible.link(&Peer::App(laptop)).is_none());

    let mut owner = trial.fleet.commander().client().await;
    owner.request(Request::SubscribeFleet).await.unwrap();
    assert!(next(&mut owner).await.you.is_none());
    trial.fleet.stop().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn revoking_a_satellite_closes_its_link_within_a_second_and_refuses_it_after() {
    let trial = Trial::new();
    let link = trial.pair(&[]);
    assert!(trial.join(&link.to_string(), "sat-r", &[]).status.success());
    let satellite = trial.satellite("sat-r");
    trial.machine("sat-r", MachineStatus::Online).await;

    let revoking = Instant::now();
    let revoked = trial.local("devices", &["revoke", "sat-r"]);
    assert!(revoked.status.success(), "{}", text(&revoked.stderr));
    let said = text(&revoked.stdout);
    assert!(
        said.contains("Revoked sat-r") && said.contains("1 live link is closed"),
        "{said}"
    );
    trial.machine("sat-r", MachineStatus::Offline).await;
    let elapsed = revoking.elapsed();
    assert!(
        elapsed < Duration::from_secs(1),
        "the link closed after {elapsed:?}"
    );

    // Its next connect is refused, and its own redial gave up: it stays offline.
    let refused = dial(
        trial.addr(),
        link.fingerprint,
        Role::Satellite,
        Credential::Token(trial.token("sat-r")),
    )
    .await
    .unwrap_err();
    let LinkError::Refused(refusal) = refused else {
        panic!("expected a refusal, got {refused:?}")
    };
    assert_eq!(refusal.code, RefusalCode::Auth);
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    trial.machine("sat-r", MachineStatus::Offline).await;
    // The satellite itself keeps running its own machine.
    assert!(satellite.client().await.welcome.log.is_some());
    trial.fleet.stop().unwrap();
}

/// Lines of a child's stdout, as they come.
fn lines(child: &mut Child) -> mpsc::Receiver<String> {
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_that_asks_is_admitted_only_after_approval_with_matching_phrases() {
    let trial = Trial::new();
    let dir = trial.dir("tablet");
    let mut asking = Process::new(FTLL)
        .args([
            "join",
            &trial.addr().to_string(),
            "--role",
            "client",
            "--name",
            "tablet",
            "--data-dir",
        ])
        .arg(&dir)
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let said = lines(&mut asking);
    let phrase = loop {
        let line = said.recv_timeout(WAIT).expect("the device prints its phrase");
        if let Some(phrase) = line.strip_prefix("Phrase: ") {
            break phrase.to_owned();
        }
    };
    assert_eq!(phrase.split(' ').count(), 6);

    let listed = text(&trial.local("devices", &[]).stdout);
    assert!(listed.contains("Waiting for approval"), "{listed}");
    assert!(
        listed.contains(&format!("phrase: {phrase}")),
        "the construct shows the same phrase:\n{listed}"
    );
    let id = listed
        .split_whitespace()
        .find(|word| word.starts_with("dev_"))
        .unwrap()
        .to_owned();

    // Unapproved, it keeps waiting.
    std::thread::sleep(Duration::from_millis(1_500));
    assert!(asking.try_wait().unwrap().is_none(), "joined without approval");
    assert!(Joined::load(&dir).unwrap().is_none());

    let approved = trial.local("devices", &["approve", &id, "--scopes", "read"]);
    assert!(approved.status.success(), "{}", text(&approved.stderr));
    assert!(
        text(&approved.stdout).contains("Approved tablet"),
        "{}",
        text(&approved.stdout)
    );
    let deadline = Instant::now() + WAIT;
    let status = loop {
        if let Some(status) = asking.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "the device never noticed its approval");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success());
    let rest: Vec<String> = said.try_iter().collect();
    assert!(rest.iter().any(|line| line == "Approved."), "{rest:?}");

    // Joined: its record pins the fingerprint it compared, and its token works.
    let joined = Joined::load(&dir).unwrap().unwrap();
    let pin = joined.pin().unwrap();
    let (link, _incoming) = dial(
        trial.addr(),
        pin,
        Role::Client,
        Credential::Token(trial.token("tablet")),
    )
    .await
    .unwrap();
    link.close("done");
    let listed = text(&trial.local("devices", &[]).stdout);
    assert!(listed.contains("tablet  client (read)"), "{listed}");
    trial.fleet.stop().unwrap();
}

/// A TCP relay to `upstream` that keeps every byte it carries, both ways.
fn tap(upstream: SocketAddr) -> (SocketAddr, Arc<Mutex<Vec<u8>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let kept = captured.clone();
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let Ok(client) = client else { break };
            let Ok(server) = std::net::TcpStream::connect(upstream) else {
                break;
            };
            for (mut from, mut to) in [
                (client.try_clone().unwrap(), server.try_clone().unwrap()),
                (server, client),
            ] {
                let kept = kept.clone();
                std::thread::spawn(move || {
                    let mut buffer = [0u8; 16 * 1024];
                    while let Ok(read) = from.read(&mut buffer) {
                        if read == 0 || to.write_all(&buffer[..read]).is_err() {
                            break;
                        }
                        kept.lock().unwrap().extend_from_slice(&buffer[..read]);
                    }
                    let _ = to.shutdown(std::net::Shutdown::Write);
                });
            }
        }
    });
    (addr, captured)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_wire_never_shows_a_code_or_token_in_plaintext() {
    let trial = Trial::new();
    let (relay, captured) = tap(trial.addr());
    let mut link = trial.pair(&[]);
    link.endpoint.port = relay.port();
    let joined = trial.join(&link.to_string(), "sat-w", &[]);
    assert!(joined.status.success(), "{}", text(&joined.stderr));
    // The satellite's own links carry its token on every connect; send one through the tap too.
    let token = trial.token("sat-w");
    let (probe, _incoming) = dial(
        relay,
        link.fingerprint,
        Role::Satellite,
        Credential::Token(token.clone()),
    )
    .await
    .unwrap();
    probe.close("done");
    tokio::time::sleep(Duration::from_millis(200)).await;

    let bytes = captured.lock().unwrap().clone();
    assert!(
        bytes.len() > 1_000,
        "the tap saw the handshakes ({} bytes)",
        bytes.len()
    );
    assert_eq!(
        bytes[0], 0x16,
        "the first byte on the wire is a TLS handshake record"
    );
    for (secret, what) in [
        (link.code.as_bytes(), "the pairing code"),
        (token.as_bytes(), "the device token"),
        (b"code:".as_slice(), "a credential's kind"),
        (b"token:".as_slice(), "a credential's kind"),
        (ftll_protocol::link::PREAMBLE.as_slice(), "the link preamble"),
    ] {
        assert!(!contains(&bytes, secret), "{what} crossed the wire in plaintext");
    }
    trial.fleet.stop().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plaintext_links_from_this_machine_need_the_local_token() {
    {
        let trial = Trial::new();
        // Loopback without the token: refused with where to find it.
        let Err(refused) = Client::try_connect(trial.addr()).await else {
            panic!("linked without the local token")
        };
        assert!(
            matches!(&refused, LinkError::Refused(refusal) if refusal.code == RefusalCode::Auth
            && refusal.reason.contains("local.token")),
            "{refused:?}"
        );
        // With it: in, as the owner, who may list devices.
        let mut owner = trial.fleet.commander().client().await;
        assert!(matches!(
            owner
                .command(Command::Machine(machine::Command::DeviceList))
                .await,
            Ok(Reply::Devices { .. })
        ));
        // `ftll pair` against a folder with no commander explains itself.
        let nowhere = ftll(&[
            "pair",
            "--port",
            "1",
            "--data-dir",
            &trial.dir("none").display().to_string(),
        ]);
        assert_eq!(nowhere.status.code(), Some(1));
        assert!(
            text(&nowhere.stderr).contains("no construct has run"),
            "{}",
            text(&nowhere.stderr)
        );
        trial.fleet.stop().unwrap();
    }
}

// Fleet UI
/// The app's "Connect to a commander": a pasted link pairs it (`ftll_client::remote`), its token
/// is kept, and the app's connection then dials the commander pinned to its fingerprint and
/// follows its fleet, as a device with only the link's scopes. The same link again is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_app_pairs_from_a_pasted_link_and_connects_pinned() {
    let trial = Trial::new();
    let link = trial.pair(&["--role", "client"]).to_string();
    let dir = trial.dir("laptop");
    let keychain = Keychain::file(&dir);
    let (_, commander) = ftll_client::remote::join_in(&link, "laptop", &dir, &keychain)
        .await
        .expect("paired");
    assert!(!commander.is_empty());
    let again = ftll_client::remote::join_in(
        &link,
        "other",
        &trial.dir("other"),
        &Keychain::file(&trial.dir("other")),
    )
    .await
    .unwrap_err();
    assert!(!again.is_empty() && again.ends_with('.'), "{again}");

    let remote = ftll_client::remote::load_in(&dir, &keychain)
        .unwrap()
        .expect("kept");
    let mut config = ftll_client::local_config("laptop");
    config.handshake_timeout = WAIT;
    config.remote(remote);
    assert!(
        config.launch.is_none(),
        "a remote commander is never started here"
    );
    let (tx, rx) = mpsc::channel();
    let _app = ftll_client::Client::start(config, move |update| {
        let _ = tx.send(update);
    })
    .unwrap();
    let deadline = Instant::now() + WAIT;
    let (mut linked, mut fleet) = (false, None);
    while fleet.is_none() {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left).expect("the app links and gets the fleet") {
            ftll_client::Update::Connected { .. } => linked = true,
            ftll_client::Update::Stream {
                item: ftll_protocol::StreamItem::Fleet(f),
                ..
            } => fleet = Some(*f),
            _ => {}
        }
    }
    let fleet = fleet.unwrap();
    assert!(linked);
    assert!(
        !fleet.admin && fleet.devices.is_empty(),
        "read and operate, not admin"
    );
}

/// Fleet roles: a pairing made `--as build-machine` starts its satellite with no threads, and
/// `ftll join --roles` narrows what the pairing granted. The roles are on the commander by the
/// time the machine shows online: it registers with them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_build_machine_pairing_starts_with_no_threads_and_a_join_narrows_it() {
    let trial = Trial::new();
    let link = trial.pair(&["--as", "build-machine"]);
    let joined = trial.join(&link.to_string(), "forge", &["--roles", "threads,builds"]);
    assert!(joined.status.success(), "{}", text(&joined.stderr));
    assert!(
        text(&joined.stdout).contains("It asks to start with threads and builds"),
        "{}",
        text(&joined.stdout)
    );
    let _satellite = trial.satellite("forge");
    trial.machine("forge", MachineStatus::Online).await;
    let (port, data) = (
        trial.addr().port().to_string(),
        trial.fleet.commander().data_dir.display().to_string(),
    );
    let roles = ftll(&[
        "machines",
        "role",
        "forge",
        "--json",
        "--port",
        &port,
        "--data-dir",
        &data,
    ]);
    assert!(roles.status.success(), "{}", text(&roles.stderr));
    let roles: serde_json::Value = serde_json::from_slice(&roles.stdout).unwrap();
    // The pairing granted builds, devices and 3D; the join asked for threads and builds: only
    // builds is in both. No Xcode or Android SDK is asked of this machine, so devices stay off.
    assert_eq!(
        (&roles["threads"], &roles["build"], &roles["devices"]),
        (
            &serde_json::json!(false),
            &serde_json::json!(true),
            &serde_json::json!(false)
        ),
        "{roles}"
    );
    for (limit, expected) in [("3", serde_json::json!(3)), ("off", serde_json::Value::Null)] {
        let out = ftll(&[
            "machines",
            "role",
            "forge",
            "--thread-slots",
            limit,
            "--json",
            "--port",
            &port,
            "--data-dir",
            &data,
        ]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let updated: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(updated["thread_slots"], expected);
        assert_eq!(updated["threads"], roles["threads"]);
    }
    trial.fleet.stop().unwrap();
}

/// O2: an app on another Mac, paired as a client with `ftll up --listen lan` (a commander that is
/// its own satellite, as an install runs it), sees that machine in its fleet: the commander's own
/// machine runs threads too, and a client never reads "no machines".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_remote_client_sees_the_commanders_own_machine() {
    use ftll_testkit::fleet::{UP_LISTENING, spawn};
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("up");
    let mut command = Process::new(FTLL);
    command
        .args([
            "up",
            "--port",
            "0",
            "--listen",
            "lan",
            "--no-opencode",
            "--name",
            "Iris",
            "--data-dir",
        ])
        .arg(&data)
        .env(KEYCHAIN.0, KEYCHAIN.1);
    let (child, addr) = spawn(command, UP_LISTENING, "ftll up").expect("ftll up starts");
    struct Up(Child);
    impl Drop for Up {
        fn drop(&mut self) {
            let _ = Process::new("kill")
                .args(["-TERM", &self.0.id().to_string()])
                .status();
            let _ = self.0.wait();
        }
    }
    let _up = Up(child);
    let output = ftll(&[
        "pair",
        "--role",
        "client",
        "--port",
        &addr.port().to_string(),
        "--data-dir",
        &data.join("commander").display().to_string(),
    ]);
    assert!(output.status.success(), "ftll pair: {}", text(&output.stderr));
    let stdout = text(&output.stdout);
    let link = stdout
        .split_whitespace()
        .find(|word| word.starts_with("ftll://"))
        .unwrap_or_else(|| panic!("no link in {stdout}"))
        .to_owned();
    let dir = root.path().join("laptop");
    let keychain = Keychain::file(&dir);
    ftll_client::remote::join_in(&link, "ftll-desktop", &dir, &keychain)
        .await
        .expect("paired");
    let remote = ftll_client::remote::load_in(&dir, &keychain)
        .unwrap()
        .expect("kept");
    let mut config = ftll_client::local_config("ftll-desktop");
    config.handshake_timeout = WAIT;
    config.remote(remote);
    let (tx, rx) = mpsc::channel();
    let _app = ftll_client::Client::start(config, move |update| {
        let _ = tx.send(update);
    })
    .unwrap();
    let deadline = Instant::now() + WAIT;
    let mut last = None;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(ftll_client::Update::Stream {
                item: ftll_protocol::StreamItem::Fleet(fleet),
                ..
            }) => {
                if let Some(home) = fleet.machines.iter().find(|m| m.machine.display_name() == "Iris") {
                    assert_eq!(fleet.home.as_ref().map(|h| h.as_str()), Some("Iris"));
                    let host = home.host.as_ref().expect("its roles");
                    assert!(
                        host.roles.threads,
                        "the machine running the construct runs threads: {host:?}"
                    );
                    return;
                }
                last = Some(fleet);
            }
            Ok(_) => {}
            Err(_) => panic!("the client's fleet never listed Iris: {last:?}"),
        }
    }
}
