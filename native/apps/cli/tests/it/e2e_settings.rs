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
    let Reply::Settings(settings::Reply::Values { values }) = client
        .command(Command::Settings(settings::Command::Get))
        .await
        .unwrap()
    else {
        panic!("reading saved settings")
    };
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
