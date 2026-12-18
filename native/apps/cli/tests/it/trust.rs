use std::io::{Read, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Command as Process, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ftll_keychain::Keychain;
use ftll_link::pairing::{Fingerprint, Joined, PairingLink};
use ftll_link::tls::{Pin, TlsDialer};
use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Dialer, Link, LinkConfig, LinkError};
use ftll_protocol::link::Role;
use ftll_protocol::machine::{self, Credential, MachineStatus};
use ftll_protocol::{Command, Reply};
use ftll_testkit::Fleet;
use ftll_testkit::fleet::{KEYCHAIN, Launcher, Satellite};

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
