//! Boat machines (V1) through a real commander's `provision.*` commands, with the mock provider
//! standing in for Boat: connect checks and keeps the key only in the vault, the guardrails refuse
//! over the protocol, a rented machine shows its provider state and FTLL health apart, disconnect
//! leaves it at the provider, and a canary key appears nowhere in the commander's folder.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_protocol::credential::Secret;
use ftll_protocol::provision::{Command, Rented, Reply};
use ftll_protocol::{Command as Any, Reply as AnyReply, Request};
use ftll_provision::boat::KeySource;
use ftll_provision::bootstrap::{Artifact, Check, Pins};
use ftll_provision::drive::Pinner;
use ftll_provision::mock::MockProvider;
use ftll_provision::provider::{BoxFuture, MachineProvider};
use ftll_testkit::Client;

use crate::routing::{commander, linked};

const CANARY: &str = "boat_CANARYcommander0123456789LEAK";
const WAIT: Duration = Duration::from_secs(60);

struct Pinned;

impl Pinner for Pinned {
    fn pins(&self) -> BoxFuture<'_, Result<Pins, String>> {
        Box::pin(async {
            Ok(Pins {
                ftll_version: "v0.1.0".into(),
                ftll: Artifact {
                    url: "https://example.invalid/ftll.tar.gz".into(),
                    check: Check::Sha256("0".repeat(64)),
                },
                opencode_version: ftll_provision::pin::opencode().0,
                opencode: ftll_provision::pin::opencode().1,
                protocols: "=https".into(),
            })
        })
    }
}

async fn ask(client: &mut Client, command: Command) -> Result<Reply, String> {
    match client.request(Request::Command(Any::Provision(command))).await {
        Ok(AnyReply::Provision(reply)) => Ok(reply),
        Ok(other) => Err(format!("{other:?}")),
        Err(error) => Err(error.message),
    }
}

async fn machines(client: &mut Client) -> Vec<Rented> {
    match ask(client, Command::Status).await.unwrap() {
        Reply::Status { machines, .. } => machines,
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rented_machine_through_the_commander() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("commander");
    let (commander, addr, _serve) = commander(&dir, None).await;
    commander.set_secrets(Arc::new(ftll_secrets::memory::MemoryStore::new()));
    let mock = MockProvider::new();
    let provider = mock.clone();
    commander
        .provision()
        .set_provider(Arc::new(move |_key: KeySource| {
            Arc::new(provider.clone()) as Arc<dyn MachineProvider>
        }));
    commander.provision().set_pinner(Arc::new(Pinned));
    let mut client = linked(&commander, addr).await;

    // Not connected: nothing can be rented.
    let error = ask(
        &mut client,
        Command::Add {
            name: None,
            provider: "boat".into(),
            size: "small".into(),
            ttl_secs: None,
            duties: vec!["builds".into()],
        },
    )
    .await
    .unwrap_err();
    assert!(error.contains("isn't connected"), "{error}");
    let error = ask(
        &mut client,
        Command::Connect {
            provider: "boat".into(),
            key: Secret::new("not-a-key"),
        },
    )
    .await
    .unwrap_err();
    assert!(error.contains("boat_"), "{error}");

    // Connect: the key is checked, then kept by reference.
    let Reply::Status { providers, .. } = ask(
        &mut client,
        Command::Connect {
            provider: "boat".into(),
            key: Secret::new(CANARY),
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    assert!(providers[0].connected);
    assert!(
        providers[0]
            .reference
            .as_deref()
            .unwrap()
            .contains("provider/boat/api-key")
    );

    let mut guard = providers[0].guard.clone();
    guard.max_running = 1;
    ask(
        &mut client,
        Command::SetGuard {
            provider: "boat".into(),
            guard,
        },
    )
    .await
    .unwrap();

    // iOS is never a Boat machine's role.
    let error = ask(
        &mut client,
        Command::Add {
            name: None,
            provider: "boat".into(),
            size: "small".into(),
            ttl_secs: None,
            duties: vec!["ios".into()],
        },
    )
    .await
    .unwrap_err();
    assert!(error.contains("never host iOS"), "{error}");

    let add = |name: &str| Command::Add {
        name: Some(name.into()),
        provider: "boat".into(),
        size: "small".into(),
        ttl_secs: None,
        duties: vec!["builds".into()],
    };
    for invalid in ["", "a b", "boat-", "-x", &"a".repeat(41)] {
        assert!(
            ask(&mut client, add(invalid))
                .await
                .unwrap_err()
                .contains("lowercase")
        );
    }
    let request = Request::Command(Any::Provision(add("boat-4")));
    let id = client.id();
    let AnyReply::Provision(Reply::Machine { machine }) =
        client.request_as(id.clone(), request.clone()).await.unwrap()
    else {
        panic!()
    };
    let AnyReply::Provision(Reply::Machine { machine: replay }) =
        client.request_as(id, request).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(machine.id, replay.id);
    assert_eq!(machine.name, "boat-4");
    assert!(!machine.ready);

    // Closing the client that started setup leaves it running for another client to inspect.
    drop(client);
    let mut client = linked(&commander, addr).await;
    // It runs at the provider and was set up, but no satellite has registered: not ready, and
    // the two states say so apart.
    let deadline = Instant::now() + WAIT;
    let seen = loop {
        let all = machines(&mut client).await;
        let seen = all.into_iter().find(|m| m.id == machine.id).unwrap();
        if seen.provider_state == "running" && seen.health == "pairing" {
            break seen;
        }
        assert!(Instant::now() < deadline, "never set up: {seen:?}");
    };
    assert!(!seen.ready);
    assert_eq!(seen.op.as_deref(), Some("bootstrap"), "waiting for its satellite");
    assert_eq!(mock.stdins().len(), 1);
    assert!(!mock.stdins()[0].contains(CANARY));

    // A second is over the running limit.
    let error = ask(
        &mut client,
        Command::Add {
            name: None,
            provider: "boat".into(),
            size: "small".into(),
            ttl_secs: None,
            duties: Vec::new(),
        },
    )
    .await
    .unwrap_err();
    assert!(error.contains("already running"), "{error}");

    // Cancellation interrupts the five-minute registration wait, then frees the name and slot.
    ask(
        &mut client,
        Command::Cancel {
            id: machine.id.clone(),
        },
    )
    .await
    .unwrap();
    let deadline = Instant::now() + WAIT;
    while !machines(&mut client).await.is_empty() {
        assert!(Instant::now() < deadline, "setup didn't cancel");
    }
    assert!(mock.vms().is_empty());
    let Reply::Machine { machine: second } = ask(&mut client, add("boat-4")).await.unwrap() else {
        panic!()
    };
    assert_ne!(machine.id, second.id);
    let deadline = Instant::now() + WAIT;
    while mock.vms().is_empty() {
        assert!(Instant::now() < deadline, "replacement never started");
        tokio::task::yield_now().await;
    }

    // Disconnect leaves it at the provider and says so.
    let Reply::Disconnected { remaining, message } = ask(
        &mut client,
        Command::Disconnect {
            provider: "boat".into(),
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    assert_eq!(remaining, 1, "{message}");
    assert_eq!(mock.vms().len(), 1);

    drop(client);
    for entry in walk(&dir) {
        let bytes = std::fs::read(&entry).unwrap_or_default();
        assert!(
            !bytes.windows(CANARY.len()).any(|w| w == CANARY.as_bytes()),
            "{} holds the key",
            entry.display()
        );
    }
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}
