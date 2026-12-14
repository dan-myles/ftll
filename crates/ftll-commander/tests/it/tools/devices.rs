//! Devices (F1) through a commander over real links, with a stand-in Simlock on the device host:
//! an agent on the scripted backend calls `ftll_device` over its satellite's MCP endpoint.
//!
//! - One lease per thread, however often it asks; `run` reaches the leased device; the app's
//!   Release gives it back, and the next lease takes a new id, as Simlock requires.
//! - A thread that settles gives its device back on the next look; a lease Simlock ended on its
//!   own (its TTL, a lost device) is dropped; a host that isn't a device host leases nothing.

use ftll_protocol::fleet;
use ftll_protocol::settings::{self, Level};
use ftll_protocol::sidebar::Shelf;
use ftll_testkit::simlock::Simlock;

use super::*;

async fn set(app: &mut Client, key: &str, machine: &str, value: Value) {
    let reply = app
        .command(Command::Settings(settings::Command::Set {
            key: key.into(),
            level: Level::Machine {
                machine: machine.into(),
            },
            value: Some(value),
            expect: None,
        }))
        .await;
    assert!(reply.is_ok(), "{reply:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_leases_one_device_uses_it_and_gives_it_back_when_released_or_settled() {
    let root = tempfile::tempdir().unwrap();
    let simlock = Simlock::start().await;
    let (commander, addr, _serve) = commander(&root.path().join("commander")).await;
    let mut mac = Daemon::start(&prepared(root.path(), "mac")).await;
    mac.use_simlock(&simlock);
    mac.dial_commander("mac", local(&commander, addr), HEARTBEAT);
    online(&commander, "mac").await;
    let mut app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    let project = add(&mut app, &folder(root.path(), "app"), "mac", None).await;
    let thread = create(&mut app, &project, "mac").await;

    // Not a device host yet: nothing to lease, and the agent is told how that changes.
    let (refused, error) = agent(
        &mut app,
        &commander,
        &thread,
        "device",
        json!({ "action": "lease", "platform": "ios" }),
    )
    .await;
    assert!(error && refused.contains("Turn on Devices"), "{refused}");

    set(&mut app, fleet::DEVICES, "mac", json!(true)).await;
    // Typed, so the test passes on a machine without Xcode.
    set(&mut app, fleet::LABELS, "mac", json!("os=macos xcode=16.4")).await;
    let (hosts, _) = agent(
        &mut app,
        &commander,
        &thread,
        "device",
        json!({ "action": "hosts" }),
    )
    .await;
    assert_eq!(json_of(&hosts)["hosts"][0]["host"], "mac", "{hosts}");

    let (first, error) = agent(
        &mut app,
        &commander,
        &thread,
        "device",
        json!({ "action": "lease", "platform": "ios", "model": "iPhone 16 Pro" }),
    )
    .await;
    assert!(!error, "{first}");
    let lease = json_of(&first)["lease"].clone();
    let id = lease["id"].as_str().unwrap().to_owned();
    assert_eq!(id, fleet::lease_id(&thread.id, 1));
    assert_eq!(lease["model"], "iPhone 16 Pro");
    // Asking again is the same lease, not a second device.
    let (again, _) = agent(
        &mut app,
        &commander,
        &thread,
        "device",
        json!({ "action": "lease", "platform": "ios" }),
    )
    .await;
    assert_eq!(json_of(&again)["lease"]["id"], id.as_str());
    assert_eq!(simlock.held(), vec![id.clone()]);
    assert_eq!(simlock.created(), 1);
    assert_eq!(ftll_commander::devices::held(&commander).await.len(), 1);

    let (ran, error) = agent(
        &mut app,
        &commander,
        &thread,
        "device",
        json!({ "action": "run", "tool": "simctl", "args": ["listapps"] }),
    )
    .await;
    assert!(!error, "{ran}");
    assert_eq!(json_of(&ran)["exit_code"], 0);
    assert!(
        json_of(&ran)["stdout"]
            .as_str()
            .unwrap()
            .contains("simctl listapps")
    );

    // The app's Release.
    let released = app
        .command(Command::Fleet(fleet::Command::Release { lease: id.clone() }))
        .await;
    assert_eq!(released, Ok(Reply::Accepted));
    assert!(simlock.held().is_empty());
    let (status, _) = agent(
        &mut app,
        &commander,
        &thread,
        "device",
        json!({ "action": "status" }),
    )
    .await;
    assert!(json_of(&status)["lease"].is_null(), "{status}");

    // A new lease takes the next id: Simlock refuses an ended one's for a day.
    let (second, _) = agent(
        &mut app,
        &commander,
        &thread,
        "device",
        json!({ "action": "lease", "platform": "ios" }),
    )
    .await;
    let second = json_of(&second)["lease"]["id"].as_str().unwrap().to_owned();
    assert_eq!(second, fleet::lease_id(&thread.id, 2));

    // Settling the thread gives the device back on the next look.
    let shelved = app
        .command(Command::ThreadShelve {
            thread: thread.id.clone(),
            shelf: Shelf::Settled,
        })
        .await;
    assert!(shelved.is_ok(), "{shelved:?}");
    until("the settled thread's mirror", async || {
        let threads = commander
            .read(|core| core.shell_snapshot().unwrap().threads)
            .await;
        threads
            .iter()
            .any(|t| t.id == thread.id && t.sidebar.shelf == Shelf::Settled)
            .then_some(())
    })
    .await;
    ftll_commander::devices::look(&commander).await;
    assert!(simlock.held().is_empty());
    assert!(ftll_commander::devices::held(&commander).await.is_empty());

    // A lease Simlock ended on its own is dropped at the next look.
    let other = create(&mut app, &project, "mac").await;
    let (third, _) = agent(
        &mut app,
        &commander,
        &other,
        "device",
        json!({ "action": "lease", "platform": "ios" }),
    )
    .await;
    let third = json_of(&third)["lease"]["id"].as_str().unwrap().to_owned();
    simlock.expire(&third);
    ftll_commander::devices::look(&commander).await;
    assert!(ftll_commander::devices::held(&commander).await.is_empty());
}
