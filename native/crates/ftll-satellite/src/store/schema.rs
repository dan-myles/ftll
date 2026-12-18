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
        // 6 (composer): queued messages in sending order and their attachments, kept out of the
        // event log because they hold file bytes; each thread's context usage; the outbox, where a
        // message waits with its bytes until the backend has it (or, `failed`, until the user
        // retries or discards it; `sent`, until the run it went in ends); where each thread's
        // current backend session starts; and attachment bytes, as raw blobs written in place, so a
        // large attachment is never also a base64 string or a second copy in memory. A sent
        // message's blobs belong to its item, for previews, and go when it does.
        "
    CREATE TABLE queue (
        id TEXT PRIMARY KEY,
        thread TEXT NOT NULL REFERENCES threads (id),
        position INTEGER NOT NULL,
        json TEXT NOT NULL
    );
    CREATE INDEX queue_by_thread ON queue (thread, position);
    CREATE TABLE queue_attachments (id TEXT PRIMARY KEY REFERENCES queue (id) ON DELETE CASCADE, json TEXT NOT NULL);
    CREATE TABLE usage (thread TEXT PRIMARY KEY REFERENCES threads (id), json TEXT NOT NULL);
    CREATE TABLE outbox (
        item TEXT PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
        thread TEXT NOT NULL REFERENCES threads (id),
        session TEXT NOT NULL,
        message TEXT NOT NULL,
        json TEXT NOT NULL,
        failed TEXT,
        refused INTEGER NOT NULL DEFAULT 0,
        discarded INTEGER NOT NULL DEFAULT 0,
        -- Back in the queue, as this entry, after the backend was too busy to take it.
        queued TEXT,
        -- Admitted by the backend: kept until the run it went in ends, since the backend may yet
        -- not take it, and a restart before then sends it again.
        sent INTEGER NOT NULL DEFAULT 0,
        -- The user stopped the run it went in: a restart before that run's end shows it
        -- undelivered rather than sending it again.
        stopped INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE session_starts (thread TEXT PRIMARY KEY REFERENCES threads (id), ordinal INTEGER NOT NULL);
    CREATE TABLE attachment_blobs (
        owner TEXT NOT NULL,
        position INTEGER NOT NULL,
        name TEXT NOT NULL DEFAULT '',
        mime TEXT NOT NULL DEFAULT '',
        data BLOB NOT NULL,
        PRIMARY KEY (owner, position)
    );
    CREATE TRIGGER item_blobs AFTER DELETE ON items BEGIN
        DELETE FROM attachment_blobs WHERE owner = 'item:' || old.id;
    END;
    CREATE TRIGGER queue_blobs AFTER DELETE ON queue BEGIN
        DELETE FROM attachment_blobs WHERE owner = 'queue:' || old.id;
    END;
    ",
        // 7 (projects and scripts): clones started on this
        // machine, kept so a restart ends one it cut short and removes its folder; and every
        // restore of a thread's files, with the ref keeping the files as they were, so a restore
        // cut short is finished by its own request.
        "
    CREATE TABLE clone_jobs (
        id TEXT PRIMARY KEY,
        json TEXT NOT NULL,
        ended INTEGER NOT NULL DEFAULT 0,
        -- git's pid (and process group) while it runs, so a restart can stop one left running.
        pid INTEGER
    );
    CREATE INDEX clone_jobs_ended ON clone_jobs (ended);
    CREATE TABLE git_restores (
        request TEXT PRIMARY KEY,
        thread TEXT NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
        run TEXT NOT NULL,
        kept TEXT NOT NULL,
        now TEXT NOT NULL,
        tree TEXT NOT NULL,
        files INTEGER NOT NULL DEFAULT 0,
        done INTEGER NOT NULL DEFAULT 0,
        -- An undo names the restore it undoes; a restore undone is marked.
        undoes TEXT,
        undone INTEGER NOT NULL DEFAULT 0,
        at INTEGER NOT NULL
    );
    ",
        // 8 (S4): how far the backend has told each session (`BackendEventKind::Checkpoint`),
        // written with the events it follows and handed back at start. None for a session that
        // never said: the backend then takes what it has stored as history.
        "
    ALTER TABLE sessions ADD COLUMN mark TEXT;
    ",
        // 9 (N3): remember only the fingerprints of hooks approved for this project.
        "
    CREATE TABLE push_hook_approvals (
        project TEXT NOT NULL,
        hash TEXT NOT NULL,
        PRIMARY KEY (project, hash)
    );
    ",
        // 10: queue order is per thread. Slot tickets order ready starts across threads.
        "
    CREATE TABLE thread_slots (
        ticket INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE REFERENCES queue (id) ON DELETE CASCADE
    );
    ",
        // 11: old deliveries and runs used the machine default.
        "
    ALTER TABLE outbox ADD COLUMN login TEXT;
    ",
    ],
    // Legacy 1 had sessions; 3 added item keys; 4 added message refs.
    legacy: &[0, 1, 1, 2, 3],
};
