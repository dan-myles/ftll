//! Settings in the real desktop and a disposable local Construct. No model calls.
#![cfg(target_os = "macos")]

use super::e2e_composer::{run_desktop_at_size, start};
use ftll_protocol::{
    Command, Project, Reply,
    settings::{self, Level, Values},
};
use ftll_testkit::Client;
use serde_json::json;

// Give the desktop a project so it opens the workspace instead of setup.
async fn add_project(client: &mut Client, folder: &std::path::Path) -> Project {
    let Reply::Project { project } = client
        .command(Command::ProjectAdd {
            path: folder.canonicalize().unwrap().display().to_string(),
        })
        .await
        .unwrap()
    else {
        panic!("expected a project")
    };
    project
}

async fn construct_values(client: &mut Client) -> Values {
    let Reply::Settings(settings::Reply::Values { values }) = client
        .command(Command::Settings(settings::Command::Get))
        .await
        .unwrap()
    else {
        panic!("reading saved settings")
    };
    values
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop and OpenCode, run scripts/e2e/settings-ui.sh updates"]
async fn review_the_installed_fleet_without_starting_an_update() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client) = start(data.path()).await;
    let project = add_project(&mut client, folder.path()).await;
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.5,"key":"settings-all","wait_s":60},
        {"t":0.8,"key":"settings-go-updates","wait_s":60},
        {"t":1.2,"key":"update-all-machines","wait_s":60},
        {"t":1.5,"type":"move","key":"review-construct","wait_s":60},
        {"t":1.9,"type":"mark","name":"before"},
        {"t":2.1,"key":"update-close","wait_s":60},
        {"t":2.6,"type":"move","key":"update-check","wait_s":60},
        {"t":2.9,"type":"mark","name":"after"}
    ]);
    let (review, page) = run_desktop_at_size(data.path(), up.1, script, "1440x1050").await;
    assert!(review.iter().any(|e| e["key"] == "update-review-sheet"));
    assert!(review.iter().any(|e| e["key"] == "review-construct"));
    assert!(!review.iter().any(|e| e["key"] == "update-start"));
    assert!(!page.iter().any(|e| e["key"] == "update-review-sheet"));
    assert!(page.iter().any(|e| e["key"] == "update-machine-construct"));
    let Reply::Release(ftll_protocol::update::Reply::Status { status }) = client
        .command(Command::Update(ftll_protocol::update::Command::Status))
        .await
        .unwrap()
    else {
        panic!("release status")
    };
    assert!(status.fleet.is_none());
    println!(
        "Settings → Updates → View all machines showed the current Construct once. Done closed the review without starting a rollout."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop and OpenCode, run scripts/e2e/settings-ui.sh"]
async fn directory_search_opens_the_matching_control_and_recovers_from_no_results() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client) = start(data.path()).await;
    let project = add_project(&mut client, folder.path()).await;
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.5,"key":"settings-all","wait_s":60},
        {"t":0.8,"key":"settings-go-updates","wait_s":60},
        {"t":1.0,"type":"move","key":"settings-page-updates","wait_s":60},
        {"t":1.2,"key":"settings-all","wait_s":60},
        {"t":1.5,"focus_key":"settings-filter","wait_s":60},
        {"t":1.6,"type":"type","text":"editor","every":0.065},
        {"t":2.2,"type":"move","key":"result-editor.default","wait_s":60},
        {"t":2.4,"type":"mark","name":"before"},
        {"t":2.6,"key":"open-setting-editor.default","wait_s":60},
        {"t":2.9,"type":"move","key":"choose-editor.default","wait_s":60},
        {"t":3.1,"key":"settings-find","wait_s":60},
        {"t":3.3,"focus_key":"settings-search","wait_s":60},
        {"t":3.5,"type":"paste","text":"worktree"},
        {"t":3.7,"key":"open-setting-git.branch_prefix","wait_s":60},
        {"t":4.0,"type":"move","key":"field-git.branch_prefix","wait_s":60},
        {"t":4.2,"key":"settings-find","wait_s":60},
        {"t":4.4,"focus_key":"settings-search","wait_s":60},
        {"t":4.6,"type":"paste","text":"shell theme"},
        {"t":4.9,"key":"settings-clear-results","wait_s":60},
        {"t":5.3,"type":"mark","name":"after"}
    ]);
    let (matches, cleared) = run_desktop_at_size(data.path(), up.1, script, "1440x1050").await;
    assert!(
        matches
            .iter()
            .any(|e| e["key"] == "settings-search" && e["text"] == "editor")
    );
    assert!(matches.iter().any(|e| e["key"] == "result-editor.default"));
    assert!(!matches.iter().any(|e| e["key"] == "settings-directory"));
    assert!(cleared.iter().any(|e| e["key"] == "settings-search"
        && e["focused"] == true
        && e["text"].as_str().unwrap_or_default().is_empty()));
    assert!(
        !cleared
            .iter()
            .any(|e| e["key"] == "settings-no-results" || e["key"] == "settings-clear-results")
    );
    println!(
        "Directory → Updates. Typed editor, opened General and the worktree prefix, cleared an empty search and retained focus."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop and OpenCode, run scripts/e2e/settings-ui.sh"]
async fn editor_and_grouping_stay_local_while_the_construct_saves_project_and_idle_preferences() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client) = start(data.path()).await;
    let project = add_project(&mut client, folder.path()).await;
    let model = "opencode/big-pickle";
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.5,"key":"choose-editor.default","wait_s":60},
        {"t":0.8,"key":"choice-editor.default-Zed","wait_s":60},
        {"t":1.1,"key":"settings-nav-chat","wait_s":60},
        {"t":1.4,"key":format!("context-project-{}",project.id),"wait_s":60},
        {"t":1.8,"focus_key":"field-models.default","wait_s":60},
        {"t":1.9,"type":"paste","text":model},
        {"t":2.3,"key":"save-models.default","wait_s":60},
        {"t":2.6,"type":"move","key":"reset-models.default","wait_s":60},
        {"t":2.9,"type":"mark","name":"before"},
        {"t":3.1,"key":"settings-nav-threads","wait_s":60},
        {"t":3.4,"key":"choose-threads.group","wait_s":60},
        {"t":3.7,"key":"choice-threads.group-By time","wait_s":60},
        {"t":4.0,"key":"choose-threads.settle_days","wait_s":60},
        {"t":4.3,"key":"more-threads.settle_days","wait_s":60},
        {"t":4.6,"type":"move","key":"reset-threads.settle_days","wait_s":60},
        {"t":5.0,"type":"mark","name":"after"}
    ]);
    let (chat, threads) = run_desktop_at_size(data.path(), up.1, script, "1440x1050").await;
    assert!(
        chat.iter()
            .any(|e| e["key"] == "field-models.default" && e["text"] == model)
    );
    assert!(
        threads
            .iter()
            .any(|e| e["key"] == "choose-threads.settle_days" && e["label"] == "8 days")
    );
    let local = Values::device(&std::fs::read_to_string(data.path().join("client/settings.json")).unwrap());
    assert_eq!(local.get("editor.default", &Level::Global), Some(&json!("zed")));
    assert_eq!(local.get("threads.group", &Level::Global), Some(&json!("time")));
    let values = construct_values(&mut client).await;
    assert_eq!(values.get("threads.settle_days", &Level::Global), Some(&json!(8)));
    assert_eq!(
        values.get("models.default", &Level::Project { project: project.id }),
        Some(&json!(model))
    );
    for key in ["editor.default", "threads.group", "models.default"] {
        assert_eq!(
            values.get(key, &Level::Global),
            None,
            "{key} leaked to the global scope"
        );
    }
    println!(
        "General → Chat → Threads. Device file contains Zed and By time. Construct confirms project model and 8 days globally. No global model or device preferences on Construct."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop and OpenCode, run scripts/e2e/settings-ui.sh"]
async fn project_overrides_survive_switching_between_source_control_diffs_and_worktrees() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client) = start(data.path()).await;
    let project = add_project(&mut client, folder.path()).await;
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.5,"key":"settings-all","wait_s":60},
        {"t":0.8,"key":"settings-go-source-control","wait_s":60},
        {"t":1.1,"key":format!("context-project-{}",project.id),"wait_s":60},
        {"t":1.4,"focus_key":"field-git.branch_prefix","wait_s":60},
        {"t":1.5,"type":"key","cmd":true,"name":"a"},
        {"t":1.6,"type":"paste","text":"topic/"},
        {"t":1.9,"key":"save-git.branch_prefix","wait_s":60},
        {"t":2.2,"type":"move","key":"reset-git.branch_prefix","wait_s":60},
        {"t":2.5,"key":"settings-nav-diffs","wait_s":60},
        {"t":2.8,"type":"move","key":"diff-preview-unified","wait_s":60},
        {"t":3.0,"key":"choice-diffs.layout-Split","wait_s":60},
        {"t":3.3,"type":"move","key":"diff-preview-split","wait_s":60},
        {"t":3.6,"type":"mark","name":"before"},
        {"t":3.8,"key":"settings-nav-worktrees","wait_s":60},
        {"t":4.1,"key":"repo-edit","wait_s":60},
        {"t":4.4,"key":"repo-cancel","wait_s":60},
        {"t":4.7,"key":"choose-worktrees.cleanup_archived_days","wait_s":60},
        {"t":5.0,"key":"more-worktrees.cleanup_archived_days","wait_s":60},
        {"t":5.3,"type":"move","key":"reset-worktrees.cleanup_archived_days","wait_s":60},
        {"t":5.6,"key":"context-everywhere","wait_s":60},
        {"t":5.9,"key":"choose-worktrees.new_threads","wait_s":60},
        {"t":6.2,"key":"choice-worktrees.new_threads-In a worktree","wait_s":60},
        {"t":6.5,"type":"move","key":"reset-worktrees.new_threads","wait_s":60},
        {"t":6.8,"type":"mark","name":"after"}
    ]);
    let (diff, worktrees) = run_desktop_at_size(data.path(), up.1, script, "1440x1050").await;
    assert!(diff.iter().any(|e| e["key"] == "diff-preview-split"));
    assert!(diff.iter().any(|e| {
        e["text"]
            .as_str()
            .is_some_and(|s| s.contains("view.scroll_to(anchor)"))
    }));
    assert!(
        worktrees
            .iter()
            .any(|e| e["key"] == "choose-worktrees.cleanup_archived_days" && e["label"] == "Never")
    );
    let local = Values::device(&std::fs::read_to_string(data.path().join("client/settings.json")).unwrap());
    assert_eq!(
        local.get("worktrees.new_threads", &Level::Global),
        Some(&json!("worktree"))
    );
    assert_eq!(local.get("diffs.layout", &Level::Global), Some(&json!("split")));
    let values = construct_values(&mut client).await;
    let level = Level::Project { project: project.id };
    assert_eq!(values.get("git.branch_prefix", &level), Some(&json!("topic/")));
    assert_eq!(
        values.get("worktrees.cleanup_archived_days", &level),
        Some(&json!(1))
    );
    for key in [
        "git.branch_prefix",
        "worktrees.cleanup_archived_days",
        "worktrees.new_threads",
        "diffs.layout",
    ] {
        assert_eq!(
            values.get(key, &Level::Global),
            None,
            "unexpected global setting {key}"
        );
    }
    println!(
        "Source control → Diffs → Worktrees. Project prefix and cleanup saved on the Construct. Split preview, new worktrees and global Never confirmed."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, Python and OpenCode, run scripts/e2e/settings-ui.sh"]
async fn this_mac_and_update_policy_then_a_provider_vault_before_and_after_locking() {
    use ftll_protocol::{credential::Secret, secret};
    use std::fs;

    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client) = start(data.path()).await;
    let project = add_project(&mut client, folder.path()).await;
    let vault = tempfile::tempdir().unwrap();
    let root = vault.path();
    fs::create_dir(root.join("authorised")).unwrap();
    fs::write(root.join("authorised/local"), "").unwrap();
    let store = secret::Store::Helper {
        argv: vec![
            "python3".into(),
            "-I".into(),
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../crates/ftll-secrets/tests/fixtures/fake-vault.py"
            )
            .into(),
            "--dir".into(),
            root.display().to_string(),
            "--me".into(),
            "local".into(),
        ],
    };
    client
        .command(Command::Secret(secret::Command::UseStore { store }))
        .await
        .unwrap();
    let name = "provider/fixture/api-key";
    let canary = "only-in-the-test-vault";
    client
        .command(Command::Secret(secret::Command::Set {
            name: name.into(),
            value: Secret::new(canary),
            expect: None,
        }))
        .await
        .unwrap();

    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.5,"key":"settings-all","wait_s":60},
        {"t":0.8,"key":"settings-go-this-mac","wait_s":60},
        {"t":1.1,"key":"this-mac-change-open","wait_s":60},
        {"t":1.4,"key":"this-mac-change-cancel","wait_s":60},
        {"t":1.7,"key":"this-mac-link","wait_s":60},
        {"t":2.0,"type":"move","key":"this-mac-details","wait_s":60},
        {"t":2.4,"type":"mark","name":"before"},
        {"t":2.6,"key":"settings-nav-updates","wait_s":60},
        {"t":2.9,"type":"move","key":"update-check","wait_s":60},
        {"t":3.2,"key":"choice-updates.window-At 3 AM","wait_s":60},
        {"t":3.5,"type":"move","key":"reset-updates.window","wait_s":60},
        {"t":3.8,"key":"settings-all","wait_s":60},
        {"t":4.1,"key":"settings-go-secrets","wait_s":60},
        {"t":4.4,"key":"secrets-change","wait_s":60},
        {"t":4.7,"type":"move","key":"secrets-helper-command","wait_s":60},
        {"t":5.0,"key":"secrets-change","wait_s":60},
        {"t":5.3,"type":"move","key":format!("secret-owner-{name}"),"wait_s":60},
        {"t":5.7,"type":"mark","name":"after"}
    ]);
    let (mac, ready) = run_desktop_at_size(data.path(), up.1, script, "1440x1050").await;
    assert!(mac.iter().any(|e| e["key"] == "this-mac-folder-0"));
    assert!(mac.iter().any(|e| e["key"] == "this-mac-reveal"));
    assert!(!mac.iter().any(|e| e["key"] == "this-mac-change-confirm"));
    assert_eq!(
        construct_values(&mut client)
            .await
            .get("updates.window", &Level::Global),
        Some(&json!("night"))
    );
    assert!(ready.iter().any(|e| e["key"] == "secrets-store"));
    assert!(!ready.iter().any(|e| e["key"] == "secrets-options"));
    assert!(!json!(ready).to_string().contains(canary));

    fs::write(root.join("locked"), "").unwrap();
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.5,"key":"settings-all","wait_s":60},
        {"t":0.8,"key":"settings-go-secrets","wait_s":60},
        {"t":1.1,"type":"move","key":"secrets-authorise","wait_s":60},
        {"t":1.5,"type":"mark","name":"before"},
        {"t":1.8,"key":"secrets-check","wait_s":60},
        {"t":2.1,"key":"secrets-change","wait_s":60},
        {"t":2.4,"type":"move","key":"secrets-use-vault","wait_s":60},
        {"t":2.8,"type":"mark","name":"after"}
    ]);
    let (locked, options) = run_desktop_at_size(data.path(), up.1, script, "1440x1050").await;
    assert!(locked.iter().any(|e| e["text"] == "Vault locked"));
    assert!(
        locked
            .iter()
            .any(|e| e["text"].as_str().is_some_and(|s| s.contains("fake-unlock")))
    );
    assert!(!locked.iter().any(|e| e["key"] == "secret-add-choose-vault"));
    assert!(options.iter().any(|e| e["key"] == "secrets-authorise"));
    assert!(!json!([locked, options]).to_string().contains(canary));
    println!(
        "This Mac showed local storage and connection details after cancelling Change role. Construct saved At 3 AM. The fixture vault went from Ready to Vault locked. Check again kept the lock and the recovery options. No value appeared in the trees."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop and OpenCode, run scripts/e2e/settings-ui.sh"]
async fn usage_changes_the_chart_and_provider_totals_together() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client) = start(data.path()).await;
    let project = add_project(&mut client, folder.path()).await;

    // Seed the disposable mirror's spending index instead of billing a provider for test turns.
    let mirror = std::fs::read_dir(data.path().join("commander/mirrors"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|ext| ext == "sqlite"))
        .unwrap();
    let db = rusqlite::Connection::open(mirror).unwrap();
    let now = ftll_store::now();
    for (model, age, input, cost) in [("local/a", 2, 120, 1.25), ("local/b", 12, 400, 2.5)] {
        let usage = ftll_protocol::TokenUsage {
            input,
            output: 25,
            reasoning: 5,
            cost,
            ..Default::default()
        };
        db.execute(
            "INSERT INTO usage_by_run(run,model,ended,usage) VALUES (?1,?1,?2,?3)",
            rusqlite::params![model, now - age * 86_400_000_i64, json!(usage).to_string()],
        )
        .unwrap();
    }
    drop(db);
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.5,"key":"settings-all","wait_s":60},
        {"t":0.8,"key":"settings-go-usage","wait_s":60},
        {"t":1.1,"type":"move","key":"usage-providers","wait_s":60},
        {"t":1.4,"type":"mark","name":"before"},
        {"t":1.6,"key":"usage-period-30 days","wait_s":60},
        {"t":1.9,"type":"move","key":"price-edit-1","wait_s":60},
        {"t":2.3,"type":"mark","name":"after"}
    ]);
    let (week, month) = run_desktop_at_size(data.path(), up.1, script, "1440x1150").await;
    for (tree, days, values) in [
        (week, 7, ["1", "120", "30", "$1.25"]),
        (month, 30, ["2", "520", "60", "$3.75"]),
    ] {
        let bars: Vec<_> = tree
            .iter()
            .filter(|e| e["key"].as_str().is_some_and(|key| key.starts_with("usage-day-")))
            .collect();
        assert_eq!(bars.len(), days);
        assert_eq!(
            bars.iter()
                .filter(|e| e["label"].as_str().is_some_and(|l| l.ends_with(" · 30 out")))
                .count(),
            if days == 7 { 1 } else { 2 }
        );
        let cells: Vec<_> = tree
            .iter()
            .filter(|e| {
                e["path"]
                    .as_str()
                    .is_some_and(|p| p.contains("/usage-providers/"))
            })
            .filter_map(|e| e["text"].as_str())
            .collect();
        assert!(
            cells.ends_with(&["local", values[0], values[1], values[2], values[3]]),
            "{cells:?}"
        );
        for (i, value) in values.iter().enumerate() {
            assert!(
                tree.iter()
                    .any(|e| e["key"] == format!("usage-total-{i}") && e["text"] == *value),
                "{value}"
            );
        }
        println!(
            "Usage over {days} days and one provider: {values:?}, {} calendar bars",
            bars.len()
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop and OpenCode, run scripts/e2e/settings-ui.sh personal"]
async fn window_shortcuts_and_display_choices_stay_on_this_device() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client) = start(data.path()).await;
    let project = add_project(&mut client, folder.path()).await;
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.5,"key":"settings-nav-keybindings","wait_s":60},
        {"t":0.8,"type":"key","name":"f","cmd":true},
        {"t":1.0,"type":"paste","text":"thread.pin"},
        {"t":1.2,"key":"keys-thread.pin","wait_s":60},
        {"t":1.4,"type":"move","key":"keys-recording","wait_s":60},
        {"t":1.6,"type":"key","name":"k","cmd":true},
        {"t":1.8,"type":"move","key":"keys-clash-reset","wait_s":60},
        {"t":2.1,"type":"mark","name":"before"},
        {"t":2.3,"key":"keys-clash-reset","wait_s":60},
        {"t":2.6,"key":"settings-nav-appearance","wait_s":60},
        {"t":2.9,"key":"choose-appearance.motion","wait_s":60},
        {"t":3.2,"key":"choice-appearance.motion-Reduced","wait_s":60},
        {"t":3.5,"key":"choose-appearance.texture","wait_s":60},
        {"t":3.8,"key":"choice-appearance.texture-Quiet","wait_s":60},
        {"t":4.1,"key":"toggle-connection-activity","wait_s":60},
        {"t":4.4,"key":"toggle-appearance.spellcheck","wait_s":60},
        {"t":4.7,"type":"move","key":"appearance-preview","wait_s":60},
        {"t":5.0,"type":"mark","name":"after"}
    ]);
    let (conflict, appearance) = run_desktop_at_size(data.path(), up.1, script, "1440x1050").await;
    assert!(
        conflict
            .iter()
            .any(|e| e["key"] == "keys-filter" && e["text"] == "thread.pin")
    );
    assert!(
        conflict
            .iter()
            .any(|e| e["text"] == "Pin or unpin thread and Command palette share this shortcut.")
    );
    assert!(!conflict.iter().any(|e| e["key"] == "keys-palette.toggle"));
    assert!(
        appearance
            .iter()
            .any(|e| e["key"] == "choose-appearance.texture" && e["label"] == "Subtle")
    );
    assert!(appearance.iter().any(|e| e["key"] == "connection-lamp"));
    assert!(!appearance.iter().any(|e| e["key"] == "connection-flow"));
    let read = |name: &str| std::fs::read_to_string(data.path().join("client").join(name)).unwrap();
    let rules: serde_json::Value = serde_json::from_str(&read("keybindings.json")).unwrap();
    assert_eq!(rules, json!([]));
    let window: serde_json::Value = serde_json::from_str(&read("window.json")).unwrap();
    assert_eq!(window["hide_connection_activity"], true);
    let settings = Values::device(&read("settings.json"));
    for (key, value) in [
        ("motion", json!("reduced")),
        ("texture", json!("quiet")),
        ("spellcheck", json!(false)),
    ] {
        assert_eq!(
            settings.get(&format!("appearance.{key}"), &Level::Global),
            Some(&value)
        );
    }
    println!(
        "Filtered to Pin, recorded ⌘K, saw the conflict with Command palette and reset it. Saved reduced motion, subtle texture, hidden activity and spelling off. The connection lamp stayed visible."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop and OpenCode, run scripts/e2e/settings-ui.sh fleet"]
async fn workspace_machine_limits_swarm_actions_and_notification_hours() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client) = start(data.path()).await;
    let project = add_project(&mut client, folder.path()).await;
    let machine = &project.checkouts[0].machine;
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.5,"key":"settings-all","wait_s":60},
        {"t":0.8,"key":"settings-go-machines","wait_s":60},
        {"t":1.1,"key":format!("context-machine-{machine}"),"wait_s":60},
        {"t":1.4,"key":"more-fleet.build_slots","wait_s":60},
        {"t":1.7,"type":"move","key":"reset-fleet.build_slots","wait_s":60},
        {"t":2.0,"key":"settings-all","wait_s":60},
        {"t":2.3,"key":"settings-go-swarms","wait_s":60},
        {"t":2.6,"type":"move","key":format!("settings-swarm-start-{}",project.id),"wait_s":60},
        {"t":2.9,"type":"mark","name":"before"},
        {"t":3.1,"key":"settings-all","wait_s":60},
        {"t":3.4,"key":"settings-go-notifications","wait_s":60},
        {"t":3.7,"key":"toggle-attention.quiet_hours","wait_s":60},
        {"t":4.0,"type":"move","key":"reset-attention.quiet_hours","wait_s":60},
        {"t":4.3,"key":"choose-attention.timezone","wait_s":60},
        {"t":4.6,"focus_key":"field-attention.timezone","wait_s":60},
        {"t":4.8,"type":"paste","text":"Europe/London"},
        {"t":5.1,"key":"save-attention.timezone","wait_s":60},
        {"t":5.4,"type":"move","key":"reset-attention.timezone","wait_s":60},
        {"t":5.7,"key":"settings-slack-manage","wait_s":60},
        {"t":6.0,"type":"move","key":"choose-slack.team","wait_s":60},
        {"t":6.3,"type":"mark","name":"after"}
    ]);
    let (swarms, slack) = run_desktop_at_size(data.path(), up.1, script, "1440x1100").await;
    assert!(swarms.iter().any(|e| e["text"] == project.name));
    assert!(swarms.iter().any(|e| e["key"] == "settings-automations"));
    assert!(slack.iter().any(|e| e["key"] == "choose-slack.channel"));
    let values = construct_values(&mut client).await;
    let home = Level::Machine {
        machine: machine.clone(),
    };
    assert_eq!(values.get("fleet.build_slots", &home), Some(&json!(2)));
    assert_eq!(values.get("fleet.build_slots", &Level::Global), None);
    assert_eq!(
        values.get("attention.quiet_hours", &Level::Global),
        Some(&json!(true))
    );
    assert_eq!(
        values.get("attention.timezone", &Level::Global),
        Some(&json!("Europe/London"))
    );
    assert_eq!(values.get("slack.enabled", &Level::Global), None);
    println!(
        "Machines → Swarms → Notifications. The Construct saved two builds on home only and quiet hours in Europe/London. The project offered Start and Automations. Slack exposed workspace and channel choices and stayed off."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop and OpenCode, run scripts/e2e/settings-ui.sh catalog"]
async fn workspace_providers_tools_and_diagnostics() {
    use ftll_protocol::config::{self, Transport};
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client) = start(data.path()).await;
    let project = add_project(&mut client, folder.path()).await;
    let machine = &project.checkouts[0].machine;
    let model = "opencode/big-pickle";
    let url = "https://example.invalid/mcp";
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.5,"key":"settings-all","wait_s":60},
        {"t":0.8,"key":"settings-go-providers","wait_s":60},
        {"t":1.1,"key":"catalog-scope","wait_s":60},
        {"t":1.4,"key":format!("context-machine-{machine}"),"wait_s":60},
        {"t":1.7,"key":"providers-text","wait_s":60},
        {"t":2.0,"focus_key":"field-models.text","wait_s":60},
        {"t":2.2,"type":"paste","text":model},
        {"t":2.5,"key":"save-models.text","wait_s":60},
        {"t":2.8,"type":"move","key":"reset-models.text","wait_s":60},
        {"t":3.1,"key":"settings-nav-tools","wait_s":60},
        {"t":3.4,"key":"tool-add","wait_s":60},
        {"t":3.7,"focus_key":"tool-form-name","wait_s":60},
        {"t":3.9,"type":"paste","text":"sample"},
        {"t":4.2,"focus_key":"tool-form-target","wait_s":60},
        {"t":4.4,"type":"paste","text":url},
        {"t":4.7,"key":"tool-form-save","wait_s":60},
        {"t":5.0,"key":"tool-manage-sample","wait_s":60},
        {"t":5.3,"type":"move","key":"tool-edit-sample","wait_s":60},
        {"t":5.6,"type":"mark","name":"before"},
        {"t":5.9,"key":"settings-all","wait_s":60},
        {"t":6.2,"key":"settings-go-diagnostics","wait_s":60},
        {"t":6.5,"type":"move","key":"diagnostics-store-passed","wait_s":60},
        {"t":6.8,"key":"diagnostics-report","wait_s":60},
        {"t":7.1,"type":"move","key":format!("diagnose-head-{machine}"),"wait_s":60},
        {"t":7.4,"type":"mark","name":"after"}
    ]);
    let (tools, report) = run_desktop_at_size(data.path(), up.1, script, "1440x1200").await;
    assert!(
        tools
            .iter()
            .any(|e| e["key"] == "tool-facts-sample" && e["text"] == "HTTP · Not assigned")
    );
    assert!(tools.iter().any(|e| e["text"] == url));
    assert!(
        report
            .iter()
            .any(|e| e["key"] == "diagnostics-store-passed" && e["text"] == "Passed")
    );
    assert!(report.iter().any(|e| {
        e["text"]
            .as_str()
            .is_some_and(|s| s.starts_with("Store integrity passed for ") && s.ends_with("commander.sqlite."))
    }));
    let values = construct_values(&mut client).await;
    let home = Level::Machine {
        machine: machine.clone(),
    };
    assert_eq!(values.get("models.text", &home), Some(&json!(model)));
    assert_eq!(values.get("models.text", &Level::Global), None);
    let Reply::Config(config::Reply::McpServers { servers }) = client
        .command(Command::Config(config::Command::McpList))
        .await
        .unwrap()
    else {
        panic!("reading the catalog")
    };
    let saved = servers
        .iter()
        .find(|entry| entry.server.name == "sample")
        .unwrap();
    assert!(matches!(&saved.server.transport, Transport::Remote { url: saved, .. } if saved == url));
    assert!(saved.used_by.is_empty());
    println!(
        "Providers → Tools → Diagnostics. The Construct saved {model} on {machine} only. Manage showed the unassigned HTTP server and its saved address. The live doctor report confirmed the Construct store passed."
    );
}
