use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_commander::Commander;
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, MachineId, Project, Reply, Thread};
use ftll_satellite::uplink::Target;
use ftll_testkit::Client;
use tokio::task::JoinHandle;

const WAIT: Duration = Duration::from_secs(60);
pub(crate) const HEARTBEAT: Duration = Duration::from_millis(50);

pub(crate) async fn commander(
    dir: &Path,
    home: Option<&str>,
) -> (Arc<Commander>, SocketAddr, JoinHandle<()>) {
    let commander = Commander::open_with(dir, "hq", home.map(MachineId::from))
        .await
        .unwrap();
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

/// A satellite on this machine dials the commander with its local token.
pub(crate) fn local(commander: &Commander, addr: SocketAddr) -> Target {
    Target {
        addr: addr.to_string(),
        pin: None,
        auth: Some(commander.trust().local_credential()),
        iroh: None,
    }
}

/// An app on this machine, linked to the commander with its local token.
pub(crate) async fn linked(commander: &Commander, addr: SocketAddr) -> Client {
    Client::connect_as(addr, Some(commander.trust().local_credential())).await
}

pub(crate) fn prepared(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(crate) fn folder(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

pub(crate) async fn until<T>(what: &str, mut check: impl AsyncFnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(found) = check().await {
            return found;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn status(commander: &Commander, id: &str) -> Option<MachineStatus> {
    commander
        .read(|core| core.machines())
        .await
        .into_iter()
        .find(|m| m.id.as_str() == id)
        .map(|m| m.status)
}

/// Online in the registry and linked: the registry says online a moment before the link is
/// routable.
pub(crate) async fn online(commander: &Commander, id: &str) {
    until(&format!("{id} online"), async || {
        (status(commander, id).await == Some(MachineStatus::Online)
            && commander.is_online(&ftll_protocol::MachineId(id.into())))
        .then_some(())
    })
    .await;
}

pub(crate) async fn offline(commander: &Commander, id: &str) {
    until(&format!("{id} offline"), async || {
        (status(commander, id).await == Some(MachineStatus::Offline)).then_some(())
    })
    .await;
}

pub(crate) async fn add(
    client: &mut Client,
    path: &Path,
    machine: &str,
    project: Option<&Project>,
) -> Project {
    let command = Command::Placement(placement::Command::ProjectAdd {
        path: path.to_str().unwrap().into(),
        machine: Some(machine.into()),
        project: project.map(|p| p.id.clone()),
    });
    match client.command(command).await {
        Ok(Reply::Project { project }) => project,
        other => panic!("expected a project, got {other:?}"),
    }
}

pub(crate) async fn create(client: &mut Client, project: &Project, on: Place) -> Thread {
    let command = Command::Placement(placement::Command::ThreadCreate {
        project: project.id.clone(),
        title: None,
        model: None,
        workspace: Default::default(),
        on,
    });
    match client.command(command).await {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected a thread, got {other:?}"),
    }
}

mod iroh_links {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use ftll_commander::auth::Identity;
    use ftll_commander::network::{self, Network, Place, Settings};
    use ftll_commander::{Commander, Listen};
    use ftll_link::iroh::{self as quic, RelayChoice, SecretKey, Watcher};
    use ftll_link::pairing::{IrohLink, IrohTarget, RelayHint};
    use ftll_link::{Dialer, Link, LinkConfig, LinkError};
    use ftll_protocol::link::Role;
    use ftll_protocol::machine::{self, Credential};
    use ftll_protocol::{ClientRequest, Command, Reply, Request, RequestId};

    const WAIT: Duration = Duration::from_secs(60);

    struct Hq {
        _dir: tempfile::TempDir,
        commander: Arc<Commander>,
        network: Arc<Network>,
    }

    async fn hq(settings: Settings) -> Hq {
        let dir = tempfile::tempdir().unwrap();
        let commander = Commander::open(dir.path(), "hq").await.unwrap();
        let place = Place {
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            advertise: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 0,
            fixed: false,
        };
        let network = network::start(&commander, Listen::Loopback, place, &settings)
            .await
            .unwrap();
        Hq {
            _dir: dir,
            commander,
            network,
        }
    }

    fn settings(relay: RelayChoice) -> Settings {
        Settings {
            relay,
            mdns: Some(false),
            n0_standin: None,
            ..Settings::default()
        }
    }

    /// A one-time iroh pairing link for a client.
    fn pair(hq: &Hq) -> IrohLink {
        let pairing = hq
            .commander
            .trust()
            .pair_over(
                &Identity::Owner { role: Role::Client },
                Role::Client,
                vec![],
                None,
                None,
                Some("iroh"),
            )
            .unwrap();
        pairing.link.parse().unwrap()
    }

    async fn dial(
        endpoint: &quic::Endpoint,
        addr: quic::EndpointAddr,
        credential: Credential,
    ) -> Result<Link, LinkError> {
        let stream = tokio::time::timeout(WAIT, quic::IrohDialer::new(endpoint.clone(), addr).dial())
            .await
            .map_err(|_| LinkError::closed("dialing timed out"))?
            .map_err(|error| match quic::refused(&error) {
                Some(refusal) => LinkError::Refused(refusal),
                None => LinkError::closed(error.to_string()),
            })?;
        let mut config = LinkConfig::new(Role::Client, "laptop");
        config.auth = Some(credential.to_auth());
        let (link, incoming, _) = Link::dial(stream, config).await?;
        tokio::spawn(async move {
            let mut incoming = incoming;
            while incoming.next().await.is_some() {}
        });
        Ok(link)
    }

    async fn network_of(link: &Link) -> machine::Network {
        let request = ClientRequest::new(
            RequestId("net".into()),
            Request::Command(Command::Machine(machine::Command::Network)),
        );
        match link.request::<_, Reply>(&request).await.unwrap() {
            Reply::Network { network } => network,
            other => panic!("{other:?}"),
        }
    }

    /// Whether `endpoint` stays off its relay for a few seconds. For a relay whose TLS fails, which
    /// leaves no status to wait on: load only makes it slower to connect, so it can't fail this.
    async fn stays_off_relay(endpoint: &quic::Endpoint) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if endpoint
                .home_relay_status()
                .get()
                .iter()
                .any(|status| status.is_connected())
            {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        true
    }

    /// Wait for a connection or an explicit refusal. A transport error may be transient.
    /// Use the same observation for the decision and the assertion: the next attempt can
    /// already be Connecting by the time a second read sees it.
    async fn relay_connected(endpoint: &quic::Endpoint) -> bool {
        let mut watch = endpoint.home_relay_status();
        let mut statuses = watch.get();
        tokio::time::timeout(WAIT, async {
            loop {
                if statuses.iter().any(|status| status.is_connected()) {
                    return true;
                }
                if statuses
                    .iter()
                    .any(|status| status.auth_denied_reason().is_some())
                {
                    return false;
                }
                statuses = watch.updated().await.expect("the relay watcher stays open");
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the relay neither took nor refused it: {statuses:?}"))
    }

    /// The relay carries only the commander's own devices: a stranger with no code is refused.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stranger_cannot_borrow_the_commanders_relay() {
        let hq = hq(settings(RelayChoice::Commander)).await;
        let link = pair(&hq);
        let mut options = link.target.options(SecretKey::generate());
        options.mdns = false;
        options.direct = false;
        let stranger = quic::bind(options).await.unwrap();
        assert!(!relay_connected(&stranger).await, "the relay refused it");
    }

    /// A relay that doesn't hold the commander's key is not the commander's relay.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_relay_without_the_commanders_key_is_refused() {
        let hq = hq(settings(RelayChoice::Commander)).await;
        let link = pair(&hq);
        let RelayHint::Commander(url) = link.target.relay.clone() else {
            panic!()
        };
        // A device told that the relay belongs to someone else.
        let mut options = quic::Options::new(
            SecretKey::generate(),
            quic::Relay::Commander {
                url,
                owner: SecretKey::generate().public(),
            },
        );
        options.relay_token = Some(ftll_link::pairing::relay_token(&link.code));
        options.mdns = false;
        options.direct = false;
        let fooled = quic::bind(options).await.unwrap();
        assert!(
            stays_off_relay(&fooled).await,
            "TLS to a relay with another key fails"
        );
    }

    /// Revoking a device closes its link, and its key is refused right after the QUIC handshake,
    /// before any stream, with the reason.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_revoked_key_is_refused_before_any_stream() {
        let hq = hq(settings(RelayChoice::Commander)).await;
        let link = pair(&hq);
        let token = ftll_link::pairing::new_token();
        let mut options = link.target.options(SecretKey::generate());
        options.mdns = false;
        options.bind = Some("127.0.0.1:0".parse().unwrap());
        let endpoint = quic::bind(options).await.unwrap();
        let linked = dial(
            &endpoint,
            link.target.addr(),
            Credential::Code {
                code: link.code.clone(),
                token: token.clone(),
            },
        )
        .await
        .unwrap();
        let devices = hq.commander.trust().list().unwrap();
        let device = devices.iter().find(|device| device.name == "laptop").unwrap();
        assert_eq!(
            device.endpoint.as_deref(),
            Some(endpoint.id().to_string().as_str()),
            "the device is bound to its key"
        );

        // Its token from another key is refused, at the handshake.
        let mut other = link.target.options(SecretKey::generate());
        other.mdns = false;
        other.bind = Some("127.0.0.1:0".parse().unwrap());
        let other = quic::bind(other).await.unwrap();
        let error = dial(&other, link.target.addr(), Credential::Token(token.clone()))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("another device key"), "{error}");

        hq.commander.trust().revoke(&device.id).unwrap();
        tokio::time::timeout(WAIT, linked.closed())
            .await
            .expect("the live link closes");
        let error = dial(&endpoint, link.target.addr(), Credential::Token(token))
            .await
            .unwrap_err();
        match error {
            LinkError::Refused(refusal) => {
                assert!(refusal.reason.contains("revoked on the construct"), "{refusal}")
            }
            other => panic!("expected the gate's refusal, got {other}"),
        }
    }

    /// Forwards UDP between a device and the commander, keeping every datagram both ways.
    async fn udp_proxy(upstream: SocketAddr) -> (SocketAddr, Arc<std::sync::Mutex<Vec<u8>>>) {
        let front = Arc::new(tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let back = Arc::new(tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap());
        back.connect(upstream).await.unwrap();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let client = Arc::new(std::sync::Mutex::new(None::<SocketAddr>));
        tokio::spawn({
            let (front, back, seen, client) = (front.clone(), back.clone(), seen.clone(), client.clone());
            async move {
                let mut buffer = vec![0u8; 65_536];
                while let Ok((len, from)) = front.recv_from(&mut buffer).await {
                    *client.lock().unwrap() = Some(from);
                    seen.lock().unwrap().extend_from_slice(&buffer[..len]);
                    let _ = back.send(&buffer[..len]).await;
                }
            }
        });
        tokio::spawn({
            let (front, back, seen) = (front.clone(), back, seen.clone());
            async move {
                let mut buffer = vec![0u8; 65_536];
                while let Ok(len) = back.recv(&mut buffer).await {
                    seen.lock().unwrap().extend_from_slice(&buffer[..len]);
                    let to = *client.lock().unwrap();
                    if let Some(to) = to {
                        let _ = front.send_to(&buffer[..len], to).await;
                    }
                }
            }
        });
        (front.local_addr().unwrap(), seen)
    }

    /// Pairing and linking over iroh never put the code or the token on the wire in plaintext:
    /// every byte between the device and the commander passes through a proxy that looks.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn no_code_or_token_crosses_the_wire_in_plaintext() {
        let hq = hq(settings(RelayChoice::Off)).await;
        let link = pair(&hq);
        let commander_udp = hq.network.addrs()[0];
        let (proxy, seen) = udp_proxy(commander_udp).await;
        let target = IrohTarget {
            relay: RelayHint::Off,
            addrs: vec![proxy],
            ..link.target.clone()
        };
        let mut options = target.options(SecretKey::generate());
        options.mdns = false;
        options.bind = Some("127.0.0.1:0".parse().unwrap());
        let endpoint = quic::bind(options).await.unwrap();
        let token = ftll_link::pairing::new_token();
        let linked = dial(
            &endpoint,
            target.addr(),
            Credential::Code {
                code: link.code.clone(),
                token: token.clone(),
            },
        )
        .await
        .unwrap();
        // The link works, so the code and token did cross.
        let network = network_of(&linked).await;
        assert_eq!(network.transport, "iroh");
        linked.close("done");
        let again = dial(&endpoint, target.addr(), Credential::Token(token.clone()))
            .await
            .unwrap();
        network_of(&again).await;
        let bytes = seen.lock().unwrap().clone();
        assert!(
            bytes.len() > 2_000,
            "the proxy carried the links ({} bytes)",
            bytes.len()
        );
        for secret in [link.code.as_str(), token.as_str()] {
            assert!(
                !bytes
                    .windows(secret.len())
                    .any(|window| window == secret.as_bytes()),
                "a secret crossed in plaintext"
            );
        }
    }
}
