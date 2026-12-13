//! Dogfood follow-ups (F3): who can reach the commander, changed while it runs. A real
//! `ftll commander` on a throwaway folder starts on this machine only; a satellite on this
//! machine links; the app's `machine.reach` opens it to the LAN with no restart; a second
//! satellite then pairs over the LAN address with `ftll pair` and `ftll join` and comes online,
//! while the first satellite's link and the app's own stay up. Every piece is its own process,
//! with the file keychain.

use std::io::{BufRead, BufReader};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Child, Command as Process, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ftll_protocol::machine::{self, MachineStatus, Reach};
use ftll_protocol::{Command, ErrorCode, Reply};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, Launcher, Satellite};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
/// Only a real hang reaches it.
const WAIT: Duration = Duration::from_secs(60);

/// A process stopped when the test ends, however it ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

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

/// `ftll commander` on a port the OS picks, with `flags`: with no `--listen`, where the app chose,
/// at first this machine only. Returns it and its loopback address once it listens.
fn commander(dir: &Path, flags: &[&str]) -> (Running, SocketAddr) {
    let mut child = Process::new(FTLL)
        .args(["commander", "--port", "0", "--name", "commander"])
        .args(flags)
        .arg("--data-dir")
        .arg(dir)
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .env("RUST_LOG", "warn")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("ftll commander starts");
    let stdout = child.stdout.take().unwrap();
    let (found, address) = mpsc::channel();
    std::thread::spawn(move || {
        let mut found = Some(found);
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(at) = line.find(COMMANDER_LISTENING)
                && let Some(found) = found.take()
            {
                let _ = found.send(line[at + COMMANDER_LISTENING.len()..].trim().to_owned());
            }
        }
    });
    let running = Running(child);
    let addr = address
        .recv_timeout(WAIT)
        .expect("the commander says where it listens")
        .parse()
        .expect("an address");
    (running, addr)
}

async fn network(client: &mut Client) -> machine::Network {
    match client.command(Command::Machine(machine::Command::Network)).await {
        Ok(Reply::Network { network }) => network,
        other => panic!("machine.network answered {other:?}"),
    }
}

/// Waits until the commander lists `name` online.
async fn online(client: &mut Client, name: &str) {
    let started = Instant::now();
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("the commander lists machines")
        };
        if machines
            .iter()
            .any(|m| m.id.as_str() == name && m.status == MachineStatus::Online)
        {
            return;
        }
        assert!(started.elapsed() < WAIT, "{name} never came online: {machines:?}");
        // The fleet stream would say so too; a list a few times a second is plenty here.
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_commander_opened_to_the_lan_while_it_runs_takes_a_second_satellites_pairing() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("commander");
    let (hq, local) = commander(&data, &[]);
    let pid = hq.0.id();
    let token = ftll_link::pairing::read_local_token(&data.join(ftll_link::pairing::LOCAL_TOKEN))
        .unwrap()
        .expect("a local token");
    let mut app = Client::connect_as(local, Some(machine::Credential::Local(token).to_auth())).await;

    // This machine only, at first: and a satellite here links over loopback.
    let before = network(&mut app).await;
    assert_eq!(before.reach, Some(Reach::ThisMachine));
    assert!(before.reach_fixed.is_none(), "no --listen: the app may change it");
    assert!(before.warning.is_some());
    let _first = Satellite::launch(
        &Launcher::Ftll(FTLL.into()),
        &root.path().join("sat-a"),
        "sat-a",
        0,
        Some(local),
    )
    .unwrap();
    online(&mut app, "sat-a").await;

    // Open it to the LAN, as Settings does.
    let opened = app
        .command(Command::Machine(machine::Command::Reach { reach: Reach::Lan }))
        .await;
    let Ok(Reply::Network { network: after }) = opened else {
        panic!("machine.reach answered {opened:?}")
    };
    assert_eq!(after.reach, Some(Reach::Lan));
    let kept = std::fs::read_to_string(data.join("reach.json")).unwrap();
    assert!(kept.contains("lan"), "kept for the next start: {kept}");

    // A pairing link names the LAN address now, and a second satellite joins through it.
    let port = local.port().to_string();
    let dir = data.display().to_string();
    let paired = ftll(&[
        "pair",
        "--port",
        &port,
        "--data-dir",
        &dir,
        "--transport",
        "tcp",
        "--role",
        "satellite",
    ]);
    assert!(paired.status.success(), "{}", text(&paired.stderr));
    let said = text(&paired.stdout);
    let link = said
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("ftll://")
                .map(|rest| format!("ftll://{rest}"))
        })
        .unwrap_or_else(|| panic!("no link in {said}"));
    let parsed: ftll_link::pairing::PairingLink = link.parse().unwrap();
    assert_ne!(
        parsed.endpoint.host, "127.0.0.1",
        "the link names an address other machines reach: {said}"
    );
    let lan: SocketAddr = format!("{}:{}", parsed.endpoint.host, parsed.endpoint.port)
        .parse()
        .unwrap();
    assert!(
        TcpStream::connect_timeout(&lan, WAIT).is_ok(),
        "the LAN address takes links"
    );
    let sat_b = root.path().join("sat-b").display().to_string();
    let joined = ftll(&["join", &link, "--name", "sat-b", "--data-dir", &sat_b]);
    assert!(joined.status.success(), "{}", text(&joined.stderr));
    let _second = Satellite::launch(
        &Launcher::Ftll(FTLL.into()),
        &root.path().join("sat-b"),
        "sat-b",
        0,
        None,
    )
    .unwrap();
    online(&mut app, "sat-b").await;

    // No restart: the same process, and the links it had are still up.
    assert_eq!(hq.0.id(), pid);
    online(&mut app, "sat-a").await;
    assert_eq!(network(&mut app).await.reach, Some(Reach::Lan));

    // Back to this machine only: the LAN address stops taking links; loopback still does.
    let closed = app
        .command(Command::Machine(machine::Command::Reach {
            reach: Reach::ThisMachine,
        }))
        .await;
    assert!(matches!(closed, Ok(Reply::Network { .. })), "{closed:?}");
    assert!(TcpStream::connect_timeout(&lan, Duration::from_secs(5)).is_err());
    assert!(TcpStream::connect_timeout(&local, WAIT).is_ok());
    drop(hq);

    // A commander started with --listen can't be changed from the app, and says why.
    let fixed_dir = root.path().join("fixed");
    let (fixed, addr) = commander(&fixed_dir, &["--listen", "loopback"]);
    let token = ftll_link::pairing::read_local_token(&fixed_dir.join(ftll_link::pairing::LOCAL_TOKEN))
        .unwrap()
        .unwrap();
    let mut app = Client::connect_as(addr, Some(machine::Credential::Local(token).to_auth())).await;
    assert!(network(&mut app).await.reach_fixed.is_some());
    let refused = app
        .command(Command::Machine(machine::Command::Reach { reach: Reach::Lan }))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unsupported);
    assert!(refused.message.contains("--listen"), "{refused:?}");
    drop(fixed);
}

/// Run on a signed-in machine. Only the disposable commander listens on the tailnet.
/// No Serve configuration, HTTPS certificates or second device required.
#[test]
#[ignore = "live tailnet: cargo test -p ftll-cli --test it reach::tailnet -- --ignored"]
fn tailnet_pairing_pins_the_commander_and_the_app_reads_its_fleet() {
    use ftll_link::pairing::{Fingerprint, PairingLink};

    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("commander");
    let client = root.path().join("client");
    let (_hq, local) = commander(&data, &["--listen", "tailscale", "--relay", "commander"]);
    let paired = ftll(&[
        "pair",
        "--port",
        &local.port().to_string(),
        "--data-dir",
        data.to_str().unwrap(),
        "--transport",
        "tcp",
        "--role",
        "client",
        "--scopes",
        "read",
    ]);
    assert!(paired.status.success(), "{}", text(&paired.stderr));
    let link: PairingLink = text(&paired.stdout)
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("ftll://"))
        .unwrap()
        .parse()
        .unwrap();
    let ip = Process::new("tailscale").args(["ip", "-4"]).output().unwrap();
    assert!(ip.status.success());
    assert_eq!(link.endpoint.host, text(&ip.stdout).trim());
    assert_eq!(link.endpoint.port, local.port());
    let join = |link: &PairingLink| {
        ftll(&[
            "join",
            &link.to_string(),
            "--role",
            "client",
            "--name",
            "tailnet-reader",
            "--data-dir",
            client.to_str().unwrap(),
        ])
    };
    let wrong = join(&PairingLink {
        fingerprint: Fingerprint::of(b"wrong commander"),
        ..link.clone()
    });
    assert!(!wrong.status.success());
    assert!(
        text(&wrong.stderr).contains("presented certificate fingerprint"),
        "{}",
        text(&wrong.stderr)
    );
    let joined = join(&link);
    assert!(joined.status.success(), "{}", text(&joined.stderr));

    let remote = ftll_client::remote::load_in(&client, &ftll_keychain::Keychain::file(&client))
        .unwrap()
        .unwrap();
    assert_eq!(remote.commander, link.endpoint.addr());
    let mut config = ftll_client::local_config("tailnet-reader");
    config.remote(remote);
    let (tx, rx) = mpsc::channel();
    let _app = ftll_client::Client::start(config, move |update| {
        if let ftll_client::Update::Stream {
            item: ftll_protocol::StreamItem::Fleet(fleet),
            ..
        } = update
        {
            let _ = tx.send(fleet);
        }
    })
    .unwrap();
    assert!(!rx.recv_timeout(WAIT).expect("paired app reads the fleet").admin);
}
