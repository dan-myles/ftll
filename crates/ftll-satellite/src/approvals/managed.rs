//! A system administrator may cap runtime modes on this machine. Read the file once,
//! before starting OpenCode. A project, a client and a loadout cannot supply this path.

use std::{io, path::Path};

use ftll_protocol::{ErrorCode, RpcError, RuntimeMode};
use serde::Deserialize;
use tokio::io::AsyncReadExt;

#[cfg(target_os = "macos")]
pub const PATH: &str = "/Library/Application Support/FTLL/policy.json";
#[cfg(windows)]
pub const PATH: &str = r"C:\Program Files\FTLL\policy.json";
#[cfg(not(any(target_os = "macos", windows)))]
pub const PATH: &str = "/etc/ftll/policy.json";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Policy {
    schema_version: u32,
    limits: Limits,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Limits {
    max_runtime_mode: String,
}

fn name(mode: RuntimeMode) -> &'static str {
    match mode {
        RuntimeMode::ApprovalRequired => "approval-required",
        RuntimeMode::AutoAcceptEdits => "auto-accept-edits",
        RuntimeMode::Auto => "auto",
        RuntimeMode::FullAccess => "full-access",
    }
}

/// A missing file is the only case in which an unread policy permits every mode.
pub async fn read(path: &Path) -> io::Result<Option<RuntimeMode>> {
    const LIMIT: usize = 16 * 1024;
    let invalid =
        |why: &str| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {why}", path.display()));
    match tokio::fs::symlink_metadata(path).await {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
        Ok(meta) if !meta.is_file() => return Err(invalid("expected a regular policy file")),
        Ok(_) => {}
    }
    let mut bytes = Vec::new();
    tokio::fs::File::open(path)
        .await?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() > LIMIT {
        return Err(invalid("policy exceeds 16 KiB"));
    }
    let policy: Policy = serde_json::from_slice(&bytes).map_err(|e| invalid(&e.to_string()))?;
    if policy.schema_version != 1 {
        return Err(invalid("unsupported policy schemaVersion"));
    }
    RuntimeMode::ALL
        .into_iter()
        .find(|mode| name(*mode) == policy.limits.max_runtime_mode)
        .map(Some)
        .ok_or_else(|| invalid("unknown limits.maxRuntimeMode"))
}

pub(crate) fn check(max: Option<RuntimeMode>, mode: RuntimeMode) -> Result<(), RpcError> {
    if let Some(max) = max
        && RuntimeMode::ALL
            .into_iter()
            .take_while(|m| *m != mode)
            .any(|m| m == max)
    {
        return Err(RpcError::new(
            ErrorCode::Forbidden,
            format!(
                "This machine's policy limits permissions to {}. Choose that mode or a stricter one.",
                name(max)
            ),
        ));
    }
    Ok(())
}
