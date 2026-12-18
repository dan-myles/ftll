//! Auto-updates (U7): `ftll update [--channel stable|nightly] [--check]`, this machine's FTLL from
//! its channel on GitHub Releases (`ftll_release`). Nothing is installed unless the release's
//! signed checksums verify with the key compiled into this build and the asset is the file
//! signed.
//!
//! What gets replaced is what runs: the binary of this machine's FTLL service if one is
//! installed, else this `ftll`. A binary inside `FTLL.app` is replaced with the whole app (the
//! release's app zip), so the app and its `ftll` stay one build. The old binary or app is kept as
//! `.prev`; a service is restarted, and if it doesn't run again within
//! [`ftll_protocol::update::ROLLBACK_SECS`] the old one goes back.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use ftll_release::{Channel, Release, Source, Version, install};

pub const USAGE: &str = "ftll update [--channel stable|nightly] [--check] [--label LABEL | --self]
  Updates this machine's FTLL to the newest release on its channel (default stable) from GitHub
  Releases, after checking the release's signature. --check only says whether there is one.
  With a service installed its binary is updated and the service restarted, rolling back if it
  doesn't run again; otherwise, or with --self, this ftll is. An FTLL.app is replaced whole.
ftll update --from BINARY|CHECKOUT [--label LABEL]
  Puts a local build in place instead (see below).";

pub struct Options {
    pub channel: Channel,
    pub check: bool,
    pub label: Option<String>,
    /// `--self`: this `ftll`, never a service's.
    pub this: bool,
}

pub fn parse(args: Vec<String>) -> Result<Options, String> {
    let mut options = Options {
        channel: Channel::Stable,
        check: false,
        label: None,
        this: false,
    };
    let mut rest = args.into_iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--channel" => {
                let value = rest.next().ok_or("--channel needs stable or nightly")?;
                options.channel =
                    Channel::parse(&value).ok_or(format!("no channel {value}; stable or nightly"))?;
            }
            "--check" => options.check = true,
            "--label" => options.label = Some(rest.next().ok_or("--label needs a label")?),
            "--self" => options.this = true,
            other => return Err(format!("unknown argument {other}\nusage:\n{USAGE}")),
        }
    }
    Ok(options)
}

pub fn run(args: Vec<String>) -> ExitCode {
    let result = parse(args).and_then(|options| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        update(&runtime, &options)
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ftll update: {error}");
            ExitCode::FAILURE
        }
    }
}

/// This build's version.
pub fn current() -> Version {
    Version::parse(ftll_link::build::version()).expect("the workspace version is semver")
}

fn update(runtime: &tokio::runtime::Runtime, options: &Options) -> Result<(), String> {
    let source = Source::github();
    let channel = options.channel.name();
    let current = current();
    let latest = runtime
        .block_on(source.latest(options.channel))
        .map_err(|error| error.to_string())?;
    let Some(latest) = latest else {
        println!("There's no {channel} release yet.");
        return Ok(());
    };
    if latest.version <= current {
        println!(
            "ftll {current} is up to date on {channel} (its newest is {}).",
            latest.tag
        );
        return Ok(());
    }
    println!("ftll {} is out on {channel}; this is {current}.", latest.version);
    if options.check {
        let notes: Vec<&str> = latest.notes.lines().take(24).collect();
        if !notes.is_empty() {
            println!("\n{}", notes.join("\n"));
        }
        return Ok(());
    }
    let target = if options.this {
        Target::this()?
    } else {
        Target::find(options.label.as_deref())?
    };
    install(runtime, &source, &latest, &target)?;
    Ok(())
}

/// What an update replaces.
pub struct Target {
    /// The binary that runs.
    pub binary: PathBuf,
    /// The service that runs it, if one does.
    pub label: Option<String>,
}

impl Target {
    /// This `ftll`.
    pub fn this() -> Result<Self, String> {
        let binary = std::env::current_exe()
            .and_then(|exe| exe.canonicalize())
            .map_err(|error| error.to_string())?;
        Ok(Self { binary, label: None })
    }

    /// The service's binary when exactly one FTLL service is installed (or `label`'s), else this
    /// `ftll`.
    pub fn find(label: Option<&str>) -> Result<Self, String> {
        let label = match label {
            Some(label) => Some(label.to_owned()),
            None => {
                let installed: Vec<String> = crate::service::installed_labels()?
                    .into_iter()
                    .filter(|label| crate::service::status(label).is_ok_and(|status| status.installed))
                    .collect();
                match installed.as_slice() {
                    [] => None,
                    [one] => Some(one.clone()),
                    many => {
                        return Err(format!(
                            "several FTLL services are installed ({}): pick one with --label",
                            many.join(", ")
                        ));
                    }
                }
            }
        };
        let binary = match &label {
            Some(label) => crate::service::status(label)?
                .spec
                .as_ref()
                .and_then(|spec| spec.binary())
                .map(Path::to_owned)
                .ok_or_else(|| format!("can't read which binary {label} runs"))?,
            None => return Self::this(),
        };
        Ok(Self { binary, label })
    }
}

/// A folder beside `path`, so what's staged there renames into place on the same volume.
pub fn stage_beside(path: &Path) -> Result<PathBuf, String> {
    let parent = path.parent().ok_or("the binary has no folder")?;
    let stage = parent.join(format!(".ftll-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|error| format!("{}: {error}", stage.display()))?;
    Ok(stage)
}

/// Downloads, verifies and puts `release` in place of `target`, then restarts its service.
pub fn install(
    runtime: &tokio::runtime::Runtime,
    source: &Source,
    release: &Release,
    target: &Target,
) -> Result<(), String> {
    let replaced = install::Target::of(&target.binary);
    let stage = stage_beside(replaced.path())?;
    let result = (|| {
        let new = runtime
            .block_on(install::stage(source, release, &replaced, &stage))
            .map_err(|error| error.to_string())?;
        let swap = install::Swap::put(&replaced, &new).map_err(|error| error.to_string())?;
        println!("Installed ftll {} at {}.", release.version, swap.at().display());
        let Some(label) = &target.label else {
            return Ok(());
        };
        restart_or_undo(label, &swap, &release.version)
    })();
    let _ = std::fs::remove_dir_all(&stage);
    result
}

/// Restarts service `label` on the build `swap` put in place, and puts the old one back if it
/// doesn't run again.
pub fn restart_or_undo(label: &str, swap: &install::Swap, version: &Version) -> Result<(), String> {
    println!("Restarting {label}…");
    let patience = Duration::from_secs(ftll_protocol::update::ROLLBACK_SECS);
    if crate::service::restart_until_ready(label, patience)? {
        println!("{label} runs ftll {version}.");
        return Ok(());
    }
    swap.undo()
        .map_err(|error| format!("putting the old build back: {error}"))?;
    let back = crate::service::restart_until_ready(label, patience)?;
    Err(format!(
        "the new build didn't run, so the old one is back{}",
        if back {
            ""
        } else {
            ", but it isn't running either; see `ftll service logs`"
        }
    ))
}

// The commander's own updates

/// Under the commander's data folder: written with the pid once the commander listens, so a
/// watchdog knows a new build came back.
pub const READY: &str = "update-ready";

/// Marks the commander in `dir` as listening.
pub fn ready(dir: &Path) {
    if let Err(error) = std::fs::write(dir.join(READY), std::process::id().to_string()) {
        tracing::warn!(%error, "writing the update-ready mark");
    }
}

/// How `ftll up` and `ftll commander` put a release in place of themselves.
pub struct CommanderApply {
    pub home: Option<ftll_satellite::update::Home>,
    /// The commander's data folder: its lock and ready mark.
    pub dir: PathBuf,
}

impl CommanderApply {
    fn exe() -> Result<PathBuf, String> {
        std::env::current_exe()
            .and_then(|exe| exe.canonicalize())
            .map_err(|error| error.to_string())
    }

    // D3
    /// Holds the home satellite's agent server for the new build. Blocking: `apply`
    /// runs off the async workers, inside the runtime.
    fn hold(&self) {
        let Some(home) = self.home.as_ref().and_then(|home| home.get()) else {
            return;
        };
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.block_on(home.hold());
        }
    }

    /// The FTLL service that runs this binary, if one does.
    fn service(exe: &Path) -> Option<String> {
        crate::service::installed_labels()
            .ok()?
            .into_iter()
            .find(|label| {
                crate::service::status(label).is_ok_and(|status| {
                    status.installed
                        && status
                            .spec
                            .as_ref()
                            .and_then(|spec| spec.binary())
                            .and_then(|binary| binary.canonicalize().ok())
                            .is_some_and(|binary| binary == exe)
                })
            })
    }
}

impl ftll_commander::release::Apply for CommanderApply {
    fn admit(&self) -> ftll_commander::release::Admission<'_> {
        Box::pin(async {
            let Some(home) = &self.home else {
                return Ok(Box::new(()) as Box<dyn Send>);
            };
            let gate = home.get().ok_or((0u32, 0u32))?;
            Ok(Box::new(gate.try_idle().await?) as Box<dyn Send>)
        })
    }

    fn target(&self) -> Result<install::Target, String> {
        let exe = Self::exe()?;
        if exe.components().any(|part| part.as_os_str() == "target") {
            return Err(format!(
                "this construct runs a build from a checkout ({}); update it with `ftll update --from`",
                exe.display()
            ));
        }
        let target = install::Target::of(&exe);
        target.asset()?;
        Ok(target)
    }

    fn apply(&self, new: &Path, version: &Version) -> Result<(), String> {
        let exe = Self::exe()?;
        let target = self.target()?;
        if let Some(label) = Self::service(&exe) {
            // The service manager stops this process on restart, so the restart and any rollback
            // run from a helper outside it.
            self.hold();
            return spawn_helper(&self.dir, &label, new, version);
        }
        // No service file protects this restart. Pass the locked descriptor as the
        // watchdog's unused stdin so there is no gap when this process exits.
        let handover =
            std::fs::File::create(self.dir.join(install::HANDOVER)).map_err(|error| error.to_string())?;
        handover
            .try_lock()
            .map_err(|error| format!("reserving the update: {error}"))?;
        let swap = install::Swap::put(&target, new).map_err(|error| error.to_string())?;
        let started = (|| {
            let log = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.dir.join(ftll_satellite::update::LOG))?;
            let mut watch = std::process::Command::new(ftll_satellite::update::watchdog_of(&exe));
            watch
                .arg("update-watch")
                .arg("--exe")
                .arg(&exe)
                .arg("--pid")
                .arg(std::process::id().to_string())
                .arg("--ready")
                .arg(self.dir.join(READY))
                .arg("--lock")
                .arg(self.dir.join(ftll_commander::config::LOCK))
                .arg("--")
                .args(std::env::args_os().skip(1))
                .stdin(handover)
                .stdout(log.try_clone()?)
                .stderr(log);
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                watch.process_group(0);
            }
            watch.spawn().map(|_| ())
        })();
        if let Err(error) = started {
            let _ = swap.undo();
            return Err(format!("starting the update's watchdog: {error}"));
        }
        let _ = std::fs::remove_file(self.dir.join(READY));
        self.hold();
        tracing::info!(%version, "updated; the watchdog starts the new build");
        std::process::exit(0);
    }
}

/// Starts `ftll update apply-staged` from a copy of this build, outside this process's service, to
/// put `new` in place, restart service `label` and roll back if it doesn't run.
fn spawn_helper(dir: &Path, label: &str, new: &Path, version: &Version) -> Result<(), String> {
    let helper = dir.join(ftll_commander::release::FOLDER).join("ftll-updater");
    std::fs::copy(CommanderApply::exe()?, &helper)
        .map_err(|error| format!("{}: {error}", helper.display()))?;
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(ftll_satellite::update::LOG))
        .map_err(|error| error.to_string())?;
    let args = |command: &mut std::process::Command| {
        command
            .arg("update")
            .arg("apply-staged")
            .arg("--label")
            .arg(label)
            .arg("--new")
            .arg(new)
            .arg("--version")
            .arg(version.to_string());
    };
    // systemd stops every process in a unit's cgroup with it: the helper gets a unit of its own.
    let systemd = cfg!(target_os = "linux") && which("systemd-run");
    let mut command = if systemd {
        let mut command = std::process::Command::new("systemd-run");
        command
            .args(["--user", "--collect", "--quiet", "--unit"])
            .arg(format!("ftll-update-{}", std::process::id()))
            .arg(&helper);
        command
    } else {
        std::process::Command::new(&helper)
    };
    args(&mut command);
    command
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone().map_err(|error| error.to_string())?)
        .stderr(log);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // launchd stops the job's process group with it: the helper leads its own.
        command.process_group(0);
    }
    command
        .spawn()
        .map_err(|error| format!("starting the updater: {error}"))?;
    tracing::info!(%version, %label, "the updater puts the release in place and restarts the service");
    Ok(())
}

fn which(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// `ftll update apply-staged --label L --new PATH --version V`: the commander's helper.
pub fn apply_staged(args: Vec<String>) -> ExitCode {
    let (mut label, mut new, mut version) = (None, None, None);
    let mut rest = args.into_iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--label" => label = rest.next(),
            "--new" => new = rest.next().map(PathBuf::from),
            "--version" => version = rest.next().and_then(|v| Version::parse(&v).ok()),
            _ => {}
        }
    }
    let (Some(label), Some(new), Some(version)) = (label, new, version) else {
        eprintln!("usage: ftll update apply-staged --label LABEL --new PATH --version VERSION");
        return ExitCode::from(2);
    };
    let result = (|| {
        let target = Target::find(Some(&label))?;
        let replaced = install::Target::of(&target.binary);
        let swap = install::Swap::put(&replaced, &new).map_err(|error| error.to_string())?;
        restart_or_undo(&label, &swap, &version)
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ftll update apply-staged: {error}");
            ExitCode::FAILURE
        }
    }
}
