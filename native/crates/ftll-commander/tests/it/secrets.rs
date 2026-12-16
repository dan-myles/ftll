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
            expect: None,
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
    let moved = Commander::open_with(&target, "new-host", None).await.unwrap();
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
        "the choice of vault moved with the construct"
    );
    assert_eq!(page.unreadable(), 2, "{page:?}");
    let last = page.previous_host.expect("the helper was used before the move");
    assert_eq!(last.name, "hq");
    assert!(last.last_used_at > 0);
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
    assert_eq!(
        page.previous_host,
        Some(last),
        "reading status must not count as use"
    );
    let store = moved.secrets();
    let value =
        tokio::task::spawn_blocking(move || store.resolve(&reference).map(|value| value.expose().to_owned()))
            .await
            .unwrap();
    assert_eq!(value.as_deref(), Ok(CANARY));

    let page = overview(
        moved_app
            .command(Command::Secret(secret::Command::Overview))
            .await,
    );
    assert!(page.previous_host.is_none(), "the new host used the helper");

    // Removing drops it from the vault and the page.
    let page = overview(
        moved_app
            .command(Command::Secret(secret::Command::Remove {
                expect: None,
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

/// The FTLL Vault (K3, `docs/SECRETS.md` §8.6): a commander that kept a secret before the Vault
/// existed restarts with the Vault as its default. It copies the secret in. The old reference (as
/// Boat's ledger holds it) resolves, the page reads it here, and the issue scrubber still gets its
/// value. Nothing under the commander's folder holds the value in the clear but the old file store
/// it came from, which is left in place.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_moves_keychain_secrets_into_the_vault_and_old_references_keep_working() {
    const CANARY: &str = "ftll-k3-migration-canary-41d9";
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("commander");
    let name = SecretName::new("provider/boat/api-key").unwrap();

    // Before: the file store (as `FTLL_KEYCHAIN=file` gives on a headless commander).
    let old: SecretRef = {
        let commander = Commander::open(&dir, "hq").await.unwrap();
        commander.set_secrets(Arc::new(KeychainStore::file(&dir)));
        let store = commander.secrets();
        let name = name.clone();
        tokio::task::spawn_blocking(move || {
            store
                .put(
                    &name,
                    &ftll_secrets::SecretValue::new(CANARY),
                    ftll_secrets::Metadata::default(),
                )
                .unwrap()
        })
        .await
        .unwrap()
    };
    assert_eq!(old.scheme, ftll_secrets::Scheme::File);

    // A saved choice from before the Vault must not keep using the keychain after the upgrade.
    let db = dir.join(ftll_commander::core::DATABASE);
    tokio::task::spawn_blocking(move || {
        let conn = rusqlite::Connection::open(db).unwrap();
        for store in [
            Store::Deadbolt {
                program: "unused".into(),
                vault: "old".into(),
            },
            Store::Keychain,
        ] {
            conn.execute(
                "INSERT OR REPLACE INTO secret_store(id, store) VALUES(1, ?1)",
                [serde_json::to_string(&store).unwrap()],
            )
            .unwrap();
            assert_eq!(ftll_commander::secrets::chosen(&conn).unwrap(), Store::Vault);
        }
    })
    .await
    .unwrap();
    let commander = Commander::open(&dir, "hq").await.unwrap();
    // The first read must already work, without a second migration or a polling loop.
    let store = commander.secrets();
    assert_eq!(store.scheme(), ftll_secrets::Scheme::Vault);
    let (resolved, scrubbed, page) = {
        let state = commander.clone();
        let old = old.clone();
        tokio::task::spawn_blocking(move || {
            let resolved = state.secrets().resolve(&old).unwrap().expose().to_owned();
            let scrubbed: Vec<String> = state
                .secrets_state()
                .values()
                .unwrap()
                .iter()
                .map(|value| value.expose().to_owned())
                .collect();
            let page = state.secrets_state().overview().unwrap();
            (resolved, scrubbed, page)
        })
        .await
        .unwrap()
    };
    assert_eq!(resolved, CANARY);
    assert_eq!(
        scrubbed,
        vec![CANARY.to_owned()],
        "the scrubber still knows the migrated value"
    );
    let info = page.secrets.iter().find(|s| s.name == name.as_str()).unwrap();
    assert_eq!(info.readable, Readable::Ok, "read here, not kept elsewhere");
    assert_eq!(page.store, Store::Vault);

    // A second start copies nothing more.
    let state = commander.clone();
    let (copied, _) = tokio::task::spawn_blocking(move || state.secrets_state().migrate())
        .await
        .unwrap();
    assert_eq!(copied, 0);

    // The vault folder holds no value in the clear.
    assert!(holding(&dir.join("vault"), CANARY.as_bytes()).is_empty());

    // An export carries the vault sealed under its passphrase, and the commander imported from it
    // answers the same old reference. The bundle never holds the value in the clear.
    let bundle_path = root.path().join("hq.ftll");
    let (from, to) = (dir.clone(), bundle_path.clone());
    tokio::task::spawn_blocking(move || {
        bundle::export(&from, &to, PASSPHRASE, false, bundle::KeyStore::File)
    })
    .await
    .unwrap()
    .unwrap();
    assert!(
        holding(root.path(), CANARY.as_bytes())
            .iter()
            .all(|p| p != &bundle_path),
        "the bundle holds the value"
    );
    let into = root.path().join("moved");
    let from = bundle_path.clone();
    let target = into.clone();
    tokio::task::spawn_blocking(move || {
        bundle::import(
            &from,
            &target,
            bundle::KeyStore::File,
            |_| Ok(PASSPHRASE.to_owned().into()),
            |_| {},
        )
    })
    .await
    .unwrap()
    .unwrap();
    let mode = |p: &std::path::Path| {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    };
    assert_eq!(mode(&into.join("vault")), 0o700);
    assert_eq!(mode(&into.join("vault/key")), 0o600);
    let moved = Commander::open(&into, "hq").await.unwrap();
    let old2 = old.clone();
    let value =
        tokio::task::spawn_blocking(move || moved.secrets().resolve(&old2).unwrap().expose().to_owned())
            .await
            .unwrap();
    assert_eq!(value, CANARY);
}

/// Splices `other`'s `vault/vault.sqlite` into `bundle`, fixing every checksum as an attacker who
/// has both files (but no passphrase) would.
#[cfg(unix)]
fn splice_vault(bundle: &[u8], other: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let parse = |bundle: &[u8]| {
        let magic_end = bundle.iter().position(|&b| b == b'\n').unwrap() + 1;
        let manifest_end = magic_end + bundle[magic_end..].iter().position(|&b| b == b'\n').unwrap() + 1;
        let manifest: serde_json::Value =
            serde_json::from_slice(&bundle[magic_end..manifest_end - 1]).unwrap();
        let mut at = manifest_end;
        let mut entries = Vec::new();
        for entry in manifest["entries"].as_array().unwrap() {
            let size = entry["size"].as_u64().unwrap() as usize;
            entries.push((
                entry["path"].as_str().unwrap().to_owned(),
                bundle[at..at + size].to_vec(),
            ));
            at += size;
        }
        (bundle[..magic_end].to_vec(), manifest, entries)
    };
    let (magic, mut manifest, mut entries) = parse(bundle);
    let (_, _, theirs) = parse(other);
    let old = theirs
        .into_iter()
        .find(|(path, _)| path == "vault/vault.sqlite")
        .unwrap()
        .1;
    for (i, (path, bytes)) in entries.iter_mut().enumerate() {
        if path == "vault/vault.sqlite" {
            *bytes = old.clone();
            manifest["entries"][i]["size"] = serde_json::json!(bytes.len());
            manifest["entries"][i]["sha256"] = serde_json::json!(hex(&Sha256::digest(&*bytes)));
        }
    }
    let mut out = magic;
    out.extend_from_slice(serde_json::to_string(&manifest).unwrap().as_bytes());
    out.push(b'\n');
    for (_, bytes) in &entries {
        out.extend_from_slice(bytes);
    }
    let end = format!("END {}\n", hex(&Sha256::digest(&out)));
    out.extend_from_slice(end.as_bytes());
    out
}

/// The security review's finding 2 (K3): with an older export of the same commander, someone who
/// holds a newer bundle but not its passphrase could swap in the older vault database and bring a
/// rotated value back. The passphrase-sealed secrets name the vault database's hash, so import
/// refuses it.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_vault_spliced_into_a_bundle_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("commander");
    let commander = Commander::open(&dir, "hq").await.unwrap();
    let store = commander.secrets();
    let name = SecretName::new("deploy").unwrap();
    let first = {
        let (store, name) = (store.clone(), name.clone());
        tokio::task::spawn_blocking(move || {
            store
                .put(
                    &name,
                    &ftll_secrets::SecretValue::new("OLD-LEAKED"),
                    ftll_secrets::Metadata::default(),
                )
                .unwrap()
        })
        .await
        .unwrap()
    };
    let export = |to: std::path::PathBuf| {
        let from = dir.clone();
        tokio::task::spawn_blocking(move || {
            bundle::export(&from, &to, PASSPHRASE, false, bundle::KeyStore::File)
        })
    };
    let old_bundle = root.path().join("old.ftll");
    export(old_bundle.clone()).await.unwrap().unwrap();
    {
        let store = store.clone();
        tokio::task::spawn_blocking(move || {
            store
                .rotate(&first, &ftll_secrets::SecretValue::new("NEW-VALUE"))
                .unwrap()
        })
        .await
        .unwrap();
    }
    let new_bundle = root.path().join("new.ftll");
    export(new_bundle.clone()).await.unwrap().unwrap();

    let forged = root.path().join("forged.ftll");
    std::fs::write(
        &forged,
        splice_vault(
            &std::fs::read(&new_bundle).unwrap(),
            &std::fs::read(&old_bundle).unwrap(),
        ),
    )
    .unwrap();
    let into = root.path().join("imported");
    let error = tokio::task::spawn_blocking(move || {
        bundle::import(
            &forged,
            &into,
            bundle::KeyStore::File,
            |_| Ok(PASSPHRASE.to_owned().into()),
            |_| {},
        )
    })
    .await
    .unwrap()
    .unwrap_err();
    assert!(error.to_string().contains("was replaced"), "{error}");
}

/// Real uplinks, real shells. Neither the checkout nor the build host receives a cached copy.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dispatch_uses_the_link_scope_and_latest_value_and_keeps_only_scrubbed_output() {
    use crate::routing::{self, HEARTBEAT, add, create, folder, linked, local, prepared};
    use base64::{Engine, engine::general_purpose::STANDARD};
    use ftll_protocol::{RequestId, RuntimeMode, config, placement::Place, tool::ToolCall};
    use ftll_satellite::mcp::{UplinkSlot, forward};
    use serde_json::{Value, json};

    let root = tempfile::tempdir().unwrap();
    let (hq, addr, _serve) = routing::commander(&root.path().join("hq"), None).await;
    let mut worker = Daemon::start(&prepared(root.path(), "worker")).await;
    worker.dial_commander("worker", local(&hq, addr), HEARTBEAT);
    routing::online(&hq, "worker").await;
    let mut host = Daemon::start(&prepared(root.path(), "host")).await;
    host.dial_commander("host", local(&hq, addr), HEARTBEAT);
    routing::online(&hq, "host").await;
    let mut app = linked(&hq, addr).await;
    let repo = folder(root.path(), "checkout");
    for args in [
        vec!["init", "-q"],
        vec![
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "base",
            "--allow-empty",
        ],
    ] {
        assert!(
            std::process::Command::new("git")
                .current_dir(&repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    let project = add(&mut app, &repo, "worker", None).await;
    let thread = create(
        &mut app,
        &project,
        Place::Machine {
            machine: "worker".into(),
        },
    )
    .await;
    // A legacy provider can have an environment-shaped name. A CLI set must never
    // publish it, even if the user pastes the same value into both fields.
    let provider = hq.secrets();
    tokio::task::spawn_blocking(move || {
        provider
            .put(
                &SecretName::new("PRIVATE").unwrap(),
                &ftll_secrets::SecretValue::new(CANARY),
                Default::default(),
            )
            .unwrap();
    })
    .await
    .unwrap();
    let collision = Command::Config(config::Command::SecretSet {
        name: "PRIVATE".into(),
        value: config::SecretValue(CANARY.into()),
    });
    assert!(matches!(app.command(collision).await, Err(error) if error.code == ErrorCode::Conflict));
    let name = "DEPLOY";
    let call = |id: &str, args: Value| ToolCall {
        request: RequestId(id.into()),
        caller: thread.id.clone(),
        run: None,
        tool: "secret".into(),
        arguments: args,
        upload: None,
        checkout: None,
    };
    let job = |id: &str| {
        call(
            id,
            json!({"action":"run", "env":{"TOKEN":"secret:DEPLOY"},
        "command":r#"test -n "$TOKEN" || exit 9; printf '%s' "$TOKEN"; printf '\n' >&2; printf '%s' "$TOKEN" | base64; printf '%s' "$TOKEN" >&2; case "$TOKEN" in *rotated) echo NEW;; *) echo OLD;; esac"#}),
        )
    };
    let run = |call| forward(&worker.uplink, call, WAIT, WAIT);
    // Two Settings pages can show the same free name. Only the first add wins, and even
    // its first dispatch is subject to the access policy chosen on that page.
    let initial = secret::Scope {
        projects: vec![project.id.to_string()],
        machines: vec!["worker".into()],
        kinds: vec!["worker".into()],
    };
    let add = |value: &str| {
        Command::Secret(secret::Command::Create {
            name: name.into(),
            value: Secret::new(value),
            scope: initial.clone(),
        })
    };
    let mut other = linked(&hq, addr).await;
    let (a, b) = tokio::join!(app.command(add(CANARY)), other.command(add(CANARY)));
    assert!(matches!((a, b), (Ok(_), Err(_)) | (Err(_), Ok(_))));
    assert!(other.command(add("wrong-value")).await.is_err());
    let policy = Command::Secret(secret::Command::Policy { name: name.into() });
    let Reply::Secret(secret::Reply::Policy {
        scope: Some(scope),
        revision: Some(first),
        recent,
        ..
    }) = app.command(policy.clone()).await.unwrap()
    else {
        panic!("initial policy")
    };
    assert_eq!(scope, initial);
    assert!(recent.is_empty());
    // Before full access, a user can decline. An agent cannot approve its own question.
    let pending = {
        let uplink = worker.uplink.clone();
        let request = job("ask");
        tokio::spawn(async move { forward(&uplink, request, WAIT, WAIT).await })
    };
    let mut changed = hq.queue_signal().subscribe();
    let question = tokio::time::timeout(WAIT, async {
        loop {
            changed.borrow_and_update();
            if let Reply::Questions { questions } = app
                .command(Command::Tool(ftll_protocol::tool::Command::Questions))
                .await
                .unwrap()
                && let Some(q) = questions
                    .into_iter()
                    .find(|q| q.id.as_str().starts_with("vault:"))
            {
                break q;
            }
            changed.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert!(question.text.contains("TOKEN=secret:DEPLOY") && !question.text.contains(CANARY));
    let mut self_grant = call(
        "self-grant",
        json!({"action":"answer_question", "question":question.id, "answer":"Allow once"}),
    );
    self_grant.tool = "queue".into();
    let refused = run(self_grant).await;
    assert!(
        refused.error && refused.text.contains("Only the user"),
        "{}",
        refused.text
    );
    app.command(Command::Tool(ftll_protocol::tool::Command::Answer {
        question: question.id,
        answer: "Decline".into(),
    }))
    .await
    .unwrap();
    let declined = pending.await.unwrap();
    assert!(declined.error && declined.text.contains("declined"));

    app.command(Command::ThreadRuntimeModeSet {
        thread: thread.id.clone(),
        mode: RuntimeMode::FullAccess,
    })
    .await
    .unwrap();
    app.command(Command::Settings(ftll_protocol::settings::Command::Set {
        key: ftll_protocol::fleet::BUILD.into(),
        level: ftll_protocol::settings::Level::Machine {
            machine: "host".into(),
        },
        value: Some(json!(true)),
        expect: None,
    }))
    .await
    .unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            let id = thread.id.clone();
            if hq
                .read(move |core| {
                    core.thread_log(&id)
                        .and_then(|log| core.mirror_store(log))
                        .and_then(|s| s.thread(&id).unwrap())
                        .is_some_and(|t| t.runtime_mode == RuntimeMode::FullAccess)
                })
                .await
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();

    let listed = run(call("list", json!({"action":"list"}))).await;
    assert!(!listed.error && listed.text.contains(name) && !listed.text.contains(CANARY));
    assert!(!listed.text.contains("PRIVATE"));
    assert!(
        run(call("spoof", json!({"action":"list","thread":thread.id})))
            .await
            .error
    );
    assert!(
        forward(&host.uplink, job("wrong-machine"), WAIT, WAIT)
            .await
            .error
    );
    let (one, again) = tokio::join!(run(job("first")), run(job("first")));
    assert_eq!(one, again);
    let check = |result: &ftll_protocol::tool::ToolResult, expected: &str| {
        assert!(!result.text.contains(CANARY) && !result.text.contains(&STANDARD.encode(CANARY)));
        assert!(!result.error, "{}", result.text);
        let output: Value = serde_json::from_str(&result.text).unwrap();
        assert_eq!(output["exit_code"], 0);
        let text = output["output"].as_str().unwrap();
        assert!(text.contains(expected) && text.matches("[redacted]").count() >= 3);
    };
    check(&one, "OLD");
    assert!(forward(&host.uplink, job("first"), WAIT, WAIT).await.error);
    let next = format!("{CANARY}-rotated");
    app.command(Command::Secret(secret::Command::Set {
        name: name.into(),
        value: Secret::new(&next),
        expect: Some(first),
    }))
    .await
    .unwrap();
    let rotated = run(job("second")).await;
    assert!(!rotated.text.contains(&STANDARD.encode(&next)));
    check(&rotated, "NEW");
    assert!(
        other
            .command(Command::Secret(secret::Command::Remove {
                name: name.into(),
                expect: Some(first)
            }))
            .await
            .is_err()
    );
    let stale = Command::Secret(secret::Command::SetScope {
        name: name.into(),
        expect: first,
        scope: secret::Scope::default(),
    });
    assert!(
        other.command(stale).await.is_err(),
        "rotation invalidates the old editor"
    );
    let scope = |project: &str, machine: &str, kind: &str| secret::Scope {
        projects: vec![project.into()],
        machines: vec![machine.into()],
        kinds: vec![kind.into()],
    };
    for (n, denied) in [
        scope("elsewhere", "worker", "worker"),
        scope(project.id.as_str(), "worker", "pm"),
        scope(project.id.as_str(), "host", "worker"),
    ]
    .into_iter()
    .enumerate()
    {
        let Reply::Secret(secret::Reply::Policy {
            revision: Some(expect),
            ..
        }) = app.command(policy.clone()).await.unwrap()
        else {
            panic!("current policy")
        };
        app.command(Command::Secret(secret::Command::SetScope {
            name: name.into(),
            scope: denied,
            expect,
        }))
        .await
        .unwrap();
        let denied = run(job(&format!("denied-{n}"))).await;
        assert!(denied.error && denied.text.contains("scope"), "{}", denied.text);
    }
    let hidden = run(call("hidden", json!({"action":"list"}))).await;
    assert!(!hidden.error && !hidden.text.contains(name));
    let mut build = call(
        "remote-build",
        json!({"action":"run","host":"host","wait":60,"env":{"TOKEN":"secret:DEPLOY"},
        "command": r#"case "$TOKEN" in *rotated) echo GOT-NEW;; *) exit 1;; esac; echo "$TOKEN"; echo "$TOKEN" >&2"#}),
    );
    build.tool = "build".into();
    let built = run(build).await;
    assert!(!built.text.contains(CANARY));
    assert!(
        !built.error
            && built.text.contains("succeeded")
            && built.text.contains("GOT-NEW")
            && built.text.contains("[redacted]"),
        "{}",
        built.text
    );
    app.command(Command::Config(config::Command::SecretRemove {
        name: name.into(),
    }))
    .await
    .unwrap();
    assert!(
        other
            .command(Command::Secret(secret::Command::Set {
                name: name.into(),
                value: Secret::new(CANARY),
                expect: Some(first)
            }))
            .await
            .is_err(),
        "a late replacement must never recreate a revoked secret"
    );
    let revoked = run(job("after-revoke")).await;
    assert!(revoked.error && revoked.text.contains("removed"));
    let offline = forward(&UplinkSlot::default(), job("offline"), WAIT, Duration::ZERO).await;
    assert!(offline.error && offline.text.contains("construct"));
    let Reply::Secret(secret::Reply::Policy { scope, recent, .. }) = app
        .command(Command::Secret(secret::Command::Policy { name: name.into() }))
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(scope.is_none());
    assert_eq!(recent.len(), 3, "one use per dispatch, including after revoke");
    assert_eq!((&*recent[0].machine, &*recent[0].action), ("host", "build"));
    assert!(
        recent
            .iter()
            .all(|entry| entry.thread.as_ref() == Some(&thread.id)
                && entry.project.as_ref() == Some(&project.id)
                && entry.kind == "worker")
    );
    for needle in [CANARY.to_owned(), STANDARD.encode(CANARY), STANDARD.encode(&next)] {
        assert_eq!(holding(root.path(), needle.as_bytes()), Vec::<PathBuf>::new());
    }
}
