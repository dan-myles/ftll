//! Session rotation and model fallback (`docs/COMMANDER.md` §3.3).
//!
//! A PM's thread is disposable: nothing lives only in its context. After `rotate_turns` turns or
//! `rotate_hours` hours its next wake goes to a fresh PM thread, made the way the first was, whose
//! first message is the rotation brief (goal, workers, what's open) followed by the wake's batch.
//! After [`FALLBACK_AFTER`] PM turns in a row failed, the next wake rotates too, onto the hub's
//! fallback model, and an alert says so. The old thread stays readable.
//!
//! [`FALLBACK_AFTER`]: ftll_protocol::hub::project::FALLBACK_AFTER

use ftll_protocol::Millis;
use ftll_protocol::hub::project::FALLBACK_AFTER;
use ftll_protocol::hub::{Settings, Worker};

use super::status_word;

/// Why a wake starts a fresh PM session, if it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rotate {
    /// The session is old: its turns or hours are spent.
    Age,
    /// Its model kept failing: the fresh session runs on `model`.
    Fallback { model: String },
}

impl Rotate {
    pub fn reason(&self) -> &'static str {
        match self {
            Rotate::Age => "rotation",
            Rotate::Fallback { .. } => "fallback",
        }
    }
}

/// Whether the next wake rotates, for a session of `turns` turns started at `started` on `model`,
/// after `failures` failed turns in a row.
pub fn due(
    settings: &Settings,
    turns: u32,
    started: Millis,
    model: Option<&str>,
    failures: u32,
    now: Millis,
) -> Option<Rotate> {
    let fallback = settings.fallback_model();
    if failures >= FALLBACK_AFTER && model != Some(fallback) {
        return Some(Rotate::Fallback {
            model: fallback.to_owned(),
        });
    }
    let hours = i64::from(settings.rotate_hours()) * 60 * 60 * 1000;
    (turns >= settings.rotate_turns() || now - started >= hours).then_some(Rotate::Age)
}

/// The first message of a fresh PM session.
pub fn brief(
    project: &str,
    settings: &Settings,
    previous: Option<(&str, u32)>,
    workers: &[Worker],
) -> String {
    let mut text = String::from("<ftll-rotation>\n");
    text.push_str(&format!(
        "You are the orchestrator of project \"{project}\", continuing in a fresh session."
    ));
    if let Some((thread, turns)) = previous {
        text.push_str(&format!(
            " The last one, thread {thread}, reached {turns} turns; read it with ftll_thread (read) if you need its details."
        ));
    }
    text.push('\n');
    match settings.goal.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
        Some(goal) => text.push_str(&format!("Goal: {goal}\n")),
        None => text.push_str("Goal: none set yet. Ask the user what this project is working toward.\n"),
    }
    if workers.is_empty() {
        text.push_str("Workers: none launched yet.\n");
    } else {
        text.push_str("Workers you launched:\n");
        for worker in workers.iter().take(20) {
            text.push_str(&format!(
                "- {} \"{}\"{}: {}\n",
                worker.thread,
                worker.title,
                worker
                    .machine
                    .as_ref()
                    .map(|m| format!(" on {m}"))
                    .unwrap_or_default(),
                status_word(worker.status)
            ));
        }
        if workers.len() > 20 {
            text.push_str(&format!(
                "- and {} more: call ftll_thread (list).\n",
                workers.len() - 20
            ));
        }
    }
    text.push_str("Open tasks: none on the Board yet. Unread for the user: nothing.\n</ftll-rotation>\n");
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_rotates_after_its_turns_or_hours_and_falls_back_after_failures() {
        let settings = Settings::default();
        assert_eq!(due(&settings, 39, 0, None, 0, 1), None);
        assert_eq!(due(&settings, 40, 0, None, 0, 1), Some(Rotate::Age));
        assert_eq!(due(&settings, 1, 0, None, 0, 24 * 3_600_000), Some(Rotate::Age));
        assert_eq!(
            due(&settings, 1, 0, Some("anthropic/x"), FALLBACK_AFTER, 1),
            Some(Rotate::Fallback {
                model: settings.fallback_model().into()
            })
        );
        assert_eq!(
            due(
                &settings,
                1,
                0,
                Some(settings.fallback_model()),
                FALLBACK_AFTER,
                1
            ),
            None,
            "already on the fallback"
        );
    }
}
