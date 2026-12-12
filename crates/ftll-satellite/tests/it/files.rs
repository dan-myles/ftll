//! Workspace files on a satellite: paths stay inside the folder (symlinks and `..` included),
//! saves check the file's hash, the index follows file events without walking again, content
//! search streams and stops when unsubscribed, and the caps hold on a generated 100,000-file
//! folder.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ftll_protocol::files::{self, Body, EntryKind, GrepQuery, GrepStop, Scope};
use ftll_protocol::{Command, ErrorCode, Project, Reply, Request, RequestId, StreamItem};
use ftll_satellite::files::Limits;
use ftll_testkit::{Client, Daemon};

/// Long enough that only a real hang fails a wait.
const WAIT: Duration = Duration::from_secs(60);

fn write(dir: &Path, file: &str, text: &str) {
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn git_init(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(["init", "-q", "-b", "main"])
        .output()
        .unwrap();
    assert!(out.status.success());
}

async fn add(client: &mut Client, path: &Path) -> Project {
    match client
        .command(Command::ProjectAdd {
            path: path.to_str().unwrap().into(),
        })
        .await
        .unwrap()
    {
        Reply::Project { project } => project,
        other => panic!("unexpected {other:?}"),
    }
}

async fn files(
    client: &mut Client,
    command: files::Command,
) -> Result<files::Reply, ftll_protocol::RpcError> {
    client
        .command(Command::Files(command))
        .await
        .map(|reply| match reply {
            Reply::Workspace(reply) => reply,
            other => panic!("unexpected {other:?}"),
        })
}

async fn read(
    client: &mut Client,
    scope: &Scope,
    path: &str,
) -> Result<files::FileContent, ftll_protocol::RpcError> {
    files(
        client,
        files::Command::Read {
            scope: scope.clone(),
            path: path.into(),
        },
    )
    .await
    .map(|reply| match reply {
        files::Reply::Content { file } => file,
        other => panic!("unexpected {other:?}"),
    })
}

async fn find(client: &mut Client, scope: &Scope, query: &str) -> (Vec<String>, u32, bool) {
    match files(
        client,
        files::Command::Find {
            scope: scope.clone(),
            query: query.into(),
            limit: 50,
        },
    )
    .await
    .unwrap()
    {
        files::Reply::Found {
            matches,
            indexed,
            complete,
        } => (matches.into_iter().map(|m| m.path).collect(), indexed, complete),
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn paths_stay_inside_the_folder_and_a_stale_save_is_refused() {
    let data = tempfile::tempdir().unwrap();
    let place = tempfile::tempdir().unwrap();
    let root = place.path().join("app");
    let outside = place.path().join("outside");
    write(&outside, "secret.txt", "keep out");
    git_init(&root);
    write(&root, ".gitignore", "target/\n");
    write(&root, "src/main.rs", "fn main() {}\n");
    write(&root, "target/debug/app", "built");
    std::fs::write(root.join("logo.png"), b"\x89PNG\r\n\x1a\nfake").unwrap();
    std::fs::write(root.join("blob.bin"), [0u8, 1, 2, 3]).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), root.join("secret-link")).unwrap();
        // A relative symlink inside the folder is followed; an absolute one, like any absolute
        // path, is refused by the capability and shows as a link.
        std::os::unix::fs::symlink("src", root.join("inner")).unwrap();
    }
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add(&mut client, &root).await;
    let scope = Scope::Project(project.id.clone());

    let files::Reply::Entries { entries, .. } = files(
        &mut client,
        files::Command::List {
            scope: scope.clone(),
            dir: String::new(),
        },
    )
    .await
    .unwrap() else {
        panic!("not entries")
    };
    let shown: Vec<(String, EntryKind, bool)> = entries
        .iter()
        .map(|e| (e.name.clone(), e.kind, e.ignored))
        .collect();
    assert_eq!(
        shown.first().map(|e| e.1),
        Some(EntryKind::Dir),
        "folders first: {shown:?}"
    );
    assert!(
        shown.contains(&("target".into(), EntryKind::Dir, true)),
        "{shown:?}"
    );
    assert!(
        shown.contains(&("src".into(), EntryKind::Dir, false)),
        "{shown:?}"
    );
    assert!(!shown.iter().any(|e| e.0 == ".git"), "{shown:?}");
    #[cfg(unix)]
    {
        assert!(
            shown.contains(&("escape".into(), EntryKind::Link, false)),
            "{shown:?}"
        );
        assert!(
            shown.contains(&("inner".into(), EntryKind::Dir, false)),
            "{shown:?}"
        );
    }

    // Out of the folder, every way: `..`, absolute, a symlink out, git's own folder.
    for (path, code) in [
        ("../outside/secret.txt", ErrorCode::Forbidden),
        ("src/../../outside/secret.txt", ErrorCode::Forbidden),
        ("/etc/hosts", ErrorCode::BadRequest),
        (".git/config", ErrorCode::Forbidden),
        #[cfg(unix)]
        ("escape/secret.txt", ErrorCode::Forbidden),
        #[cfg(unix)]
        ("secret-link", ErrorCode::Forbidden),
    ] {
        let error = read(&mut client, &scope, path).await.unwrap_err();
        assert_eq!(error.code, code, "{path}: {error}");
    }
    #[cfg(unix)]
    assert!(matches!(
        read(&mut client, &scope, "inner/main.rs").await.unwrap().body,
        Body::Text { .. }
    ));
    assert!(matches!(
        read(&mut client, &scope, "logo.png").await.unwrap().body,
        Body::Image { .. }
    ));
    assert_eq!(
        read(&mut client, &scope, "blob.bin").await.unwrap().body,
        Body::Binary
    );

    // Saves: a stale hash is refused and changes nothing; the right one saves once, even when
    // two saves of it race and when the same request comes again.
    let opened = read(&mut client, &scope, "src/main.rs").await.unwrap();
    let stale = files(
        &mut client,
        files::Command::Write {
            scope: scope.clone(),
            path: "src/main.rs".into(),
            text: "fn main() { lost(); }\n".into(),
            base: "0".repeat(64),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(stale.code, ErrorCode::Conflict);
    assert!(stale.message.contains("changed on disk"), "{}", stale.message);
    assert_eq!(
        std::fs::read_to_string(root.join("src/main.rs")).unwrap(),
        "fn main() {}\n"
    );
    let save = |text: &str| {
        Request::Command(Command::Files(files::Command::Write {
            scope: scope.clone(),
            path: "src/main.rs".into(),
            text: text.into(),
            base: opened.hash.clone(),
        }))
    };
    let mut other = Client::connect(daemon.addr).await;
    let id: RequestId = "save-1".into();
    let (first, second) = tokio::join!(
        client.request_as(id.clone(), save("fn main() { one(); }\n")),
        other.request(save("fn main() { two(); }\n")),
    );
    let outcomes = [first.clone(), second];
    assert_eq!(
        outcomes.iter().filter(|o| o.is_ok()).count(),
        1,
        "exactly one save wins: {outcomes:?}"
    );
    let on_disk = std::fs::read_to_string(root.join("src/main.rs")).unwrap();
    let again = client.request_as(id, save("fn main() { one(); }\n")).await;
    assert_eq!(again, first, "a repeated request replays its first outcome");
    assert_eq!(
        std::fs::read_to_string(root.join("src/main.rs")).unwrap(),
        on_disk
    );
    #[cfg(unix)]
    {
        let through = files(
            &mut client,
            files::Command::Write {
                scope: scope.clone(),
                path: "escape/secret.txt".into(),
                text: "pwned".into(),
                base: String::new(),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(through.code, ErrorCode::Forbidden);
        assert_eq!(
            std::fs::read_to_string(outside.join("secret.txt")).unwrap(),
            "keep out"
        );

        // Dreaming: code drift (N3/S5). What memory cites is there only inside the folder.
        use files::Citation;
        let exist = |paths: &[&str]| files::Command::Exist {
            scope: scope.clone(),
            paths: paths.iter().map(|p| Citation::Path((*p).to_owned())).collect(),
        };
        let files::Reply::Missing {
            missing,
            unchecked: 0,
        } = files(
            &mut client,
            exist(&["src/main.rs", "src/gone.rs", "inner/main.rs"]),
        )
        .await
        .unwrap()
        else {
            panic!("missing paths")
        };
        assert_eq!(missing, [Citation::Path("src/gone.rs".into())]);
        std::fs::File::create(root.join("large.rs"))
            .unwrap()
            .set_len(files::MAX_GREP_FILE + 1)
            .unwrap();
        let symbol = |path: &str, name: &str| Citation::Symbol {
            path: path.into(),
            name: name.into(),
        };
        let reply = files(
            &mut client,
            files::Command::Exist {
                scope: scope.clone(),
                paths: vec![
                    symbol("src/main.rs", "main"),
                    symbol("inner/main.rs", "mai"),
                    symbol("blob.bin", "missing"),
                    symbol("large.rs", "missing"),
                ],
            },
        )
        .await
        .unwrap();
        assert_eq!(
            reply,
            files::Reply::Missing {
                missing: vec![symbol("inner/main.rs", "mai")],
                unchecked: 2,
            }
        );
        for outside in ["../outside/secret.txt", "escape/secret.txt", "/etc/hosts"] {
            let error = files(&mut client, exist(&["src/gone.rs", outside]))
                .await
                .unwrap_err();
            assert!(
                matches!(error.code, ErrorCode::Forbidden | ErrorCode::BadRequest),
                "{error}"
            );
        }
        let too_many = files(
            &mut client,
            files::Command::Exist {
                scope: scope.clone(),
                paths: vec![Citation::Path("a".into()); files::MAX_EXIST + 1],
            },
        )
        .await
        .unwrap_err();
        assert_eq!(too_many.code, ErrorCode::BadRequest);
    }
    daemon.stop();
}

/// Waits until `check` holds, re-checking after each change the index applies.
async fn until_index(daemon: &Daemon, root: &Path, mut check: impl AsyncFnMut() -> bool) {
    let index = daemon.orchestrator.files.index(root);
    let mut changes = index.changes();
    tokio::time::timeout(WAIT, async {
        loop {
            changes.borrow_and_update();
            if check().await {
                return;
            }
            changes.changed().await.unwrap();
        }
    })
    .await
    .expect("the index caught up");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_index_follows_file_events_without_walking_again() {
    let data = tempfile::tempdir().unwrap();
    let place = tempfile::tempdir().unwrap();
    let root = place.path().join("app");
    git_init(&root);
    let root: PathBuf = root.canonicalize().unwrap();
    write(&root, ".gitignore", "target/\n");
    write(&root, "src/main.rs", "fn main() {}\n");
    write(&root, "src/orchestrator.rs", "\n");
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add(&mut client, &root).await;
    let scope = Scope::Project(project.id.clone());

    let (found, _, complete) = find(&mut client, &scope, "orch").await;
    assert_eq!(found.first().map(String::as_str), Some("src/orchestrator.rs"));
    assert!(complete);
    for query in ["o", "or", "orc", "orch", "orche"] {
        find(&mut client, &scope, query).await;
    }

    // A new file, a new folder with a file in it, and an ignored file appear; a removed one goes.
    write(&root, "src/fresh_thing.rs", "\n");
    write(&root, "docs/deep/notes.md", "\n");
    write(&root, "target/new.rs", "\n");
    until_index(&daemon, &root, async || {
        let (found, ..) = find(&mut client, &scope, "").await;
        found.contains(&"src/fresh_thing.rs".into()) && found.contains(&"docs/deep/notes.md".into())
    })
    .await;
    let (all, ..) = find(&mut client, &scope, "").await;
    assert!(!all.iter().any(|p| p.starts_with("target")), "ignored: {all:?}");
    std::fs::remove_file(root.join("src/fresh_thing.rs")).unwrap();
    until_index(&daemon, &root, async || {
        !find(&mut client, &scope, "")
            .await
            .0
            .contains(&"src/fresh_thing.rs".into())
    })
    .await;
    std::fs::remove_dir_all(root.join("docs")).unwrap();
    until_index(&daemon, &root, async || {
        !find(&mut client, &scope, "")
            .await
            .0
            .iter()
            .any(|p| p.starts_with("docs"))
    })
    .await;
    let index = daemon.orchestrator.files.index(&root);
    assert_eq!(
        index.walks.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "every search and change after the first walk used the index"
    );

    // Content search reads what the index holds, and passes over a file past the byte cap.
    write(
        &root,
        "src/big.txt",
        &"fn main\n".repeat(files::MAX_GREP_FILE as usize / 8 + 64),
    );
    until_index(&daemon, &root, async || {
        find(&mut client, &scope, "")
            .await
            .0
            .contains(&"src/big.txt".into())
    })
    .await;
    let id: RequestId = "grep-small".into();
    client
        .request_as(
            id.clone(),
            Request::SubscribeGrep {
                scope: scope.clone(),
                query: GrepQuery {
                    pattern: "fn main".into(),
                    regex: false,
                    case_sensitive: false,
                },
            },
        )
        .await
        .unwrap();
    let (hits, done) = grep_all(&mut client, &id).await;
    let paths: Vec<&str> = hits.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["src/main.rs"]);
    assert_eq!(hits[0].matches[0].line, 1);
    assert_eq!(hits[0].matches[0].ranges, [(0, 7)]);
    assert_eq!((done.skipped, done.stopped, done.partial), (1, None, false));
    let bad = client
        .request(Request::SubscribeGrep {
            scope: scope.clone(),
            query: GrepQuery {
                pattern: "(".into(),
                regex: true,
                case_sensitive: false,
            },
        })
        .await
        .unwrap_err();
    assert_eq!(bad.code, ErrorCode::BadRequest);
    daemon.stop();
}

/// A folder of `count` files (100 folders of `count / 100`), each a few lines with `needle` in
/// it, made once per target folder and kept: generated, never committed.
fn fixture(count: usize) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("files-fixture-{count}"));
    let done = root.join(".made");
    if done.exists() {
        return root.canonicalize().unwrap();
    }
    let _ = std::fs::remove_dir_all(&root);
    let per = count / 100;
    std::thread::scope(|scope| {
        for chunk in 0..8 {
            let root = &root;
            scope.spawn(move || {
                for dir in (chunk..100).step_by(8) {
                    let folder = root.join(format!("pkg{dir:02}/src"));
                    std::fs::create_dir_all(&folder).unwrap();
                    for n in 0..per {
                        std::fs::write(
                            folder.join(format!("module_{n:04}.rs")),
                            format!("// file {dir} {n}\nfn f() {{ needle(); }}\n"),
                        )
                        .unwrap();
                    }
                }
            });
        }
    });
    std::fs::write(&done, "").unwrap();
    root.canonicalize().unwrap()
}

/// Every batch of content search `id`, through its last.
async fn grep_all(client: &mut Client, id: &RequestId) -> (Vec<files::GrepFile>, files::GrepDone) {
    let mut found = Vec::new();
    loop {
        let (from, item) = client.next_stream_within(WAIT).await;
        if &from != id {
            continue;
        }
        let StreamItem::Grep(batch) = item else {
            panic!("not a search batch: {item:?}")
        };
        found.extend(batch.files);
        if let Some(done) = batch.done {
            return (found, done);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_a_100k_file_folder_the_caps_hold_and_a_search_stops_when_unsubscribed() {
    let root = fixture(100_000);
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    daemon.orchestrator.files.set_limits(Limits {
        max_paths: 50_000,
        ..Limits::default()
    });
    let mut client = Client::connect(daemon.addr).await;
    let project = add(&mut client, &root).await;
    let scope = Scope::Project(project.id.clone());

    // The index stops at its cap and says so.
    let (found, indexed, complete) = find(&mut client, &scope, "module_0042").await;
    assert_eq!(indexed, 50_000);
    assert!(!complete);
    assert!(!found.is_empty());

    // The match cap ends a search that would match everywhere.
    let query = GrepQuery {
        pattern: "needle".into(),
        regex: false,
        case_sensitive: false,
    };
    let id: RequestId = "grep-1".into();
    let reply = client
        .request_as(
            id.clone(),
            Request::SubscribeGrep {
                scope: scope.clone(),
                query: query.clone(),
            },
        )
        .await
        .unwrap();
    assert_eq!(reply, Reply::Subscribed);
    let (hits, done) = grep_all(&mut client, &id).await;
    let matched: u32 = hits.iter().map(|f| f.matches.len() as u32).sum();
    assert_eq!(done.stopped, Some(GrepStop::Matches));
    assert!(done.partial, "the index was cut, so the search says so");
    assert!((files::MAX_GREP_MATCHES..files::MAX_GREP_MATCHES + 100).contains(&matched));

    // A search that finds nothing reads every file, unless it is stopped: unsubscribing ends it
    // well before that.
    let before = daemon
        .orchestrator
        .files
        .greps
        .read
        .load(std::sync::atomic::Ordering::SeqCst);
    let id: RequestId = "grep-2".into();
    let nothing = GrepQuery {
        pattern: "no such text anywhere".into(),
        ..query.clone()
    };
    client
        .request_as(
            id.clone(),
            Request::SubscribeGrep {
                scope: scope.clone(),
                query: nothing,
            },
        )
        .await
        .unwrap();
    client
        .request(Request::Unsubscribe { subscription: id })
        .await
        .unwrap();
    tokio::time::timeout(WAIT, daemon.orchestrator.files.greps.idle())
        .await
        .expect("the search stopped");
    let read = daemon
        .orchestrator
        .files
        .greps
        .read
        .load(std::sync::atomic::Ordering::SeqCst)
        - before;
    assert!(read < 50_000, "the search stopped early, after {read} files");

    // The time budget ends a search too.
    daemon.orchestrator.files.set_limits(Limits {
        max_paths: 50_000,
        grep_budget: Duration::from_millis(1),
    });
    let id: RequestId = "grep-3".into();
    client
        .request_as(
            id.clone(),
            Request::SubscribeGrep {
                scope: scope.clone(),
                query: GrepQuery {
                    pattern: "nowhere at all".into(),
                    ..query
                },
            },
        )
        .await
        .unwrap();
    let (_, done) = grep_all(&mut client, &id).await;
    assert_eq!(done.stopped, Some(GrepStop::Budget));
    daemon.stop();
}

/// ⌘P's budget: each keystroke's search over 100,000 indexed files, through the link, under 5 ms.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-satellite --test it files::file_search_budget -- --nocapture"
)]
async fn file_search_budget() {
    let root = fixture(100_000);
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add(&mut client, &root).await;
    let scope = Scope::Project(project.id.clone());
    let (_, indexed, _) = find(&mut client, &scope, "").await;
    assert!(indexed > 100_000, "{indexed}");
    let typed = "pkg42/src/module_0815";
    let mut worst = Duration::ZERO;
    let mut times = Vec::new();
    for round in 0..5 {
        for end in 1..=typed.len() {
            let start = Instant::now();
            let (found, ..) = find(&mut client, &scope, &typed[..end]).await;
            let took = start.elapsed();
            if round > 0 {
                times.push(took);
                worst = worst.max(took);
            }
            assert!(!found.is_empty());
        }
    }
    times.sort();
    let p50 = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    println!("file search over {indexed} paths: p50 {p50:?}, p95 {p95:?}, worst {worst:?}");
    assert!(p95 < Duration::from_millis(5), "p95 {p95:?}");
    daemon.stop();
}
