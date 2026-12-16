//! An agent on a scripted satellite files through MCP. The real desktop reads and changes
//! the issue through a live link to Construct.

use super::{Event, MachineStatus, StreamItem, WAIT, fleet, send, thread_on, until_status};
use crate::e2e_composer::{run_desktop_at_size, snapshot};
use ftll_protocol::{Command, Reply, feedback};
use serde_json::json;

#[tokio::test]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/issues-ui.sh"]
async fn desktop_opens_an_agent_report_and_changes_repository_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut client, folder.path(), "sat-0").await;
    let id = thread.id;
    snapshot(&mut client, &id).await;
    let empty = json!([
        {"t":0.1,"type":"move","key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"key":"rail-issues","wait_s":60},
        {"t":0.3,"type":"move","key":"issues-empty","wait_s":60},
        {"t":0.6,"type":"mark","name":"before"},
        {"t":0.7,"key":"issues-refresh","wait_s":60},
        {"t":1.0,"type":"move","key":"issues-refresh","wait_s":60},
        {"t":1.2,"type":"mark","name":"after"}
    ]);
    let (_, refreshed) = run_desktop_at_size(root.path(), fleet.commander().addr, empty, "1440x900").await;
    assert!(
        refreshed
            .iter()
            .any(|el| el["key"] == "issues-empty" && el["exiting"] != true)
    );

    let args = json!({
        "action":"report", "title":"Simulator image missing", "priority":2,
        "intent":"Run the iOS smoke test", "details":"No simulator runtime available.",
        "workaround":"Run the test on studio.", "tags":["ios"]
    });
    client
        .command(send(&id, &format!("tool issue {args}")))
        .await
        .unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Event(record) = client.next_item_within(WAIT).await
                && let Event::RunFinished { thread, .. } = record.event
                && thread == id
            {
                break;
            }
        }
    })
    .await
    .expect("reporter finished");
    let get = Command::Feedback(feedback::Command::Get { seq: 1 });
    let Ok(Reply::Feedback(feedback::Reply::Issue(original))) = client.command(get.clone()).await else {
        panic!("the reporter did not file issue #1")
    };
    assert!(original.summary.automatic_cleanup && original.filed[0].thread == id);

    let script = json!([
        {"t":0.1,"type":"move","key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"key":"rail-issues","wait_s":60},
        {"t":0.3,"type":"move","key":"issue-1","wait_s":60},
        {"t":0.7,"type":"mark","name":"before"},
        {"t":0.8,"key":"issue-1","wait_s":60},
        {"t":1.1,"key":"issue-auto","wait_s":60},
        {"t":1.2,"type":"move","key":"issue-cleanup-off","wait_s":60},
        {"t":1.7,"type":"mark","name":"after"}
    ]);
    let (list, page) = run_desktop_at_size(root.path(), fleet.commander().addr, script, "1440x900").await;
    for (tree, key) in [
        (&list, "issues-totals"),
        (&list, "issue-1"),
        (&page, "issue-title"),
        (&page, "issue-latest"),
        (&page, "issue-report-0-thread"),
        (&page, "issue-cleanup-off"),
    ] {
        assert!(
            tree.iter().any(|el| el["key"] == key && el["exiting"] != true),
            "missing {key}"
        );
    }
    let Ok(Reply::Feedback(feedback::Reply::Issue(confirmed))) = client.command(get.clone()).await else {
        panic!("reload issue")
    };
    assert!(!confirmed.summary.automatic_cleanup);
    println!(
        "Desktop opened #1 from sat-0, showed the report and disabled cleanup. Construct confirmed the change."
    );
    let task = json!([
        {"t":0.1,"type":"move","key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"key":"rail-issues","wait_s":60},
        {"t":0.3,"type":"move","key":"issue-1","wait_s":60},
        {"t":0.8,"key":"issue-1","wait_s":60},
        {"t":0.9,"type":"move","key":"issue-make-task","wait_s":60},
        {"t":1.3,"key":"issue-make-task","wait_s":60},
        {"t":1.4,"type":"move","key":"issue-task-created","wait_s":60},
        {"t":1.9,"type":"mark","name":"before"},
        {"t":2.1,"key":"issue-open-task","wait_s":60},
        {"t":2.2,"type":"move","key":"board-detail-title","wait_s":60},
        {"t":2.8,"type":"mark","name":"after"}
    ]);
    let (assigned, board) = run_desktop_at_size(root.path(), fleet.commander().addr, task, "1440x900").await;
    assert!(
        assigned
            .iter()
            .any(|el| el["key"] == "issue-view-board" && el["exiting"] != true)
    );
    assert!(
        board
            .iter()
            .any(|el| el["key"] == "board-detail-title" && el["exiting"] != true)
    );
    let Ok(Reply::Feedback(feedback::Reply::Issue(assigned))) = client.command(get).await else {
        panic!("reload the assigned issue")
    };
    assert_eq!(assigned.summary.task.unwrap().project, original.summary.project);
    println!("Desktop refreshed an empty list and opened the new task on its project's board.");
    fleet.stop().unwrap();
}
