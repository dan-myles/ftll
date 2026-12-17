//! Self-update (U6): the commander is the fleet's update source, and its own binary is the
//! version. `update.machine` hands a machine announcing another build the commander's binary: it
//! goes into the commander's blob store once (named by its SHA-256, so the satellite fetches and
//! checks it as it does a skill's files), and the satellite is told to take it (`update.apply`).
//! The satellite renames it into place, keeps its old binary, and restarts; if the new build isn't
//! back within [`ftll_protocol::update::ROLLBACK_SECS`], it puts the old one back.

use std::sync::Arc;

use ftll_link::build;
use ftll_protocol::lane::BlobId;
use ftll_protocol::placement::Delivery;
use ftll_protocol::update::Command;
use ftll_protocol::{Command as MachineCommand, ErrorCode, MachineId, Reply, RequestId, RpcError};

use crate::Commander;
use crate::server::router::forward;

fn bad(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, message)
}

/// `update.*` from an app.
pub async fn command(commander: &Arc<Commander>, id: RequestId, command: Command) -> Result<Reply, RpcError> {
    match command {
        Command::Machine { machine } => update_machine(commander, id, machine).await,
        Command::Apply { .. } => Err(bad("only a construct sends update.apply, to its own satellites")),
        // Auto-updates (U7)
        Command::Release { .. } => Err(bad(
            "only a construct sends update.release, to its own satellites",
        )),
        Command::Fleet { .. } | Command::Retry { .. } | Command::Logs { .. } => {
            crate::release::fleet::command(commander, command).await
        }
        Command::Status | Command::Check | Command::Now => crate::release::command(commander, command).await,
        Command::App => app_bundle(commander).await,
        // The machine checks the version against what it supports, and installs it.
        Command::Opencode { machine, version } => {
            forward(
                commander,
                &machine,
                RequestId(format!("{id}/opencode")),
                MachineCommand::Update(Command::Opencode {
                    machine: machine.clone(),
                    version,
                }),
                Delivery::Now,
            )
            .await
        }
    }
}

/// The environment variable naming a binary the commander offers instead of its own build: a
/// local build to roll out without restarting the commander, or a test's build.
pub const OFFER: &str = "FTLL_UPDATE_OFFER";

/// Builds this commander has offered since it started, by digest: its satellites may fetch them.
static OFFERED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Whether `blob` is a build this commander offers, which any of its satellites may fetch.
pub fn serves(blob: &BlobId) -> bool {
    build::digest() == Some(blob.as_str())
        || OFFERED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|offered| offered == blob.as_str())
}

/// The build on offer, in the commander's blob store: its blob and size. Its own binary, or the
/// file [`OFFER`] names, read now.
async fn offer(commander: &Arc<Commander>) -> Result<(BlobId, u64), RpcError> {
    let blobs = commander.loadouts().blobs().clone();
    tokio::task::spawn_blocking(move || -> std::io::Result<(BlobId, u64)> {
        let source = match std::env::var_os(OFFER) {
            Some(path) => std::path::PathBuf::from(path),
            None => build::exe()
                .ok_or_else(|| std::io::Error::other("this construct can't tell which binary it runs"))?
                .to_owned(),
        };
        let digest = build::file_digest(&source)?;
        let blob = BlobId::parse(&digest).ok_or_else(|| std::io::Error::other("a digest that isn't one"))?;
        let path = blobs.path(&blob);
        if !path.exists() {
            let dir = path.parent().expect("a blob under the blob folder");
            std::fs::create_dir_all(dir)?;
            let staged = dir.join(format!(".update-{}", std::process::id()));
            std::fs::copy(&source, &staged)?;
            // What's kept must be the build the digest names, even if the file changed meanwhile.
            if build::file_digest(&staged)? != digest {
                let _ = std::fs::remove_file(&staged);
                return Err(std::io::Error::other(
                    "the build changed while it was read; try again",
                ));
            }
            std::fs::rename(&staged, &path)?;
        }
        let mut offered = OFFERED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !offered.contains(&digest) {
            offered.push(digest);
        }
        Ok((blob, std::fs::metadata(&path)?.len()))
    })
    .await
    .map_err(|error| RpcError::new(ErrorCode::Internal, error.to_string()))?
    .map_err(|error| {
        RpcError::new(
            ErrorCode::Internal,
            format!("keeping the build on offer: {error}"),
        )
    })
}

/// The app bundle this commander runs from, if it runs from one: `…/FTLL.app/Contents/MacOS/ftll`.
fn own_bundle() -> Option<std::path::PathBuf> {
    build::exe()?
        .ancestors()
        .find(|dir| dir.extension().is_some_and(|ext| ext == "app"))
        .map(std::path::Path::to_owned)
}

/// `update.app`: this commander's app bundle, zipped into the blob store once per build.
async fn app_bundle(commander: &Arc<Commander>) -> Result<Reply, RpcError> {
    let build = build::digest()
        .ok_or_else(|| RpcError::new(ErrorCode::Unsupported, "this construct can't read its own binary"))?
        .to_owned();
    let Some(bundle) = own_bundle().filter(|_| cfg!(target_os = "macos")) else {
        return Err(RpcError::new(
            ErrorCode::Unsupported,
            "this construct doesn't run from FTLL.app, so it has no app to hand out",
        ));
    };
    let blobs = commander.loadouts().blobs().clone();
    let packed = build.clone();
    let (blob, size) = tokio::task::spawn_blocking(move || -> std::io::Result<(BlobId, u64)> {
        // One zip per build, named for it, so a second app asking takes the same one.
        let dir = blobs
            .path(&BlobId::parse(&packed).expect("a digest"))
            .with_file_name("app-bundles");
        std::fs::create_dir_all(&dir)?;
        let zip = dir.join(format!("{packed}.zip"));
        if !zip.exists() {
            let staged = dir.join(format!(".{packed}-{}.zip", std::process::id()));
            let made = std::process::Command::new("ditto")
                .args(["-c", "-k", "--sequesterRsrc", "--keepParent"])
                .arg(&bundle)
                .arg(&staged)
                .status()?;
            if !made.success() {
                let _ = std::fs::remove_file(&staged);
                return Err(std::io::Error::other("ditto couldn't pack the app"));
            }
            std::fs::rename(&staged, &zip)?;
        }
        let digest = build::file_digest(&zip)?;
        let blob = BlobId::parse(&digest).ok_or_else(|| std::io::Error::other("a digest that isn't one"))?;
        let path = blobs.path(&blob);
        if !path.exists() {
            std::fs::copy(&zip, &path)?;
        }
        Ok((blob, std::fs::metadata(&path)?.len()))
    })
    .await
    .map_err(|error| RpcError::new(ErrorCode::Internal, error.to_string()))?
    .map_err(|error| RpcError::new(ErrorCode::Internal, format!("packing the app: {error}")))?;
    Ok(Reply::AppBundle { blob, size, build })
}

async fn update_machine(
    commander: &Arc<Commander>,
    id: RequestId,
    machine: MachineId,
) -> Result<Reply, RpcError> {
    let wanted = machine.clone();
    let found = commander
        .read(move |core| core.machines().into_iter().find(|m| m.id == wanted))
        .await
        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, format!("no machine {machine}")))?;
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    if found.os != os || found.arch != arch {
        return Err(RpcError::new(
            ErrorCode::Unsupported,
            format!(
                "{} is {} on {}; this construct's build is for {os} on {arch}",
                found.display_name(),
                found.os,
                found.arch
            ),
        ));
    }
    let (blob, size) = offer(commander).await?;
    if build::build_of(&found.software).is_some_and(|theirs| blob.as_str().starts_with(theirs)) {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            format!("{} already runs this build", found.display_name()),
        ));
    }
    tracing::info!(%machine, %blob, size, "updating a machine to the build on offer");
    forward(
        commander,
        &machine,
        RequestId(format!("{id}/apply")),
        MachineCommand::Update(Command::Apply { blob, size }),
        Delivery::Now,
    )
    .await
}
