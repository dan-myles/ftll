//! The commander's core across crashes: a batch mirrored but not relayed is relayed when the
//! commander next opens, once; machines it showed online come back offline; mirrors and the
//! thread directory come back from disk.

use ftll_commander::Core;
use ftll_commander::core::{ShellStart, ThreadStart};
use ftll_protocol::machine::{self, Load, MachineStatus, Registration};
use ftll_protocol::{Event, EventRecord, LogId, Project, Seq, Thread, ThreadStatus};

fn registration(log: &LogId) -> Registration {
    Registration {
        machine: "sat".into(),
        log: log.clone(),
        os: "macos".into(),
        arch: "aarch64".into(),
        software: "ftll test".into(),
        load: Load::default(),
        backend: None,
        labels: Vec::new(),
        fleet: None,
    }
}

/// A satellite log with a project and `threads` threads.
fn origin(threads: usize) -> ftll_store::Store {
    let mut store = ftll_store::Store::open_in_memory(&[]).unwrap();
    let mut events = vec![Event::ProjectAdded {
        project: Project {
            id: "p".into(),
            name: "app".into(),
            path: "/src/app".into(),
            created_at: 1,
            sidebar: Default::default(),
            checkouts: Vec::new(),
            trust: Default::default(),
            git: None,
            remote: None,
            repo: None,
        },
    }];
    for n in 0..threads {
        events.push(Event::ThreadCreated {
            thread: Thread {
                group: None,
                id: format!("t{n}").as_str().into(),
                project: "p".into(),
                title: "New thread".into(),
                backend: "scripted".into(),
                model: None,
                variant: None,
                status: ThreadStatus::Idle,
                created_at: 1,
                updated_at: 1,
                sidebar: Default::default(),
                workspace: Default::default(),
                pr: None,
                issue: None,
                machine: None,
                runtime_mode: Default::default(),
                grants: Vec::new(),
                project_config: true,
                resume_at: None,
                login: Default::default(),
                activity: None,
                forked_from: None,
            },
        });
    }
    store.append_events(events).unwrap();
    store
}

fn relayed(core: &Core) -> Vec<Event> {
    core.events()
        .unwrap()
        .into_iter()
        .map(|record| record.event)
        .filter(|event| !event.is_commander_event())
        .collect()
}

#[test]
fn a_batch_mirrored_before_a_crash_is_relayed_once_on_the_next_open() {
    let dir = tempfile::tempdir().unwrap();
    let sat = origin(3);
    let log = sat.log().clone();
    let all: Vec<EventRecord> = sat.log_after(Seq(0), 100).unwrap();
    {
        let mut core = Core::open(dir.path()).unwrap();
        let link = core.register(registration(&log), "sat".into(), 5).unwrap();
        assert_eq!(link.cursor, Seq(0));
        core.ingest(&log, link.generation, all[..2].to_vec()).unwrap();
        core.crash_after_next_mirror();
        assert!(core.ingest(&log, link.generation, all[2..].to_vec()).is_err());
        // The mirror has everything; the commander's log only the first batch's shell events.
        assert_eq!(core.mirror_events(&log).unwrap(), all);
        assert_eq!(relayed(&core).len(), 2);
    }
    let core = Core::open(dir.path()).unwrap();
    let expected: Vec<Event> = all.iter().map(|record| record.event.clone()).collect();
    assert_eq!(relayed(&core), expected, "relayed once each, in order");
    assert_eq!(core.mirror_cursor(&log), Some(all.last().unwrap().seq));
    assert_eq!(core.thread_log(&"t2".into()), Some(&log));
    let machine = &core.machines()[0];
    assert_eq!(machine.status, MachineStatus::Offline);
    let snapshot = core.shell_snapshot().unwrap();
    assert_eq!((snapshot.projects.len(), snapshot.threads.len()), (1, 3));

    // Opening again changes nothing more.
    drop(core);
    let again = Core::open(dir.path()).unwrap();
    assert_eq!(relayed(&again), expected);
    let offline = again
        .events()
        .unwrap()
        .iter()
        .filter(|record| matches!(record.event, Event::Machine(machine::Event::Offline { .. })))
        .count();
    assert_eq!(offline, 1);
}

#[test]
fn a_resumed_feed_replays_unwatched_events_then_publishes_only_new_ones() {
    let dir = tempfile::tempdir().unwrap();
    let mut sat = origin(1);
    let log = sat.log().clone();
    let thread = ftll_protocol::ThreadId::from("t0");
    sat.append_events(
        [ThreadStatus::NeedsInput, ThreadStatus::Idle]
            .into_iter()
            .map(|status| Event::ThreadStatusChanged {
                activity: None,
                thread: thread.clone(),
                status,
            })
            .collect(),
    )
    .unwrap();
    let all = sat.log_after(Seq(0), 100).unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    let link = core.register(registration(&log), "sat".into(), 5).unwrap();
    let before = core.shell_snapshot().unwrap().seq;
    let first = core.ingest(&log, link.generation, all[..2].to_vec()).unwrap();

    let (mut shell, ShellStart::Events(replay), _) = core.shell_start(Some(before)).unwrap() else {
        panic!("expected a shell replay");
    };
    assert_eq!(replay, first.relayed);
    let mut feed = core
        .thread_start(&thread, Some(all[0].seq), Some(&log))
        .unwrap()
        .unwrap();
    let ThreadStart::Events(replay) = feed.start else {
        panic!("expected a thread replay")
    };
    assert_eq!(replay, all[1..2]);

    let ingested = core.ingest(&log, link.generation, all.clone()).unwrap();
    assert_eq!(ingested.mirrored, all[2..]);
    for record in &ingested.mirrored {
        assert_eq!(feed.live.try_recv().unwrap(), *record);
    }
    for record in &ingested.relayed {
        assert_eq!(shell.try_recv().unwrap(), *record);
    }
    assert!(feed.live.is_empty() && shell.is_empty());
    assert_eq!(core.mirror_events(&log).unwrap(), all);
    assert_eq!(relayed(&core).len(), all.len());
}

#[test]
fn a_wiped_satellite_gets_a_fresh_mirror_and_the_old_one_stays_readable() {
    let dir = tempfile::tempdir().unwrap();
    let old = origin(1);
    let new = origin(2);
    let mut core = Core::open(dir.path()).unwrap();
    let first = core.register(registration(old.log()), "sat".into(), 5).unwrap();
    core.ingest(old.log(), first.generation, old.log_after(Seq(0), 100).unwrap())
        .unwrap();
    assert!(
        core.disconnect(&"sat".into(), old.log(), first.generation, 6)
            .unwrap()
    );
    let second = core.register(registration(new.log()), "sat".into(), 7).unwrap();
    assert_eq!(second.cursor, Seq(0), "a new log starts from the beginning");
    core.ingest(new.log(), second.generation, new.log_after(Seq(0), 100).unwrap())
        .unwrap();
    // The old link can't write any more.
    assert!(matches!(
        core.ingest(old.log(), first.generation, vec![]),
        Err(ftll_commander::Error::Superseded)
    ));
    assert_eq!(core.machines()[0].log, *new.log());
    assert!(core.mirror_store(old.log()).is_some());
    // Both mirrors' threads are served; "t0" exists in both, and the newest mirror holds it now.
    assert_eq!(core.thread_log(&"t1".into()), Some(new.log()));
    assert!(core.thread_start(&"t0".into(), None, None).unwrap().is_some());
}

#[test]
fn a_log_id_that_is_not_a_plain_name_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    let bad = LogId("../escape".into());
    assert!(core.register(registration(&bad), "sat".into(), 5).is_err());
    assert!(core.machines().is_empty());
}

#[test]
fn an_older_link_of_a_machine_can_neither_feed_its_mirror_nor_take_it_offline() {
    let dir = tempfile::tempdir().unwrap();
    let sat = origin(2);
    let log = sat.log().clone();
    let all = sat.log_after(Seq(0), 100).unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    let old = core.register(registration(&log), "sat".into(), 5).unwrap();
    core.ingest(&log, old.generation, all[..1].to_vec()).unwrap();
    // The machine links again before the old link is noticed gone.
    let new = core.register(registration(&log), "sat".into(), 6).unwrap();
    assert_eq!(new.cursor, all[0].seq);
    assert!(matches!(
        core.ingest(&log, old.generation, all[1..].to_vec()),
        Err(ftll_commander::Error::Superseded)
    ));
    assert!(!core.disconnect(&"sat".into(), &log, old.generation, 7).unwrap());
    assert_eq!(core.machines()[0].status, MachineStatus::Online);
    core.ingest(&log, new.generation, all[1..].to_vec()).unwrap();
    assert_eq!(core.mirror_events(&log).unwrap(), all);
}

/// An offline feed can route from the commander's index alone. The next feed
/// invalidates that index before the first write, even if the relay then dies.
#[test]
fn an_offline_mirror_opens_on_demand_and_a_crash_invalidates_its_index() {
    let dir = tempfile::tempdir().unwrap();
    let mut sat = origin(1);
    let log = sat.log().clone();
    let thread = ftll_protocol::ThreadId::from("t0");
    sat.append_events(vec![Event::ThreadStatusChanged {
        activity: None,
        thread: thread.clone(),
        status: ThreadStatus::NeedsInput,
    }])
    .unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    let link = core.register(registration(&log), "sat".into(), 5).unwrap();
    assert_eq!(core.machines()[0].last_mirrored, None);
    core.set_clock(Some(5));
    core.ingest(&log, link.generation, sat.log_after(Seq(0), 100).unwrap())
        .unwrap();
    assert_eq!(core.machines()[0].last_mirrored, Some(5));
    core.disconnect(&"sat".into(), &log, link.generation, 6).unwrap();
    let path = core.mirror_paths().pop().unwrap();
    drop(core);

    // A temporary outage must neither replace the mirror with an empty database
    // nor lose the pending decision. A failed first read can be retried.
    let held = dir.path().join("held.sqlite");
    std::fs::rename(&path, &held).unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    assert_eq!(core.thread_log(&thread), Some(&log));
    assert_eq!(core.mirror_cursor(&log), Some(sat.last_seq().unwrap()));
    assert_eq!(core.machines()[0].last_mirrored, Some(5));
    assert!(ftll_commander::queue::snapshot(&core, 7).is_err());
    let error = ftll_commander::queue::answer(
        &mut core,
        "input:t0:question",
        ftll_protocol::queue::Answer::Dismiss,
        7,
    )
    .unwrap_err();
    assert_eq!(error.code, ftll_protocol::ErrorCode::Internal);
    let backup = tempfile::tempdir().unwrap();
    assert!(ftll_commander::backup::snapshot::databases(dir.path(), backup.path()).is_err());
    assert!(!path.exists());
    std::fs::rename(&held, &path).unwrap();
    assert!(core.thread_start(&thread, None, None).unwrap().is_some());

    // Backups copy each mirror after the commander. Simulate an event landing
    // in that gap by replacing the backup's mirror with the later copy below.
    ftll_commander::backup::snapshot::databases(dir.path(), backup.path()).unwrap();
    let link = core.register(registration(&log), "sat".into(), 8).unwrap();
    core.set_clock(Some(9));
    core.ingest(&log, link.generation, sat.log_after(Seq(0), 100).unwrap())
        .unwrap();
    assert_eq!(
        core.machines()[0].last_mirrored,
        Some(5),
        "a replay is not a new batch"
    );
    let batch = sat
        .append_events(vec![Event::ThreadDeleted {
            thread: thread.clone(),
        }])
        .unwrap();
    core.crash_after_next_mirror();
    assert!(matches!(
        core.ingest(&log, link.generation, batch),
        Err(ftll_commander::Error::Crashed)
    ));
    drop(core);
    let copy = backup.path().join(path.strip_prefix(dir.path()).unwrap());
    ftll_commander::backup::snapshot::online_copy(&path, &copy).unwrap();
    for root in [dir.path(), backup.path()] {
        let core = Core::open(root).unwrap();
        assert_eq!(core.machines()[0].last_mirrored, Some(9));
        assert_eq!(core.thread_log(&thread), None);
        assert_eq!(core.mirror_cursor(&log), Some(sat.last_seq().unwrap()));
        assert!(matches!(relayed(&core).last(), Some(Event::ThreadDeleted { .. })));
    }
}
