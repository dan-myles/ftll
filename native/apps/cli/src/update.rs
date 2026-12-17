//! Self-update (U6): `ftll update-watch`, the watchdog a satellite hands over to once its new build
//! is in place. It waits for the old process to end, starts the new build with the same arguments,
//! and waits for it to register with its commander (the build writes the ready mark when it does).
//! If it doesn't within the rollback time (`FTLL_UPDATE_ROLLBACK_SECS`, else
//! [`ftll_protocol::update::ROLLBACK_SECS`]), it stops the new build, puts the old binary back
//! from `<binary>.prev`, and starts that.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

/// How often the watchdog looks.
const TICK: Duration = Duration::from_millis(100);
/// How long the old process gets to end before the watchdog ends it.
const GRACE: Duration = Duration::from_secs(30);

/// Whether the old build still holds its data folder's lock.
fn held(lock: &Path) -> bool {
    match std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock)
    {
        Ok(file) => file.try_lock().is_err(),
        Err(_) => false,
    }
}

fn stop(pid: u32) {
    let _ = Command::new("kill").args(["-TERM", &pid.to_string()]).status();
}

fn start(exe: &Path, args: &[String]) -> std::io::Result<Child> {
    let mut command = Command::new(exe);
    // A listener the old build took on stdin went with it: this build binds its port itself.
    command
        .args(args)
        .stdin(Stdio::null())
        .env_remove(ftll_link::transport::tcp::LISTEN_ON_STDIN);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn()
}

/// Waits up to `limit` for the ready mark, or for `child` to end. True when the build came back.
fn came_back(ready: &Path, child: &mut Child, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        // A stale mark, or a different process registering in the same
        // folder, cannot certify the child the watchdog just started.
        if std::fs::read_to_string(ready)
            .ok()
            .and_then(|pid| pid.trim().parse::<u32>().ok())
            == Some(child.id())
        {
            return true;
        }
        if let Ok(Some(status)) = child.try_wait() {
            eprintln!("update-watch: the new build ended with {status} before it registered");
            return false;
        }
        std::thread::sleep(TICK);
    }
    false
}

#[cfg(all(test, unix))]
#[test]
fn another_process_registering_cannot_prevent_rollback() {
    let root = tempfile::tempdir().unwrap();
    let ready = root.path().join("update-ready");
    std::fs::write(&ready, std::process::id().to_string()).unwrap();
    let mut child = Command::new("true").spawn().unwrap();
    assert!(!came_back(&ready, &mut child, Duration::from_secs(60)));
    child.wait().unwrap();
}

pub fn watch(args: Vec<String>) -> ExitCode {
    let (mut pid, mut ready, mut lock, mut exe) = (None, None, None, None);
    let mut rest = args.into_iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--pid" => pid = rest.next().and_then(|p| p.parse::<u32>().ok()),
            "--ready" => ready = rest.next().map(PathBuf::from),
            "--lock" => lock = rest.next().map(PathBuf::from),
            "--exe" => exe = rest.next().map(PathBuf::from),
            "--" => break,
            other => {
                eprintln!("update-watch: unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }
    let program: Vec<String> = rest.collect();
    let (Some(pid), Some(ready), Some(lock), Some(exe)) = (pid, ready, lock, exe) else {
        eprintln!("usage: ftll update-watch --exe PATH --pid PID --ready PATH --lock PATH -- ARGS...");
        return ExitCode::from(2);
    };
    let limit = std::env::var("FTLL_UPDATE_ROLLBACK_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(ftll_protocol::update::ROLLBACK_SECS);
    // The old build first lets go of its data folder (its lock goes as it exits).
    let deadline = Instant::now() + GRACE;
    let mut stopped = false;
    while held(&lock) {
        if !stopped && Instant::now() >= deadline {
            stop(pid);
            stopped = true;
        }
        std::thread::sleep(TICK);
    }
    let _ = std::fs::remove_file(&ready);
    eprintln!("update-watch: starting the new build");
    let mut child = match start(&exe, &program) {
        Ok(child) => child,
        Err(error) => {
            eprintln!("update-watch: the new build didn't start: {error}");
            return rollback(&exe, &program, &ready);
        }
    };
    if came_back(&ready, &mut child, Duration::from_secs(limit)) {
        eprintln!("update-watch: the new build registered");
        return ExitCode::SUCCESS;
    }
    eprintln!("update-watch: the new build didn't come back within {limit} s; rolling back");
    let _ = child.kill();
    let _ = child.wait();
    rollback(&exe, &program, &ready)
}

/// Puts the old binary (or, after an auto-update, the old app) back and starts it.
fn rollback(exe: &Path, program: &[String], ready: &Path) -> ExitCode {
    let prev = ftll_satellite::update::prev_of(exe);
    let back = if prev.exists() {
        std::fs::rename(&prev, exe).map_err(|error| error.to_string())
    } else {
        // Auto-updates (U7): the whole app was replaced.
        let target = ftll_release::install::Target::of(exe);
        ftll_release::install::undo(target.path()).map_err(|error| error.to_string())
    };
    if let Err(error) = back {
        eprintln!(
            "update-watch: couldn't put the old build back from {}: {error}",
            prev.display()
        );
        return ExitCode::FAILURE;
    }
    let _ = std::fs::remove_file(ready);
    match start(exe, program) {
        Ok(_) => {
            eprintln!("update-watch: rolled back to the old build");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("update-watch: the old build didn't start: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `ftll update`'s usage.
pub const USAGE: &str = "ftll update --from BINARY|CHECKOUT [--label LABEL]
  Puts another build in place of the one this machine's service runs (the construct's, on the
  construct), keeping the old one as <binary>.prev, and restarts the service. A checkout is built
  first (cargo build --release -p ftll-cli). If the service doesn't run again within a minute,
  the old build goes back. The construct then offers its new build to its machines.";

/// `ftll update --from SRC`: the commander's own update, from a binary or a checkout.
pub fn from(args: Vec<String>) -> ExitCode {
    match update_from(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ftll update: {error}");
            ExitCode::FAILURE
        }
    }
}

fn update_from(args: Vec<String>) -> Result<(), String> {
    let (mut source, mut label) = (None, None);
    let mut rest = args.into_iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--from" => source = rest.next().map(PathBuf::from),
            "--label" => label = rest.next(),
            "help" | "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => return Err(format!("unknown argument {other}\nusage:\n{USAGE}")),
        }
    }
    let source = source.ok_or_else(|| format!("which build? --from BINARY|CHECKOUT\nusage:\n{USAGE}"))?;
    let label = match label {
        Some(label) => label,
        None => match crate::service::installed_labels()?.as_slice() {
            [one] => one.clone(),
            [] => {
                return Err(
                    "no FTLL service is installed here: install one with `ftll service install`".into(),
                );
            }
            many => {
                return Err(format!(
                    "several FTLL services are installed ({}): pick one with --label",
                    many.join(", ")
                ));
            }
        },
    };
    let status = crate::service::status(&label)?;
    let target = status
        .spec
        .as_ref()
        .and_then(|spec| spec.binary())
        .map(Path::to_owned)
        .ok_or_else(|| format!("can't read which binary {label} runs"))?;
    let binary = if source.is_dir() {
        build_checkout(&source)?
    } else {
        source
    };
    let says = Command::new(&binary)
        .arg("--version")
        .output()
        .map_err(|error| format!("{} doesn't run: {error}", binary.display()))?;
    let version = String::from_utf8_lossy(&says.stdout).trim().to_owned();
    if !says.status.success() || !version.starts_with("ftll ") {
        return Err(format!(
            "{} isn't an ftll build (it says {version:?})",
            binary.display()
        ));
    }
    let digest = ftll_link::build::file_digest(&binary).map_err(|error| error.to_string())?;
    if ftll_link::build::file_digest(&target).ok().as_deref() == Some(digest.as_str()) {
        println!("{label} already runs this build ({}).", &digest[..12]);
        return Ok(());
    }
    ftll_satellite::update::install_at(&target, &binary, &digest)
        .map_err(|error| format!("putting it in place of {}: {error}", target.display()))?;
    println!(
        "Installed build {} as {}; restarting {label}.",
        &digest[..12],
        target.display()
    );
    let patience = Duration::from_secs(ftll_protocol::update::ROLLBACK_SECS);
    if crate::service::restart_until_ready(&label, patience)? {
        println!("{label} runs build {}.", &digest[..12]);
        return Ok(());
    }
    let prev = ftll_satellite::update::prev_of(&target);
    std::fs::rename(&prev, &target).map_err(|error| format!("putting the old build back: {error}"))?;
    let back = crate::service::restart_until_ready(&label, patience)?;
    Err(format!(
        "the new build didn't start, so the old one is back{}",
        if back {
            ""
        } else {
            ", but it isn't running either; see `ftll service logs`"
        }
    ))
}

/// Builds `ftll` in a checkout and returns the build.
fn build_checkout(checkout: &Path) -> Result<PathBuf, String> {
    if !checkout.join("Cargo.toml").is_file() {
        return Err(format!(
            "{} is neither a binary nor a checkout",
            checkout.display()
        ));
    }
    println!("Building ftll in {}…", checkout.display());
    let built = Command::new("cargo")
        .args(["build", "--release", "-p", "ftll-cli"])
        .current_dir(checkout)
        .status()
        .map_err(|error| format!("cargo: {error}"))?;
    if !built.success() {
        return Err("the build failed".into());
    }
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| checkout.join("target"));
    let binary = target.join("release").join("ftll");
    binary
        .is_file()
        .then_some(binary)
        .ok_or_else(|| "the build left no target/release/ftll".into())
}
