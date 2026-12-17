//! What FTLL has put on this Mac, and taking all of it back (O2: Settings › This Mac).
//!
//! [`survey`] lists it: FTLL's folders and their sizes, its keychain items, the login services
//! it installed, the `ftll` command it put on `PATH`, and the port its own FTLL listens on.
//! [`remove`] undoes each, in an order that never leaves a running FTLL without its folder: stop
//! the services, stop the FTLL the app started, take the command back, forget the keychain
//! items, then delete the folders. Only an explicit request includes local projects and keys.
//!
//! Everything reads from a [`Places`], so tests point it at throwaway folders: nothing here
//! looks at the real home, keychain or launchd unless the app asks for [`Places::here`].

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ftll_keychain::Keychain;

use crate::role::{self, Role};

/// Where FTLL keeps things on this Mac.
#[derive(Debug, Clone)]
pub struct Places {
    /// FTLL's folder: `$FTLL_DATA_DIR`, else `~/.ftll`.
    pub root: PathBuf,
    /// The app's preferences folder (`$FTLL_CONFIG_DIR`, else the platform's).
    pub config: Option<PathBuf>,
    /// The home whose launch agents or user units are FTLL's services.
    pub home: PathBuf,
    /// The keychain FTLL's secrets are in.
    pub keychain: Keychain,
    /// The `ftll` binary that uninstalls services and the command shim.
    pub ftll: PathBuf,
    /// The port this Mac's own FTLL listens on, when it is the commander.
    pub port: u16,
}

impl Places {
    /// This Mac's, as the app sees them. `None` without a home folder.
    pub fn here() -> Option<Self> {
        let root = role::root()?;
        let home = PathBuf::from(std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?);
        let port = std::env::var("FTLL_PORT")
            .ok()
            .and_then(|port| port.parse().ok())
            .unwrap_or(crate::DEFAULT_PORT);
        Some(Self {
            keychain: Keychain::open(&root),
            config: crate::device::prefs_path().and_then(|file| file.parent().map(Path::to_path_buf)),
            root,
            home,
            ftll: crate::local::ftll_binary(),
            port,
        })
    }
}

/// Reveal only FTLL's own data folder. Finder receives no path from a remote machine.
#[cfg(target_os = "macos")]
pub fn show_in_finder() -> Result<(), String> {
    let root = role::root().ok_or("FTLL couldn't find its data folder.")?;
    let path = root
        .canonicalize()
        .map_err(|e| format!("Couldn't find FTLL's data folder. {e}"))?;
    let status = Command::new("/usr/bin/open")
        .arg("-R")
        .arg(path)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("Couldn't open Finder. {e}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| "Finder couldn't show FTLL's data folder.".into())
}

#[cfg(not(target_os = "macos"))]
pub fn show_in_finder() -> Result<(), String> {
    Err("Finder is only available on macOS.".into())
}

/// The short description shown on This Mac. Keep only model, processor and OS version.
#[cfg(any(target_os = "macos", test))]
fn description(hardware: &[u8], version: &str) -> String {
    let report = serde_json::from_slice::<serde_json::Value>(hardware).unwrap_or_default();
    let hardware = &report["SPHardwareDataType"][0];
    let field = |key: &str| {
        hardware
            .get(key)?
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let mut parts = Vec::new();
    if let Some(name) = field("machine_name").or_else(|| field("machine_model")) {
        parts.push(name.to_owned());
    }
    if let Some(chip) = field("chip_type").or_else(|| field("cpu_type")) {
        parts.push(chip.to_owned());
    }
    let version = version.trim();
    if !version.is_empty() {
        parts.push(format!("macOS {version}"));
    }
    parts.join(" · ")
}

fn device_description() -> String {
    #[cfg(target_os = "macos")]
    {
        // The model and OS stay the same across surveys in one app session.
        static DEVICE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        DEVICE
            .get_or_init(|| {
                let read = |tool: &str, args: &[&str]| {
                    Command::new(tool)
                        .args(args)
                        .stdin(Stdio::null())
                        .output()
                        .ok()
                        .filter(|output| output.status.success())
                        .map(|output| output.stdout)
                        .unwrap_or_default()
                };
                let hardware = read(
                    "/usr/sbin/system_profiler",
                    &[
                        "SPHardwareDataType",
                        "-detailLevel",
                        "mini",
                        "-timeout",
                        "5",
                        "-json",
                    ],
                );
                let version = read("/usr/bin/sw_vers", &["-productVersion"]);
                description(&hardware, &String::from_utf8_lossy(&version))
            })
            .clone()
    }
    #[cfg(not(target_os = "macos"))]
    String::new()
}

/// A folder FTLL keeps, and how much it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub kind: FolderKind,
    pub path: PathBuf,
    pub bytes: u64,
}

/// Which of FTLL's folders it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderKind {
    /// FTLL's data folder (`~/.ftll`): the commander's projects and threads, the app's pairing.
    Data,
    /// The app's preferences folder.
    Preferences,
}

/// What FTLL has put on this Mac.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Footprint {
    /// Model, processor and macOS version when available. Independent of FTLL's files.
    pub device: String,
    pub role: Option<Role>,
    pub folders: Vec<Folder>,
    /// Keychain items, by account, and where they are ("the macOS Keychain").
    pub keychain: Vec<String>,
    pub keychain_store: &'static str,
    /// FTLL's login service files (launch agents or systemd user units), by label.
    pub services: Vec<(String, PathBuf)>,
    /// The `ftll` command `ftll path install` put on `PATH`.
    pub command: Option<PathBuf>,
    /// The port FTLL listens on here, when it does.
    pub listening: Option<u16>,
}

impl Footprint {
    /// Whether FTLL left nothing on this Mac.
    pub fn is_empty(&self) -> bool {
        self.folders.is_empty()
            && self.keychain.is_empty()
            && self.services.is_empty()
            && self.command.is_none()
            && self.listening.is_none()
    }
}

/// Where a user's login services live on this platform.
fn services_dir(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/LaunchAgents")
    } else {
        home.join(".config/systemd/user")
    }
}

/// The label of an FTLL service file: `dev.ftll.up.plist` is `dev.ftll.up`.
fn service_label(name: &str) -> Option<&str> {
    let label = name
        .strip_suffix(".plist")
        .or_else(|| name.strip_suffix(".service"))?;
    label.starts_with("dev.ftll.").then_some(label)
}

fn size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    std::fs::read_dir(path)
        .map(|entries| entries.flatten().map(|entry| size(&entry.path())).sum())
        .unwrap_or(0)
}

/// The `ftll` command shim, as `ftll path status --json` reports it.
fn command_shim(ftll: &Path) -> Option<PathBuf> {
    let output = Command::new(ftll)
        .args(["path", "status", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    if report.get("installed")?.as_bool()? {
        report.get("shim")?.as_str().map(PathBuf::from)
    } else {
        None
    }
}

/// The pid listening on `port`, when it is an `ftll`.
fn ftll_on(port: u16) -> Option<u32> {
    let output = Command::new("lsof")
        .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-t"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let pid: u32 = String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.trim().parse().ok())?;
    let name = Command::new("ps")
        .args(["-o", "comm=", "-p", &pid.to_string()])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let name = String::from_utf8_lossy(&name.stdout).trim().to_owned();
    (Path::new(&name).file_name()? == "ftll").then_some(pid)
}

/// Lists what FTLL has put on this Mac. Blocking: it reads folders and the keychain and asks
/// `ftll path status` and `lsof`.
pub fn survey(places: &Places) -> Footprint {
    let role = role::read(&places.root).ok().flatten();
    let folders = [
        Some((FolderKind::Data, places.root.clone())),
        places.config.clone().map(|path| (FolderKind::Preferences, path)),
    ]
    .into_iter()
    .flatten()
    .filter(|(_, path)| path.exists())
    .map(|(kind, path)| Folder {
        kind,
        bytes: size(&path),
        path,
    })
    .collect();
    let mut services: Vec<(String, PathBuf)> = std::fs::read_dir(services_dir(&places.home))
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    service_label(&name).map(|label| (label.to_owned(), entry.path()))
                })
                .collect()
        })
        .unwrap_or_default();
    services.sort();
    // A client starts no FTLL, so whatever listens on the port isn't this Mac's.
    let listening = (role != Some(Role::Client))
        .then(|| ftll_on(places.port).map(|_| places.port))
        .flatten();
    Footprint {
        device: device_description(),
        role,
        folders,
        keychain: places.keychain.accounts().unwrap_or_default(),
        keychain_store: places.keychain.store().describe(),
        services,
        command: command_shim(&places.ftll),
        listening,
    }
}

fn run(ftll: &Path, args: &[&str]) -> Result<(), String> {
    let output = Command::new(ftll)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{}: {error}", ftll.display()))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "`ftll {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Stops what runs FTLL here: the login services (uninstalled) and the FTLL listening on the
/// port. Folders, keychain items and the command stay. Blocking.
fn stop(places: &Places, found: &Footprint, done: &mut Vec<String>) -> Result<(), String> {
    for (label, _) in &found.services {
        run(&places.ftll, &["service", "uninstall", "--label", label])?;
        done.push(format!("Removed the login service {label}."));
    }
    if let Some(port) = found.listening
        && let Some(pid) = ftll_on(port)
    {
        let stopped = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .map_err(|error| format!("kill: {error}"))?;
        if !stopped.success() {
            return Err(format!("Could not stop FTLL (pid {pid})."));
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while ftll_on(port) == Some(pid) {
            if std::time::Instant::now() >= deadline {
                return Err(format!("FTLL (pid {pid}) didn't stop within 30 s."));
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        done.push(format!("Stopped FTLL on port {port}."));
    }
    Ok(())
}

/// Changing role (O2): this Mac stops being the commander. Its login services are removed and
/// its FTLL stops; its folder, with the projects and threads, stays, so it can be the commander
/// again or be moved. Then it is a client, with no commander yet. Blocking.
pub fn stop_commander(places: &Places, found: &Footprint) -> Result<Vec<String>, String> {
    let mut done = Vec::new();
    stop(places, found, &mut done)?;
    role::choose(&places.root, Role::Client)
        .map_err(|error| format!("Could not keep the new role: {error}"))?;
    done.push("This Mac is a client now.".into());
    Ok(done)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    App,
    IncludingConstruct,
}

pub fn remove(places: &Places, found: &Footprint, scope: Removal) -> Result<Vec<String>, String> {
    let mut done = Vec::new();
    stop(places, found, &mut done)?;
    if let Some(shim) = &found.command {
        run(&places.ftll, &["path", "uninstall"])?;
        done.push(format!("Removed the ftll command ({}).", shim.display()));
    }
    if scope == Removal::App {
        // A former host can still hold a Construct and its keys. Never infer permission
        // to erase them from the current role, or recursively remove a shared config dir.
        let client = places.root.join("client");
        crate::remote::forget(&client).map_err(|e| format!("Could not clear the local pairing: {e}"))?;
        if let Some(dir) = &places.config {
            remove_file(&dir.join("prefs.json"))?;
        }
        if places.root.join(ftll_link::pairing::COMMANDER_FOLDER).exists() {
            // With no explicit role, the next launch would restart the retained Construct.
            role::choose(&places.root, Role::Client)
                .map_err(|e| format!("Could not reset this Mac's role: {e}"))?;
        } else {
            remove_file(&client.join(role::FILE))?;
        }
        done.push("Removed local pairing details and preferences. Kept local construct data.".into());
        return Ok(done);
    }
    let forgotten = places
        .keychain
        .forget_all()
        .map_err(|error| format!("Could not clear the keychain: {error}"))?;
    if forgotten > 0 {
        done.push(format!(
            "Forgot {forgotten} item{} in {}.",
            if forgotten == 1 { "" } else { "s" },
            found.keychain_store
        ));
    }
    for folder in &found.folders {
        match std::fs::remove_dir_all(&folder.path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("Could not delete {}: {error}", folder.path.display()));
            }
            _ => done.push(format!("Deleted {}.", folder.path.display())),
        }
    }
    Ok(done)
}

fn remove_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("Could not delete {}: {error}", path.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(home: &Path) -> Places {
        let root = home.join(".ftll");
        Places {
            keychain: Keychain::file(&root.join("client")),
            config: Some(home.join("Library/Application Support/FTLL")),
            root,
            home: home.to_path_buf(),
            // No such binary: no command shim to find or take back.
            ftll: home.join("no-ftll"),
            port: 1,
        }
    }

    #[test]
    fn the_device_description_keeps_no_hardware_identifiers() {
        let report = br#"{"SPHardwareDataType":[{"machine_name":"MacBook Pro","chip_type":"Apple M4 Pro","serial_number":"private","platform_UUID":"private"}]}"#;
        assert_eq!(
            description(report, "26.2\n"),
            "MacBook Pro · Apple M4 Pro · macOS 26.2"
        );
        assert_eq!(description(b"unavailable", "26.2"), "macOS 26.2");
        assert!(description(b"{}", "").is_empty());
    }

    /// A client's footprint is its folder and its keychain items; removing it leaves nothing,
    /// and a second survey finds nothing. Other files in the home are untouched.
    #[test]
    fn a_client_is_surveyed_and_removed_without_a_trace() {
        let home = tempfile::tempdir().unwrap();
        let places = places(home.path());
        assert!(survey(&places).is_empty(), "a fresh Mac has nothing of FTLL's");

        role::choose(&places.root, Role::Client).unwrap();
        places.keychain.set("token.client.laptop", "secret").unwrap();
        std::fs::create_dir_all(places.config.as_ref().unwrap()).unwrap();
        std::fs::write(places.config.as_ref().unwrap().join("prefs.json"), "{}").unwrap();
        let agents = home.path().join("Library/LaunchAgents");
        std::fs::create_dir_all(&agents).unwrap();
        std::fs::write(agents.join("com.other.app.plist"), "theirs").unwrap();

        let found = survey(&places);
        assert_eq!(found.role, Some(Role::Client));
        assert_eq!(found.keychain, ["token.client.laptop"]);
        assert_eq!(found.folders.len(), 2);
        assert!(found.folders.iter().all(|folder| folder.bytes > 0));
        assert!(found.services.is_empty(), "another app's agent isn't FTLL's");
        assert_eq!(found.listening, None, "a client listens on nothing");

        let done = remove(&places, &found, Removal::IncludingConstruct).unwrap();
        assert_eq!(done.len(), 3, "{done:?}");
        assert!(survey(&places).is_empty());
        assert!(agents.join("com.other.app.plist").exists());
    }

    /// O2: a commander that becomes a client keeps its folder and keys, and is a client after.
    #[test]
    fn a_commander_becomes_a_client_and_keeps_its_data() {
        let home = tempfile::tempdir().unwrap();
        let places = places(home.path());
        role::keep_service(&places.root, "dev.ftll.up").unwrap();
        std::fs::create_dir_all(places.root.join("commander")).unwrap();
        std::fs::write(places.root.join("commander/commander.sqlite"), "projects").unwrap();
        places.keychain.set("provider.anthropic", "key").unwrap();
        let found = survey(&places);
        assert_eq!(found.role, Some(Role::Commander));
        let done = stop_commander(&places, &found).unwrap();
        assert_eq!(done, ["This Mac is a client now."], "nothing ran here to stop");
        assert_eq!(role::read(&places.root).unwrap(), Some(Role::Client));
        assert_eq!(
            role::service(&places.root).unwrap(),
            None,
            "no service runs it now"
        );
        assert!(
            places.root.join("commander/commander.sqlite").exists(),
            "the data stays"
        );
        assert_eq!(places.keychain.accounts().unwrap(), ["provider.anthropic"]);

        let mut places = places;
        places.config = Some(places.root.clone());
        let prefs = places.root.join("prefs.json");
        std::fs::write(&prefs, "{}").unwrap();
        remove(&places, &survey(&places), Removal::App).unwrap();
        assert!(!prefs.exists());
        assert_eq!(role::read(&places.root).unwrap(), Some(Role::Client));
        assert_eq!(
            std::fs::read(places.root.join("commander/commander.sqlite")).unwrap(),
            b"projects"
        );
        assert_eq!(
            places.keychain.get("provider.anthropic").unwrap().as_deref(),
            Some("key")
        );
    }

    #[test]
    fn only_ftlls_service_files_are_its_services() {
        assert_eq!(service_label("dev.ftll.up.plist"), Some("dev.ftll.up"));
        assert_eq!(
            service_label("dev.ftll.satellite.service"),
            Some("dev.ftll.satellite")
        );
        assert_eq!(service_label("com.apple.thing.plist"), None);
        assert_eq!(service_label("dev.ftll.up.plist.bak"), None);
    }
}
