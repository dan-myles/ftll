//! Live output of a running shell call. OpenCode puts a shell call's output on the event stream
//! only when it ends, so while one runs its session's task reads it from
//! `GET /api/shell/{id}/output` and feeds each new chunk to [`Mapper::shell_output`].
//!
//! A reader belongs to its session's run and to the server it reads from: the task aborts it when
//! the run ends, the shell exits or the server is replaced. A dropped event stream leaves it
//! alone, so it carries on from the cursor it reached. A failed read is retried with backoff.
//!
//! [`Mapper::shell_output`]: crate::mapper::Mapper::shell_output

use std::time::Duration;

use std::sync::Arc;

use ftll_retry::Backoff;
use tokio::sync::mpsc;

use crate::api::Api;
use crate::mapper::ShellWatch;
use crate::session::Input;

/// How often a running shell's output is read: a few frames, and the coalescer joins what arrives
/// between flushes.
const POLL: Duration = Duration::from_millis(150);
/// The poll, longer after each failed read in a row.
const RETRY: Backoff = Backoff {
    first: POLL,
    max: Duration::from_secs(2),
};

/// Reads `watch`'s output until aborted, handing each new chunk to the session task as `input`
/// makes it, in order, waiting when its inbox is full. Stops when the task is gone.
pub async fn read(
    api: Arc<dyn Api>,
    watch: ShellWatch,
    inbox: mpsc::WeakSender<Input>,
    input: impl Fn(String) -> Input,
) {
    let mut cursor = 0;
    let mut failures = 0;
    loop {
        match api
            .shell_output(watch.shell.clone(), watch.directory.clone(), cursor)
            .await
        {
            Ok((output, next)) => {
                cursor = next;
                failures = 0;
                if !output.is_empty() {
                    let Some(inbox) = inbox.upgrade() else { return };
                    if inbox.send(input(output)).await.is_err() {
                        return;
                    }
                }
            }
            Err(error) => {
                tracing::debug!(%error, shell = %watch.shell, "could not read a shell's output; will retry");
                failures += 1;
            }
        }
        tokio::time::sleep(RETRY.ceiling(failures)).await;
    }
}
