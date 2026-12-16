//! The desktop edits a satellite checkout and remembers the panel across launches.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use ftll_protocol::settings::{Level, Values};
use ftll_protocol::{Command, Event, Shelf, StreamItem};
use serde_json::{Value, json};

use super::git::{GH, git};
use super::{WAIT, gateway_thread_with, gateway_tool_turn};
use crate::e2e_composer::{PIXEL, run_desktop_at_size};

fn find<'a>(tree: &'a [Value], key: &str) -> Option<&'a Value> {
    tree.iter()
        .find(|e| e["key"] == key && e["inert"] != true && e["exiting"] != true)
}

fn reduce_motion(data: &Path) {
    // A keyed wait sees a row as soon as Rune builds it, even while it is still
    // outside the window. Fade the panel in place for pointer input on every launch.
    let mut device = Values::default();
    device.put("appearance.motion", Level::Global, Some(json!("reduced")));
    fs::create_dir_all(data.join("client")).unwrap();
    fs::write(
        data.join("client/settings.json"),
        serde_json::to_vec(&device).unwrap(),
    )
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/files-panel.sh"]
async fn edit_files_and_restore_the_panel() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let data = root.join("data");
    let repo = root.join("project");
    git(&root, &["init", "-q", "-b", "main", "project"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    let file = repo.join("src/main.rs");
    fs::create_dir(repo.join("src")).unwrap();
    fs::write(&file, "fn main() {}").unwrap();
    fs::write(repo.join("README.md"), "# Marigold\n").unwrap();
    fs::write(repo.join("pixel.png"), PIXEL).unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "Start project"]);
    let gh = root.join("gh");
    fs::write(&gh, GH).unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    let (up, mut app, thread) = gateway_thread_with(&data, &repo, |cmd| {
        cmd.env("OPENCODE_FLAGS", "todo")
            .env("FTLL_GH", &gh)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
    })
    .await;
    let id = thread.id;
    gateway_tool_turn(&mut app, &id,
        "Use todowrite to record one pending task, 'Check main'. Leave it pending for my next message. Use no other tools and reply with just Ready.",
        &["todo", "todowrite"]).await;
    reduce_motion(&data);
    // Leave room to dock the panel beside the sidebar and transcript.
    let desktop = async |script| run_desktop_at_size(&data, up.addr, script, "1540x900").await;
    let (closed, reopened) = desktop(json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"key":"panel-toggle","wait_s":60},
        {"t":0.3,"type":"move","key":"diff-tab","wait_s":60},
        {"t":0.4,"key":"panel-tab-terminal","wait_s":60},
        {"t":0.5,"type":"move","key":"terminal","wait_s":60},
        {"t":0.6,"key":"panel-tab-plan","wait_s":60},
        {"t":0.7,"type":"move","key":"plan-0","wait_s":60},
        {"t":0.8,"key":"panel-tab-pr","wait_s":60},
        {"t":0.9,"type":"move","key":"pr-tab","wait_s":60},
        {"t":1.0,"key":"panel-tab-details","wait_s":60},
        {"t":1.1,"type":"move","key":"details","wait_s":60},
        {"t":1.2,"key":"panel-tab-files","wait_s":60},
        {"t":1.3,"type":"move","key":"tree-src","wait_s":60},
        {"t":1.4,"type":"drag","key":"panel-grip","dx":80,"dur":0.25},
        {"t":1.8,"key":"panel-close","wait_s":60},
        {"t":2.1,"type":"mark","name":"before"},
        {"t":2.2,"key":"panel-toggle","wait_s":60},
        {"t":2.3,"type":"move","key":"tree-src","wait_s":60},
        {"t":2.6,"type":"mark","name":"after"}
    ]))
    .await;
    assert!(find(&closed, "git-panel").is_none());
    let width = |tree: &[Value]| find(tree, "git-panel").unwrap()["rect"][2].as_f64().unwrap();
    let dragged = width(&reopened);
    assert!((dragged - 590.).abs() <= 1., "dragged to {dragged}");
    println!("Diff, Terminal, Plan, PR, Details and Files opened. Reopened Files at {dragged} pt.");

    let (restored, saved) = desktop(json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"key":"panel-toggle","wait_s":60},
        {"t":0.3,"type":"move","key":"tree-src","wait_s":60},
        {"t":0.6,"type":"mark","name":"before"},
        {"t":0.7,"key":"tree-README.md","wait_s":60},
        {"t":0.8,"type":"move","key":"files-markdown-scroll","wait_s":60},
        {"t":0.9,"key":"files-markdown-source","wait_s":60},
        {"t":1.0,"type":"move","key":"files-code","wait_s":60},
        {"t":1.1,"key":"files-back","wait_s":60},
        {"t":1.2,"key":"tree-pixel.png","wait_s":60},
        {"t":1.3,"type":"move","key":"files-image","wait_s":60},
        {"t":1.4,"key":"files-zoom-100%","wait_s":60},
        {"t":1.5,"type":"move","key":"files-image-actual","wait_s":60},
        {"t":1.6,"key":"files-zoom-Fit","wait_s":60},
        {"t":1.7,"type":"move","key":"files-image-fit","wait_s":60},
        {"t":1.8,"key":"files-back","wait_s":60},
        {"t":1.9,"key":"tree-src","wait_s":60},
        {"t":2.0,"key":"tree-src/main.rs","wait_s":60},
        {"t":2.1,"type":"move","key":"files-code","wait_s":60},
        {"t":2.2,"key":"files-edit","wait_s":60},
        {"t":2.3,"type":"move","key":"files-editor","wait_s":60},
        {"t":2.4,"type":"key","name":"a","cmd":true},
        {"t":2.5,"type":"type","text":"fn saved() {}","every":0.003},
        {"t":2.7,"key":"files-save","wait_s":60},
        {"t":2.8,"type":"move","key":"files-code","wait_s":60},
        {"t":2.9,"type":"mark","name":"after"}
    ]))
    .await;
    assert_eq!(width(&restored), dragged);
    assert!(find(&restored, "files-tree").is_some() && find(&saved, "files-code").is_some());
    assert_eq!(fs::read(&file).unwrap(), b"fn saved() {}");
    println!(
        "Files and width survived relaunch. Previewed Markdown, source and PNG. Verified saved Rust bytes."
    );

    let (hits, editors) = desktop(json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"key":"panel-toggle","wait_s":60},
        {"t":0.3,"key":"files-search-input","wait_s":60},
        {"t":0.4,"type":"type","text":"main","every":0.01},
        {"t":0.5,"type":"move","key":"files-name-src/main.rs","wait_s":60},
        {"t":0.6,"key":"files-mode-Contents","wait_s":60},
        {"t":0.7,"key":"files-search-input-clear","wait_s":60},
        {"t":0.8,"type":"type","text":"saved","every":0.01},
        {"t":0.9,"type":"move","key":"hit-src/main.rs-1","wait_s":60},
        {"t":1.0,"type":"mark","name":"before"},
        {"t":1.1,"key":"hit-src/main.rs-1","wait_s":60},
        {"t":1.2,"type":"move","key":"chunk-0","wait_s":60},
        {"t":1.3,"key":"files-back","wait_s":60},
        {"t":1.4,"key":"files-search-input-clear","wait_s":60},
        {"t":1.5,"key":"files-goto","wait_s":60},
        {"t":1.6,"type":"type","text":"main.rs","every":0.01},
        {"t":1.8,"key":"goto-src/main.rs","wait_s":60},
        {"t":1.9,"key":"files-open-in-more","wait_s":60},
        {"t":2.0,"type":"move","key":"open-in-files","wait_s":60},
        {"t":2.1,"type":"mark","name":"after"}
    ]))
    .await;
    assert!(find(&hits, "hit-file-src/main.rs").is_some());
    assert!(find(&editors, "open-in-files").is_some());
    println!("Found the saved line by name and content. Go to file opened main.rs and listed its editors.");

    // Both folders belong to this disposable checkout. The unreadable one is still
    // visible in its parent, so it exercises the real satellite's list failure.
    let blocked = repo.join("unreadable");
    fs::create_dir(repo.join("empty")).unwrap();
    fs::create_dir(&blocked).unwrap();
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o000)).unwrap();
    let (empty, failed) = desktop(json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"key":"panel-toggle","wait_s":60},
        {"t":0.3,"key":"tree-empty","wait_s":60},
        {"t":0.4,"type":"move","key":"files-up","wait_s":60},
        {"t":0.5,"type":"mark","name":"before"},
        {"t":0.6,"key":"files-up","wait_s":60},
        {"t":0.7,"key":"tree-unreadable","wait_s":60},
        {"t":0.8,"key":"files-retry","wait_s":60},
        {"t":0.9,"type":"move","key":"files-failed","wait_s":60},
        {"t":1.0,"type":"mark","name":"after"}
    ]))
    .await;
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(find(&empty, "files-empty").is_some());
    assert!(find(&failed, "files-retry").is_some());
    println!("Returned from an empty folder and retried an unreadable folder.");

    // Pin only after the editor has a draft. The new group acknowledges the external writer,
    // so the stale save cannot race either the initial read or the replacement.
    let writer = async {
        loop {
            if let StreamItem::Event(record) = app.next_item().await
                && let Event::ThreadPlaced { thread, place } = record.event
                && thread == id
                && place.shelf == Shelf::Pinned
            {
                break;
            }
        }
        fs::write(&file, "fn external() {}").unwrap();
        app.command(Command::ThreadGroupSet {
            thread: id.clone(),
            group: Some("Replaced".into()),
        })
        .await
        .unwrap();
    };
    let stale = desktop(json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"key":"panel-toggle","wait_s":60},
        {"t":0.3,"key":"tree-src","wait_s":60},
        {"t":0.4,"key":"tree-src/main.rs","wait_s":60},
        {"t":0.5,"key":"files-edit","wait_s":60},
        {"t":0.6,"type":"move","key":"files-editor","wait_s":60},
        {"t":0.7,"type":"key","name":"a","cmd":true},
        {"t":0.8,"type":"type","text":"fn draft() {}","every":0.003},
        {"t":1.0,"key":format!("thread-menu-{id}"),"wait_s":60},
        {"t":1.1,"key":"menu-pin","wait_s":60},
        {"t":1.2,"type":"move","key":"group-named-replaced","wait_s":60},
        {"t":1.3,"type":"mark","name":"before"},
        {"t":1.4,"key":"files-save","wait_s":60},
        {"t":1.5,"type":"move","key":"files-save-error","wait_s":60},
        {"t":1.6,"type":"mark","name":"after"}
    ]));
    let ((draft, conflict), result) = tokio::join!(stale, tokio::time::timeout(WAIT, writer));
    result.expect("editor signalled its draft was ready");
    for tree in [&draft, &conflict] {
        assert!(find(tree, "files-editor").is_some());
        assert!(
            tree.iter()
                .any(|e| e["key"] == "input" && e["text"] == "fn draft() {}")
        );
    }
    assert!(find(&conflict, "files-reload").is_some());
    assert!(
        conflict
            .iter()
            .any(|e| e["text"].as_str().is_some_and(|s| s.contains("changed on disk")))
    );
    assert_eq!(fs::read(&file).unwrap(), b"fn external() {}");
    println!("The stale save showed a conflict and Reload, leaving the external edit intact.");
    up.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/files-panel.sh"]
async fn split_and_restore_real_terminals() {
    let data = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    git(project.path(), &["init", "-q", "-b", "main"]);
    // A real PTY with predictable output and no login files. The process exits only after input.
    let shell = data.path().join("check");
    fs::write(
        &shell,
        r#"#!/bin/sh
printf '$ '
read -r task
printf 'finished %s\n' "$task"
"#,
    )
    .unwrap();
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o700)).unwrap();
    let (up, _app, thread) = gateway_thread_with(data.path(), project.path(), |cmd| {
        cmd.env("SHELL", &shell);
    })
    .await;
    reduce_motion(data.path());
    let (full, split) = run_desktop_at_size(
        data.path(),
        up.addr,
        json!([
            {"t":0.1,"key":format!("thread-{}", thread.id),"wait_s":60},
            {"t":0.2,"type":"move","key":"transcript-empty","wait_s":60},
            {"t":0.3,"type":"key","name":"j","cmd":true},
            {"t":0.4,"focus_key":"terminal-pane-1","wait_s":60},
            {"t":0.5,"type":"type","text":"tests","every":0.01},
            {"t":0.6,"type":"key","name":"Enter"},
            {"t":0.7,"type":"move","key":"terminal-dismiss-1","wait_s":60},
            {"t":0.8,"key":"terminal-split-down","wait_s":60},
            {"t":0.9,"key":"terminal-maximize-2","wait_s":60},
            {"t":1.0,"focus_key":"terminal-pane-2","wait_s":60},
            {"t":1.1,"type":"mark","name":"before"},
            {"t":1.2,"key":"terminal-maximize-2","wait_s":60},
            {"t":1.3,"key":"terminal-new","wait_s":60},
            {"t":1.4,"type":"move","key":"terminal-pane-3","wait_s":60},
            {"t":1.5,"key":"terminal-tab-1","wait_s":60},
            {"t":1.6,"focus_key":"terminal-pane-2","wait_s":60},
            {"t":1.7,"type":"type","text":"status","every":0.01},
            {"t":1.8,"type":"key","name":"Enter"},
            {"t":1.9,"type":"move","key":"terminal-dismiss-2","wait_s":60},
            {"t":2.0,"type":"mark","name":"after"}
        ]),
        "1540x900",
    )
    .await;
    assert!(find(&full, "terminal-pane-1").is_none());
    assert!(find(&full, "terminal-pane-2").is_some());
    assert!(find(&split, "terminal-pane-1").is_some());
    assert!(find(&split, "terminal-pane-2").is_some());
    for line in ["finished tests", "finished status"] {
        assert!(
            split
                .iter()
                .any(|el| el["text"].as_str().is_some_and(|s| s.contains(line))),
            "{line}"
        );
    }
    println!("Two PTYs received separate commands across maximize, restore and a tab switch.");
    up.stop();
}
