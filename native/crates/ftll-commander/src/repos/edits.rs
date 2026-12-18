//! GitHub can't replay a lost mutation reply. Claim the request before sending it.
//! If FTLL stops in between, ask the person to refresh instead of posting twice.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use ftll_protocol::repos::RepoKey;
use ftll_protocol::{ErrorCode, RequestId, RpcError};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex as Turn;

use crate::Commander;

pub(crate) const SUBJECT: Subject = Subject {
    name: "forge_edits",
    steps: &["
        CREATE TABLE forge_edits (
            request TEXT PRIMARY KEY, intent BLOB NOT NULL, outcome TEXT, at INTEGER NOT NULL
        );
        CREATE INDEX forge_edits_by_age ON forge_edits(at);
    "],
    legacy: &[],
};

type Outcome = Result<(), RpcError>;
type Key = (RepoKey, u64);
type Last = Option<([u8; 32], Outcome)>;

#[derive(Default)]
pub(super) struct Edits(Mutex<HashMap<Key, Arc<Turn<Last>>>>);

impl Edits {
    fn turn(&self, key: Key) -> Arc<Turn<Last>> {
        let mut turns = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        turns.retain(|_, turn| Arc::strong_count(turn) > 1);
        turns.entry(key).or_default().clone()
    }
}

/// Serialize across projects and checkouts. The receipt stores a digest, never the comment.
pub(super) async fn once(
    commander: &Commander,
    request: RequestId,
    key: &RepoKey,
    number: u64,
    command: &impl serde::Serialize,
    send: impl Future<Output = Outcome>,
) -> Outcome {
    let mut last = commander
        .repos()
        .edits
        .turn((key.clone(), number))
        .lock_owned()
        .await;
    let intent: [u8; 32] =
        Sha256::digest(serde_json::to_vec(&(key, command)).map_err(RpcError::internal)?).into();
    let id = request.clone();
    let kept = commander
        .with(move |inner| {
            let db = inner.core.conn();
            let now = inner.core.now();
            let existing: Option<(Vec<u8>, Option<String>)> = db
                .query_row(
                    "SELECT intent, outcome FROM forge_edits WHERE request=?1",
                    [id.as_str()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(RpcError::internal)?;
            if let Some((before, outcome)) = existing {
                if before != intent {
                    return Err(RpcError::new(
                        ErrorCode::Conflict,
                        "That request already names a different GitHub change.",
                    ));
                }
                let json = outcome.ok_or_else(|| {
                    RpcError::new(
                        ErrorCode::Conflict,
                        "GitHub may have applied this change. Refresh before trying again.",
                    )
                })?;
                return serde_json::from_str::<Outcome>(&json)
                    .map(Some)
                    .map_err(RpcError::internal);
            }
            db.execute("DELETE FROM forge_edits WHERE at < ?1", [now - 30 * 86_400_000])
                .map_err(RpcError::internal)?;
            db.execute(
                "INSERT INTO forge_edits(request,intent,at) VALUES(?1,?2,?3)",
                params![id.as_str(), intent, now],
            )
            .map_err(RpcError::internal)?;
            Ok(None)
        })
        .await?;
    if let Some(answer) = kept {
        return answer;
    }
    // Only callers already waiting on this issue can see the prior result.
    // Two simultaneous clicks can have different request IDs.
    let answer = match last.as_ref() {
        Some((before, outcome)) if *before == intent => outcome.clone(),
        _ => send.await,
    };
    *last = Some((intent, answer.clone()));
    let json = serde_json::to_string(&answer).map_err(RpcError::internal)?;
    commander
        .with(move |inner| {
            inner.core.conn().execute(
                "UPDATE forge_edits SET outcome=?2 WHERE request=?1",
                params![request.as_str(), json],
            )
        })
        .await
        .map_err(RpcError::internal)?;
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_lost_reply_stays_uncertain_after_restart() {
        let root = tempfile::tempdir().unwrap();
        let commander = Commander::open(root.path(), "test").await.unwrap();
        let key = RepoKey::parse("github.com/org/app").unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let sent = once(&commander, "lost".into(), &key, 7, &"comment", async {
            tx.send(()).unwrap();
            std::future::pending().await
        });
        tokio::select! {
            _ = sent => panic!("the change is still in flight"),
            result = tokio::time::timeout(std::time::Duration::from_secs(60), rx) => result.unwrap().unwrap(),
        }
        drop(commander);
        let commander = Commander::open(root.path(), "test").await.unwrap();
        let refused = once(&commander, "lost".into(), &key, 7, &"comment", async {
            panic!("must not repeat an uncertain mutation")
        })
        .await
        .unwrap_err();
        assert_eq!(refused.code, ErrorCode::Conflict);
        assert!(refused.message.contains("Refresh"));
    }
}
