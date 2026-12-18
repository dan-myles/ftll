use std::path::Path;

use ftll_protocol::files::{self, Body, EntryKind, Scope};
use ftll_protocol::{Command, ErrorCode, Project, Reply, Request, RequestId};
use ftll_testkit::{Client, Daemon};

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
