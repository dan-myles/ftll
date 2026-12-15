//! The scripted backend is honest about what it can do: everything its capabilities claim
//! answers, so a feature the app offers because of a claim is one the tests really run.

use std::sync::atomic::Ordering;

use ftll_backend::Backend;
use ftll_testkit::{Scripted, unserved_claims};

#[tokio::test]
async fn the_scripted_backend_serves_every_capability_it_claims() {
    let (sink, mut events) = tokio::sync::mpsc::unbounded_channel();
    let scripted = Scripted::new(sink);
    scripted.abilities.store(true, Ordering::SeqCst);
    let session = ftll_backend::SessionId("s".into());
    assert_eq!(
        unserved_claims(scripted.as_ref(), &session, "/tmp").await,
        Vec::<&str>::new()
    );
    // Running a command and compacting each end their run.
    let mut finished = 0;
    while let Ok(event) = events.try_recv() {
        finished += usize::from(matches!(
            event.kind,
            ftll_backend::BackendEventKind::RunFinished { .. }
        ));
    }
    assert_eq!(finished, 2);
    assert!(scripted.capabilities().compact && scripted.capabilities().slash_commands);
}
