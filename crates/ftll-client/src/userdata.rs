//! The app's own small files in its data folder (`~/.ftll/client`, as [`crate::remote::data_dir`]
//! names it): the keybindings file the user can edit, and what the window remembers between
//! launches (palette recents, its place on the desktop).
//!
//! The UI never touches the filesystem, so it reads these through here. [`read`] is for a host
//! before its window opens; [`Writer`] saves on a thread of its own, so a frame never waits on a
//! disk.

pub mod print;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// The largest file this reads or writes. Anything bigger is not one of ours.
pub const MAX_BYTES: usize = 256 * 1024;

/// The files the app keeps, by name. Nothing else is read or written here.
pub const KEYBINDINGS: &str = "keybindings.json";
pub const WINDOW: &str = "window.json";
// Settings and providers
/// This device's settings (`ftll_protocol::settings::Scope::Device`).
pub const SETTINGS: &str = "settings.json";

fn known(name: &str) -> bool {
    matches!(name, KEYBINDINGS | WINDOW | SETTINGS)
}

fn path(dir: &Path, name: &str) -> io::Result<PathBuf> {
    if !known(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("not an app file: {name}"),
        ));
    }
    Ok(dir.join(name))
}

/// The file `name` in the app's data folder, or `None` when there is none yet. Blocking.
pub fn read(name: &str) -> io::Result<Option<String>> {
    let dir = crate::remote::data_dir().ok_or_else(|| io::Error::other("no data folder"))?;
    read_in(&dir, name)
}

/// [`read`] in `dir`.
pub fn read_in(dir: &Path, name: &str) -> io::Result<Option<String>> {
    use std::io::Read;
    let file = match std::fs::File::open(path(dir, name)?) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut text = String::new();
    file.take(MAX_BYTES as u64 + 1).read_to_string(&mut text)?;
    if text.len() > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{name} is over {} KB", MAX_BYTES / 1024),
        ));
    }
    Ok(Some(text))
}

/// Replaces `name` in `dir` with `contents` whole: written beside it, then renamed over it, so a
/// crash leaves the old file or the new one, never half of one.
pub fn write_in(dir: &Path, name: &str, contents: &str) -> io::Result<()> {
    if contents.len() > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{name} would be too large"),
        ));
    }
    let target = path(dir, name)?;
    std::fs::create_dir_all(dir)?;
    let partial = dir.join(format!(".{name}.partial"));
    std::fs::write(&partial, contents)?;
    std::fs::rename(&partial, &target)
}

/// One save: a file's whole contents, and who waits for it to be written, if anyone.
type Save = (&'static str, String, Option<mpsc::Sender<()>>);

/// Saves app files on its own thread, in the order asked, so no two writes of a file ever run
/// at once. Each save carries the whole file, so a later save of the same file replaces an
/// earlier one still waiting.
#[derive(Clone)]
pub struct Writer {
    saves: mpsc::Sender<Save>,
}

/// How long [`Writer::save_now`] waits for its write: long enough for a small file, short
/// enough that quitting never hangs on a stuck disk.
const SAVE_NOW_PATIENCE: std::time::Duration = std::time::Duration::from_secs(2);

impl Writer {
    /// A writer into the app's data folder; with none, saves are dropped and say so in the log.
    pub fn start() -> Self {
        Self::start_in(crate::remote::data_dir())
    }

    /// A writer into `dir`.
    pub fn start_in(dir: Option<PathBuf>) -> Self {
        let (saves, queue) = mpsc::channel::<Save>();
        let spawned = std::thread::Builder::new()
            .name("ftll-userdata".into())
            .spawn(move || {
                while let Ok(first) = queue.recv() {
                    // Everything queued behind it: only each file's newest contents are written.
                    let mut batch = vec![first];
                    batch.extend(queue.try_iter());
                    let mut newest: Vec<(&'static str, String)> = Vec::new();
                    let mut waiting = Vec::new();
                    for (name, contents, done) in batch {
                        newest.retain(|(n, _)| *n != name);
                        newest.push((name, contents));
                        waiting.extend(done);
                    }
                    for (name, contents) in newest {
                        let Some(dir) = &dir else {
                            tracing::warn!(name, "no data folder; not saved");
                            continue;
                        };
                        if let Err(error) = write_in(dir, name, &contents) {
                            tracing::warn!(name, %error, "could not save an app file");
                        }
                    }
                    for done in waiting {
                        let _ = done.send(());
                    }
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the app file writer");
        }
        Self { saves }
    }

    /// Queues `contents` as the whole of `name`.
    pub fn save(&self, name: &'static str, contents: String) {
        let _ = self.saves.send((name, contents, None));
    }

    /// Saves `contents` as the whole of `name` after anything queued, and waits (a little) for
    /// it to be written: for the app's last save as it quits.
    pub fn save_now(&self, name: &'static str, contents: String) {
        let (done, written) = mpsc::channel();
        if self.saves.send((name, contents, Some(done))).is_ok() {
            let _ = written.recv_timeout(SAVE_NOW_PATIENCE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_round_trip_whole_and_only_known_names_are_touched() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_in(dir.path(), KEYBINDINGS).unwrap(), None);
        write_in(dir.path(), KEYBINDINGS, "[]").unwrap();
        write_in(dir.path(), KEYBINDINGS, "[{\"key\":\"mod+k\"}]").unwrap();
        assert_eq!(
            read_in(dir.path(), KEYBINDINGS).unwrap().as_deref(),
            Some("[{\"key\":\"mod+k\"}]")
        );
        assert!(write_in(dir.path(), "../escape.json", "x").is_err());
        assert!(read_in(dir.path(), "paired.json").is_err());
        std::fs::write(dir.path().join(WINDOW), "x".repeat(MAX_BYTES + 1)).unwrap();
        assert!(read_in(dir.path(), WINDOW).is_err());
        // Saves land in order; the last one waits for its write and wins.
        let writer = Writer::start_in(Some(dir.path().to_owned()));
        writer.save(WINDOW, "{\"recents\": []}".into());
        writer.save_now(WINDOW, "{\"recents\": [\"a\"]}".into());
        assert_eq!(
            read_in(dir.path(), WINDOW).unwrap().as_deref(),
            Some("{\"recents\": [\"a\"]}")
        );
    }
}
