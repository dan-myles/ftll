//! The satellite's own tables: what ties a thread to its agent backend. Migrated after
//! [`ftll_store::LOG`], whose tables these refer to. A step on main never changes; add a new one.

use ftll_store::Subject;

pub const SATELLITE: Subject = Subject {
    name: "satellite",
    steps: &[
        // 1: each thread's backend session.
        "
    CREATE TABLE sessions (
        thread TEXT PRIMARY KEY REFERENCES threads (id),
        backend TEXT NOT NULL,
        session TEXT NOT NULL
    );
    ",
        // 2: the backend's key for each item, so a copy of an item that arrives twice (recovered
        // after a dropped stream, then live) lands on the same item, also across restarts.
        "
    CREATE TABLE item_keys (
        thread TEXT NOT NULL REFERENCES threads (id),
        key TEXT NOT NULL,
        item TEXT NOT NULL REFERENCES items (id),
        PRIMARY KEY (thread, key)
    );
    ",
        // 3: the backend's ids for user messages it didn't let FTLL choose (copies in a fork); and
        // what backends can do for threads made before threads said so: titles, but no forks,
        // since their messages' backend ids were never recorded.
        "
    CREATE TABLE message_refs (
        item TEXT PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
        backend TEXT NOT NULL
    );
    UPDATE threads
        SET json = json_set(json, '$.sidebar.can', json_object(
            'generate_title', json('true'), 'fork', json('false'), 'predates_forks', json('true')))
        WHERE json_extract(json, '$.backend') = 'opencode';
    ",
        // 4 (git): a tree of each thread's workspace when it was made and as each turn ended, for
        // turn diffs. `seq` is the event the capture followed.
        "
    CREATE TABLE git_checkpoints (
        thread TEXT NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
        seq INTEGER NOT NULL,
        run TEXT,
        tree TEXT NOT NULL,
        PRIMARY KEY (thread, seq)
    );
    ",
        // 5 (git actions): what a pull request's watch has already told the agent, which linked
        // pull requests the user unlinked, when each watch began (`git_pr_marks`); and the
        // follow-ups owed to agents, kept until delivered (`git_pr_wakes`).
        "
    CREATE TABLE git_pr_marks (
        thread TEXT NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
        key TEXT NOT NULL,
        at INTEGER NOT NULL,
        PRIMARY KEY (thread, key)
    );
    CREATE TABLE git_pr_wakes (
        id TEXT PRIMARY KEY,
        thread TEXT NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
        text TEXT NOT NULL,
        attempt INTEGER NOT NULL DEFAULT 0,
        done INTEGER NOT NULL DEFAULT 0,
        at INTEGER NOT NULL
    );
    CREATE INDEX git_pr_wakes_open ON git_pr_wakes (done, thread);
    ",
    ],
    // Legacy 1 had sessions; 3 added item keys; 4 added message refs.
    legacy: &[0, 1, 1, 2, 3],
};
