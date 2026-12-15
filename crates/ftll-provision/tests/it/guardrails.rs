//! Guardrails hold under racing creates, the spend cap counts run time, and disconnecting leaves
//! every VM where it is.

use std::sync::{Arc, Mutex};

use ftll_provision::guard::{Guard, Refusal};
use ftll_provision::ledger::{Ledger, LedgerError, ProviderState};
use ftll_provision::mock::{Faults, MockProvider};
use ftll_provision::provider::Size;
use ftll_provision::secret::{MemoryStore, SecretValue, Status};

use crate::{CANARY, Rig, request};

fn refusal(error: ftll_provision::drive::DriveError) -> Refusal {
    match error {
        ftll_provision::drive::DriveError::Ledger(LedgerError::Refused(refusal)) => refusal,
        other => panic!("expected a refusal, got {other}"),
    }
}

#[tokio::test(start_paused = true)]
async fn creates_above_a_limit_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("commander.db");
    let rig = Rig::with(
        MockProvider::new(),
        Arc::new(Mutex::new(Ledger::open(&db).unwrap())),
        Arc::new(MemoryStore::new()),
    );
    // Not connected: nothing can be created.
    assert!(matches!(
        refusal(rig.driver.record(&request(Size::Small)).unwrap_err()),
        Refusal::NotConnected
    ));
    rig.connect().await;
    let guard = Guard {
        max_running: 1,
        monthly_cap_micro_dollars: 600_000, // $0.60
        ..Guard::default()
    };
    rig.ledger.lock().unwrap().set_guard("boat", &guard).unwrap();

    assert!(matches!(
        refusal(rig.driver.record(&request(Size::Xlarge)).unwrap_err()),
        Refusal::Size { .. }
    ));

    // Eight commanders' worth of racing creates on one database, each on its own connection: one
    // wins the single slot.
    let mut handles = Vec::new();
    for _ in 0..8 {
        let db = db.clone();
        handles.push(std::thread::spawn(move || {
            let mut ledger = Ledger::open(&db).unwrap();
            ledger.begin_create(&request(Size::Small), crate::COMMANDER, crate::T0)
        }));
    }
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert!(results.iter().all(|r| matches!(
        r,
        Ok(_) | Err(LedgerError::Refused(Refusal::Running { running: 1, max: 1 }))
    )));
    let winner = results.into_iter().find_map(Result::ok).unwrap();
    rig.driver.run(&winner.id).await.unwrap();

    // Run 20 hours of small ($0.36), stop it; now a 1-hour default would fit, an 8-hour one wouldn't.
    rig.advance_ms(20 * 3_600_000);
    rig.driver.stop(&winner.id).await.unwrap();
    assert_eq!(
        rig.ledger
            .lock()
            .unwrap()
            .spent(rig.clock.load(std::sync::atomic::Ordering::SeqCst))
            .unwrap(),
        360_000
    );
    let mut long = request(Size::Default);
    long.ttl_secs = Some(8 * 3600);
    assert!(matches!(
        refusal(rig.driver.record(&long).unwrap_err()),
        Refusal::Spend { spent: 360_000, .. }
    ));
    assert!(rig.driver.record(&request(Size::Default)).is_ok());

    // That one now runs, so resuming the stopped one is refused by the running limit.
    let error = rig.driver.resume(&winner.id).await.unwrap_err();
    assert!(error.to_string().contains("already running"), "{error}");
    assert_eq!(rig.intent(&winner.id).provider_state, ProviderState::Stopped);
}

#[tokio::test(start_paused = true)]
async fn disconnect_removes_the_key_and_leaves_the_machines() {
    let rig = Rig::new(MockProvider::new(), Ledger::in_memory().unwrap());
    let connector = rig.connector();

    // A refused key is never stored.
    rig.provider.set_faults(Faults {
        unauthorized: true,
        ..Faults::default()
    });
    let error = connector.connect(SecretValue::new(CANARY)).await.unwrap_err();
    assert!(error.to_string().contains("refused"), "{error}");
    assert!(rig.store.names().is_empty());
    rig.provider.set_faults(Faults::default());
    assert!(connector.connect(SecretValue::new("not a key")).await.is_err());

    rig.connect().await;
    let first = rig.ledger.lock().unwrap().connected("boat").unwrap().unwrap();
    // Replace swaps the value under the same name.
    connector
        .connect(SecretValue::new("boat_REPLACEMENT0123456789"))
        .await
        .unwrap();
    let second = rig.ledger.lock().unwrap().connected("boat").unwrap().unwrap();
    assert_eq!(first.secret.name, second.secret.name);
    assert_eq!(second.secret.version, first.secret.version + 1);
    assert_eq!(rig.store.names().len(), 1);

    let a = rig.driver.record(&request(Size::Small)).unwrap();
    rig.driver.run(&a.id).await.unwrap();
    let b = rig.driver.record(&request(Size::Small)).unwrap();
    rig.driver.run(&b.id).await.unwrap();
    rig.driver.stop(&b.id).await.unwrap();

    // A locked vault fails closed: still connected, nothing removed.
    rig.store.set_status(Status::Locked {
        hint: "unlock it".into(),
    });
    assert!(connector.disconnect().await.is_err());
    assert!(rig.ledger.lock().unwrap().connected("boat").unwrap().is_some());
    rig.store.set_status(Status::Ok);

    let vms_before = rig.provider.vms();
    let gone = connector.disconnect().await.unwrap();
    assert_eq!(gone.remaining.len(), 2);
    assert!(
        gone.message().contains("2 FTLL machines remain"),
        "{}",
        gone.message()
    );
    assert!(rig.store.names().is_empty(), "the key is gone from the vault");
    assert!(rig.ledger.lock().unwrap().connected("boat").unwrap().is_none());
    assert_eq!(rig.provider.vms(), vms_before, "no VM was stopped or deleted");
    assert!(connector.provider().unwrap().is_none(), "automation has no key");
}
