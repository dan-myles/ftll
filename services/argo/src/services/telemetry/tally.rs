//! What a request spent its time on, summed onto its server span.
//!
//! One row per request should answer "was it the database or a provider?"
//! without opening the trace, and makes a request that issues a statement per
//! item stand out. Each SQL statement and outbound call adds itself here while
//! the request runs; `route` records the totals when it answers.

use std::cell::Cell;
use std::time::Duration;

tokio::task_local! {
    static TALLY: Tally;
}

/// A request's statements and outbound calls: how many, and for how long.
#[derive(Default, Clone)]
pub(super) struct Tally {
    pub(super) statements: Cell<u64>,
    pub(super) statement_time: Cell<Duration>,
    pub(super) calls: Cell<u64>,
    pub(super) call_time: Cell<Duration>,
}

/// Count one SQL statement toward the current request.
pub fn statement(elapsed: Duration) {
    // Outside a request, such as at startup, there is nothing to add to.
    let _outside = TALLY.try_with(|tally| {
        tally.statements.set(tally.statements.get() + 1);
        tally
            .statement_time
            .set(tally.statement_time.get() + elapsed);
    });
}

/// Count one outbound HTTP call toward the current request.
pub fn call(elapsed: Duration) {
    let _outside = TALLY.try_with(|tally| {
        tally.calls.set(tally.calls.get() + 1);
        tally.call_time.set(tally.call_time.get() + elapsed);
    });
}

/// Run `request` with a fresh tally, and return its totals with its result.
pub(super) async fn scope<F: Future>(request: F) -> (F::Output, Tally) {
    TALLY
        .scope(Tally::default(), async {
            let output = request.await;
            (output, TALLY.with(Tally::clone))
        })
        .await
}
