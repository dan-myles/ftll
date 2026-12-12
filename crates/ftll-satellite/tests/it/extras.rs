//! Thread extras on a scripted backend: a fork is exactly its prefix and links back, and a fork
//! from before a cleared session is refused.

use ftll_protocol::{Command, ErrorCode, Reply, TurnItemBody};
use ftll_testkit::{Client, Daemon};

use crate::sidebar::{add_project, converse, create_thread, fork, reply_saying, transcript};

#[tokio::test]
async fn a_fork_is_exactly_its_prefix_links_back_and_one_from_before_a_clear_is_refused() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    converse(&mut client, &daemon, &thread.id, "say first answer").await;
    converse(&mut client, &daemon, &thread.id, "say second answer").await;

    let snapshot = transcript(&daemon, &thread.id).await;
    let forked = fork(&mut client, &thread.id, reply_saying(&snapshot, "first answer")).await;
    let copied: Vec<TurnItemBody> = transcript(&daemon, &forked.id)
        .await
        .items
        .into_iter()
        .map(|i| i.body)
        .collect();
    assert_eq!(
        copied,
        snapshot.items[..2]
            .iter()
            .map(|i| i.body.clone())
            .collect::<Vec<_>>(),
        "exactly the prefix"
    );
    let origin = forked.forked_from.expect("the fork links back");
    assert!(!origin.side_chat);
    assert_eq!(origin.thread, thread.id);
    let Reply::Thread { thread: side } = client
        .command(Command::ThreadSideChat {
            thread: thread.id.clone(),
        })
        .await
        .unwrap()
    else {
        panic!("side chat")
    };
    let side = transcript(&daemon, &side.id).await;
    let from = side.thread.forked_from.unwrap();
    assert!(from.side_chat && from.thread == thread.id);
    assert_eq!(side.items.len(), snapshot.items.len());
    assert_eq!(origin.title, thread.title);
    assert_eq!(origin.item, Some(reply_saying(&snapshot, "first answer")));

    // After `/clear`, the new session never had the earlier turns, and their ids are gone: a
    // fork from one is refused; one from after the clear is made.
    assert_eq!(
        client
            .command(Command::ThreadClear {
                thread: thread.id.clone(),
            })
            .await,
        Ok(Reply::Accepted)
    );
    converse(&mut client, &daemon, &thread.id, "say after the clear").await;
    let snapshot = transcript(&daemon, &thread.id).await;
    let refused = client
        .command(Command::ThreadFork {
            thread: thread.id.clone(),
            item: Some(reply_saying(&snapshot, "second answer")),
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unsupported);
    assert_eq!(refused.message, ftll_satellite::manage::BEFORE_CLEAR);
    fork(
        &mut client,
        &thread.id,
        reply_saying(&snapshot, "after the clear"),
    )
    .await;
    daemon.stop();
}
