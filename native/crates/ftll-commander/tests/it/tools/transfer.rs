//! Export, import and backup of a commander (P3's evidence, `docs/COMMANDER.md` §7.2), over a
//! real fleet: satellites on the scripted backend, the app as a client.
//!
//! - A commander exported while it runs imports into another folder and starts there with the
//!   same projects, memory revisions, artifacts, Board, automations, settings and devices, its
//!   sealed secrets still open and its identity the same; no secret is in the bundle in the clear.
//!   Exported as a move, the source refuses to start until `--override`.
//! - A bundle with one byte changed, or cut short, or opened with the wrong passphrase, imports
//!   nothing.
//! - An import killed after some entries, or just before its rename, leaves the target absent;
//!   the next import makes it whole ([`import_child`] is the process that dies).
//! - Backups taken while two machines' threads write each open as a consistent commander, and a
//!   restore cut short at its swap is finished by the next start.

use std::path::Path;

use ftll_commander::backup::{self, bundle};
use ftll_protocol::automation::{self as auto, Action, Draft, Template, Trigger};
use ftll_protocol::backup::Reason;
use ftll_protocol::config::{self, SecretValue};
use ftll_protocol::hub::board;
use ftll_protocol::hub::memory as memory_wire;

use super::*;

const PASSPHRASE: &str = "correct horse battery staple";
const SECRET: &str = "hunter2-the-plaintext-secret";

/// What must travel, table by table, as `(table, rows)`.
const TABLES: &[&str] = &[
    "memory_revisions",
    "board_tasks",
    "artifacts",
    "artifact_versions",
    "automations",
    "config_secrets",
    "settings_values",
    "devices",
    "hubs",
    // Named swarms (H7)
    "captains",
    "captain_drive",
    "mirrors",
];

fn rows(conn: &rusqlite::Connection, table: &str) -> Vec<Vec<String>> {
    rows_of(conn, table, "*")
}

fn rows_of(conn: &rusqlite::Connection, table: &str, columns: &str) -> Vec<Vec<String>> {
    let mut statement = conn
        .prepare(&format!("SELECT {columns} FROM {table} ORDER BY rowid"))
        .unwrap();
    let columns = statement.column_count();
    statement
        .query_map([], |row| {
            (0..columns)
                .map(|i| {
                    Ok(match row.get_ref(i)? {
                        rusqlite::types::ValueRef::Null => "NULL".to_owned(),
                        rusqlite::types::ValueRef::Integer(n) => n.to_string(),
                        rusqlite::types::ValueRef::Real(x) => x.to_string(),
                        rusqlite::types::ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
                        rusqlite::types::ValueRef::Blob(b) => format!("{b:?}"),
                    })
                })
                .collect()
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// A reader of the commander's database beside the commander's own connection.
fn database(dir: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(dir.join("commander.sqlite")).unwrap()
}

async fn dump(commander: &Commander) -> Vec<(String, Vec<Vec<String>>)> {
    let (dir, mut projects, routes) = commander
        .read(|core| {
            let shell = core.shell_snapshot().unwrap();
            let mut routes: Vec<_> = shell
                .threads
                .iter()
                .map(|thread| {
                    let log = core
                        .thread_log(&thread.id)
                        .expect("every imported thread has a route");
                    vec![thread.id.to_string(), log.to_string()]
                })
                .collect();
            routes.sort();
            (core.dir().to_path_buf(), shell.projects, routes)
        })
        .await;
    let conn = database(&dir);
    let mut out: Vec<_> = TABLES
        .iter()
        .map(|&table| {
            // A live feed clears its resume index. Import rebuilds it from the
            // mirror, so compare the resulting routes and the durable columns.
            let data = if table == "mirrors" {
                rows_of(&conn, table, "log, machine, relayed, floor")
            } else {
                rows(&conn, table)
            };
            (table.to_owned(), data)
        })
        .collect();
    out.push(("thread routes".into(), routes));
    projects.sort_by(|a, b| a.id.cmp(&b.id));
    out.push(("projects".into(), vec![vec![format!("{projects:?}")]]));
    out
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_running_commander_exports_imports_equal_and_a_moved_one_stays_stopped() {
    let Fleet {
        commander,
        mut app,
        project,
        _root: root,
        ..
    } = fleet().await;
    let source = root.path().join("commander");
    commander
        .loadouts()
        .set_keychain(ftll_keychain::Keychain::file(&source));

    // Something of everything: a swarm, its memory, Board and an artifact, an automation, a
    // sealed secret and a setting.
    let enable = Command::Hub(ftll_protocol::hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Ship the login page".into()),
        machine: Some("sat-1".into()),
    });
    assert_eq!(app.command(enable).await, Ok(Reply::Accepted));
    for (expected_revision, text) in [(0, "# Memory\n\nOne.\n"), (1, "# Memory\n\nOne.\nTwo.\n")] {
        let write = Command::Memory(memory_wire::Command::Write {
            project: project.id.clone(),
            path: "MEMORY.md".into(),
            text: text.into(),
            expected_revision,
        });
        assert!(app.command(write).await.is_ok());
    }
    for title in ["Write the login form", "Wire the API"] {
        let create = Command::Board(board::Command::TaskCreate {
            project: project.id.clone(),
            title: title.into(),
            body: String::new(),
            priority: None,
            labels: vec!["login".into()],
            depends_on: Vec::new(),
            artifacts: Vec::new(),
        });
        assert_eq!(app.command(create).await, Ok(Reply::Accepted));
    }
    let automation = Command::Automation(auto::Command::Create {
        project: project.id.clone(),
        draft: Draft {
            name: "Deploy finished".into(),
            trigger: Trigger::Webhook,
            action: Action::StartThread {
                template: Template {
                    brief: "Check the deploy".into(),
                    ..Template::default()
                },
            },
        },
    });
    assert!(app.command(automation).await.is_ok());
    // A named swarm with its rules in its Drive, once it has its thread (so nothing about it is
    // still settling while it is exported).
    let parity = ftll_protocol::captain::CaptainId("parity".into());
    let make = Command::Captain(ftll_protocol::captain::Command::Create {
        repositories: Vec::new(),
        captain: parity.clone(),
        project: project.id.clone(),
        name: "Parity".into(),
        settings: Box::new(ftll_protocol::hub::Settings {
            machine: Some("sat-1".into()),
            coalesce_ms: Some(600_000),
            ..Default::default()
        }),
        runs_on: Default::default(),
    });
    assert_eq!(app.command(make).await, Ok(Reply::Accepted));
    let drive = Command::Captain(ftll_protocol::captain::Command::DriveWrite {
        captain: parity.clone(),
        path: "CREW.md".into(),
        text: "Run the parity checker before you report.".into(),
        expected_revision: 0,
    });
    let wrote = app.command(drive).await;
    assert!(wrote.is_ok(), "{wrote:?}");
    let source_dir = root.path().join("commander");
    until("the swarm's thread", async || {
        database(&source_dir)
            .query_row("SELECT thread FROM captains WHERE id = 'parity'", [], |row| {
                row.get::<_, Option<String>>(0)
            })
            .ok()
            .flatten()
    })
    .await;
    let worker = create(&mut app, &project, "sat-2").await;
    let (published, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_artifact",
        json!({ "action": "publish", "slug": "plan", "title": "Plan", "kind": "markdown",
                "content": "# Plan\n\nLogin first.\n" }),
    )
    .await;
    assert!(!error, "{published}");
    let secret = Command::Config(config::Command::SecretSet {
        name: "TOKEN".into(),
        value: SecretValue(SECRET.into()),
    });
    assert!(app.command(secret).await.is_ok());
    let keep = Command::Settings(ftll_protocol::settings::Command::Set {
        key: "backups.keep".into(),
        level: ftll_protocol::settings::Level::Global,
        value: Some(json!(9)),
        expect: None,
    });
    assert!(app.command(keep).await.is_ok());

    // Exported while it runs: the online copy, not a file copy.
    let file = root.path().join("hq.ftll");
    let (from, to) = (source.clone(), file.clone());
    let exported = blocking(move || bundle::export(&from, &to, PASSPHRASE, false, bundle::KeyStore::File))
        .await
        .unwrap();
    assert!(!exported.moved && exported.entries > 3, "{exported:?}");
    let before = dump(&commander).await;
    let bytes = std::fs::read(&file).unwrap();
    for (what, secret) in [
        ("the secret's value", SECRET.as_bytes().to_vec()),
        ("the TLS key", std::fs::read(source.join("tls/key.der")).unwrap()),
        ("the iroh key", std::fs::read(source.join("iroh.key")).unwrap()),
        ("the vault key", std::fs::read(source.join("vault/key")).unwrap()),
        ("the passphrase", PASSPHRASE.as_bytes().to_vec()),
    ] {
        assert!(!contains(&bytes, &secret), "{what} is in the bundle in the clear");
    }

    // Imported elsewhere and started: the same commander.
    let target = root.path().join("elsewhere").join("commander");
    let (from, into) = (file.clone(), target.clone());
    let imported = blocking(move || {
        bundle::import(
            &from,
            &into,
            bundle::KeyStore::File,
            |_| Ok(PASSPHRASE.to_owned().into()),
            |_| {},
        )
    })
    .await
    .unwrap();
    assert_eq!(imported.log, exported.log);
    let moved = Commander::open_with(&target, "hq", None).await.unwrap();
    moved
        .loadouts()
        .set_keychain(ftll_keychain::Keychain::file(&target));
    assert_eq!(
        dump(&moved).await,
        before,
        "the imported commander holds what was exported"
    );
    let empty: Vec<&str> = before
        .iter()
        .filter(|(_, rows)| rows.is_empty())
        .map(|(table, _)| table.as_str())
        .collect();
    assert_eq!(
        empty,
        ["devices"],
        "every kind of state took part (no device was paired)"
    );
    assert_eq!(moved.trust().fingerprint(), commander.trust().fingerprint());
    assert_eq!(moved.log(), commander.log());
    assert_eq!(
        database(&target)
            .query_row(
                "SELECT length(sealed) FROM config_secrets WHERE name = 'TOKEN'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0,
        "the old sealer keeps no second copy"
    );
    assert_eq!(
        ftll_commander::catalog::secrets::reveal(&moved, "TOKEN")
            .await
            .unwrap(),
        SECRET
    );
    // The imported commander serves its artifact and memory through the protocol, as it did.
    let read = ftll_protocol::hub::artifact::Command::Read {
        project: project.id.clone(),
        slug: "plan".into(),
        version: None,
    };
    let reply = ftll_commander::hub::artifact::tool::command(&moved, RequestId("r-read".into()), read).await;
    assert!(matches!(reply, Ok(Reply::Artifact(_))), "{reply:?}");

    // Moved: the source won't start as a commander until `--override`.
    let (from, to) = (source.clone(), root.path().join("moved.ftll"));
    let exported = blocking(move || bundle::export(&from, &to, PASSPHRASE, true, bundle::KeyStore::File))
        .await
        .unwrap();
    assert!(exported.moved);
    let config = ftll_commander::Config::from_args(
        [
            "--data-dir",
            source.to_str().unwrap(),
            "--port",
            "0",
            "--transport",
            "tcp",
        ]
        .map(String::from),
    )
    .unwrap();
    let refused = ftll_commander::run(config, |_| panic!("a moved commander must not listen"))
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("was moved"), "{refused}");
    assert!(backup::moved(&source).unwrap().is_some());
    backup::check_start(&source, true).unwrap();
    assert!(
        backup::moved(&source).unwrap().is_none(),
        "--override takes the marker away"
    );

    // A changed byte, a cut-short file and a wrong passphrase import nothing.
    let mut damaged = bytes.clone();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 0x40;
    let truncated = bytes[..bytes.len() - 100].to_vec();
    let cut_in_an_entry = bytes[..bytes.len() / 3].to_vec();
    for (case, contents, passphrase, says) in [
        ("damaged", damaged, PASSPHRASE, "checksum"),
        ("truncated", truncated, PASSPHRASE, "cut short"),
        ("cut", cut_in_an_entry, PASSPHRASE, "cut short"),
        ("wrong", bytes.clone(), "not the passphrase at all", "passphrase"),
    ] {
        let bad = root.path().join(format!("{case}.ftll"));
        std::fs::write(&bad, contents).unwrap();
        let into = root.path().join(case).join("commander");
        let (from, dir) = (bad.clone(), into.clone());
        let error = blocking(move || {
            bundle::import(
                &from,
                &dir,
                bundle::KeyStore::File,
                |_| Ok(passphrase.to_owned().into()),
                |_| {},
            )
        })
        .await
        .unwrap_err();
        assert!(error.to_string().contains(says), "{case}: {error}");
        assert!(!into.exists(), "{case}: nothing was imported");
        let leftovers = std::fs::read_dir(into.parent().unwrap()).unwrap().count();
        assert_eq!(leftovers, 0, "{case}: no staging folder is left behind");
    }
}

/// The import the kill test runs as a child process and stops at `FTLL_TEST_STOP`. Does nothing in
/// a normal run.
#[test]
fn import_child() {
    let (Ok(file), Ok(dir), Ok(stop)) = (
        std::env::var("FTLL_TEST_BUNDLE"),
        std::env::var("FTLL_TEST_TARGET"),
        std::env::var("FTLL_TEST_STOP"),
    ) else {
        return;
    };
    let _ = bundle::import(
        Path::new(&file),
        Path::new(&dir),
        bundle::KeyStore::File,
        |_| Ok(PASSPHRASE.to_owned().into()),
        |step| {
            let here = match step {
                bundle::Step::Entries(2) => "entries",
                bundle::Step::Staged => "staged",
                _ => "",
            };
            if here == stop {
                // As a kill would: no unwinding, no destructors.
                std::process::abort();
            }
        },
    );
    panic!("the import should have stopped at {stop}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_import_killed_on_the_way_leaves_nothing_and_the_next_one_is_whole() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("hq");
    let commander = Commander::open_with(&source, "hq", None).await.unwrap();
    commander
        .loadouts()
        .set_keychain(ftll_keychain::Keychain::file(&source));
    // A sealed secret (so there is a key to carry) and a blob.
    commander.loadouts().sealer().await.unwrap();
    commander.loadouts().blobs().store(b"a skill file").unwrap();
    drop(commander);
    let file = root.path().join("hq.ftll");
    let (from, to) = (source.clone(), file.clone());
    blocking(move || bundle::export(&from, &to, PASSPHRASE, false, bundle::KeyStore::File))
        .await
        .unwrap();

    let target = root.path().join("new").join("commander");
    for stop in ["entries", "staged"] {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tools::transfer::import_child",
                "--nocapture",
                "--test-threads",
                "1",
            ])
            .env("FTLL_TEST_BUNDLE", &file)
            .env("FTLL_TEST_TARGET", &target)
            .env("FTLL_TEST_STOP", stop)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(!status.success(), "the child stopped at {stop}");
        assert!(!target.exists(), "killed at {stop}, the target is not half there");
    }
    let (from, into) = (file.clone(), target.clone());
    let imported = blocking(move || {
        bundle::import(
            &from,
            &into,
            bundle::KeyStore::File,
            |_| Ok(PASSPHRASE.to_owned().into()),
            |_| {},
        )
    })
    .await
    .unwrap();
    // Whole: every entry, the key filed, and what the killed imports left beside it gone.
    assert!(target.join("commander.sqlite").is_file());
    assert!(target.join("blobs").read_dir().unwrap().count() == 1);
    assert!(
        ftll_keychain::Keychain::file(&target)
            .get(&bundle::key_account(&imported.log))
            .unwrap()
            .is_some()
    );
    let beside: Vec<_> = std::fs::read_dir(target.parent().unwrap())
        .unwrap()
        .map(|item| item.unwrap().file_name())
        .collect();
    assert_eq!(beside, vec![std::ffi::OsString::from("commander")]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn backups_taken_while_threads_write_open_consistent_and_a_cut_restore_finishes() {
    let Fleet {
        commander,
        mut app,
        project,
        _root: root,
        ..
    } = fleet().await;
    let dir = root.path().join("commander");
    let one = create(&mut app, &project, "sat-1").await;
    let two = create(&mut app, &project, "sat-2").await;

    // Two machines' threads write while three backups are taken.
    let writing = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let writer = tokio::spawn({
        let writing = writing.clone();
        let (one, two) = (one.id.clone(), two.id.clone());
        let mut app = app;
        async move {
            let mut n = 0;
            while writing.load(Ordering::Relaxed) {
                for thread in [&one, &two] {
                    let send = Command::MessageSend {
                        thread: thread.clone(),
                        text: format!("message {n}"),
                        attachments: Vec::new(),
                        delivery: Default::default(),
                    };
                    let _ = app.command(send).await;
                }
                n += 1;
            }
            n
        }
    });
    let mut taken = Vec::new();
    for _ in 0..3 {
        let at = dir.clone();
        taken.push(
            blocking(move || backup::take(&at, Reason::Manual, 10))
                .await
                .unwrap(),
        );
    }
    writing.store(false, Ordering::Relaxed);
    let sent = writer.await.unwrap();
    assert!(sent > 0);

    for backup in &taken {
        // A backup's folder is a commander's: open a copy of it as one.
        let copy = root.path().join("opened").join(&backup.name);
        copy_tree(&backup::folder(&dir).join(&backup.name), &copy);
        let opened = copy.clone();
        let core = blocking(move || ftll_commander::Core::open(&opened))
            .await
            .unwrap();
        let shell = core.shell_snapshot().unwrap();
        for thread in &shell.threads {
            let log = core.thread_log(&thread.id).expect("every thread has its mirror");
            let store = core.mirror_store(log).unwrap();
            let snapshot = store.thread_snapshot(&thread.id);
            assert!(matches!(snapshot, Ok(Some(_))), "{}: {snapshot:?}", backup.name);
        }
        let check: String = database(&copy)
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(check, "ok");
    }

    // A restore cut short after its journal is finished by the next start, and the state before
    // it is kept as a backup.
    drop(commander);
    let first = taken[0].name.clone();
    let at = dir.clone();
    let cut = blocking(move || {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            backup::restore(&at, &first, || panic!("the process dies here"))
        }))
    })
    .await;
    assert!(cut.is_err());
    assert!(dir.join(backup::PENDING).is_file());
    let lock = ftll_commander::lock(&dir).unwrap();
    assert!(
        !dir.join(backup::PENDING).exists(),
        "taking the lock finished the restore"
    );
    drop(lock);
    let listed = backup::list(&dir).unwrap();
    assert!(listed.iter().any(|b| b.reason == Reason::BeforeRestore));
    let restored = rusqlite::Connection::open(dir.join("commander.sqlite")).unwrap();
    let original =
        rusqlite::Connection::open(backup::folder(&dir).join(&taken[0].name).join("commander.sqlite"))
            .unwrap();
    assert_eq!(rows(&restored, "mirrors"), rows(&original, "mirrors"));
    assert_eq!(rows(&restored, "machines"), rows(&original, "machines"));
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for item in std::fs::read_dir(from).unwrap() {
        let item = item.unwrap();
        let target = to.join(item.file_name());
        if item.file_type().unwrap().is_dir() {
            copy_tree(&item.path(), &target);
        } else {
            std::fs::copy(item.path(), target).unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_an_admin_can_export_and_stream_a_saved_backup_and_a_bad_download_keeps_the_old_file() {
    use ftll_client::Outbox as _;
    use ftll_protocol::backup as wire;
    use ftll_protocol::machine::Scope;
    use ftll_protocol::{ErrorCode, Request};

    let Fleet {
        _root: root,
        commander,
        addr,
        mut app,
        ..
    } = fleet().await;
    let stored = commander
        .loadouts()
        .blobs()
        .store(&vec![9; 2 * 1024 * 1024])
        .unwrap();
    let Reply::Backup(wire::Reply::Status { status }) =
        app.command(Command::Backup(wire::Command::Now)).await.unwrap()
    else {
        panic!("expected a saved backup")
    };
    assert!(!status.running && status.progress.is_none());
    let name = status.last().unwrap().name.clone();
    let export = Command::Backup(wire::Command::Export { name });
    let (mut operator, _) =
        super::agents::device(&commander, addr, "operator", vec![Scope::Read, Scope::Operate]).await;
    assert_eq!(
        operator.command(export.clone()).await.unwrap_err().code,
        ErrorCode::Forbidden
    );
    let Reply::Backup(wire::Reply::Exported { archive }) = app.command(export).await.unwrap() else {
        panic!("expected an archive")
    };
    let blob = archive.blob.clone();
    assert_eq!(
        operator
            .request(Request::BackupGet { blob: blob.clone() })
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    assert_eq!(
        app.request(Request::BlobGet { blob }).await.unwrap_err().code,
        ErrorCode::NotFound
    );

    let client = ftll_client::Client::start(
        ftll_client::ClientConfig {
            addr,
            launch: None,
            name: "MacBook".into(),
            handshake_timeout: WAIT,
            auth: Some(commander.trust().local_credential()),
            remote: None,
        },
        |_| {},
    )
    .unwrap();
    // Wait for the client link by reading a regular blob.
    tokio::time::timeout(WAIT, client.get_blob(stored))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let dest = root.path().join("saved.ftll-backup");
    let save = || client.save_backup(archive.clone(), dest.clone()).unwrap();
    tokio::time::timeout(WAIT, save())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let mut bytes = std::fs::read(&archive.path).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), bytes);
    bytes[0] ^= 1;
    std::fs::write(&archive.path, bytes).unwrap();
    std::fs::write(&dest, b"keep this file").unwrap();
    let error = tokio::time::timeout(WAIT, save())
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert!(error.message.contains("checksum"), "{error:?}");
    assert_eq!(std::fs::read(dest).unwrap(), b"keep this file");
}
