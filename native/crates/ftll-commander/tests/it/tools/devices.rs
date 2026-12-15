//! Devices (F1) through a commander over real links, with a stand-in Simlock on the device host:
//! an agent on the scripted backend calls `ftll_device` over its satellite's MCP endpoint.
//!
//! - One lease per thread, however often it asks; `run` reaches the leased device; the app's
//!   Release gives it back, and the next lease takes a new id, as Simlock requires.
//! - A thread that settles gives its device back on the next look; a lease Simlock ended on its
//!   own (its TTL, a lost device) is dropped; a host that isn't a device host leases nothing.
//! - Fleet roles: a build and simulator machine takes no new thread, and a thread satellite's
//!   builds and simulators go to it rather than staying on the satellite.

use ftll_protocol::fleet;
use ftll_protocol::placement::{self, Place};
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
    // Label requirements pick hosts by F2's matcher: a newer Xcode than any host has leases nothing.
    let (refused, error) = agent(
        &mut app,
        &commander,
        &thread,
        "device",
        json!({ "action": "lease", "platform": "ios", "labels": ["xcode>=17"] }),
    )
    .await;
    assert!(error && refused.contains("every label"), "{refused}");
    assert_eq!(simlock.created(), 0);

    let (first, error) = agent(
        &mut app,
        &commander,
        &thread,
        "device",
        json!({
            "action": "lease", "platform": "ios", "model": "iPhone 16 Pro",
            "labels": ["xcode>=16", "os=macos"],
        }),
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

/// A watched device streams its screen through the commander as pictures the app can decode, and
/// a tap from the app reaches the device's input; nothing streams once the app stops watching.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_watched_device_streams_pictures_through_the_commander_and_takes_a_tap() {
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
    set(&mut app, fleet::DEVICES, "mac", json!(true)).await;
    set(&mut app, fleet::LABELS, "mac", json!("os=macos xcode=16.4")).await;
    let (leased, _) = agent(
        &mut app,
        &commander,
        &thread,
        "device",
        json!({ "action": "lease", "platform": "ios" }),
    )
    .await;
    let lease = json_of(&leased)["lease"]["id"].as_str().unwrap().to_owned();
    assert_eq!(simlock.streams(), 0, "nothing is captured before anyone watches");

    let watching = app
        .request(ftll_protocol::Request::DeviceWatch { lease: lease.clone() })
        .await;
    let Ok(Reply::Fleet(fleet::Reply::Watching { ticket })) = watching else {
        panic!("expected a screen lane, got {watching:?}");
    };
    let lane = app.link().accept_lane(&ticket).await.unwrap();
    let (mut up, mut down) = lane.split();

    // A tap goes up the same lane, to Simlock's input socket.
    let tap = [
        fleet::Input::Touch {
            phase: fleet::Touch::Begin,
            x: 120.0,
            y: 300.0,
        },
        fleet::Input::Touch {
            phase: fleet::Touch::End,
            x: 120.0,
            y: 300.0,
        },
    ];
    for input in &tap {
        up.send(&input.framed()).await.unwrap();
    }

    let mut splitter = ftll_video::FrameSplitter::new();
    let mut decoder = ftll_video::Decoder::new();
    let mut pictures = 0;
    while pictures < 30 {
        let chunk = tokio::time::timeout(WAIT, down.recv())
            .await
            .unwrap()
            .unwrap()
            .expect("the screen stays open while it is watched");
        for frame in splitter.push(&chunk).unwrap() {
            if let Some(picture) = decoder.push(&frame).unwrap() {
                assert_eq!((picture.width, picture.height), (360, 780));
                pictures += 1;
            }
        }
    }
    assert_eq!(simlock.streams(), 1);
    until("the tap at the device", async || {
        let inputs = simlock.inputs();
        (inputs.len() == 2).then_some(inputs)
    })
    .await
    .iter()
    .zip(["begin", "end"])
    .for_each(|(message, phase)| {
        assert_eq!(message[0], 3, "Simlock's touch tag");
        let body: Value = serde_json::from_slice(&message[1..]).unwrap();
        assert_eq!(body["type"], phase);
        assert_eq!(body["x"], 120.0);
    });

    // The app stops watching: the host's request to Simlock goes, so nothing is captured, and
    // the decoder gives its session back.
    drop((up, down));
    drop(decoder);
    assert_eq!(
        ftll_video::live_sessions(),
        0,
        "a decoder session outlived its stream"
    );
    until("the screen to stop", async || {
        (simlock.open_streams() == 0).then_some(())
    })
    .await;
}

/// A new thread for `project` placed by `on`.
async fn placed(app: &mut Client, project: &Project, on: Place) -> Result<Thread, String> {
    let command = Command::Placement(placement::Command::ThreadCreate {
        project: project.id.clone(),
        title: None,
        model: None,
        workspace: Default::default(),
        on,
    });
    match app.command(command).await {
        Ok(Reply::Thread { thread }) => Ok(thread),
        Err(error) => Err(error.message),
        other => panic!("expected a thread or an error, got {other:?}"),
    }
}

/// Fleet roles: a build and simulator machine (`forge`, Runs threads off) never gets a new
/// thread, while the thread satellite (`laptop`) does, and placement follows a role change at
/// once. The laptop can build and host devices itself, yet its agent's build and simulator go to
/// forge, each result saying where it ran, and the agent is told where they go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_build_machine_takes_no_threads_and_takes_the_thread_satellites_builds_and_devices() {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander")).await;
    let (laptop_lock, forge_lock) = (Simlock::start().await, Simlock::start().await);
    let mut laptop = Daemon::start(&prepared(root.path(), "laptop")).await;
    laptop.use_simlock(&laptop_lock);
    laptop.dial_commander("laptop", local(&commander, addr), HEARTBEAT);
    let forge_dir = prepared(root.path(), "forge");
    let mut forge = Daemon::start(&forge_dir).await;
    forge.use_simlock(&forge_lock);
    forge.dial_commander("forge", local(&commander, addr), HEARTBEAT);
    online(&commander, "laptop").await;
    online(&commander, "forge").await;
    let mut app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    for machine in ["laptop", "forge"] {
        set(&mut app, fleet::BUILD, machine, json!(true)).await;
        set(&mut app, fleet::DEVICES, machine, json!(true)).await;
        set(&mut app, fleet::LABELS, machine, json!("os=macos xcode=16.4")).await;
    }
    set(&mut app, fleet::THREADS, "forge", json!(false)).await;

    // The project has a checkout on both; a git one on the laptop, for builds.
    let repo = folder(root.path(), "app");
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&repo)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-qm", "one"]);
    let project = add(&mut app, &repo, "laptop", None).await;
    add(
        &mut app,
        &folder(root.path(), "app-forge"),
        "forge",
        Some(&project),
    )
    .await;

    // Forge takes no new thread, named or not.
    let refused = placed(
        &mut app,
        &project,
        Place::Machine {
            machine: "forge".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(refused.contains("doesn't run threads"), "{refused}");
    for _ in 0..3 {
        let auto = placed(&mut app, &project, Place::Auto).await.unwrap();
        assert_eq!(auto.machine.as_ref().map(|m| m.as_str()), Some("laptop"));
    }
    // A role change counts at once, and a thread placed meanwhile stays when it's turned off.
    set(&mut app, fleet::THREADS, "forge", json!(true)).await;
    let on_forge = placed(
        &mut app,
        &project,
        Place::Machine {
            machine: "forge".into(),
        },
    )
    .await
    .unwrap();
    set(&mut app, fleet::THREADS, "forge", json!(false)).await;
    assert!(
        placed(
            &mut app,
            &project,
            Place::Machine {
                machine: "forge".into()
            }
        )
        .await
        .is_err()
    );
    let kept = commander
        .read({
            let id = on_forge.id.clone();
            move |core| core.thread_machine(&id).ok()
        })
        .await;
    assert_eq!(kept.as_ref().map(|m| m.as_str()), Some("forge"));

    // The laptop's agent is told where builds and simulators go.
    let line = commander
        .read(|core| ftll_commander::hub::context::fleet_line(core, &"laptop".into()))
        .await
        .expect("a fleet line for the laptop's threads");
    assert!(
        line.contains("ftll_build (on forge)") && line.contains("ftll_device (on forge)"),
        "{line}"
    );

    // Its build runs on forge, in forge's slot, though the laptop builds too.
    let thread = create(&mut app, &project, "laptop").await;
    let full = app
        .command(Command::ThreadRuntimeModeSet {
            thread: thread.id.clone(),
            mode: ftll_protocol::RuntimeMode::FullAccess,
        })
        .await;
    assert!(full.is_ok(), "{full:?}");
    let (built, error) = agent(
        &mut app,
        &commander,
        &thread,
        "build",
        json!({ "action": "run", "command": "pwd", "wait": 60 }),
    )
    .await;
    assert!(!error, "{built}");
    let built = json_of(&built);
    assert_eq!(built["state"], "succeeded", "{built:#}");
    assert_eq!(built["host"], "forge", "{built:#}");
    assert_eq!(built["ran_on"], "forge, the build machine");
    // `pwd` in the build: a slot under forge's own folder, which no laptop process touches.
    let ran_in = built["log_tail"]
        .as_str()
        .unwrap()
        .lines()
        .find(|line| line.starts_with('/'))
        .expect("pwd printed a path")
        .trim()
        .to_owned();
    let forge_at = forge_dir.canonicalize().unwrap();
    assert!(
        std::path::Path::new(&ran_in).starts_with(&forge_at)
            || std::path::Path::new(&ran_in).starts_with(&forge_dir),
        "the build ran in {ran_in}, not under forge's {}",
        forge_at.display()
    );

    // So does its simulator.
    let (leased, error) = agent(
        &mut app,
        &commander,
        &thread,
        "device",
        json!({ "action": "lease", "platform": "ios" }),
    )
    .await;
    assert!(!error, "{leased}");
    let leased = json_of(&leased);
    assert_eq!(leased["lease"]["host"], "forge", "{leased:#}");
    assert_eq!(leased["ran_on"], "forge, the simulator machine");
    assert_eq!((laptop_lock.created(), forge_lock.created()), (0, 1));

    // Draining forge: it takes no thread even with threads on, and the next build has only the
    // laptop left, which says so.
    set(&mut app, fleet::THREADS, "forge", json!(true)).await;
    set(&mut app, fleet::CORDON, "forge", json!(true)).await;
    let draining = placed(
        &mut app,
        &project,
        Place::Machine {
            machine: "forge".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(draining.contains("is draining"), "{draining}");
    let (fallback, error) = agent(
        &mut app,
        &commander,
        &thread,
        "build",
        json!({ "action": "run", "command": "true", "wait": 60 }),
    )
    .await;
    assert!(!error, "{fallback}");
    let fallback = json_of(&fallback);
    assert_eq!(fallback["host"], "laptop", "{fallback:#}");
    assert_eq!(
        fallback["ran_on"],
        "laptop, this thread's own machine: no other build machine could take it"
    );
}
