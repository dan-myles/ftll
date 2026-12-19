//! Folds warnings a dependency repeats on every tick into one line per [`EVERY`].
//!
//! iroh's mDNS lookup (through `swarm_discovery`) warns on every failed send, and on a Mac with an
//! interface that has no route (a VPN's `utun`, a dropped Wi-Fi) that is every few hundred
//! milliseconds: about 75,000 lines in eight hours of one
//! Construct's log. [`Noise`] lets the first
//! of each distinct message through, then counts the repeats and logs how many there were once
//! per [`EVERY`]. A new kind of failure still shows at once, and so do the crate's other warnings
//! (a socket it couldn't open, an actor that stopped).

use std::collections::HashMap;
use std::fmt::Debug;
use std::sync::{LazyLock, Mutex, Once, PoisonError};
use std::time::Duration;

use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, Layer};

/// How often the repeats are summed up.
const EVERY: Duration = Duration::from_secs(600);

/// Warnings folded this way: the target and the start of the message.
const REPEATS: &[(&str, &str)] = &[("swarm_discovery::socket", "error sending mDNS")];

/// Repeats since the last summary, by message.
static SEEN: LazyLock<Mutex<HashMap<String, u64>>> = LazyLock::new(Mutex::default);
static SUMMARY: Once = Once::new();

/// The layer. Add it to the registry ahead of the output layers; it drops a repeat for all of them.
pub struct Noise;

impl<S: Subscriber> Layer<S> for Noise {
    fn event_enabled(&self, event: &Event<'_>, _: Context<'_, S>) -> bool {
        let meta = event.metadata();
        if *meta.level() != Level::WARN || !REPEATS.iter().any(|(target, _)| meta.target() == *target) {
            return true;
        }
        let mut message = Message(None);
        event.record(&mut message);
        let Some(message) = message.0 else { return true };
        if !REPEATS
            .iter()
            .any(|(target, start)| meta.target() == *target && message.starts_with(start))
        {
            return true;
        }
        let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
        match seen.get_mut(&message) {
            Some(count) => {
                *count += 1;
                SUMMARY.call_once(spawn_summary);
                false
            }
            None => {
                seen.insert(message, 0);
                true
            }
        }
    }
}

struct Message(Option<String>);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "message" {
            self.0 = Some(format!("{value:?}"));
        }
    }
}

/// Logs the repeats once per [`EVERY`] on a thread of its own, started at the first repeat.
fn spawn_summary() {
    let spawned = std::thread::Builder::new()
        .name("ftll-log-repeats".into())
        .spawn(|| {
            loop {
                std::thread::sleep(EVERY);
                let repeats: Vec<(String, u64)> = {
                    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
                    seen.iter_mut()
                        .filter(|(_, count)| **count > 0)
                        .map(|(message, count)| (message.clone(), std::mem::take(count)))
                        .collect()
                };
                for (message, count) in repeats {
                    tracing::warn!(count, minutes = EVERY.as_secs() / 60, "repeated: {message}");
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "repeated warnings won't be summed up");
    }
}
