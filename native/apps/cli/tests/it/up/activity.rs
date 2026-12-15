//! Inspect OpenCode's work under the finished turns in the desktop transcript.

use ftll_protocol::{ItemStatus, TodoStatus, TurnItemBody};
use serde_json::{Value, json};

use super::{WAIT, gateway_thread_with, gateway_tool_turn};
use crate::e2e_composer::{run_desktop, snapshot};

fn visible(tree: &[Value], key: &str) -> bool {
    tree.iter().any(|e| e["inert"] != true && e["key"] == key)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/activity.sh"]
async fn filter_a_plan_and_inspect_a_child_read() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("first.txt"), "Marigold").unwrap();
    std::fs::write(folder.path().join("second.txt"), "Saffron").unwrap();
    let (up, mut app, thread) = gateway_thread_with(data.path(), folder.path(), |process| {
        process.env("OPENCODE_FLAGS", "todo");
    })
    .await;
    let id = thread.id;
    gateway_tool_turn(
        &mut app,
        &id,
        "Test the desktop activity log. Use the read tool twice. First read missing.txt (the error is expected), then read first.txt. \
         Use todowrite to record exactly two tasks: 'Check first file' completed and 'Check second file' pending. \
         Leave that second task pending for my next message. Reply with only the word in first.txt.",
        &["read", "todo", "todowrite"],
    )
    .await;
    let state = snapshot(&mut app, &id).await;
    let read = |status| {
        let item = state
            .items
            .iter()
            .find(|item| {
                item.status == status
                    && matches!(&item.body, TurnItemBody::Tool { name, .. } if name == "read")
            })
            .unwrap_or_else(|| panic!("missing {status:?} read"));
        format!("line-{}", item.id)
    };
    let success = read(ItemStatus::Completed);
    let failure = read(ItemStatus::Failed);
    assert!(
        state.items.iter().any(|item| {
            let TurnItemBody::TodoList { todos } = &item.body else {
                return false;
            };
            todos.len() == 2
                && todos[0].status == TodoStatus::Completed
                && todos[1].status == TodoStatus::Pending
        }),
        "a two-step plan with one completed task"
    );
    let run = &state.runs[0].id;
    let filter = async |mode: &str| {
        let script = json!([
            {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
            {"t":0.2,"type":"move","key":format!("title-of-{id}"),"wait_s":60},
            {"t":0.3,"type":"move","key":format!("copy-{run}"),"wait_s":60},
            {"t":0.4,"key":format!("toggle-turn-{run}"),"wait_s":60},
            {"t":0.5,"type":"move","key":success,"wait_s":60},
            {"t":0.6,"type":"mark","name":"before"},
            {"t":0.7,"key":"tool-visibility","wait_s":60},
            {"t":0.8,"key":format!("tools-{mode}"),"wait_s":60},
            {"t":1.1,"type":"mark","name":"after"}
        ]);
        run_desktop(data.path(), up.addr, script).await
    };
    let (all, errors) = filter("HideSuccessful").await;
    assert!(visible(&all, &failure) && visible(&all, &success));
    assert!(visible(&errors, &failure) && !visible(&errors, &success));
    let (_, none) = filter("None").await;
    assert!(!visible(&none, &failure) && !visible(&none, &success));
    for tree in [&all, &errors, &none] {
        assert!(visible(tree, "todo-0") && visible(tree, "todo-1"));
        for text in ["1 of 2", "Check first file", "Check second file", "Marigold"] {
            assert!(
                tree.iter().any(|e| e["inert"] != true && e["text"] == text),
                "missing {text}"
            );
        }
    }
    println!(
        "All tools showed both reads. Hide successful kept the error. Hide tools left the reply and the half-complete plan."
    );

    gateway_tool_turn(
        &mut app,
        &id,
        "Use the subagent tool with the general agent. Have it use the read tool to read second.txt and return its one word. \
         Wait for the child to finish. Do not read it yourself. Reply with only the word it found.",
        &["read", "subagent", "task", "todo", "todowrite"],
    )
    .await;
    // A background child can finish after the parent's first reply.
    let (run, header, child) = tokio::time::timeout(WAIT, async {
        loop {
            let state = snapshot(&mut app, &id).await;
            let card = state.items.iter().find(|item| {
                item.status == ItemStatus::Completed && matches!(item.body, TurnItemBody::Subagent { .. })
            });
            if let Some(card) = card
                && let Some(read) = state.items.iter().find(|item| {
                    item.parent.as_ref() == Some(&card.id)
                        && item.status == ItemStatus::Completed
                        && matches!(&item.body, TurnItemBody::Tool { name, output: Some(text), .. }
                            if name == "read" && text.contains("Saffron"))
                })
            {
                let run = card.run.clone().unwrap();
                for owner in [&state.runs[0].id, &run] {
                    assert!(
                        state.items.iter().any(|item| {
                            item.run.as_ref() == Some(owner)
                                && matches!(item.body, TurnItemBody::Usage { .. })
                        }),
                        "the transcript kept usage for {owner}"
                    );
                }
                break (
                    run,
                    format!("subagent-header-{}", card.id),
                    format!("line-{}", read.id),
                );
            }
            app.next_item().await;
        }
    })
    .await
    .expect("the child read second.txt");
    let script = json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"type":"move","key":format!("title-of-{id}"),"wait_s":60},
        {"t":0.3,"type":"move","key":format!("copy-{run}"),"wait_s":60},
        {"t":0.4,"type":"wheel","key":"transcript-items","dy":-5000,"precise":true},
        {"t":0.6,"type":"move","key":format!("toggle-turn-{run}"),"wait_s":60},
        {"t":0.7,"key":format!("toggle-turn-{run}")},
        {"t":1.0,"type":"wheel","key":"transcript-items","dy":-5000,"precise":true},
        {"t":1.2,"type":"move","key":header,"wait_s":60},
        {"t":1.3,"type":"mark","name":"before"},
        {"t":1.4,"key":header},
        {"t":1.7,"type":"wheel","key":"transcript-items","dy":-5000,"precise":true},
        {"t":1.9,"type":"move","key":child,"wait_s":60},
        {"t":2.0,"type":"mark","name":"after"}
    ]);
    let (collapsed, expanded) = run_desktop(data.path(), up.addr, script).await;
    assert!(visible(&collapsed, &header) && !visible(&collapsed, &child));
    assert!(visible(&expanded, &header) && visible(&expanded, &child));
    println!("Expanding the subagent card revealed its read of second.txt.");
    up.stop();
}
