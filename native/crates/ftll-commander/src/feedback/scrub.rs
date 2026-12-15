//! Secrets out of what agents report, before anything is stored. Only secrets: internal names,
//! hosts and paths stay, because they make a failure traceable.
//!
//! 1. **Known values.** Every secret this commander holds: those kept by reference (K2's store),
//!    the accounts' keys and tokens (BYOK), and the loadouts' secrets. Each is replaced wherever it
//!    appears. If the secret store holds references but is shut (locked, unavailable, not
//!    authorised), the report is refused: FTLL can't check it, so it fails closed.
//! 2. **Token shapes.** Provider keys (`sk-…`, `ghp_…`, `xoxb-…`, `AKIA…`, `AIza…`), JWTs, private
//!    key blocks, bearer tokens, passwords in URLs, and `password=`, `token:`, `api_key=` values.

use std::sync::{Arc, LazyLock};

use ftll_protocol::{ErrorCode, RpcError};
use regex::Regex;
use zeroize::Zeroizing;

use crate::Commander;

/// What a removed secret becomes.
pub const REDACTED: &str = "[redacted]";
/// Values shorter than this aren't replaced on their own: too likely to be ordinary words.
const SHORTEST: usize = 6;

/// The values to take out of reports, gathered for one report and dropped after it.
pub struct Known(Vec<Zeroizing<String>>);

impl std::fmt::Debug for Known {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Known({} values)", self.0.len())
    }
}

impl Known {
    pub fn none() -> Self {
        Self(Vec::new())
    }

    pub fn new(values: Vec<Zeroizing<String>>) -> Self {
        let mut values: Vec<Zeroizing<String>> = values
            .into_iter()
            .filter(|value| value.trim().chars().count() >= SHORTEST)
            .collect();
        // Longest first, so a value that contains another goes whole.
        values.sort_by_key(|value| std::cmp::Reverse(value.len()));
        Self(values)
    }
}

/// `text` with every known value and every token shape replaced by [`REDACTED`].
pub fn scrub(known: &Known, text: &str) -> String {
    let mut out = text.to_owned();
    for value in &known.0 {
        let value = value.trim();
        if out.contains(value) {
            out = out.replace(value, REDACTED);
        }
    }
    for (pattern, replace) in SHAPES.iter() {
        out = pattern.replace_all(&out, *replace).into_owned();
    }
    out
}

static SHAPES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    let shape =
        |pattern: &str, replace: &'static str| (Regex::new(pattern).expect("a valid pattern"), replace);
    vec![
        // PEM private keys, whole.
        shape(
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
            REDACTED,
        ),
        // Passwords in URLs: keep the scheme, user and host.
        shape(
            r"(?i)\b([a-z][a-z0-9+.\-]*://[^\s/:@]+):[^\s/@]+@",
            "$1:[redacted]@",
        ),
        // `password=…`, `token: …`, `"api_key": "…"`.
        shape(
            r#"(?i)\b((?:password|passwd|pwd|secret|client[_-]?secret|api[_-]?key|access[_-]?token|auth[_-]?token|refresh[_-]?token|token)"?\s*[:=]\s*)(?:"[^"\n]*"|'[^'\n]*'|[^\s"',;&]{4,})"#,
            "${1}[redacted]",
        ),
        // `Bearer …`, `Authorization: Basic …`.
        shape(
            r"(?i)\b(bearer|basic)\s+[A-Za-z0-9._~+/=\-]{12,}",
            "$1 [redacted]",
        ),
        // JWTs.
        shape(
            r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}",
            REDACTED,
        ),
        // Provider key shapes.
        shape(r"\b(?:sk|pk|rk)-[A-Za-z0-9_\-]{16,}", REDACTED),
        shape(r"\bgh[pousr]_[A-Za-z0-9]{20,}", REDACTED),
        shape(r"\bgithub_pat_[A-Za-z0-9_]{20,}", REDACTED),
        shape(r"\bglpat-[A-Za-z0-9_\-]{16,}", REDACTED),
        shape(r"\bxox[abprs]-[A-Za-z0-9\-]{10,}", REDACTED),
        shape(r"\bAKIA[0-9A-Z]{16}\b", REDACTED),
        shape(r"\bAIza[0-9A-Za-z_\-]{30,}", REDACTED),
    ]
});

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// Every secret value this commander holds now. Refused when the secret store has references
/// but won't answer: a report FTLL can't check isn't stored.
pub async fn known(commander: &Arc<Commander>) -> Result<Known, RpcError> {
    let mut values: Vec<Zeroizing<String>> = Vec::new();

    // Kept by reference (K2).
    let held = commander.clone();
    let kept = tokio::task::spawn_blocking(move || held.secrets_state().values())
        .await
        .map_err(internal)?
        .map_err(|error| {
            RpcError::new(
                ErrorCode::Conflict,
                format!("FTLL can't check this report for secrets, so it isn't stored: {error}. Try again once the vault answers."),
            )
        })?;
    values.extend(
        kept.into_iter()
            .map(|value| Zeroizing::new(value.expose().to_owned())),
    );

    // The accounts (BYOK) and the loadouts' secrets, sealed in the database.
    let (accounts, loadout) = commander
        .read(|core| {
            let conn = core.conn();
            Ok::<_, crate::Error>((
                crate::credentials::store::accounts(conn)?,
                crate::loadout::store::secrets(conn)?,
            ))
        })
        .await
        .map_err(internal)?;
    if !accounts.is_empty() || !loadout.is_empty() {
        let sealer = commander.loadouts().sealer().await?;
        for row in accounts.values() {
            if let Ok(value) = crate::credentials::open(&sealer, row) {
                leaves(value.0.expose(), &mut values);
            }
        }
        for (name, row) in &loadout {
            if let Ok(value) = sealer.open(name, &row.sealed) {
                values.push(Zeroizing::new(value));
            }
        }
    }
    Ok(Known::new(values))
}

/// A credential's value is JSON text (`{"type":"key","key":…}`): its string leaves, or the whole
/// text when it isn't JSON.
fn leaves(text: &str, out: &mut Vec<Zeroizing<String>>) {
    fn walk(value: &serde_json::Value, out: &mut Vec<Zeroizing<String>>) {
        match value {
            serde_json::Value::String(text) => out.push(Zeroizing::new(text.clone())),
            serde_json::Value::Array(items) => items.iter().for_each(|item| walk(item, out)),
            serde_json::Value::Object(map) => map.values().for_each(|item| walk(item, out)),
            _ => {}
        }
    }
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(value) => walk(&value, out),
        Err(_) => out.push(Zeroizing::new(text.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_go_and_traces_stay() {
        let known = Known::new(vec![
            Zeroizing::new("hunter2-the-vault-value".into()),
            Zeroizing::new("abc".into()),
        ]);
        let text = "curl -H 'Authorization: Bearer abcdefghijklmnopqrstuvwxyz012345' \
https://deploy:s3cr3tpass@git.internal.example:8443/repo.git failed on host build-07 at /srv/ftll/cache/x.lock: \
key sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAA token=ghp_0123456789abcdefghijABCDEFGHIJ and the vault said \
hunter2-the-vault-value; password=\"p4ss w0rd\" AKIAABCDEFGHIJKLMNOP xoxb-1234567890-abcdef \
eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U at abc";
        let clean = scrub(&known, text);
        for gone in [
            "abcdefghijklmnopqrstuvwxyz012345",
            "s3cr3tpass",
            "sk-ant-api03",
            "ghp_0123456789",
            "hunter2-the-vault-value",
            "p4ss",
            "AKIAABCDEFGHIJKLMNOP",
            "xoxb-1234567890",
            "eyJhbGciOiJIUzI1NiJ9",
        ] {
            assert!(!clean.contains(gone), "{gone} is still in: {clean}");
        }
        for kept in [
            "build-07",
            "/srv/ftll/cache/x.lock",
            "git.internal.example:8443",
            "deploy:[redacted]@",
            " at abc",
        ] {
            assert!(clean.contains(kept), "{kept} went: {clean}");
        }
    }
}
