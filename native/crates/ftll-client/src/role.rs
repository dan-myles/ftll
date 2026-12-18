//! What this Mac is for, as its user chose it (O2): a client of a commander elsewhere, or the
//! commander itself. Until a role is chosen the app starts nothing, makes no folder and probes
//! nothing: [`crate::app_launch`] hands the window no connection at all.
//!
//! The choice is kept in `role.json` in the app's folder (`$FTLL_DATA_DIR/client`, else
//! `~/.ftll/client`). A Mac set up before roles existed has none, and reads as what it already
//! is: a client when it paired with a commander, the commander when `~/.ftll/commander` exists.
//! Reading never writes.

use std::io;
use std::path::{Path, PathBuf};

use ftll_link::pairing::{self, Joined};
use ftll_protocol::link;

/// The role file's name, in the app's folder.
pub const FILE: &str = "role.json";
/// The largest role file this reads. Anything bigger is not one of ours.
const MAX_BYTES: u64 = 4 * 1024;

/// What this Mac is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Runs only the app, reaching a commander on another machine. Nothing listens here.
    Client,
    /// Runs `ftll up`: the commander and a satellite.
    Commander,
}

impl Role {
    /// The word kept in the file.
    pub fn name(self) -> &'static str {
        match self {
            Role::Client => "client",
            Role::Commander => "commander",
        }
    }

    fn parse(name: &str) -> Option<Role> {
        match name {
            "client" => Some(Role::Client),
            "commander" => Some(Role::Commander),
            _ => None,
        }
    }
}

/// FTLL's folder on this Mac: `$FTLL_DATA_DIR`, else `~/.ftll`. Only named, never made.
pub fn root() -> Option<PathBuf> {
    match std::env::var_os("FTLL_DATA_DIR") {
        Some(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        _ => Some(
            PathBuf::from(std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?)
                .join(".ftll"),
        ),
    }
}

/// The role chosen under `root`, or `None` when none was and nothing says what this Mac is.
/// Blocking: it reads a few small files.
pub fn read(root: &Path) -> io::Result<Option<Role>> {
    let client = root.join("client");
    match std::fs::read(client.join(FILE)) {
        Ok(bytes) if bytes.len() as u64 <= MAX_BYTES => {
            let value: serde_json::Value = serde_json::from_slice(&bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("{FILE}: {error}")))?;
            return match value.get("role").and_then(|r| r.as_str()).and_then(Role::parse) {
                Some(role) => Ok(Some(role)),
                None => Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{FILE} names no role this app knows"),
                )),
            };
        }
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{FILE} is over {MAX_BYTES} bytes"),
            ));
        }
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        Err(_) => {}
    }
    // Set up before roles: what is already here says what this Mac is.
    if Joined::load(&client)?.is_some_and(|joined| joined.role == link::Role::Client) {
        return Ok(Some(Role::Client));
    }
    if root.join(pairing::COMMANDER_FOLDER).is_dir() {
        return Ok(Some(Role::Commander));
    }
    Ok(None)
}

/// Setup records its service here, but a CLI install (including older installations)
/// may have only a service file. The process itself can be absent during an update.
pub fn service(root: &Path) -> io::Result<Option<String>> {
    let saved = match std::fs::read(root.join("client").join(FILE)) {
        Ok(bytes) if bytes.len() as u64 <= MAX_BYTES => {
            let value: serde_json::Value = serde_json::from_slice(&bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("{FILE}: {error}")))?;
            Ok(value.get("service").and_then(|s| s.as_str()).map(str::to_owned))
        }
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }?;
    if saved.is_some() {
        return Ok(saved);
    }
    ftll_release::service::owner(root)
}

/// Keeps `role` as this Mac's, making the app's folder if it isn't there. Blocking.
pub fn choose(root: &Path, role: Role) -> io::Result<()> {
    write(root, role, None)
}

/// Keeps that this Mac is the commander and that the login service `label` runs it. Blocking.
pub fn keep_service(root: &Path, label: &str) -> io::Result<()> {
    write(root, Role::Commander, Some(label))
}

fn write(root: &Path, role: Role, service: Option<&str>) -> io::Result<()> {
    let client = root.join("client");
    std::fs::create_dir_all(&client)?;
    let mut value = serde_json::json!({ "role": role.name() });
    if let Some(label) = service {
        value["service"] = serde_json::Value::from(label);
    }
    let text = value.to_string();
    // Written whole, then moved into place, so a crash leaves the old choice or the new one.
    let staged = client.join(format!("{FILE}.tmp"));
    std::fs::write(&staged, text)?;
    std::fs::rename(&staged, client.join(FILE))
}
