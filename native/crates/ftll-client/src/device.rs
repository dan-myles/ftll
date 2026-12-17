//! The app's own machine, off the UI thread: files the user picks or drops into the composer, read
//! so their bytes can travel to a daemon anywhere, and the app's preferences file.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use ftll_protocol::composer::MAX_ATTACHMENT_BYTES;

/// A file or folder from this machine, ready to attach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalFile {
    File {
        name: String,
        mime: String,
        data: bytes::Bytes,
    },
    /// Sent by path; only meaningful to a daemon on this machine.
    Folder { path: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceEvent {
    // Session import (N1)
    SessionFile {
        request: ftll_protocol::RequestId,
        result: Result<crate::session_file::Conversation, String>,
    },
    /// The answer to [`Device::read`] for `request`.
    Read {
        request: u64,
        path: PathBuf,
        result: Result<LocalFile, String>,
    },
    /// The preferences file's contents, once at start; `None` when there is none yet.
    PrefsLoaded(Option<String>),
    // Organize (N1)
    /// What [`Device::install_cli`] did, in a sentence: where the command went, or why not.
    Cli(Result<String, String>),
    // Self-update (U6)
    /// The build of the `ftll` in the app's bundle, once at start; `None` outside a bundle.
    BundledBuild(Option<String>),
    /// The answer to [`Device::install_app`]: the new app is opening, so this one quits.
    AppInstalled(Result<(), String>),
    AppPrepared {
        version: String,
        result: Result<(), String>,
    },
}

/// The room left for attachment bytes in one draft, shared by every read on its way for it, so
/// reads running together can't fill more than it has. Each read claims what it read.
#[derive(Debug, Clone)]
pub struct Budget(Arc<AtomicUsize>);

impl Budget {
    pub fn new(bytes: usize) -> Self {
        Self(Arc::new(AtomicUsize::new(bytes)))
    }

    pub fn left(&self) -> usize {
        self.0.load(Ordering::Acquire)
    }

    /// Takes `bytes` if there's room for them.
    pub fn claim(&self, bytes: usize) -> bool {
        self.0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |left| {
                left.checked_sub(bytes)
            })
            .is_ok()
    }

    /// Gives back `bytes` claimed earlier, as when an attachment is removed.
    pub fn release(&self, bytes: usize) {
        self.0.fetch_add(bytes, Ordering::AcqRel);
    }
}

/// What the UI asks of its own machine. [`LocalDevice`] is the real one; tests record calls.
pub trait Device: Send + Sync {
    // Session import (N1)
    fn session_file(&self, _request: ftll_protocol::RequestId, _path: PathBuf) -> Result<(), String> {
        Err("This device can't read session files.".into())
    }
    /// Read `path` into the draft's `budget`; the answer arrives as [`DeviceEvent::Read`] with
    /// `request`.
    fn read(&self, request: u64, path: PathBuf, budget: Budget);
    /// Replace the preferences file with `json`.
    fn save_prefs(&self, json: String);
    // Organize (N1)
    /// Install the `ftll` command for this device's terminals (`ftll path install`); the
    /// outcome arrives as [`DeviceEvent::Cli`].
    fn install_cli(&self);
    /// Stage a signed app for the user to restart later.
    fn prepare_release(&self, _version: String) -> Result<(), String> {
        Err("This device can't download app updates.".into())
    }
    /// A newer Construct refused the link. Fetch its signed app without that link.
    fn install_release(&self, _version: String) -> Result<(), String> {
        Err("This device can't install app updates.".into())
    }
    // Self-update (U6)
    /// Put the app bundle zipped in `zip` (its `ftll` build `build`) in place of this one and
    /// open it; the answer arrives as [`DeviceEvent::AppInstalled`].
    fn install_app(&self, zip: Vec<u8>, build: String) {
        let _ = (zip, build);
    }
}

enum Op {
    SessionFile(ftll_protocol::RequestId, PathBuf),
    Read(u64, PathBuf, Budget),
    Save(String),
    // Organize (N1)
    InstallCli,
    // Self-update (U6)
    InstallApp(Vec<u8>, String),
    // Offline upgrades (U7)
    ReleaseInstalled(Result<(), String>),
    Prepared(String, Result<(), String>),
}

/// A worker thread that does the reading and writing. Dropping every handle stops it.
pub struct LocalDevice {
    ops: mpsc::Sender<Op>,
    downloads: crate::app_update::Downloads,
}

/// Where the app keeps its preferences: `FTLL_CONFIG_DIR`, else the platform's config folder.
pub fn prefs_path() -> Option<PathBuf> {
    let dir = match std::env::var_os("FTLL_CONFIG_DIR") {
        Some(dir) => PathBuf::from(dir),
        None if cfg!(target_os = "macos") => {
            PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support/FTLL")
        }
        None if cfg!(windows) => PathBuf::from(std::env::var_os("APPDATA")?).join("FTLL"),
        None => match std::env::var_os("XDG_CONFIG_HOME") {
            Some(config) => PathBuf::from(config).join("ftll"),
            None => PathBuf::from(std::env::var_os("HOME")?).join(".config/ftll"),
        },
    };
    Some(dir.join("prefs.json"))
}

/// The MIME type for a file, by its name's extension; text when the bytes are UTF-8.
pub fn mime_for(name: &str, data: &[u8]) -> String {
    ftll_protocol::composer::mime_for(name, data).to_owned()
}

/// Reads `path` as an attachment: no more than [`MAX_ATTACHMENT_BYTES`], nor more than is left in
/// the draft's `budget`, which it claims.
pub fn read_local(path: &Path, budget: &Budget) -> Result<LocalFile, String> {
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    let file = std::fs::File::open(path).map_err(failed)?;
    if file.metadata().map_err(failed)?.is_dir() {
        return Ok(LocalFile::Folder {
            path: path.to_string_lossy().into_owned(),
        });
    }
    // Opened once and read no further than one byte past the limit, so a file that grows after
    // a size check can't be read whole.
    let limit = MAX_ATTACHMENT_BYTES.min(budget.left());
    let mut data = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(failed)?;
    if data.len() > MAX_ATTACHMENT_BYTES {
        return Err(format!(
            "{} is over {} MB; attachments can be at most that",
            path.display(),
            MAX_ATTACHMENT_BYTES / (1024 * 1024)
        ));
    }
    if data.len() > limit || !budget.claim(data.len()) {
        return Err(format!(
            "{} doesn't fit: the message has room for {} more",
            path.display(),
            size(budget.left())
        ));
    }
    let name = path
        .file_name()
        .map_or_else(|| "file".to_owned(), |n| n.to_string_lossy().into_owned());
    let mime = mime_for(&name, &data);
    Ok(LocalFile::File {
        name,
        mime,
        data: data.into(),
    })
}

/// A byte count for people: `512 bytes`, `3.4 MB`.
fn size(bytes: usize) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f64 / MB),
    }
}

/// Writes through a temporary file and a rename, so a crash leaves the old file or the new.
fn save(path: &Path, json: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, json)?;
    std::fs::rename(temporary, path)
}

impl LocalDevice {
    /// Starts the worker. It reports the preferences in `prefs` first, then answers reads.
    pub fn start(
        prefs: Option<PathBuf>,
        on_event: impl Fn(DeviceEvent) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (ops, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("ftll-device".into())
            .spawn(move || {
                let loaded = prefs.as_deref().and_then(|p| std::fs::read_to_string(p).ok());
                on_event(DeviceEvent::PrefsLoaded(loaded));
                // Self-update (U6)
                on_event(DeviceEvent::BundledBuild(crate::app_update::bundled_build()));
                for op in rx {
                    match op {
                        Op::SessionFile(request, path) => {
                            on_event(DeviceEvent::SessionFile {
                                request,
                                result: crate::session_file::read(&path),
                            });
                        }
                        Op::Read(request, path, budget) => {
                            let result = read_local(&path, &budget);
                            on_event(DeviceEvent::Read {
                                request,
                                path,
                                result,
                            });
                        }
                        Op::Prepared(version, result) => {
                            on_event(DeviceEvent::AppPrepared { version, result })
                        }
                        Op::ReleaseInstalled(result) => on_event(DeviceEvent::AppInstalled(result)),
                        Op::InstallApp(zip, build) => {
                            on_event(DeviceEvent::AppInstalled(crate::app_update::install(
                                &zip, &build,
                            )));
                        }
                        Op::Save(json) => {
                            if let Some(path) = &prefs
                                && let Err(error) = save(path, &json)
                            {
                                tracing::warn!(%error, path = %path.display(), "could not save preferences");
                            }
                        }
                        // Organize (N1)
                        Op::InstallCli => {
                            on_event(DeviceEvent::Cli(install_cli(&crate::local::ftll_binary())))
                        }
                    }
                }
            })?;
        Ok(Self {
            ops,
            downloads: crate::app_update::downloads(),
        })
    }
}

impl Device for LocalDevice {
    fn session_file(&self, request: ftll_protocol::RequestId, path: PathBuf) -> Result<(), String> {
        self.ops
            .send(Op::SessionFile(request, path))
            .map_err(|_| "The file reader stopped.".into())
    }

    fn read(&self, request: u64, path: PathBuf, budget: Budget) {
        let _ = self.ops.send(Op::Read(request, path, budget));
    }

    fn save_prefs(&self, json: String) {
        let _ = self.ops.send(Op::Save(json));
    }

    fn install_app(&self, zip: Vec<u8>, build: String) {
        let _ = self.ops.send(Op::InstallApp(zip, build));
    }

    fn prepare_release(&self, version: String) -> Result<(), String> {
        let ops = self.ops.clone();
        let downloads = self.downloads.clone();
        std::thread::Builder::new()
            .name("ftll-app-download".into())
            .spawn(move || {
                let result = crate::app_update::prepare(&downloads, &version);
                let _ = ops.send(Op::Prepared(version, result));
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn install_release(&self, version: String) -> Result<(), String> {
        // A slow download must not hold up preference saves or attachment reads.
        let ops = self.ops.clone();
        std::thread::Builder::new()
            .name("ftll-app-release".into())
            .spawn(move || {
                let result = crate::app_update::install_release(&version);
                let _ = ops.send(Op::ReleaseInstalled(result));
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn install_cli(&self) {
        let _ = self.ops.send(Op::InstallCli);
    }
}

// Organize (N1)
/// How long `ftll path install` may take: it asks the login shell for its `PATH`.
const CLI_PATIENCE: std::time::Duration = std::time::Duration::from_secs(20);

/// Runs `binary path install --json` and says what it did, in a sentence. Blocking: the device
/// worker runs it.
pub fn install_cli(binary: &Path) -> Result<String, String> {
    let mut child = std::process::Command::new(binary)
        .args(["path", "install", "--json"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| format!("Couldn't run {}: {error}", binary.display()))?;
    let deadline = std::time::Instant::now() + CLI_PATIENCE;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Installing the ftll command took too long.".into());
            }
        }
    }
    let mut out = String::new();
    if let Some(stdout) = child.stdout.take() {
        let _ = stdout.take(64 * 1024).read_to_string(&mut out);
    }
    cli_said(&out)
}

/// What `ftll path install --json` printed, in a sentence.
fn cli_said(out: &str) -> Result<String, String> {
    let said: serde_json::Value = serde_json::from_str(out.trim())
        .map_err(|_| "The ftll command didn't say what it did.".to_owned())?;
    if let Some(error) = said.get("error").and_then(|e| e.as_str()) {
        let mut error = error.to_owned();
        if let Some(first) = error.get(..1) {
            error.replace_range(..1, &first.to_uppercase());
        }
        return Err(format!("Couldn't install the ftll command: {error}."));
    }
    let shim = said.get("shim").and_then(|s| s.as_str()).unwrap_or("ftll");
    let mut sentence = format!("Installed the ftll command at {shim}.");
    if let Some(next) = said.get("next").and_then(|n| n.as_str()) {
        sentence.push(' ');
        sentence.push_str(next);
    }
    Ok(sentence)
}

// Organize (N1)
/// This device's time zone, from the system's settings; UTC when it has none.
pub fn local_zone() -> jiff::tz::TimeZone {
    jiff::tz::TimeZone::try_system().unwrap_or(jiff::tz::TimeZone::UTC)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    // Organize (N1)
    #[test]
    fn what_ftll_path_install_said_reads_as_a_sentence() {
        assert_eq!(
            cli_said(r#"{"shim":"/Users/you/.local/bin/ftll","installed":true,"runs":"/Applications/FTLL.app/Contents/MacOS/ftll","on_path":false,"profile":"/Users/you/.zshrc","next":"Open a new terminal to use `ftll`."}"#),
            Ok("Installed the ftll command at /Users/you/.local/bin/ftll. Open a new terminal to use `ftll`.".into())
        );
        assert_eq!(
            cli_said(r#"{"error":"/usr/local/bin/ftll is already there and FTLL didn't write it; remove it or pass --dir"}"#),
            Err("Couldn't install the ftll command: /usr/local/bin/ftll is already there and FTLL didn't write it; remove it or pass --dir.".into())
        );
        assert!(cli_said("ftll: unknown command").is_err());
    }

    #[test]
    fn files_are_read_with_a_type_and_folders_stay_paths() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.md"), "# hi").unwrap();
        assert_eq!(
            read_local(&dir.path().join("notes.md"), &Budget::new(usize::MAX)),
            Ok(LocalFile::File {
                name: "notes.md".into(),
                mime: "text/plain".into(),
                data: b"# hi".to_vec().into(),
            })
        );
        assert!(matches!(
            read_local(dir.path(), &Budget::new(usize::MAX)),
            Ok(LocalFile::Folder { .. })
        ));
        assert!(read_local(&dir.path().join("missing"), &Budget::new(usize::MAX)).is_err());
        assert_eq!(mime_for("shot.PNG", &[0x89]), "image/png");
        assert_eq!(mime_for("blob", &[0xff, 0xfe]), "application/octet-stream");
    }

    /// Regression: the size was checked, then the file read whole.
    #[test]
    fn a_file_over_the_limit_is_refused_without_reading_it_all() {
        let big = tempfile::NamedTempFile::new().unwrap();
        big.as_file().set_len(MAX_ATTACHMENT_BYTES as u64 + 1).unwrap();
        let error = read_local(big.path(), &Budget::new(usize::MAX)).unwrap_err();
        assert!(error.contains("over 20 MB"), "{error}");
    }

    /// Regression: each read was bounded by the per-file limit only, so
    /// several files could each be read whole into a draft with room for none of them.
    #[test]
    fn a_file_over_the_drafts_room_is_refused_without_reading_it_all() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mid.bin");
        std::fs::write(&file, vec![0u8; 4096]).unwrap();
        let error = read_local(&file, &Budget::new(1024)).unwrap_err();
        assert!(error.contains("room for 1 KB more"), "{error}");
        let budget = Budget::new(6000);
        assert!(matches!(read_local(&file, &budget), Ok(LocalFile::File { data, .. }) if data.len() == 4096));
        assert_eq!(budget.left(), 6000 - 4096, "the read claims what it took");
        let error = read_local(&file, &budget).unwrap_err();
        assert!(
            error.contains("room for 1 KB more"),
            "a second read shares the room: {error}"
        );
    }

    #[test]
    fn the_worker_loads_prefs_then_saves_and_reads() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = dir.path().join("nested/prefs.json");
        let (tx, events) = mpsc::channel();
        let device = LocalDevice::start(Some(prefs.clone()), move |event| {
            if !matches!(event, DeviceEvent::BundledBuild(_)) {
                tx.send(event).unwrap();
            }
        })
        .unwrap();
        device.save_prefs("{\"a\":1}".into());
        device.read(7, prefs, Budget::new(usize::MAX));
        let next = || events.recv_timeout(Duration::from_secs(60)).unwrap();
        assert_eq!(next(), DeviceEvent::PrefsLoaded(None));
        let read = next();
        assert!(
            matches!(&read, DeviceEvent::Read { request: 7, result: Ok(LocalFile::File { data, .. }), .. } if data.as_ref() == b"{\"a\":1}"),
            "saved before the read, in order: {read:?}"
        );
    }
}
