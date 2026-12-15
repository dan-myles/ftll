//! The project's own instructions for sessions on a server that reads no project config: the one
//! FTLL runs for projects whose plugins the user chose not to run. OpenCode 2.4.6 ties project
//! instruction discovery to the project-config switch, so there FTLL finds `AGENTS.md`, or
//! `CLAUDE.md` in a folder with no `AGENTS.md`, as OpenCode would (`config/plugin/instruction.ts`)
//! and attaches them to each session, subagents' included, as OpenCode session instruction entries.
//! The model sees them as system parts.
//!
//! - A thread's prompt goes out only once its session has them (see [`refresh`]): before each
//!   prompt they are read again, and sent only when they changed. A failure is retried, then fails
//!   the prompt rather than running without them.
//! - A subagent's session gets them as soon as the stream reports it. OpenCode starts a subagent
//!   without waiting for that, so its first step may run before they land; OpenCode tells the model
//!   at its next step.
//! - Reads are bounded: 512 KB a file as OpenCode's, 1 MB in all, and cached by size and
//!   modification time. Entries are split to stay under OpenCode's 256 KiB limit each.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use ftll_backend::{BackendError, Result, SessionId};
use serde_json::json;

use std::sync::Arc;

use crate::session::Shared;

/// The instruction entries FTLL keeps on each session: `<KEY>.01`, `<KEY>.02` and so on.
pub const KEY: &str = "ftll.project-instructions";
/// The largest instruction file read, as OpenCode's own limit.
const MAX_FILE: u64 = 512 * 1024;
/// The most read for one session in all.
const MAX_TOTAL: usize = 1024 * 1024;
/// OpenCode's limit on one entry, JSON-encoded, less room to spare.
const MAX_ENTRY: usize = 256 * 1024 - 1024;
/// Sessions remembered; past it, the oldest are forgotten and attached afresh.
const REMEMBERED: usize = 100_000;
/// Tries at attaching, and the pause before the next.
const ATTEMPTS: u32 = 3;
const RETRY: Duration = Duration::from_millis(250);

/// The instruction files for a session in `directory`, nearest first, as OpenCode finds them: in
/// each folder from `directory` up to the home folder when it's inside it, else up to the project
/// root (the nearest folder with `.git` or `.hg`, or `directory` itself), `AGENTS.md`, or
/// `CLAUDE.md` when `AGENTS.md` can't be read.
pub fn files(directory: &Path, home: Option<&Path>, cache: &Cache) -> Vec<(PathBuf, String)> {
    let Ok(start) = directory.canonicalize() else {
        return Vec::new();
    };
    let home = home.and_then(|home| home.canonicalize().ok());
    let stop = match home {
        Some(home) if start.starts_with(&home) => home,
        _ => start
            .ancestors()
            .find(|dir| dir.join(".git").exists() || dir.join(".hg").exists())
            .unwrap_or(&start)
            .to_path_buf(),
    };
    let mut found = Vec::new();
    let mut total = 0;
    for dir in start.ancestors() {
        let file = ["AGENTS.md", "CLAUDE.md"]
            .iter()
            .map(|name| dir.join(name))
            .find_map(|path| cache.read(&path).map(|content| (path, content)));
        if let Some((path, content)) = file {
            total += content.len();
            if total > MAX_TOTAL {
                tracing::warn!(path = %path.display(), "project instructions past 1 MB in all; the rest are left out");
                break;
            }
            found.push((path, content));
        }
        if dir == stop {
            break;
        }
    }
    found
}

/// File contents by path, kept while their size and modification time stay the same.
#[derive(Debug, Default)]
pub struct Cache {
    files: Mutex<HashMap<PathBuf, (u64, SystemTime, String)>>,
}

impl Cache {
    /// `path` decoded as OpenCode decodes it, or `None` if it's missing, unreadable or too large.
    fn read(&self, path: &Path) -> Option<String> {
        let meta = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file)?;
        let (size, modified) = (meta.len(), meta.modified().ok()?);
        if size > MAX_FILE {
            return None;
        }
        let files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((cached_size, cached_time, content)) = files.get(path)
            && (*cached_size, *cached_time) == (size, modified)
        {
            return Some(content.clone());
        }
        drop(files);
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .ok()?
            .take(MAX_FILE + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > MAX_FILE {
            return None;
        }
        let text = String::from_utf8_lossy(&bytes);
        let content = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
        let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if files.len() >= REMEMBERED {
            files.clear();
        }
        files.insert(path.to_path_buf(), (size, modified, content.clone()));
        Some(content)
    }
}

/// The files as OpenCode renders its own instruction files, in entries each small enough for
/// OpenCode to take. A file too big for one entry continues in the next, split at a line end.
pub fn entries(files: &[(PathBuf, String)]) -> Vec<String> {
    // JSON escapes each character on its own, so encoded lengths add up: the quotes, once, plus
    // what each piece's characters encode to.
    let inner = |text: &str| serde_json::to_string(text).map_or(usize::MAX, |json| json.len() - 2);
    let mut entries: Vec<String> = Vec::new();
    let (mut current, mut size) = (String::new(), 2);
    for (path, content) in files {
        let block = format!("Instructions from: {}\n{content}", path.display());
        let separator = if current.is_empty() { "" } else { "\n\n" };
        let whole = inner(separator) + inner(&block);
        if size + whole <= MAX_ENTRY {
            current.push_str(separator);
            current.push_str(&block);
            size += whole;
            continue;
        }
        if !current.is_empty() {
            entries.push(std::mem::take(&mut current));
            size = 2;
        }
        // One file alone may still be too big: lines, in as many entries as it takes, and a line
        // too long for one entry in pieces (each byte encodes to at most 6).
        for line in block.split_inclusive('\n') {
            for piece in pieces(line, MAX_ENTRY / 6) {
                let length = inner(piece);
                if !current.is_empty() && size + length > MAX_ENTRY {
                    entries.push(std::mem::take(&mut current));
                    size = 2;
                }
                current.push_str(piece);
                size += length;
            }
        }
    }
    if !current.is_empty() {
        entries.push(current);
    }
    entries
}

/// `text` in pieces of at most `bytes`, split on character boundaries.
fn pieces(text: &str, bytes: usize) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while rest.len() > bytes {
        let cut = rest.floor_char_boundary(bytes).max(rest.ceil_char_boundary(1));
        let (piece, tail) = rest.split_at(cut);
        pieces.push(piece);
        rest = tail;
    }
    pieces.push(rest);
    pieces
}

/// What each session reads its instructions from and was last sent.
#[derive(Debug, Default)]
pub struct Attached {
    /// Whether sessions on this server get instructions from FTLL at all.
    enabled: std::sync::atomic::AtomicBool,
    /// The folder each session reads from, kept whether or not attaching worked.
    directories: Mutex<HashMap<SessionId, String>>,
    /// What each session holds now, by key, as FTLL last confirmed it. Missing when FTLL doesn't
    /// know (since the satellite started, or after a write that failed): then it reads what is there.
    sent: Mutex<HashMap<SessionId, BTreeMap<String, String>>>,
    /// One change at a time per session, so an older write never lands after a newer one.
    writing: Mutex<HashMap<SessionId, Arc<tokio::sync::Mutex<()>>>>,
    pub cache: Cache,
}

impl Attached {
    /// Sessions on this server get the project's instructions from FTLL.
    pub fn enable(&self) {
        self.enabled.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// `session` reads its instructions from `directory` from now on.
    pub fn track(&self, session: &SessionId, directory: &str) {
        let mut directories = self.directories.lock().unwrap_or_else(PoisonError::into_inner);
        if directories.len() >= REMEMBERED && !directories.contains_key(session) {
            directories.clear();
            self.sent.lock().unwrap_or_else(PoisonError::into_inner).clear();
            self.writing
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
        }
        directories.insert(session.clone(), directory.to_owned());
    }

    /// The folder `session` reads its instructions from, once it is tracked.
    pub fn directory(&self, session: &SessionId) -> Option<String> {
        let directories = self.directories.lock().unwrap_or_else(PoisonError::into_inner);
        directories.get(session).cloned()
    }

    fn sent(&self, session: &SessionId) -> Option<BTreeMap<String, String>> {
        let sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        sent.get(session).cloned()
    }

    fn set_sent(&self, session: &SessionId, entries: Option<BTreeMap<String, String>>) {
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        match entries {
            Some(entries) => sent.insert(session.clone(), entries),
            None => sent.remove(session),
        };
    }

    fn writer(&self, session: &SessionId) -> Arc<tokio::sync::Mutex<()>> {
        let mut writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        writing.entry(session.clone()).or_default().clone()
    }
}

fn key(index: usize) -> String {
    format!("{KEY}.{:02}", index + 1)
}

/// Whether FTLL put entry `key` there: one of its numbered ones, or the single one it used before.
fn owned(key: &str) -> bool {
    key == KEY || key.strip_prefix(KEY).is_some_and(|rest| rest.starts_with('.'))
}

/// Makes `session` hold the instructions for its folder now: sends the entries that changed and
/// takes away any no longer needed. Nothing goes out when nothing changed. Tries a few times;
/// the error is the last failure.
pub async fn refresh(shared: &Arc<Shared>, session: &SessionId) -> Result<()> {
    if !shared.instructions.enabled() {
        return Ok(());
    }
    let Some(directory) = shared.instructions.directory(session) else {
        return Ok(());
    };
    let mut attempt = 0;
    loop {
        match attach_once(shared, session, &directory).await {
            Ok(()) => return Ok(()),
            Err(error) if attempt + 1 >= ATTEMPTS => {
                tracing::warn!(%session, %error, "could not attach the project's instructions");
                return Err(BackendError::Other(format!(
                    "could not give the agent this project's AGENTS.md: {error}"
                )));
            }
            Err(_) => {
                attempt += 1;
                tokio::time::sleep(RETRY * attempt).await;
            }
        }
    }
}

/// Starts giving `session` the project's instructions for `directory`, as [`refresh`] does.
pub async fn attach(shared: &Arc<Shared>, session: &SessionId, directory: &str) -> Result<()> {
    if !shared.instructions.enabled() {
        return Ok(());
    }
    shared.instructions.track(session, directory);
    refresh(shared, session).await
}

/// One go at making `session` hold the instructions for `directory`, waiting for any change under
/// way first. What FTLL put there before and no longer wants is taken away, entries of others are
/// left alone. A failure leaves FTLL not knowing what the session holds, so the next go reads it.
async fn attach_once(shared: &Arc<Shared>, session: &SessionId, directory: &str) -> Result<()> {
    let writer = shared.instructions.writer(session);
    let _writing = writer.lock().await;
    let result = write(shared, session, directory).await;
    if result.is_err() {
        shared.instructions.set_sent(session, None);
    }
    result
}

async fn write(shared: &Arc<Shared>, session: &SessionId, directory: &str) -> Result<()> {
    let (reader, folder) = (shared.clone(), PathBuf::from(directory));
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let wanted = tokio::task::spawn_blocking(move || {
        entries(&files(&folder, home.as_deref(), &reader.instructions.cache))
    })
    .await
    .map_err(|e| BackendError::Other(format!("reading the project's instructions: {e}")))?;
    let api = shared.api();
    let held = match shared.instructions.sent(session) {
        Some(held) => held,
        None => {
            let listed = api.instruction_entries(session.clone()).await?;
            listed["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    let key = entry["key"].as_str().filter(|key| owned(key))?;
                    let value = entry["value"].as_str().unwrap_or_default();
                    Some((key.to_owned(), value.to_owned()))
                })
                .collect()
        }
    };
    let wanted: BTreeMap<String, String> = wanted
        .into_iter()
        .enumerate()
        .map(|(index, entry)| (key(index), entry))
        .collect();
    for (key, entry) in &wanted {
        if held.get(key) != Some(entry) {
            api.put_instruction(session.clone(), key.clone(), json!(entry))
                .await?;
        }
    }
    for key in held.keys().filter(|key| !wanted.contains_key(*key)) {
        api.remove_instruction(session.clone(), key.clone()).await?;
    }
    shared.instructions.set_sent(session, Some(wanted));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn contents(found: &[(PathBuf, String)]) -> Vec<&str> {
        found.iter().map(|(_, content)| content.as_str()).collect()
    }

    #[test]
    fn agents_md_from_each_folder_up_to_the_repository_root_and_claude_md_where_there_is_none() {
        let outside = tempfile::tempdir().unwrap();
        let repo = outside.path().join("repo");
        write(&outside.path().join("AGENTS.md"), "above the repository");
        write(&repo.join(".git").join("HEAD"), "ref: refs/heads/main");
        write(&repo.join("AGENTS.md"), "repo");
        write(&repo.join("CLAUDE.md"), "ignored: AGENTS.md is here");
        write(&repo.join("crates").join("CLAUDE.md"), "crates");
        write(&repo.join("crates").join("sub").join("AGENTS.md"), "sub");
        let found = files(&repo.join("crates").join("sub"), None, &Cache::default());
        assert_eq!(
            contents(&found),
            ["sub", "crates", "repo"],
            "nearest first, stopping at the root"
        );
    }

    // Review 4, item 9.
    #[test]
    fn a_mercurial_checkout_or_a_plain_folder_outside_home_stops_at_its_own_root() {
        let outside = tempfile::tempdir().unwrap();
        write(&outside.path().join("AGENTS.md"), "outside");
        let hg = outside.path().join("hg");
        write(&hg.join(".hg").join("requires"), "");
        write(&hg.join("AGENTS.md"), "hg");
        write(&hg.join("sub").join("AGENTS.md"), "sub");
        let cache = Cache::default();
        assert_eq!(contents(&files(&hg.join("sub"), None, &cache)), ["sub", "hg"]);
        let plain = outside.path().join("plain");
        write(&plain.join("AGENTS.md"), "plain");
        assert_eq!(
            contents(&files(&plain, None, &cache)),
            ["plain"],
            "no VCS: the folder itself"
        );
    }

    #[test]
    fn an_agents_md_that_cant_be_read_falls_back_to_claude_md() {
        let repo = tempfile::tempdir().unwrap();
        write(&repo.path().join(".git").join("HEAD"), "");
        write(&repo.path().join("AGENTS.md"), &"x".repeat(MAX_FILE as usize + 1));
        write(&repo.path().join("CLAUDE.md"), "claude");
        assert_eq!(contents(&files(repo.path(), None, &Cache::default())), ["claude"]);
        write(&repo.path().join("CLAUDE.md"), "\u{feff}bad \u{fffd}");
        std::fs::write(repo.path().join("CLAUDE.md"), b"\xef\xbb\xbfbad \xff").unwrap();
        assert_eq!(
            contents(&files(repo.path(), None, &Cache::default())),
            ["bad \u{fffd}"],
            "decoded as OpenCode decodes it"
        );
    }

    #[test]
    fn inside_the_home_folder_the_walk_goes_up_to_it() {
        let home = tempfile::tempdir().unwrap();
        let repo = home.path().join("src").join("repo");
        write(&repo.join(".git").join("HEAD"), "");
        write(&home.path().join("src").join("AGENTS.md"), "src");
        write(&repo.join("AGENTS.md"), "repo");
        assert_eq!(
            contents(&files(&repo, Some(home.path()), &Cache::default())),
            ["repo", "src"]
        );
    }

    // Review 4, item 4.
    #[test]
    fn instructions_too_big_for_one_entry_are_split_under_the_limit_in_order() {
        let big = "a line of instructions\n".repeat(20_000);
        let found = vec![
            (PathBuf::from("/r/AGENTS.md"), big.clone()),
            (PathBuf::from("/AGENTS.md"), "short".to_owned()),
        ];
        let split = entries(&found);
        assert!(split.len() >= 2);
        for entry in &split {
            assert!(serde_json::to_string(entry).unwrap().len() <= MAX_ENTRY);
        }
        let joined = split.concat();
        assert!(joined.starts_with("Instructions from: /r/AGENTS.md\n"));
        assert!(joined.ends_with("Instructions from: /AGENTS.md\nshort"));
        assert_eq!(joined.matches("a line of instructions").count(), 20_000);

        let one_line = vec![(PathBuf::from("/AGENTS.md"), "é".repeat(200_000))];
        let split = entries(&one_line);
        assert!(split.len() >= 2, "a line too long for one entry is split");
        for entry in &split {
            assert!(serde_json::to_string(entry).unwrap().len() <= MAX_ENTRY);
        }
        assert_eq!(split.concat().matches('é').count(), 200_000);
    }

    #[test]
    fn a_file_read_again_unchanged_comes_from_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("AGENTS.md");
        write(&path, "one");
        let cache = Cache::default();
        assert_eq!(cache.read(&path).as_deref(), Some("one"));
        assert_eq!(cache.files.lock().unwrap().len(), 1);
        write(&path, "two, longer");
        assert_eq!(
            cache.read(&path).as_deref(),
            Some("two, longer"),
            "a change is read again"
        );
    }
}
