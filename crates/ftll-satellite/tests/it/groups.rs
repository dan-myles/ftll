//! Thread groups (N1): a thread joins a group by name, keeps it across a restart and a new
//! subscriber, a second identical ask changes nothing, and a name too long is refused.

use ftll_protocol::{Command, ErrorCode, Reply};
use ftll_testkit::{Client, Daemon};

use crate::sidebar::{add_project, create_thread, shell_thread};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_joins_a_group_by_name_keeps_it_and_leaves_it() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let folder = root.path().join("app");
    std::fs::create_dir_all(&folder).unwrap();
    let daemon = Daemon::start(&data).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, &folder).await;
    let thread = create_thread(&mut client, &project).await;
    let set = |group: Option<&str>| Command::ThreadGroupSet {
        thread: thread.id.clone(),
        group: group.map(str::to_owned),
    };

    // Spaces are tidied; the name is kept as written.
    assert_eq!(
        client.command(set(Some("  Launch   week "))).await,
        Ok(Reply::Accepted)
    );
    assert_eq!(
        shell_thread(&daemon, &thread.id).await.and_then(|t| t.group),
        Some("Launch week".into())
    );
    // Asked again: accepted, and nothing new happens.
    let seq = shell_thread(&daemon, &thread.id).await.map(|t| t.updated_at);
    assert_eq!(
        client.command(set(Some("Launch week"))).await,
        Ok(Reply::Accepted)
    );
    assert_eq!(shell_thread(&daemon, &thread.id).await.map(|t| t.updated_at), seq);

    let refused = client.command(set(Some(&"x".repeat(61)))).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::BadRequest);

    // Across a restart, from the log.
    drop(client);
    daemon.stop();
    let daemon = Daemon::start(&data).await;
    assert_eq!(
        shell_thread(&daemon, &thread.id).await.and_then(|t| t.group),
        Some("Launch week".into())
    );
    let mut client = Client::connect(daemon.addr).await;
    assert_eq!(client.command(set(None)).await, Ok(Reply::Accepted));
    assert_eq!(
        shell_thread(&daemon, &thread.id).await.and_then(|t| t.group),
        None
    );
}
