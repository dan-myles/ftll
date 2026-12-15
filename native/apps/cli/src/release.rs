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
use std::process::{Command, ExitCode};
use std::time::Duration;

use ftll_release::{Channel, Release, Source, Version};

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

    /// The app bundle the binary is in, if it is in one.
    pub fn bundle(&self) -> Option<PathBuf> {
        self.binary
            .ancestors()
            .find(|dir| dir.extension().is_some_and(|ext| ext == "app"))
            .map(Path::to_owned)
    }
}

/// A folder beside `path`, so what's staged there renames into place on the same volume.
fn stage_beside(path: &Path) -> Result<PathBuf, String> {
    let parent = path.parent().ok_or("the binary has no folder")?;
    let stage = parent.join(format!(".ftll-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|error| format!("{}: {error}", stage.display()))?;
    Ok(stage)
}

/// Checks that `binary` runs here and is FTLL `version`.
fn says_version(binary: &Path, version: &Version) -> Result<(), String> {
    let output = Command::new(binary)
        .arg("--version")
        .output()
        .map_err(|error| format!("the new build doesn't run here: {error}"))?;
    let said = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !output.status.success() || said != format!("ftll {version}") {
        return Err(format!("the new build says {said:?}, not ftll {version}"));
    }
    Ok(())
}

/// Downloads, verifies and puts `release` in place of `target`, then restarts its service.
pub fn install(
    runtime: &tokio::runtime::Runtime,
    source: &Source,
    release: &Release,
    target: &Target,
) -> Result<(), String> {
    let bundle = target.bundle();
    let replaced = bundle.clone().unwrap_or_else(|| target.binary.clone());
    let stage = stage_beside(&replaced)?;
    let result = (|| {
        let swap = match &bundle {
            Some(bundle) => {
                let zip = runtime
                    .block_on(source.fetch(release, ftll_release::APP_ASSET, &stage))
                    .map_err(|error| error.to_string())?;
                let app =
                    ftll_release::unpack_app(&zip, &stage.join("app")).map_err(|error| error.to_string())?;
                says_version(&app.join("Contents/MacOS/ftll"), &release.version)?;
                Swap::bundle(bundle, &app)?
            }
            None => {
                let asset =
                    ftll_release::binary_asset().ok_or("there's no release build for this machine")?;
                let archive = runtime
                    .block_on(source.fetch(release, &asset, &stage))
                    .map_err(|error| error.to_string())?;
                let binary = stage.join("ftll");
                ftll_release::unpack_binary(&archive, &binary).map_err(|error| error.to_string())?;
                says_version(&binary, &release.version)?;
                Swap::binary(&target.binary, &binary)?
            }
        };
        println!("Installed ftll {} at {}.", release.version, swap.at.display());
        let Some(label) = &target.label else {
            return Ok(());
        };
        println!("Restarting {label}…");
        let patience = Duration::from_secs(ftll_protocol::update::ROLLBACK_SECS);
        if crate::service::restart(label, patience)? {
            println!("{label} runs ftll {}.", release.version);
            return Ok(());
        }
        swap.undo()?;
        let back = crate::service::restart(label, patience)?;
        Err(format!(
            "the new build didn't run, so the old one is back{}",
            if back {
                ""
            } else {
                ", but it isn't running either; see `ftll service logs`"
            }
        ))
    })();
    let _ = std::fs::remove_dir_all(&stage);
    result
}

/// A new build put in place of an old one, which is kept as `.prev` until the next update.
pub struct Swap {
    at: PathBuf,
    prev: PathBuf,
}

fn prev_of(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".prev");
    path.with_file_name(name)
}

impl Swap {
    fn binary(at: &Path, new: &Path) -> Result<Self, String> {
        let digest = ftll_link::build::file_digest(new).map_err(|error| error.to_string())?;
        ftll_satellite::update::install_at(at, new, &digest)
            .map_err(|error| format!("putting it in place of {}: {error}", at.display()))?;
        Ok(Self {
            at: at.to_owned(),
            prev: ftll_satellite::update::prev_of(at),
        })
    }

    /// Renames the running app aside and the new one into its place: the app is never missing.
    fn bundle(at: &Path, new: &Path) -> Result<Self, String> {
        let prev = prev_of(at);
        let _ = std::fs::remove_dir_all(&prev);
        std::fs::rename(at, &prev).map_err(|error| format!("keeping the old app: {error}"))?;
        if let Err(error) = std::fs::rename(new, at) {
            let _ = std::fs::rename(&prev, at);
            return Err(format!("putting the new app in place: {error}"));
        }
        Ok(Self {
            at: at.to_owned(),
            prev,
        })
    }

    /// Puts the old build back.
    fn undo(&self) -> Result<(), String> {
        if self.at.is_dir() {
            let _ = std::fs::remove_dir_all(&self.at);
        }
        std::fs::rename(&self.prev, &self.at).map_err(|error| format!("putting the old build back: {error}"))
    }
}
