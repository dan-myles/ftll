//! Crashes at the create boundary, and reconcile: a commander that dies between recording an
//! intent and saving the provider's id adopts its VM by label on restart, never makes a second
//! one, and never touches a VM that isn't its own.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use ftll_provision::ledger::{Ledger, ProviderState};
use ftll_provision::mock::{Call, MockProvider};
use ftll_provision::provider::{INTENT_LABEL, MachineProvider, OWNER_LABEL, Size, VmState};
use ftll_provision::secret::MemoryStore;

use crate::{COMMANDER, Rig, request};

fn labels(owner: Option<&str>, intent: Option<&str>) -> BTreeMap<String, String> {
    let mut labels = BTreeMap::new();
    if let Some(owner) = owner {
        labels.insert(OWNER_LABEL.to_owned(), owner.to_owned());
    }
    if let Some(intent) = intent {
        labels.insert(INTENT_LABEL.to_owned(), intent.to_owned());
    }
    labels
}

#[tokio::test(start_paused = true)]
async fn a_crash_between_create_and_saving_the_id_adopts_the_vm() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("commander.db");
    let provider = MockProvider::new();
    let store = Arc::new(MemoryStore::new());

    // First life: the intent is recorded and the create reaches the provider, then the commander
    // dies before it saves the id. The create here even used another idempotency key, as if
    // Boat's 24-hour key memory had passed: only the label can find it.
    let intent = {
        let rig = Rig::with(
            provider.clone(),
            Arc::new(Mutex::new(Ledger::open(&db).unwrap())),
            store.clone(),
        );
        rig.connect().await;
        let intent = rig.driver.record(&request(Size::Default)).unwrap();
        provider.create(&intent.spec, "a-key-boat-forgot").await.unwrap();
        intent
    };
    assert_eq!(provider.vms().len(), 1);

    // Second life, on the same database.
    let rig = Rig::with(
        provider.clone(),
        Arc::new(Mutex::new(Ledger::open(&db).unwrap())),
        store,
    );
    let report = rig.driver.reconcile().await.unwrap();
    assert_eq!(report.adopted, vec![intent.id.clone()]);
    assert_eq!(report.resume, vec![intent.id.clone()]);
    assert!(report.orphans.is_empty());
    let ready = rig.driver.run(&intent.id).await.unwrap();
    assert!(ready.is_ready());
    assert_eq!(provider.vms().len(), 1, "adopted, not created again");
    assert_eq!(ready.provider_id.as_deref(), Some(provider.vms()[0].id.as_str()));
    assert!(
        rig.driver.request_cancel(&intent.id).is_err(),
        "a stale cancel must leave a ready VM alone"
    );
}

#[tokio::test(start_paused = true)]
async fn a_crash_before_the_create_was_sent_creates_once() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("commander.db");
    let provider = MockProvider::new();
    let store = Arc::new(MemoryStore::new());
    let intent = {
        let rig = Rig::with(
            provider.clone(),
            Arc::new(Mutex::new(Ledger::open(&db).unwrap())),
            store.clone(),
        );
        rig.connect().await;
        rig.driver.record(&request(Size::Small)).unwrap()
    };
    let rig = Rig::with(
        provider.clone(),
        Arc::new(Mutex::new(Ledger::open(&db).unwrap())),
        store,
    );
    let report = rig.driver.reconcile().await.unwrap();
    assert!(report.adopted.is_empty());
    assert_eq!(report.resume, vec![intent.id.clone()]);
    // Run twice at once (a reconcile and a user's retry): one create, one VM.
    let (a, b) = tokio::join!(rig.driver.run(&intent.id), rig.driver.run(&intent.id));
    assert!(a.unwrap().is_ready() && b.unwrap().is_ready());
    assert_eq!(provider.vms().len(), 1);
    assert_eq!(rig.fleet.paired.lock().unwrap().len(), 1, "set up once");
    let creates: Vec<_> = provider
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Create { idempotency_key } => Some(idempotency_key),
            _ => None,
        })
        .collect();
    assert_eq!(creates, vec![intent.idempotency_key.clone()]);
}

#[tokio::test(start_paused = true)]
async fn cancellation_survives_a_lost_create_reply_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("commander.db");
    let provider = MockProvider::new();
    let mut named = request(Size::Small);
    named.name = Some("boat-4".into());
    let intent = {
        let rig = Rig::new(provider.clone(), Ledger::open(&db).unwrap());
        rig.connect().await;
        let (intent, created) = rig.driver.record_once(&named, "first").unwrap();
        assert!(created);
        assert!(
            rig.driver
                .record_once(&named, "second")
                .unwrap_err()
                .to_string()
                .contains("already has that name")
        );
        provider
            .create(&intent.spec, &intent.idempotency_key)
            .await
            .unwrap();
        rig.driver.request_cancel(&intent.id).unwrap();
        intent
    };
    let rig = Rig::new(provider.clone(), Ledger::open(&db).unwrap());
    assert_eq!(
        rig.driver.reconcile().await.unwrap().resume,
        std::slice::from_ref(&intent.id)
    );
    let (a, b) = tokio::join!(rig.driver.run(&intent.id), rig.driver.finish_cancel(&intent.id));
    assert_eq!(a.unwrap().provider_state, ProviderState::Deleted);
    assert_eq!(b.unwrap().provider_state, ProviderState::Deleted);
    let (replay, created) = rig.driver.record_once(&named, "first").unwrap();
    assert!(!created);
    assert_eq!(replay.id, intent.id);
    assert!(provider.vms().is_empty());
    assert_eq!(provider.creates(), 1);
    assert!(provider.stdins().is_empty());
    assert_eq!(
        provider
            .calls()
            .iter()
            .filter(|call| matches!(call, Call::Delete(_)))
            .count(),
        1
    );
}

#[tokio::test(start_paused = true)]
async fn reconcile_touches_only_its_own() {
    let rig = Rig::new(MockProvider::new(), Ledger::in_memory().unwrap());
    rig.connect().await;
    let mine = rig.driver.record(&request(Size::Small)).unwrap();
    rig.driver.run(&mine.id).await.unwrap();
    let gone = rig.driver.record(&request(Size::Small)).unwrap();
    rig.driver.run(&gone.id).await.unwrap();

    // Someone's untagged VM; another commander's, even one claiming our intent id; and one with
    // our label but no intent we know.
    let untagged = rig.provider.insert_foreign(BTreeMap::new(), VmState::Running);
    let theirs = rig
        .provider
        .insert_foreign(labels(Some("cmdr-other"), Some(&mine.id)), VmState::Running);
    let orphan = rig.provider.insert_foreign(
        labels(Some(COMMANDER), Some("an-intent-we-lost")),
        VmState::Stopped,
    );
    // And one of ours deleted in Boat's dashboard.
    rig.provider
        .delete_outside(rig.intent(&gone.id).provider_id.as_deref().unwrap());

    let before = rig.provider.calls().len();
    let report = rig.driver.reconcile().await.unwrap();
    assert_eq!(report.deleted, vec![gone.id.clone()]);
    assert_eq!(rig.intent(&gone.id).provider_state, ProviderState::Deleted);
    assert_eq!(
        report.orphans.iter().map(|vm| vm.id.clone()).collect::<Vec<_>>(),
        vec![orphan.clone()]
    );
    assert!(report.adopted.is_empty() && report.resume.is_empty());

    // Deleting our machine afterwards touches only it.
    rig.driver.delete(&mine.id).await.unwrap();
    for call in &rig.provider.calls()[before..] {
        let touched = match call {
            Call::Get(id) | Call::Stop(id) | Call::Resume(id) | Call::Delete(id) | Call::Extend(id, _) => id,
            Call::Exec { id, .. } => id,
            _ => continue,
        };
        assert!(
            ![&untagged, &theirs, &orphan].contains(&touched),
            "acted on {touched}: {call:?}"
        );
    }
    let left: Vec<_> = rig.provider.vms().into_iter().map(|vm| vm.id).collect();
    assert_eq!(left.len(), 3);
    for id in [&untagged, &theirs, &orphan] {
        assert!(left.contains(id));
        assert!(rig.ledger.lock().unwrap().by_provider_id(id).unwrap().is_none());
    }
}
