//! One machine through its whole life on the mock provider: create, ready only once its satellite
//! registered and is healthy, stop, resume, drain and delete; and the two states shown apart when
//! they disagree.

use std::sync::Arc;

use ftll_provision::drive::AfterDrain;
use ftll_provision::ledger::{Health, Ledger, Op, ProviderState};
use ftll_provision::mock::{Call, Faults, MockProvider};
use ftll_provision::provider::Size;

use crate::{Rig, machine_of, request};

#[tokio::test(start_paused = true)]
async fn a_machine_lives_and_dies() {
    let rig = Arc::new(Rig::new(MockProvider::new(), Ledger::in_memory().unwrap()));
    rig.connect().await;
    rig.provider.set_faults(Faults {
        slow_ready: 3,
        ..Faults::default()
    });

    let intent = rig.driver.record(&request(Size::Default)).unwrap();
    assert_eq!(intent.provider_state, ProviderState::Requested);
    assert_eq!(intent.op, Some(Op::Create));

    // Its satellite registers but fails the health check: running at the provider, never ready.
    rig.fleet.set_health(&intent.id, Health::Degraded);
    let error = rig.driver.run(&intent.id).await.unwrap_err();
    assert!(error.to_string().contains("health check"), "{error}");
    let seen = rig.intent(&intent.id);
    assert_eq!(seen.provider_state, ProviderState::Running);
    assert_eq!(seen.health, Health::Degraded);
    assert!(!seen.is_ready());
    assert!(seen.error.is_some());

    // Healthy now: a retry reaches ready without pairing again.
    rig.fleet.set_health(&intent.id, Health::Healthy);
    let ready = rig.driver.run(&intent.id).await.unwrap();
    assert!(ready.is_ready(), "{ready:?}");
    assert_eq!(ready.machine.as_deref(), Some(machine_of(&intent.id).as_str()));
    assert_eq!(ready.op, None);
    assert_eq!(ready.error, None);
    assert_eq!(
        rig.fleet.paired.lock().unwrap().len(),
        1,
        "one pairing for one machine"
    );
    let vm_id = ready.provider_id.clone().unwrap();
    let creates = rig
        .provider
        .calls()
        .into_iter()
        .filter(|call| matches!(call, Call::Create { .. }))
        .count();
    assert_eq!(creates, 1);
    // The setup ran once, as `bash -s`, on that VM.
    let execs: Vec<_> = rig
        .provider
        .calls()
        .into_iter()
        .filter(|call| matches!(call, Call::Exec { .. }))
        .collect();
    assert_eq!(
        execs,
        vec![Call::Exec {
            id: vm_id.clone(),
            command: "bash -s".into()
        }]
    );

    let spend = || {
        let ledger = rig.ledger.lock().unwrap();
        let now = rig.clock.load(std::sync::atomic::Ordering::SeqCst);
        let charges = ledger.machine_spent(&intent, now).unwrap();
        (charges.session, charges.total, ledger.spent(now).unwrap())
    };
    rig.advance_ms(3_600_000);
    // Stop keeps the disk; the satellite goes offline with it.
    let stopped = rig.driver.stop(&intent.id).await.unwrap();
    assert_eq!(stopped.provider_state, ProviderState::Stopped);
    assert_eq!(stopped.health, Health::Offline);
    assert!(!stopped.is_ready());
    rig.advance_ms(600_000);
    assert_eq!(spend(), (Some(36_000), 36_000, 36_000));

    // Resume brings the same satellite back: no new pairing, no new setup.
    let resumed = rig.driver.resume(&intent.id).await.unwrap();
    assert!(resumed.is_ready(), "{resumed:?}");
    assert_eq!(spend(), (Some(0), 36_000, 36_000));
    rig.advance_ms(1_800_000);
    assert_eq!(spend(), (Some(18_000), 54_000, 54_000));
    assert_eq!(rig.fleet.paired.lock().unwrap().len(), 1);

    // Drain: cordoned at once, nothing stops while work runs, then it stops.
    rig.fleet.set_busy(&intent.id, 2);
    let driver = rig.clone();
    let id = intent.id.clone();
    let draining = tokio::spawn(async move { driver.driver.drain(&id, AfterDrain::Stop).await });
    let cordon = (machine_of(&intent.id), true);
    while rig.fleet.cordoned.lock().unwrap().last() != Some(&cordon) {
        tokio::task::yield_now().await;
    }
    assert_eq!(rig.intent(&intent.id).op, Some(Op::Drain));
    assert_eq!(rig.intent(&intent.id).provider_state, ProviderState::Running);
    rig.fleet.set_busy(&intent.id, 0);
    let drained = draining.await.unwrap().unwrap();
    assert_eq!(drained.provider_state, ProviderState::Stopped);
    assert_eq!(spend(), (Some(18_000), 54_000, 54_000));

    // A resume lifts the cordon.
    rig.driver.resume(&intent.id).await.unwrap();
    assert_eq!(
        rig.fleet.cordoned.lock().unwrap().last(),
        Some(&(machine_of(&intent.id), false))
    );

    // Delete removes the VM and forgets the satellite.
    let deleted = rig.driver.delete(&intent.id).await.unwrap();
    assert_eq!(deleted.provider_state, ProviderState::Deleted);
    assert!(rig.provider.vms().is_empty());
    assert_eq!(
        rig.fleet.forgotten.lock().unwrap().as_slice(),
        &[machine_of(&intent.id)]
    );
    // Deleting again does nothing.
    rig.driver.delete(&intent.id).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn provider_state_and_health_are_kept_apart() {
    let rig = Rig::new(MockProvider::new(), Ledger::in_memory().unwrap());
    rig.connect().await;
    let intent = rig.driver.record(&request(Size::Small)).unwrap();
    rig.driver.run(&intent.id).await.unwrap();

    // The VM runs but its satellite dropped off.
    rig.fleet.set_health(&intent.id, Health::Offline);
    let seen = rig.driver.refresh(&intent.id).await.unwrap();
    assert_eq!(
        (seen.provider_state, seen.health),
        (ProviderState::Running, Health::Offline)
    );
    assert!(!seen.is_ready());

    // The reverse: the provider stopped it (its auto-stop) while the satellite still reads as
    // linked for a moment. Both are recorded as reported; it isn't ready.
    rig.fleet.set_health(&intent.id, Health::Healthy);
    let vm = seen.provider_id.unwrap();
    rig.provider.auto_stop(&vm);
    let seen = rig.driver.refresh(&intent.id).await.unwrap();
    assert_eq!(
        (seen.provider_state, seen.health),
        (ProviderState::Stopped, Health::Healthy)
    );
    assert!(!seen.is_ready());
}

#[tokio::test(start_paused = true)]
async fn a_vm_that_never_starts_fails_and_stays_deletable() {
    let rig = Rig::new(MockProvider::new(), Ledger::in_memory().unwrap());
    rig.connect().await;
    rig.provider.set_faults(Faults {
        never_ready: true,
        server_errors: 2,
        rate_limits: 1,
        ..Faults::default()
    });
    let intent = rig.driver.record(&request(Size::Small)).unwrap();
    let error = rig.driver.run(&intent.id).await.unwrap_err();
    assert!(error.to_string().contains("wasn't running"), "{error}");
    let seen = rig.intent(&intent.id);
    assert_eq!(seen.provider_state, ProviderState::Starting);
    assert!(
        rig.fleet.paired.lock().unwrap().is_empty(),
        "no pairing for a VM that never ran"
    );
    assert_eq!(
        rig.provider.creates(),
        1,
        "5xx and 429 retried with the same key: one VM"
    );
    rig.driver.delete(&intent.id).await.unwrap();
    assert!(rig.provider.vms().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_unverified_release_is_never_installed() {
    let rig = Rig::new(MockProvider::new(), Ledger::in_memory().unwrap());
    rig.connect().await;
    *rig.pinner.refuse.lock().unwrap() = Some("The release's SHA256SUMS isn't signed.".into());
    let intent = rig.driver.record(&request(Size::Small)).unwrap();
    let error = rig.driver.run(&intent.id).await.unwrap_err();
    assert!(error.to_string().contains("isn't signed"), "{error}");
    assert!(
        !rig.provider
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Exec { .. })),
        "nothing ran on the VM"
    );
    assert!(
        rig.fleet.paired.lock().unwrap().is_empty(),
        "no pairing was minted"
    );
    assert_eq!(rig.intent(&intent.id).health, Health::Pending);
}
