//! A disposable database under the Construct's private data directory. It stores
//! hashed keys, validators and bodies, never request headers, tokens or query text.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ftll_store::{Store, Subject};
use rusqlite::{Connection, OptionalExtension, params};

use super::policy::HOUR;
use super::{CACHE_BYTES, Millis, lock};

const CACHE: Subject = Subject {
    name: "github",
    legacy: &[],
    steps: &[
        "
        CREATE TABLE github_revisions (scope BLOB PRIMARY KEY, revision INTEGER NOT NULL);
        CREATE TABLE github_cache (
            key BLOB PRIMARY KEY, scope BLOB NOT NULL, at INTEGER NOT NULL,
            etag TEXT, modified TEXT, body BLOB NOT NULL
        );
        CREATE INDEX github_by_time ON github_cache(at);
    ",
        "
        ALTER TABLE github_cache ADD COLUMN verified INTEGER NOT NULL DEFAULT 0;
        ALTER TABLE github_cache ADD COLUMN poll_after INTEGER NOT NULL DEFAULT 0;
    ",
    ],
};

pub(super) type Key = [u8; 32];

#[derive(Default)]
pub(super) struct Cache {
    pub path: Option<PathBuf>,
    store: Arc<Mutex<Option<Store>>>,
}

pub(super) struct Entry {
    pub at: Millis,
    pub verified: Millis,
    pub poll_after: Millis,
    pub etag: Option<String>,
    pub modified: Option<String>,
    pub body: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Snapshot {
    pub revision: i64,
    pub entry: Option<Entry>,
}

fn revision(db: &Connection, scope: Key) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT revision FROM github_revisions WHERE scope=?1",
        [scope],
        |row| row.get(0),
    )
    .optional()
    .map(Option::unwrap_or_default)
}

impl Cache {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path: Some(path),
            ..Self::default()
        }
    }

    // A busy or damaged cache is a miss. GitHub still answers the request.
    async fn run<T: Default + Send + 'static>(
        &self,
        op: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> T {
        let store = self.store.clone();
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let mut slot = lock(&store);
            if slot.is_none() {
                *slot = match path {
                    Some(path) => Store::open(&path, &[&CACHE]),
                    None => Store::open_in_memory(&[&CACHE]),
                }
                .ok();
            }
            slot.as_ref().and_then(|s| op(s.conn()).ok()).unwrap_or_default()
        })
        .await
        .unwrap_or_default()
    }

    pub async fn get(&self, scope: Key, key: Key, now: Millis) -> Snapshot {
        self.run(move |db| {
            let revision = revision(db, scope)?;
            let entry = db
                .query_row(
                    "SELECT at,etag,modified,body,verified,poll_after FROM github_cache
                 WHERE key=?1 AND scope=?2 AND at>?3 AND at<=?4 AND length(body)<=?5",
                    params![key, scope, now - HOUR, now, CACHE_BYTES],
                    |r| {
                        Ok(Entry {
                            at: r.get(0)?,
                            etag: r.get(1)?,
                            modified: r.get(2)?,
                            body: r.get(3)?,
                            verified: r.get(4)?,
                            poll_after: r.get(5)?,
                        })
                    },
                )
                .optional()?;
            Ok(Snapshot { revision, entry })
        })
        .await
    }

    pub async fn put(&self, scope: Key, key: Key, expected: i64, entry: Entry) {
        self.run(move |db| {
            let tx = db.unchecked_transaction()?;
            if revision(&tx, scope)? != expected {
                return Ok(());
            }
            tx.execute(
                "INSERT INTO github_cache(key,scope,at,etag,modified,body,verified,poll_after) VALUES(?,?,?,?,?,?,?,?)
                 ON CONFLICT(key) DO UPDATE SET at=excluded.at, etag=excluded.etag,
                    modified=excluded.modified,body=excluded.body,verified=excluded.verified,
                    poll_after=excluded.poll_after WHERE excluded.at>=github_cache.at",
                params![key, scope, entry.at, entry.etag, entry.modified, entry.body, entry.verified, entry.poll_after],
            )?;
            tx.execute(
                "DELETE FROM github_cache WHERE at<=?1 OR rowid IN (
                   SELECT id FROM (
                     SELECT rowid id, row_number() OVER recent AS n, sum(length(body)) OVER recent AS bytes
                     FROM github_cache WINDOW recent AS (ORDER BY at DESC,rowid DESC)
                   ) WHERE n>512 OR bytes>?2
                 )",
                params![entry.at - HOUR, CACHE_BYTES],
            )?;
            tx.commit()
        })
        .await
    }

    /// Share a successful fingerprint across satellites without moving the full-read deadline.
    pub async fn verified(&self, scope: Key, key: Key, at: Millis, now: Millis) {
        self.run(move |db| {
            db.execute(
                "UPDATE github_cache SET verified=max(verified,?4) WHERE scope=?1 AND key=?2 AND at=?3",
                params![scope, key, at, now],
            )?;
            Ok(())
        })
        .await
    }

    /// An in-flight read that predates a mutation cannot refill a cleared scope.
    pub async fn invalidate(&self, scope: Key) {
        self.run(move |db| {
            let tx = db.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO github_revisions VALUES(?1,1)
                 ON CONFLICT(scope) DO UPDATE SET revision=revision+1",
                [scope],
            )?;
            tx.execute("DELETE FROM github_cache WHERE scope=?1", [scope])?;
            tx.commit()
        })
        .await
    }
}
