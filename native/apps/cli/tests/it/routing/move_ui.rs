//! Exercise the desktop's move sheet against two disposable scripted workers.
use super::{MachineStatus, Watcher, fleet, send, until_status};
use crate::e2e_bootstrap::git;
use crate::e2e_composer::{run_desktop, snapshot};
use ftll_protocol::{
    Command, Reply, TurnItemBody,
    git::WorkspaceChoice,
    placement::{self, Place},
    setup,
};
use serde_json::json;

#[tokio::test]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/move-ui.sh"]
async fn desktop_moves_a_thread_to_the_confirmed_machine() {
    let root = tempfile::tempdir().unwrap();
    let repos = tempfile::tempdir().unwrap();
    let dir = repos.path();
    git(dir, &["init", "-q", "-b", "main", "seed"]);
    git(&dir.join("seed"), &["commit", "--allow-empty", "-qm", "initial"]);
    let mut fleet = fleet(root.path(), 0);
    // An empty fleet with no projects opens setup until the user has finished it.
    let mut client = fleet.commander().client().await;
    client
        .command(Command::Setup(setup::Command::Save {
            progress: setup::Progress {
                finished: true,
                ..Default::default()
            },
        }))
        .await
        .unwrap();
    let inspect = json!([
        {"t":0.1,"key":"rail-machines","wait_s":60},
        {"t":0.3,"type":"move","key":"pair-machine","wait_s":60},
        {"t":0.8,"type":"mark","name":"before"},
        {"t":1.0,"key":"add-ssh","wait_s":60},
        {"t":1.2,"type":"move","key":"ssh-target","wait_s":60},
        {"t":1.8,"type":"mark","name":"after"}
    ]);
    let (empty, ssh) = run_desktop(root.path(), fleet.commander().addr, inspect).await;
    assert!(empty.iter().any(|e| e["text"] == "Add your first machine"));
    assert!(ssh.iter().any(|e| e["key"] == "ssh-dialog"));
    fleet.add_satellite().unwrap();
    fleet.add_satellite().unwrap();
    until_status(&fleet, &["sat-0", "sat-1"], MachineStatus::Online).await;
    let mut project = None;
    for machine in ["sat-0", "sat-1"] {
        git(dir, &["clone", "-q", "seed", machine]);
        let Reply::Project { project: added } = client
            .command(Command::Placement(placement::Command::ProjectAdd {
                path: dir.join(machine).canonicalize().unwrap().to_str().unwrap().into(),
                machine: Some(machine.into()),
                project,
            }))
            .await
            .unwrap()
        else {
            panic!("a checkout on {machine}")
        };
        project = Some(added.id);
    }
    let Reply::Thread { thread } = client
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: project.unwrap(),
            title: Some("Check the scroll anchor".into()),
            model: None,
            workspace: WorkspaceChoice::NewWorktree { base: None },
            on: Place::Machine {
                machine: "sat-0".into(),
            },
        }))
        .await
        .unwrap()
    else {
        panic!("a thread on sat-0")
    };
    let id = thread.id;
    let mut watcher = Watcher::start(&fleet);
    watcher.watch(&id);
    client
        .command(send(&id, "say Scroll anchor checked"))
        .await
        .unwrap();
    watcher.finished(&id, 1);
    drop(watcher);
    let script = json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.4,"key":format!("thread-menu-{id}"),"wait_s":60},
        {"t":0.6,"key":"menu-move","wait_s":60},
        {"t":1.1,"key":"move-to-sat-1","wait_s":60},
        {"t":1.5,"type":"mark","name":"before"},
        {"t":1.7,"key":"move-go","wait_s":60},
        {"t":1.9,"type":"move","key":"move-card-moved","wait_s":60},
        {"t":2.5,"type":"mark","name":"after"}
    ]);
    let (dialog, moved) = run_desktop(root.path(), fleet.commander().addr, script).await;
    for (tree, key, label) in [
        (&dialog, "move-go", "Move to sat-1"),
        (&moved, "move-line", "Moved to sat-1"),
    ] {
        assert!(
            tree.iter()
                .any(|e| e["key"] == key && e["label"] == label && e["exiting"] != true),
            "{key} says {label}"
        );
    }
    let after = snapshot(&mut client, &id).await;
    assert_eq!(after.thread.machine.as_ref().unwrap().as_str(), "sat-1");
    assert!(after.items.iter().any(|item| matches!(&item.body,
        TurnItemBody::AssistantMessage {text,..} if text.contains("Scroll anchor checked")
    )));
    println!(
        "Opened Add over SSH in an empty fleet, then moved a thread to sat-1 and read its original reply."
    );
    fleet.stop().unwrap();
}
