//! Round-trip the log's event types and the notices that share the satellite link.

use super::*;
use ftll_protocol::config::{Rev, Took};
use ftll_protocol::machine::{BackendHealth, Load};
use ftll_protocol::{Event, Seq};

#[tokio::test]
async fn events_relays_and_machine_notices_reach_their_own_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let commander = Commander::open(dir.path(), "hq").await.unwrap();
    let machine = MachineId::from("sat");
    let subscription = RequestId::from("mirror:log:1");
    let relays = Relays::default();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    lock(&relays).insert("git".into(), tx);
    let mut batch = Vec::new();
    let mut load = None;
    let mut feed = Feeding {
        generation: crate::core::Generation(1),
        commander: &commander,
        machine: &machine,
        subscription: &subscription,
        relays: &relays,
        batch: &mut batch,
        load: &mut load,
    };

    let mut expected = Vec::new();
    for (i, line) in include_str!("../../../tests/fixtures/events.jsonl")
        .lines()
        .enumerate()
    {
        let event: Event = serde_json::from_str(line).unwrap_or_else(|e| panic!("{line}: {e}"));
        // The commander stores its own subjects as bare events. A satellite never sends
        // them or ThreadLaunched on the replication feed.
        if event.is_commander_event() || matches!(event, Event::ThreadLaunched { .. }) {
            assert_eq!(Payload::json(&event).unwrap().decode::<Event>().unwrap(), event);
            continue;
        }
        let record = EventRecord {
            seq: Seq(i as u64 + 1),
            at: 1,
            event,
        };
        let message = Notification::Stream {
            subscription: subscription.clone(),
            item: StreamItem::Event(record.clone()),
        };
        feed.take(Inbound::Notify(Payload::json(&message).unwrap()));
        expected.push(record);
    }
    assert!(!expected.is_empty());
    let git = StreamItem::Git(Default::default());
    feed.take(Inbound::Notify(
        Payload::json(&Notification::Stream {
            subscription: "git".into(),
            item: git.clone(),
        })
        .unwrap(),
    ));
    assert_eq!(rx.try_recv().unwrap(), git);

    let reported = Load {
        running_runs: 2,
        running_threads: 2,
    };
    let mut changes = commander.fleet().changes();
    for notice in [
        UplinkNotice::Load(reported),
        UplinkNotice::Backend(BackendHealth {
            id: "test".into(),
            version: None,
            healthy: true,
            error: None,
            supported: Vec::new(),
        }),
        UplinkNotice::ConfigApplied {
            rev: Rev(1),
            hash: "test".into(),
            took: Took::Live,
        },
    ] {
        let payload = Payload::json(&notice).unwrap();
        assert_eq!(payload.decode::<UplinkNotice>().unwrap(), notice);
        feed.take(Inbound::Notify(payload));
        if !matches!(notice, UplinkNotice::Load(_)) {
            tokio::time::timeout(Duration::from_secs(60), changes.changed())
                .await
                .unwrap()
                .unwrap();
        }
    }
    assert_eq!(batch, expected);
    assert_eq!(load, Some(reported));
    let events = commander.read(|core| core.events().unwrap()).await;
    let applied = Event::Config(ftll_protocol::config::Event::Applied {
        machine,
        rev: Rev(1),
        hash: "test".into(),
        took: Took::Live,
        deadbolt: None,
    });
    assert!(events.iter().any(|r| r.event == applied));
}
