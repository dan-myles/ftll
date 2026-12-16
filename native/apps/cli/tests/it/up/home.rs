//! A real window on an empty fleet, then a Git project and its first two threads.
//! Run scripts/e2e/macos.sh up::home::start_a_thread_and_return_to_recent_work.

use ftll_protocol::{Command, Reply, setup};

use super::construct::{capture, fleet, open_desktop};
use super::git::git;
use crate::e2e_captain::project;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop, Git and ftll-desktop next to ftll"]
async fn start_a_thread_and_return_to_recent_work() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (_commander, _sat, mut app, addr) = fleet(&root).await;
    // First project is the empty Home after the user has left setup.
    app.command(Command::Setup(setup::Command::Save {
        progress: setup::Progress {
            finished: true,
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    let mut desktop = open_desktop(&root, addr).await;
    capture(&mut desktop, "empty-browse", "first-project").await;
    desktop.click("main", "empty-create").await;
    desktop.wait("main", "new-project-name").await;
    desktop.click("main", "new-project-cancel").await;

    let folder = root.join("garden");
    git(&root, &["init", "-q", "-b", "main", "garden"]);
    git(
        &folder,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-qm",
            "First planting",
        ],
    );
    let garden = project(&mut app, &folder).await;
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: garden.id,
            title: Some("Planting calendar".into()),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("the first thread")
    };
    let id = thread.id;
    let row = format!("home-recent-thread-{id}");
    capture(&mut desktop, &row, "home").await;
    let Reply::MessageSent { run, .. } = app
        .command(Command::MessageSend {
            thread: id.clone(),
            text: "hang".into(),
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("expected a running thread")
    };
    let running = format!("home-running-thread-{id}");
    tokio::time::timeout(super::WAIT, async {
        loop {
            desktop.wait("main", &running).await;
            let tree = desktop.call("tree", serde_json::json!({"window":"main"})).await;
            if tree["tree"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|el| el["text"] == "Writing" && el["exiting"] != true)
            {
                break;
            }
        }
    })
    .await
    .expect("Home showed the current activity");
    capture(&mut desktop, &running, "home-running").await;
    app.command(Command::RunInterrupt {
        thread: id.clone(),
        run,
    })
    .await
    .unwrap();
    desktop.wait("main", &row).await;
    desktop.click("main", "home-new-thread").await;
    desktop.wait("main", "composer-input").await;
    let recent = format!("recent-thread-{id}");
    capture(&mut desktop, &recent, "new-thread").await;
    desktop.click("main", &recent).await;
    desktop.wait("main", &format!("title-of-{id}")).await;
    println!("Opened Planting calendar from the new thread in garden");
    desktop.quit().await;
}
