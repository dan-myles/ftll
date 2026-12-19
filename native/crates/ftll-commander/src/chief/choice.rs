//! Choices (`docs/GENERATIVE-CANVAS.md` §5): a decision only the user can make, which Construct
//! files with `ftll_chief decide` and draws on its canvas. Unlike [`super::decide`] there is no
//! command behind it: the user picks one of its options, and Construct is told which.
//!
//! - **Filing** ([`file`]): the question, 2 to 4 options with what each changes, and the one
//!   Construct recommends. One choice per tool call (its request id), so a resend files once. The
//!   key (`choice:<id>`) comes back at once: Iris wires it to its canvas options with `entry=`.
//! - **Answering** ([`answer`]): only with one of the choice's own options, or a dismissal; the
//!   queue's claim keeps the first answer. The canvas's decided trail gets it under the same lock,
//!   wherever it was answered (the canvas, the Inbox, another device), and Construct is told.
//! - Only a person answers one: an agent's `queue.answer` naming a `choice:` key is refused
//!   (`tools::agent`).

use ftll_protocol::queue::{Answer, Decision, Entry, Kind, OptionChange};
use ftll_protocol::{ErrorCode, Millis, RequestId, RpcError, ThreadId};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::core::Core;
use crate::queue::Answered;

/// The chief subject's step: its choices.
pub const STEP: &str = "
    CREATE TABLE chief_choices (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        request TEXT NOT NULL UNIQUE,
        thread TEXT,
        question TEXT NOT NULL,
        options TEXT NOT NULL,
        recommended INTEGER,
        state TEXT NOT NULL,
        answer TEXT,
        at INTEGER NOT NULL,
        answered INTEGER
    );
    CREATE INDEX chief_choices_waiting ON chief_choices (state, id);
";

/// The most options a choice offers, and the fewest.
pub const MAX_OPTIONS: usize = 4;
const MIN_OPTIONS: usize = 2;
/// A question's and an option's length, in bytes.
const MAX_QUESTION: usize = 300;
const MAX_TITLE: usize = 120;
const MAX_NOTE: usize = 300;

/// One option as filed: its title is the answer's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub title: String,
    /// What it changes, in a sentence: time, cost, risk, who waits, and whether it can be undone.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub changes: String,
}

/// Files a choice for the user, once per `request`. Returns its queue key.
pub fn file(
    core: &mut Core,
    request: &RequestId,
    thread: &ThreadId,
    question: &str,
    options: &[Choice],
    recommended: Option<usize>,
) -> Result<String, String> {
    let question = question.trim();
    if question.is_empty() || question.len() > MAX_QUESTION {
        return Err(format!("The question is 1 to {MAX_QUESTION} bytes."));
    }
    if !(MIN_OPTIONS..=MAX_OPTIONS).contains(&options.len()) {
        return Err(format!("A choice offers {MIN_OPTIONS} to {MAX_OPTIONS} options."));
    }
    let mut titles = Vec::new();
    for option in options {
        let title = option.title.trim();
        if title.is_empty() || title.len() > MAX_TITLE || option.changes.len() > MAX_NOTE {
            return Err(format!(
                "Each option has a title of 1 to {MAX_TITLE} bytes and what it changes in at most {MAX_NOTE}."
            ));
        }
        if titles.contains(&title) {
            return Err("Each option needs its own title: the title is the answer.".into());
        }
        titles.push(title);
    }
    if recommended.is_some_and(|r| r >= options.len()) {
        return Err("`recommended` is the index of one of the options, from 0.".into());
    }
    let existing: Option<i64> = core
        .conn()
        .query_row(
            "SELECT id FROM chief_choices WHERE request = ?1",
            [request.as_str()],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(id) = existing {
        return Ok(key(id));
    }
    let options: Vec<Choice> = options
        .iter()
        .map(|o| Choice {
            title: o.title.trim().to_owned(),
            changes: o.changes.trim().to_owned(),
        })
        .collect();
    let json = serde_json::to_string(&options).map_err(|e| e.to_string())?;
    let now = core.now();
    let mut id = 0;
    let (request, thread, question) = (
        request.as_str().to_owned(),
        thread.as_str().to_owned(),
        question.to_owned(),
    );
    core.write(Vec::new(), |tx| {
        tx.execute(
            "INSERT INTO chief_choices (request, thread, question, options, recommended, state, at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'waiting', ?6)",
            params![
                request,
                thread,
                question,
                json,
                recommended.map(|r| r as i64),
                now
            ],
        )?;
        id = tx.last_insert_rowid();
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    Ok(key(id))
}

fn key(id: i64) -> String {
    format!("choice:{id}")
}

struct Row {
    id: i64,
    thread: Option<String>,
    question: String,
    options: Vec<Choice>,
    recommended: Option<usize>,
    at: Millis,
}

fn rows(conn: &Connection, only: Option<i64>) -> crate::Result<Vec<Row>> {
    let mut statement = conn.prepare(
        "SELECT id, thread, question, options, recommended, at FROM chief_choices
          WHERE state = 'waiting' AND (?1 IS NULL OR id = ?1) ORDER BY id LIMIT 50",
    )?;
    let found = statement.query_map([only], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<i64>>(4)?,
            r.get::<_, Millis>(5)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in found {
        let (id, thread, question, options, recommended, at) = row?;
        out.push(Row {
            id,
            thread,
            question,
            options: serde_json::from_str(&options)?,
            recommended: recommended.and_then(|r| usize::try_from(r).ok()),
            at,
        });
    }
    Ok(out)
}

/// The waiting choices, as queue entries.
pub fn entries(conn: &Connection) -> crate::Result<Vec<Entry>> {
    Ok(rows(conn, None)?
        .into_iter()
        .map(|row| {
            let mut entry = crate::queue::bare(key(row.id), Kind::Question, row.at, row.question.clone());
            entry.options = row.options.iter().map(|o| o.title.clone()).collect();
            entry.recommended = row.recommended.and_then(|r| u32::try_from(r).ok());
            entry.other = false;
            entry.machine = Some("Construct".into());
            entry.thread = row.thread.map(ThreadId);
            entry.decision_card = Some(Box::new(Decision {
                question: row.question,
                context: String::new(),
                links: Vec::new(),
                options: row
                    .options
                    .iter()
                    .map(|o| OptionChange {
                        label: o.title.clone(),
                        consequence: o.changes.clone(),
                        diagram: None,
                    })
                    .collect(),
                recommendation: row
                    .recommended
                    .and_then(|r| row.options.get(r))
                    .map(|o| o.title.clone()),
                why_human: "Construct can't make this call for you.".into(),
            }));
            entry
        })
        .collect())
}

/// Answers choice `rest` (its id) with one of its own options, or dismisses it. The caller
/// ([`crate::queue::answer`]) has already refused a second, different answer.
pub fn answer(
    core: &mut Core,
    key: &str,
    rest: &str,
    answer: &Answer,
    now: Millis,
) -> Result<Answered, RpcError> {
    let gone = || RpcError::new(ErrorCode::NotFound, "no such choice, or it was already answered");
    let id = rest.parse::<i64>().map_err(|_| gone())?;
    let row = rows(core.conn(), Some(id))
        .map_err(RpcError::internal)?
        .pop()
        .ok_or_else(gone)?;
    let words = match answer {
        Answer::Text { text } => row
            .options
            .iter()
            .find(|o| o.title == *text)
            .map(|o| o.title.clone())
            .ok_or_else(|| RpcError::bad_request("pick one of its options"))?,
        Answer::Dismiss => String::new(),
        _ => return Err(RpcError::bad_request("a choice takes one of its options")),
    };
    let state = if words.is_empty() { "dismissed" } else { "answered" };
    let json = serde_json::to_string(answer).map_err(RpcError::internal)?;
    let event = ftll_protocol::Event::Queue(ftll_protocol::queue::Event::Answered {
        entry: key.to_owned(),
        answer: answer.clone(),
    });
    let (claim, title, chosen) = (key.to_owned(), row.question.clone(), words.clone());
    core.write(vec![event], move |tx| {
        crate::queue::claim_in(tx, &claim, &title, &json, 0, "done", None, now)?;
        tx.execute(
            "UPDATE chief_choices SET state = ?2, answer = ?3, answered = ?4 WHERE id = ?1 AND state = 'waiting'",
            params![id, state, chosen, now],
        )?;
        Ok(())
    })
    .map_err(RpcError::internal)?;
    if !words.is_empty() {
        // On the canvas's trail whether it was pressed there or answered elsewhere.
        crate::canvas::trail(core, &words).map_err(RpcError::internal)?;
    }
    Ok(Answered::Choice {
        question: row.question,
        words,
    })
}
