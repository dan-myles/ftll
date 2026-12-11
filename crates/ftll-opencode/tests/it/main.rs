//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

mod composer_events;
mod live;
mod mapper;
mod parts;
mod probes;
mod request_lifetimes;
mod requests;
mod stream;
mod supervise;

/// A sink for a backend under test, and what it reports of the transcript: everything but its
/// checkpoints (S4), which are bookkeeping and come between transcript events.
pub fn transcript_events() -> (
    ftll_backend::EventSink,
    tokio::sync::mpsc::UnboundedReceiver<ftll_backend::BackendEvent>,
) {
    let (sink, mut all) = tokio::sync::mpsc::unbounded_channel::<ftll_backend::BackendEvent>();
    let (tx, events) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some(event) = all.recv().await {
            if matches!(event.kind, ftll_backend::BackendEventKind::Checkpoint { .. }) {
                continue;
            }
            if tx.send(event).is_err() {
                return;
            }
        }
    });
    (sink, events)
}
