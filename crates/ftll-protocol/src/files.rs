//! Workspace files on the machine that has them: a folder's entries for the tree, reading a file
//! for the viewer, saving a small text edit, fuzzy file search, content search, and opening a
//! file in an editor there.
//!
//! Every request names a [`Scope`] (a thread's checkout, or a project's folder) and paths
//! relative to it, `/`-separated. The machine confines each path to the scope's folder after
//! resolving symlinks, and refuses one that leaves it.
//!
//! File search (`files.find`) answers from an index the machine keeps per folder. Content search
//! is a subscription ([`crate::Request::SubscribeGrep`]) whose [`GrepBatch`]es stream in as files
//! are searched; unsubscribing stops the search on the machine.
//!
//! Wire names are dotted under `files.`.

use serde::{Deserialize, Serialize};

use crate::ids::{ProjectId, ThreadId};

/// The most entries one `files.list` returns; a larger folder says it was cut.
pub const MAX_ENTRIES: usize = 5_000;
/// The most text `files.read` sends. A larger file is refused with [`Body::TooLarge`].
pub const MAX_TEXT: u64 = 4 * 1024 * 1024;
/// The most bytes of an image `files.read` sends (as base64, so a third more on the wire).
pub const MAX_IMAGE: u64 = 8 * 1024 * 1024;
/// The largest text `files.write` saves: editing here is for small fixes.
pub const MAX_SAVE: usize = 1024 * 1024;
/// The most matches `files.find` returns.
pub const MAX_FOUND: u32 = 200;
/// Content search: the most matches in all, the most per file, the largest file it reads, and
/// how long it may run.
pub const MAX_GREP_MATCHES: u32 = 2_000;
pub const MAX_GREP_PER_FILE: u32 = 100;
pub const MAX_GREP_FILE: u64 = 1024 * 1024;
pub const GREP_BUDGET_MS: u64 = 10_000;
/// A matched line longer than this is clipped around its first match.
pub const MAX_GREP_LINE: usize = 400;
/// The longest search query.
pub const MAX_QUERY: usize = 1_000;
// Dreaming: code drift (N3/S5)
/// Citations one `files.exist` asks about, at most.
pub const MAX_EXIST: usize = 500;

/// Memory can cite a path alone or a particular identifier at that path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Citation {
    Path(String),
    Symbol { path: String, name: String },
}

impl Citation {
    pub fn path(&self) -> &str {
        match self {
            Self::Path(path) | Self::Symbol { path, .. } => path,
        }
    }
}

/// Where a request works: a thread's checkout (its worktree, or its project's folder), or a
/// project's folder on the machine that holds it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Thread(ThreadId),
    Project(ProjectId),
}

/// One entry of a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub kind: EntryKind,
    /// Bytes, for a file.
    #[serde(default)]
    pub size: u64,
    /// Git (or an `.ignore` file) ignores it. Listed, so the tree can show it dimmed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignored: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// Folders sort first.
    Dir,
    File,
    /// A symlink leading outside the scope, nowhere, or to an absolute path. It can't be opened
    /// here; one with a relative target inside the scope lists as what it leads to.
    Link,
}

/// What `files.read` found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileContent {
    pub path: String,
    pub size: u64,
    /// SHA-256 of the bytes, lowercase hex: what a save names as its base.
    pub hash: String,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Body {
    /// UTF-8 text.
    Text { text: String },
    /// An image the app can draw: its MIME type and the bytes as standard base64.
    Image { mime: String, base64: String },
    /// Not text and not an image the app draws.
    Binary,
    /// Over [`MAX_TEXT`] (or [`MAX_IMAGE`] for an image).
    TooLarge { limit: u64 },
}

/// A path matching `files.find`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMatch {
    /// Relative to the scope's folder, `/`-separated.
    pub path: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub directory: bool,
    /// Character positions in `path` that matched, for highlighting.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub positions: Vec<u32>,
}

/// An editor (or the file manager) a file can open in on its machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Editor {
    /// Stable: `cursor`, `vscode`, `zed`, `idea`, `files`.
    pub id: String,
    /// What the picker calls it: `Cursor`, `VS Code`, `Finder`.
    pub name: String,
}

/// A content search.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GrepQuery {
    pub pattern: String,
    /// A regular expression (Rust's syntax) rather than literal text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub regex: bool,
    /// Match case exactly. Otherwise the case is ignored unless the pattern has a capital.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub case_sensitive: bool,
}

/// Matches in one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrepFile {
    pub path: String,
    pub matches: Vec<GrepLine>,
}

/// One matched line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrepLine {
    /// From 1.
    pub line: u32,
    /// The line, clipped to [`MAX_GREP_LINE`] around its first match.
    pub text: String,
    /// Byte ranges of the matches in `text`.
    pub ranges: Vec<(u32, u32)>,
}

/// Why a content search ended before it searched every file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrepStop {
    /// [`MAX_GREP_MATCHES`] found.
    Matches,
    /// [`GREP_BUDGET_MS`] spent.
    Budget,
    /// The machine's link went before the search ended (a commander says so).
    Lost,
}

/// How a content search ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrepDone {
    /// Files read.
    pub searched: u32,
    /// Files passed over: binary, or over [`MAX_GREP_FILE`].
    pub skipped: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<GrepStop>,
    /// The folder has more files than the index keeps, so some were never searched.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
}

/// One item of a content search's subscription: the files matched since the last, and once,
/// last, how it ended. Nothing follows an item with `done`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrepBatch {
    pub files: Vec<GrepFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<GrepDone>,
}

/// File commands. Reading needs `read`; saving and opening an editor need `operate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// The entries of folder `dir` (`""` is the scope's folder), folders first, then by name.
    #[serde(rename = "files.list")]
    List { scope: Scope, dir: String },
    /// One file's content, for the viewer.
    #[serde(rename = "files.read")]
    Read { scope: Scope, path: String },
    /// Save `text` over `path` if its content still hashes to `base`, the hash it was read
    /// with. A file that changed since is refused with `Conflict`, never overwritten.
    #[serde(rename = "files.write")]
    Write {
        scope: Scope,
        path: String,
        text: String,
        base: String,
    },
    /// Paths matching `query` (fuzzy), best first. An empty query lists files.
    #[serde(rename = "files.find")]
    Find { scope: Scope, query: String, limit: u32 },
    /// The editors installed on the scope's machine.
    #[serde(rename = "files.editors")]
    Editors { scope: Scope },
    /// Open `path` (at `line`, from 1, where the editor takes one) in `editor` on the scope's
    /// machine.
    #[serde(rename = "files.open")]
    Open {
        scope: Scope,
        path: String,
        editor: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<u32>,
    },
    // Dreaming: code drift (N3/S5)
    /// Which citations (relative to the scope's folder, at most [`MAX_EXIST`]) aren't there.
    /// Refuses paths outside the folder. Replies [`Reply::Missing`].
    #[serde(rename = "files.exist")]
    Exist { scope: Scope, paths: Vec<Citation> },
}

impl Command {
    pub fn scope(&self) -> &Scope {
        match self {
            Command::List { scope, .. }
            | Command::Read { scope, .. }
            | Command::Write { scope, .. }
            | Command::Find { scope, .. }
            | Command::Editors { scope }
            | Command::Open { scope, .. }
            | Command::Exist { scope, .. } => scope,
        }
    }

    /// Whether it changes anything. The rest are reads: no receipt is kept, and a repeat runs
    /// again.
    pub fn changes(&self) -> bool {
        matches!(self, Command::Write { .. } | Command::Open { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "files.entries")]
    Entries {
        dir: String,
        entries: Vec<Entry>,
        /// The folder has more than [`MAX_ENTRIES`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        truncated: bool,
    },
    #[serde(rename = "files.content")]
    Content { file: FileContent },
    #[serde(rename = "files.written")]
    Written { hash: String, size: u64 },
    #[serde(rename = "files.found")]
    Found {
        matches: Vec<FileMatch>,
        /// Files the index holds now.
        indexed: u32,
        /// False while the first walk of a large folder runs, or when it hit the index's cap.
        complete: bool,
    },
    #[serde(rename = "files.editors")]
    Editors { editors: Vec<Editor> },
    // Dreaming: code drift (N3/S5)
    /// Missing paths or identifiers in request order. Unreadable, binary and oversized
    /// files count as unchecked for identifiers, never as evidence of a missing name.
    #[serde(rename = "files.missing")]
    Missing {
        missing: Vec<Citation>,
        #[serde(default)]
        unchecked: usize,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_commands_sit_flat_under_their_names() {
        let read = crate::Command::Files(Command::Read {
            scope: Scope::Thread("t1".into()),
            path: "src/main.rs".into(),
        });
        let json = serde_json::to_string(&read).unwrap();
        assert_eq!(
            json,
            r#"{"command":"files.read","scope":{"thread":"t1"},"path":"src/main.rs"}"#
        );
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), read);
        let found = crate::Reply::Workspace(Reply::Found {
            matches: vec![FileMatch {
                path: "a.rs".into(),
                directory: false,
                positions: vec![0],
            }],
            indexed: 1,
            complete: true,
        });
        let json = serde_json::to_string(&found).unwrap();
        assert_eq!(serde_json::from_str::<crate::Reply>(&json).unwrap(), found);
    }
}
