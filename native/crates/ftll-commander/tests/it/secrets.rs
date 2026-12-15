//! The commander's own secrets (K2, `docs/SECRETS.md`), through a real commander with a satellite
//! linked and the app as a client, kept in a fake operator vault (a helper program), with a
//! canary for a value:
//!
//! - The app switches the store, sets a secret and reads the page; the commander moves (export,
//!   import) carrying only references. While the vault doesn't trust it, the moved commander lists
//!   the secret as unreadable with the vault's own hint and refuses to resolve; once authorised,
//!   it resolves; a keychain secret made before the switch shows as kept elsewhere.
//! - The canary is nowhere: not in a reply on the wire, the commander's or the satellite's data
//!   folder, or the export bundle.
//! - A locked vault fails closed on every path: the page, a set, and a caller resolving.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_commander::Commander;
use ftll_commander::backup::bundle;
use ftll_protocol::credential::Secret;
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::secret::{self, Overview, Readable, Status, Store};
use ftll_protocol::{Command, ErrorCode, MachineId, Reply};
use ftll_satellite::uplink::Target;
use ftll_secrets::keychain::KeychainStore;
use ftll_secrets::{SecretError, SecretName, SecretRef};
use ftll_testkit::{Client, Daemon};

const WAIT: Duration = Duration::from_secs(60);
const CANARY: &str = "ftll-canary-commander-41d7-not-a-real-key";
const PASSPHRASE: &str = "correct horse battery staple";

fn vault_script() -> String {
    // The fake vault `ftll-secrets` tests use: it speaks `ftll-secret-helper/1`.
    format!(
        "{}/../ftll-secrets/tests/fixtures/fake-vault.py",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn helper(vault: &Path) -> Store {
    Store::Helper {
        argv: vec![
            "python3".into(),
            "-I".into(),
            vault_script(),
            "--dir".into(),
            vault.to_string_lossy().into_owned(),
            "--me".into(),
            "hq".into(),
        ],
    }
}

fn authorise(vault: &Path, trusted: bool) {
    let file = vault.join("authorised").join("hq");
    if trusted {
        std::fs::create_dir_all(vault.join("authorised")).unwrap();
        std::fs::write(file, "").unwrap();
    } else {
        std::fs::remove_file(file).unwrap();
    }
}

fn overview(reply: Result<Reply, ftll_protocol::RpcError>) -> Overview {
    match reply {
        Ok(Reply::Secret(secret::Reply::Overview(overview))) => overview,
        other => panic!("not an overview: {other:?}"),
    }
}

/// Every file under `dir` that contains `needle`.
fn holding(dir: &Path, needle: &[u8]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(at) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if std::fs::read(&path).is_ok_and(|bytes| bytes.windows(needle.len()).any(|w| w == needle))
            {
                found.push(path);
            }
        }
    }
    found
}

async fn online(commander: &Commander, name: &str) {
    let wanted = MachineId(name.into());
    let deadline = Instant::now() + WAIT;
    loop {
        let machines = commander.read(|core| core.machines()).await;
        if machines
            .iter()
            .any(|m| m.id == wanted && m.status == MachineStatus::Online)
        {
            return;
        }
        assert!(Instant::now() < deadline, "{name} never came online");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn serve(commander: &Arc<Commander>) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let commander = commander.clone();
    tokio::spawn(async move {
        let _ = commander.serve(listener).await;
    });
    addr
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn secrets_move_by_reference_and_resolve_once_the_vault_trusts_the_new_commander() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let (source, vault) = (root.join("hq"), root.join("vault"));
    authorise(&vault, true);
    let commander = Commander::open_with(&source, "hq", None).await.unwrap();
    commander
        .loadouts()
        .set_keychain(ftll_keychain::Keychain::file(&source));
    // Before any switch: this machine's keychain (the file store in tests).
    commander.set_secrets(Arc::new(KeychainStore::file(&source)));
    let addr = serve(&commander).await;
    let sat_dir = root.join("sat-1");
    std::fs::create_dir_all(&sat_dir).unwrap();
    let mut daemon = Daemon::start(&sat_dir).await;
    let _uplink = daemon.dial_commander(
        "sat-1",
        Target {
            addr: addr.to_string(),
            pin: None,
            auth: Some(commander.trust().local_credential()),
            iroh: None,
        },
        Duration::from_millis(50),
    );
    online(&commander, "sat-1").await;
    let mut app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;

    let set = |name: &str, value: &str| {
        Command::Secret(secret::Command::Set {
            name: name.into(),
            value: Secret::new(value),
        })
    };
    let mut wire = Vec::new();
    let page = overview(app.command(set("local/legacy", "kept-on-this-machine")).await);
    assert_eq!(page.secrets[0].scheme, "file");
    wire.push(serde_json::to_string(&page).unwrap());

    // The operator points the commander at their vault, then sets the Boat key there.
    let page = overview(
        app.command(Command::Secret(secret::Command::UseStore {
            store: helper(&vault),
        }))
        .await,
    );
    assert_eq!((page.status.clone(), page.portable), (Status::Ok, true));
    let page = overview(app.command(set("provider/boat/api-key", CANARY)).await);
    wire.push(serde_json::to_string(&page).unwrap());
    let readable: Vec<_> = page
        .secrets
        .iter()
        .map(|info| (info.name.as_str(), info.readable.clone()))
        .collect();
    assert_eq!(
        readable,
        [
            ("local/legacy", Readable::Elsewhere),
            ("provider/boat/api-key", Readable::Ok)
        ]
    );
    // Setting it again rotates it: same reference, next version.
    let page = overview(app.command(set("provider/boat/api-key", CANARY)).await);
    assert_eq!(page.secrets[1].version, 2);

    // A caller (the Boat adapter) resolves through `Commander::secrets()`, from a blocking thread.
    let reference = SecretRef {
        scheme: ftll_secrets::Scheme::Helper,
        name: SecretName::new("provider/boat/api-key").unwrap(),
        version: 2,
        metadata: Default::default(),
    };
    let store = commander.secrets();
    let held = reference.clone();
    let value =
        tokio::task::spawn_blocking(move || store.resolve(&held).map(|value| value.expose().to_owned()))
            .await
            .unwrap();
    assert_eq!(value.as_deref(), Ok(CANARY));

    // Locked: the page says so, a set is refused, a caller gets the typed error. Nothing falls back.
    std::fs::write(vault.join("locked"), "").unwrap();
    let page = overview(app.command(Command::Secret(secret::Command::Overview)).await);
    assert_eq!(
        page.status,
        Status::Locked {
            hint: "fake vault is locked: run fake-unlock".into()
        }
    );
    assert!(
        matches!(&page.secrets[1].readable, Readable::Blocked { message } if message.starts_with("the vault is locked"))
    );
    let refused = app
        .command(set("provider/boat/api-key", "other"))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert!(refused.message.starts_with("the vault is locked"), "{refused:?}");
    let store = commander.secrets();
    let held = reference.clone();
    let error = tokio::task::spawn_blocking(move || store.resolve(&held).map(drop))
        .await
        .unwrap();
    assert!(matches!(error, Err(SecretError::Locked { .. })));
    std::fs::remove_file(vault.join("locked")).unwrap();

    // The move: export, then the operator revokes the old commander on the vault's side.
    let bundle_file = root.join("hq.ftll");
    let (from, to) = (source.clone(), bundle_file.clone());
    tokio::task::spawn_blocking(move || bundle::export(&from, &to, PASSPHRASE, true, bundle::KeyStore::File))
        .await
        .unwrap()
        .unwrap();
    authorise(&vault, false);
    let target = root.join("elsewhere").join("commander");
    let (from, into) = (bundle_file.clone(), target.clone());
    tokio::task::spawn_blocking(move || {
        bundle::import(
            &from,
            &into,
            bundle::KeyStore::File,
            |_| Ok(PASSPHRASE.to_owned().into()),
            |_| {},
        )
    })
    .await
    .unwrap()
    .unwrap();
    let moved = Commander::open_with(&target, "hq", None).await.unwrap();
    let moved_addr = serve(&moved).await;
    let mut moved_app = Client::connect_as(moved_addr, Some(moved.trust().local_credential())).await;
    let page = overview(
        moved_app
            .command(Command::Secret(secret::Command::Overview))
            .await,
    );
    assert_eq!(
        page.store,
        helper(&vault),
        "the choice of vault moved with the commander"
    );
    assert_eq!(page.unreadable(), 2, "{page:?}");
    assert!(matches!(&page.status, Status::NotAuthorized { hint } if hint.contains("fake-authorise hq")));
    assert_eq!(page.secrets[0].readable, Readable::Elsewhere);
    assert!(
        matches!(&page.secrets[1].readable, Readable::Blocked { message } if message.contains("isn't authorised"))
    );

    // The operator authorises it on the vault; the same reference resolves.
    authorise(&vault, true);
    let page = overview(
        moved_app
            .command(Command::Secret(secret::Command::Overview))
            .await,
    );
    wire.push(serde_json::to_string(&page).unwrap());
    assert_eq!(page.unreadable(), 1, "only the keychain secret stays behind");
    let store = moved.secrets();
    let value =
        tokio::task::spawn_blocking(move || store.resolve(&reference).map(|value| value.expose().to_owned()))
            .await
            .unwrap();
    assert_eq!(value.as_deref(), Ok(CANARY));

    // Removing drops it from the vault and the page.
    let page = overview(
        moved_app
            .command(Command::Secret(secret::Command::Remove {
                name: "provider/boat/api-key".into(),
            }))
            .await,
    );
    assert_eq!(page.secrets.len(), 1);
    assert_eq!(std::fs::read_dir(vault.join("values")).unwrap().count(), 0);

    // Leak boundaries: the canary is in no reply, and in no file but the vault's.
    for reply in &wire {
        assert!(!reply.contains(CANARY), "{reply}");
    }
    for dir in [&source, &target, &sat_dir] {
        assert_eq!(
            holding(dir, CANARY.as_bytes()),
            Vec::<PathBuf>::new(),
            "in {}",
            dir.display()
        );
    }
    assert!(
        holding(&root, CANARY.as_bytes()).is_empty(),
        "the bundle or anything else"
    );
}
