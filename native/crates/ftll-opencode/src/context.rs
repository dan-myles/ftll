//! Hub core: the context a project hub gives a thread's session (`docs/COMMANDER.md` §3.3).
//!
//! - **The block** is one session instruction entry, [`KEY`]
//!   (`PUT /api/experimental/session/{id}/instructions/entries/ftll-project`). The model reads it as
//!   a system part from its next step; the user's message stays clean in the transcript. A thread
//!   whose project has no hub gets none, and an entry left from a hub turned off is taken off.
//! - **The planner profile**, `ftll-captain`, for a PM: no edits and no shell, so it plans and
//!   delegates rather than doing the work inline. OpenCode 2.4.6 fixes a session's agent when the
//!   session is made and applies the session's own rules over its agent's, and FTLL's fixed rule
//!   (ask for everything) is a session rule, so an agent profile's denies would never hold. The
//!   profile is therefore session rules: FTLL's fixed ones, then denies for `shell` and `edit`
//!   (`edit` covers `write` and patches), which also hide those tools from the model.
//!
//! What was set on each session is remembered, so a turn whose context didn't change costs no call.
//! A session not remembered (after a restart) is read back first.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError};

use ftll_backend::{Result, SessionId};
use ftll_protocol::hub::Context;
use ftll_protocol::hub::project::PLANNER_LINE;
use serde_json::{Value, json};

use crate::api::Api;

/// The instruction entry a hub's context lives in.
pub const KEY: &str = "ftll-project";
/// The planner profile's name, as COMMANDER.md calls it.
pub const PROFILE: &str = "ftll-captain";
/// Sessions remembered; past it, all are forgotten and read back when next set.
const REMEMBERED: usize = 50_000;

/// FTLL's fixed rules with the planner profile's denies after them: later rules win.
pub fn planner_rules() -> Value {
    let mut rules = match crate::approvals::fixed_rules() {
        Value::Array(rules) => rules,
        _ => Vec::new(),
    };
    for action in ["shell", "edit"] {
        rules.push(json!({ "action": action, "resource": "*", "effect": "deny" }));
    }
    Value::Array(rules)
}

/// What a session carries, as far as FTLL set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Carried {
    /// The entry's text, hashed; `None` with no entry.
    entry: Option<u64>,
    planner: bool,
}

fn hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// What each session carries.
#[derive(Default)]
pub struct Applied(Mutex<HashMap<SessionId, Carried>>);

impl Applied {
    fn get(&self, session: &SessionId) -> Option<Carried> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(session)
            .copied()
    }

    fn set(&self, session: &SessionId, carried: Carried) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if held.len() >= REMEMBERED {
            held.clear();
        }
        held.insert(session.clone(), carried);
    }
}

/// Gives `session` `context` (or takes the hub's off it), as [`Applied`] remembers what it has.
pub async fn apply(
    applied: &Applied,
    api: Arc<dyn Api>,
    session: &SessionId,
    context: Option<&Context>,
) -> Result<()> {
    let wanted = Carried {
        entry: context.map(|context| hash(&context.text)),
        planner: context.is_some_and(Context::planner),
    };
    let held = match applied.get(session) {
        Some(held) => held,
        None => read_back(api.as_ref(), session).await?,
    };
    if held == wanted {
        applied.set(session, wanted);
        return Ok(());
    }
    if held.planner != wanted.planner {
        let rules = if wanted.planner {
            planner_rules()
        } else {
            crate::approvals::fixed_rules()
        };
        api.set_rules(session.clone(), rules).await?;
    }
    match context {
        Some(context) if held.entry != wanted.entry => {
            api.put_instruction(session.clone(), KEY.into(), json!(context.text))
                .await?;
        }
        Some(_) => {}
        None if held.entry.is_some() => api.remove_instruction(session.clone(), KEY.into()).await?,
        None => {}
    }
    applied.set(session, wanted);
    Ok(())
}

/// What `session` carries now, read from OpenCode: its hub entry, and (since only FTLL sets it)
/// the planner profile when the entry says the session is a PM's. A session whose rules were left
/// planner with no entry is set back by the next change of role, which always writes the rules.
async fn read_back(api: &dyn Api, session: &SessionId) -> Result<Carried> {
    let entries = api.instruction_entries(session.clone()).await?;
    let entry = entries["data"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["key"] == KEY)
        .and_then(|entry| entry["value"].as_str().map(str::to_owned));
    Ok(Carried {
        planner: entry.as_deref().is_some_and(is_planner_block),
        entry: entry.as_deref().map(hash),
    })
}

/// Whether a context block is a PM's, or (Dreaming, H8) a dream worker's, by the line the
/// commander writes in every such block.
fn is_planner_block(text: &str) -> bool {
    text.lines()
        .any(|line| line.trim() == PLANNER_LINE || line.trim() == ftll_protocol::hub::dream::DREAM_LINE)
}
