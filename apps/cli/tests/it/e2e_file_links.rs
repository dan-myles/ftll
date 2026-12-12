//! A gateway edit, its diff, and a Markdown link to a different file in the same checkout.
#![cfg(unix)]

use ftll_protocol::{Command, Reply, RunOutcome, TurnItemBody};
use serde_json::{Value, json};

use super::e2e_bootstrap::git;
use super::e2e_composer::{gateway_project, run_desktop, snapshot};
use super::e2e_delegate::{finished, local_auth};

fn contains(tree: &[Value], part: &str, text: &str) -> bool {
    tree.iter().any(|e| {
        e["inert"] != true
            && e["path"].as_str().is_some_and(|p| p.contains(part))
            && e["text"].as_str().is_some_and(|s| s.contains(text))
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/file-links.sh"]
async fn open_a_turn_diff_and_follow_a_link_to_a_source_line() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let repo = folder.path();
    git(repo, &["init", "-q", "-b", "main"]);
    let report = [
        "Pending\n".repeat(900),
        "Verified Juniper\n".into(),
        "Pending\n".repeat(123),
    ]
    .concat();
    std::fs::write(repo.join("report.txt"), report).unwrap();
    git(repo, &["add", "report.txt"]);
    git(repo, &["commit", "-q", "-m", "Add report"]);
    let (up, mut client, project, model) = gateway_project(data.path(), repo).await;
    let Reply::Thread { thread } = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: Some("Review results".into()),
            model: Some(model),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let id = thread.id;
    // Make the link span the center of the single-line reply so the script can click
    // the message by its stable item key, independent of the sidebar width.
    let link = "[Read the full report and check the results for the latest release](report.txt#L901)";
    let prompt = format!(
        "Use only the write tool to create result.txt with one line containing Saffron. \
         Then reply with exactly this Markdown link and nothing else: {link}"
    );
    client
        .command(Command::MessageSend {
            thread: id.clone(),
            text: prompt,
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap();
    let answer = finished(up.1, &local_auth(&data.path().join("commander")), &id).await;
    assert_eq!(answer.outcome, RunOutcome::Completed);
    assert_eq!(answer.said.trim(), link);
    assert_eq!(
        std::fs::read_to_string(repo.join("result.txt")).unwrap().trim(),
        "Saffron"
    );
    let state = snapshot(&mut client, &id).await;
    let reply = state
        .items
        .iter()
        .find(|item| matches!(&item.body, TurnItemBody::AssistantMessage { text, .. } if text.trim() == link))
        .unwrap();
    let patch = state
        .items
        .iter()
        .find(|item| {
            let TurnItemBody::FileChange { diffs, .. } = &item.body else {
                return false;
            };
            diffs
                .first()
                .is_some_and(|d| d.path.ends_with("result.txt") && d.patch.contains("Saffron"))
        })
        .expect("OpenCode reported the file patch");
    let card = format!("diff-card-{}-0", patch.id);
    let script = json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.3,"key":format!("row-file-{}-0",patch.id),"wait_s":60},
        {"t":0.5,"type":"move","key":card,"wait_s":60},
        {"t":0.7,"type":"mark","name":"before"},
        {"t":0.9,"key":format!("open-diff-{}-0",patch.id),"wait_s":60},
        {"t":1.1,"type":"move","key":"diff-content","wait_s":60},
        {"t":1.3,"type":"mark","name":"after"}
    ]);
    let (inline, panel) = run_desktop(data.path(), up.1, script).await;
    assert!(contains(&inline, &card, "Saffron"));
    assert!(contains(&panel, "diff-content", "result.txt"));
    assert!(panel.iter().any(|e| e["key"] == "diff-turn"));
    println!("The expanded changes card showed Saffron. Open diff selected the turn and result.txt.");

    let script = json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.4,"key":format!("item-{}",reply.id),"wait_s":60},
        {"t":0.6,"type":"move","key":"chunk-7","wait_s":60},
        {"t":0.8,"type":"move","key":"files-open-in-more","wait_s":60},
        {"t":1.0,"type":"mark","name":"before"},
        {"t":1.2,"key":"files-open-in-more"},
        {"t":1.4,"type":"move","key":"open-in-files","wait_s":60},
        {"t":1.6,"type":"mark","name":"after"}
    ]);
    let (viewer, editors) = run_desktop(data.path(), up.1, script).await;
    assert!(
        viewer
            .iter()
            .any(|e| e["key"] == "files-path" && e["label"] == "report.txt")
    );
    assert!(contains(&viewer, "chunk-7", "Verified Juniper"));
    assert!(!viewer.iter().any(|e| e["key"] == "chunk-0"));
    assert!(editors.iter().any(|e| e["key"] == "open-in-files"));
    println!("The link opened report.txt at line 901. Open in listed the file manager without launching it.");
}
