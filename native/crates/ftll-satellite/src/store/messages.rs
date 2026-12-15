//! The backend's id for each user message, minted before sending: where a fork can cut. Named and
//! shaped as the composer's message refs.

use std::collections::HashMap;

use ftll_protocol::{ThreadId, TurnItemId};

use super::{Result, Store};

impl Store {
    /// The backend's ids for `thread`'s user messages, by item.
    pub fn message_refs(&self, thread: &ThreadId) -> Result<HashMap<TurnItemId, String>> {
        let mut statement = self.conn().prepare_cached(
            "SELECT m.item, m.backend FROM message_refs m JOIN items i ON i.id = m.item
             WHERE i.thread = ?1",
        )?;
        let rows = statement.query_map([thread.as_str()], |row| {
            Ok((TurnItemId(row.get(0)?), row.get::<_, String>(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
