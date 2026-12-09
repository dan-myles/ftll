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
    ],
    legacy: &[],
};
