//! The desktop reads a real worktree through the selected thread's satellite.
use super::{Command, MachineStatus, fleet, thread_on, until_status};
use crate::e2e_bootstrap::git;
use crate::e2e_composer::{run_desktop_at_size, snapshot};
use ftll_protocol::Reply;
use serde_json::json;

#[tokio::test]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/changes.sh"]
async fn desktop_reviews_the_worktree_and_a_commit_without_changing_either() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let repo = folder.path();
    git(repo, &["init", "-q", "-b", "main"]);
    let file = repo.join("viewport.txt");
    std::fs::write(&file, "First line\n").unwrap();
    git(repo, &["add", "viewport.txt"]);
    git(repo, &["commit", "-qm", "Add the viewport"]);
    git(repo, &["switch", "-qc", "keep-anchor"]);
    std::fs::write(&file, "First line\nKeep this point\n").unwrap();
    git(repo, &["commit", "-qam", "Keep the active line in view"]);
    let edited = "First line\nKeep this point\nAnchor both panes\n";
    std::fs::write(&file, edited).unwrap();

    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut client, repo, "sat-0").await;
    let id = thread.id;
    let history = Command::GitCommits {
        thread: id.clone(),
        limit: 10,
    };
    let commits = client.command(history.clone()).await.unwrap();
    let Reply::Commits { commits: list } = &commits else {
        panic!("commit history")
    };
    assert_eq!(list[0].subject, "Keep the active line in view");
    let script = json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"type":"move","key":"composer-input","wait_s":60},
        {"t":0.4,"key":"panel-toggle","wait_s":60},
        {"t":1.25,"key":"diff-mode-Split","wait_s":60},
        {"t":1.45,"key":"diff-find-open","wait_s":60},
        {"t":1.65,"focus_key":"diff-find-input","wait_s":60},
        {"t":1.75,"type":"type","text":"Anchor","every":0.01},
        {"t":1.95,"type":"key","name":"Enter"},
        {"t":2.25,"type":"mark","name":"before"},
        {"t":2.35,"key":"diff-find-close","wait_s":60},
        {"t":2.55,"key":"diff-mode-Unified","wait_s":60},
        {"t":2.75,"key":"diff-turn","wait_s":60},
        {"t":2.95,"key":"git-repositories","wait_s":60},
        {"t":3.15,"type":"move","key":"worktree-current-0","wait_s":60},
        {"t":3.35,"key":"repositories-close","wait_s":60},
        {"t":3.65,"key":"diff-turn","wait_s":60},
        {"t":3.85,"key":"diff-kind-Branch","wait_s":60},
        {"t":4.05,"type":"move","key":"diff-sides","wait_s":60},
        {"t":4.25,"key":"diff-turn","wait_s":60},
        {"t":4.45,"key":"diff-kind-Commits","wait_s":60},
        {"t":4.75,"key":format!("commit-{}",list[0].short),"wait_s":60},
        {"t":4.95,"type":"move","key":"diff-stat","wait_s":60},
        {"t":5.25,"type":"mark","name":"after"}
    ]);
    let (search, commit) = run_desktop_at_size(root.path(), fleet.commander().addr, script, "1440x900").await;
    assert!(
        search
            .iter()
            .any(|e| e["key"] == "diff-find-count" && e["text"] == "1 of 1")
    );
    assert!(search.iter().any(|e| e["text"] == "After"));
    assert!(
        commit
            .iter()
            .any(|e| e["key"] == "diff-commits-back" && e["exiting"] != true)
    );
    assert!(commit.iter().any(|e| e["text"] == "Keep the active line in view"));
    assert!(commit.iter().any(|e| e["text"] == "viewport.txt"));
    assert_eq!(client.command(history).await.unwrap(), commits);
    assert_eq!(std::fs::read_to_string(file).unwrap(), edited);
    assert!(snapshot(&mut client, &id).await.runs.is_empty());
    println!(
        "Found Anchor once in Split, opened Repositories, Branch and the selected commit. History and worktree unchanged. No runs started."
    );
    fleet.stop().unwrap();
}

#[tokio::test]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/branches.sh"]
async fn a_branch_created_in_place_leaves_a_dirty_worktree_intact() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let repo = folder.path();
    git(repo, &["init", "-q", "-b", "main"]);
    let file = repo.join("viewport.txt");
    std::fs::write(&file, "First line\n").unwrap();
    git(repo, &["add", "viewport.txt"]);
    git(repo, &["commit", "-qm", "Add the viewport"]);
    git(repo, &["switch", "-qc", "keep-anchor"]);
    std::fs::write(&file, "First line\nSecond line\n").unwrap();
    git(repo, &["commit", "-qam", "Add a line"]);
    let edited = "First line\nSecond line\nKeep this edit\n";
    std::fs::write(&file, edited).unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut client, repo, "sat-0").await;
    let id = thread.id;
    let script = json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.3,"key":"git-workspace","wait_s":60},
        {"t":0.5,"type":"move","key":"workspace-new","wait_s":60},
        {"t":0.7,"type":"key","name":"Escape"},
        {"t":0.9,"key":"git-branch","wait_s":60},
        {"t":1.1,"key":"branch-create","wait_s":60},
        {"t":1.3,"focus_key":"branch-name","wait_s":60},
        {"t":1.5,"type":"type","text":"save-for-later","every":0.005},
        {"t":1.8,"key":"branch-base"},
        {"t":2.0,"key":"branch-1","wait_s":60},
        {"t":2.2,"key":"branch-switch","wait_s":60},
        {"t":2.5,"type":"mark","name":"before"},
        {"t":2.7,"key":"branch-confirm"},
        {"t":3.1,"key":"git-branch","wait_s":60},
        {"t":3.3,"type":"move","key":"branch-2","wait_s":60},
        {"t":3.5,"key":"branch-1"},
        {"t":3.8,"type":"move","key":"branch-review","wait_s":60},
        {"t":4.2,"key":"branch-review"},
        {"t":4.5,"type":"move","key":"diff-stat","wait_s":60},
        {"t":4.7,"type":"mark","name":"after"}
    ]);
    let (form, review) = run_desktop_at_size(root.path(), fleet.commander().addr, script, "1440x900").await;
    assert!(
        form.iter()
            .any(|e| e["key"] == "branch-name" && e["text"] == "save-for-later")
    );
    assert!(review.iter().any(|e| e["text"] == "viewport.txt"));
    let rev = |branch: &str| std::fs::read_to_string(repo.join(".git/refs/heads").join(branch)).unwrap();
    assert_eq!(rev("main"), rev("save-for-later"));
    assert_ne!(rev("main"), rev("keep-anchor"));
    assert_eq!(
        std::fs::read_to_string(repo.join(".git/HEAD")).unwrap().trim(),
        "ref: refs/heads/keep-anchor"
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), edited);
    assert!(snapshot(&mut client, &id).await.runs.is_empty());
    println!(
        "Opened workspace choices. Created save-for-later at main without switching. Reviewed viewport.txt after Git refused to switch. Branch and edits intact, no runs started."
    );
    fleet.stop().unwrap();
}
