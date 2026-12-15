//! The commander's own tables, as a [`ftll_store::Subject`] migrated after [`ftll_store::LOG`].
//! A step on main never changes; add a new one.

use ftll_store::Subject;

pub const COMMANDER: Subject = Subject {
    name: "commander",
    steps: &[
        // 1: the machine registry, a projection of the `machine.*` events; and the mirror of each
        // satellite log, with how far its shell events have been re-emitted into this log.
        "
    CREATE TABLE machines (id TEXT PRIMARY KEY, json TEXT NOT NULL);
    CREATE TABLE mirrors (
        log TEXT PRIMARY KEY,
        machine TEXT NOT NULL,
        relayed INTEGER NOT NULL DEFAULT 0
    );
    ",
        // 2: the per-machine outbox: commands queued for an offline machine (`when_online`), in
        // order, until it answers them or they expire. `sent` counts attempts: an entry sent once
        // never expires, since it may have run.
        "
    CREATE TABLE outbox (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        request TEXT NOT NULL UNIQUE,
        machine TEXT NOT NULL,
        command TEXT NOT NULL,
        queued_at INTEGER NOT NULL,
        expires_at INTEGER NOT NULL,
        sent INTEGER NOT NULL DEFAULT 0,
        state TEXT NOT NULL DEFAULT 'queued',
        outcome TEXT,
        finished_at INTEGER
    );
    CREATE INDEX outbox_waiting ON outbox (machine, state, id);
    ",
        // 3: recovery: a mirror started over after its machine's history went backwards. Cursors
        // at or before `floor` are the old mirror's, and get a snapshot instead of events.
        "
    ALTER TABLE mirrors ADD COLUMN floor INTEGER NOT NULL DEFAULT 0;
    ",
        // 4: a disconnected mirror's cursor, thread ids and waiting flags. A live
        // feed invalidates this before its first write, so a crash always gets a full read.
        "
    ALTER TABLE mirrors ADD COLUMN resume TEXT;
    ",
    ],
    legacy: &[],
};
