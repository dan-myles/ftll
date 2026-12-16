//! Snapshots of the Files tab: the tree, the viewer on code, Markdown and an image, search
//! results, Go to file, and the Open in menu. Each folds what the machine would answer.

use ftll_protocol::files::{
    Body, Editor, Entry, EntryKind, FileContent, FileMatch, GrepDone, GrepFile, GrepLine, GrepQuery,
};
use rune::TextEdit;

use super::{Dir, viewer};
use crate::app::State;
use crate::git::Tab;

fn entry(name: &str, kind: EntryKind, ignored: bool) -> Entry {
    Entry {
        name: name.into(),
        kind,
        size: 0,
        ignored,
    }
}

/// The streaming thread with the panel open on Files, the tree's root and `crates/` open.
pub fn tree(s: &mut State) {
    crate::scenes::streaming(s);
    s.git.open = true;
    s.git.tab = Tab::Files;
    s.files.thread = s.selected.clone();
    let (d, f) = (EntryKind::Dir, EntryKind::File);
    s.files.dirs.insert(
        String::new(),
        Dir::Loaded {
            entries: vec![
                entry(".github", d, false),
                entry("apps", d, false),
                entry("crates", d, false),
                entry("docs", d, false),
                entry("target", d, true),
                entry(".gitignore", f, false),
                entry("AGENTS.md", f, false),
                entry("Cargo.lock", f, false),
                entry("Cargo.toml", f, false),
                entry("README.md", f, false),
            ],
            truncated: false,
        },
    );
    s.files.dirs.insert(
        "crates".into(),
        Dir::Loaded {
            entries: vec![
                entry("ftll-client", d, false),
                entry("ftll-commander", d, false),
                entry("ftll-protocol", d, false),
                entry("ftll-satellite", d, false),
                entry("ftll-ui", d, false),
            ],
            truncated: false,
        },
    );
    s.files.dirs.insert(
        "crates/ftll-protocol".into(),
        Dir::Loaded {
            entries: vec![entry("src", d, false), entry("Cargo.toml", f, false)],
            truncated: false,
        },
    );
    s.files
        .dirs
        .insert("crates/ftll-protocol/src".into(), Dir::Loading);
    for open in ["crates", "crates/ftll-protocol", "crates/ftll-protocol/src"] {
        s.files.expanded.insert(open.into());
    }
    s.files.last_path = Some("crates/ftll-protocol/Cargo.toml".into());
    s.files.rebuild_rows();
}

const CODE: &str = r#"//! Workspace files on the machine that has them.

use serde::{Deserialize, Serialize};

/// The most entries one `files.list` returns; a larger folder says it was cut.
pub const MAX_ENTRIES: usize = 5_000;

/// Where a request works: a thread's checkout, or a project's folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Scope {
    Thread(ThreadId),
    Project(ProjectId),
}

impl Command {
    /// Whether it changes anything.
    pub fn changes(&self) -> bool {
        matches!(self, Command::Write { .. } | Command::Open { .. })
    }
}
"#;

const MARKDOWN: &str = "# FTLL\n\nA native client for coding agents. Run agents from any provider, using any of your \
subscriptions, on any of your machines, from one fast, polished app.\n\n## Develop\n\nThe toolchain is pinned in \
`rust-toolchain.toml`; rustup installs it on first use.\n\n```sh\ncargo build --workspace\ncargo desktop\n```\n\n\
- `ftll up` runs this machine's Construct and satellite.\n- `ftll doctor` checks OpenCode, the port and the data folder.\n";

fn open(s: &mut State, path: &str, body: Body, size: u64) {
    tree(s);
    s.files.work.inline = true;
    s.files.editors = Some(vec![
        Editor {
            id: "zed".into(),
            name: "Zed".into(),
        },
        Editor {
            id: "cursor".into(),
            name: "Cursor".into(),
        },
        Editor {
            id: "vscode".into(),
            name: "VS Code".into(),
        },
        Editor {
            id: "idea".into(),
            name: "IntelliJ IDEA".into(),
        },
        Editor {
            id: "files".into(),
            name: "Finder".into(),
        },
    ]);
    let mut v = viewer::Viewer::loading(path, 1, None);
    v.loaded(
        FileContent {
            path: path.into(),
            size,
            hash: "0".repeat(64),
            body,
        },
        &mut s.files.work,
    );
    s.files.viewer = Some(v);
    s.files.work.poll(s.files.viewer.as_mut());
}

/// The viewer on Rust, highlighted, with Edit and Open in.
pub fn code(s: &mut State) {
    open(
        s,
        "crates/ftll-protocol/src/files.rs",
        Body::Text { text: CODE.into() },
        CODE.len() as u64,
    );
}

/// A small edit before Save.
pub fn edit(s: &mut State) {
    code(s);
    s.files_edit(&mut rune::Tx::default());
}

/// The viewer on Markdown, rendered.
pub fn markdown(s: &mut State) {
    open(
        s,
        "README.md",
        Body::Text {
            text: MARKDOWN.into(),
        },
        MARKDOWN.len() as u64,
    );
}

/// The viewer on a picture.
pub fn image(s: &mut State) {
    use base64::Engine;
    let png = include_bytes!("../../../ftll-design/assets/backdrop/sounion-sunset.png");
    open(
        s,
        "docs/sounion-sunset.png",
        Body::Image {
            mime: "image/png".into(),
            base64: base64::engine::general_purpose::STANDARD.encode(png),
        },
        png.len() as u64,
    );
}

/// The viewer with Open in's menu open.
pub fn open_in(s: &mut State) {
    code(s);
    s.files.open_in = true;
}

/// A content search's results, finished.
pub fn search(s: &mut State) {
    tree(s);
    // The match's byte range, found in the line as the machine finds it.
    let line = |line: u32, text: &str| {
        let at = text.find("MAX_ENTRIES").unwrap_or(0) as u32;
        GrepLine {
            line,
            text: text.into(),
            ranges: vec![(at, at + 11)],
        }
    };
    s.files.search.contents = true;
    s.files.search.query = TextEdit::new("MAX_ENTRIES");
    s.files.search.searched = Some(GrepQuery {
        pattern: "MAX_ENTRIES".into(),
        regex: false,
        case_sensitive: false,
    });
    let files = vec![
        GrepFile {
            path: "crates/ftll-protocol/src/files.rs".into(),
            matches: vec![
                line(20, "pub const MAX_ENTRIES: usize = 5_000;"),
                line(172, "    /// The folder has more than [`MAX_ENTRIES`]."),
            ],
        },
        GrepFile {
            path: "crates/ftll-satellite/src/files/fsops.rs".into(),
            matches: vec![
                line(
                    16,
                    "    Body, Entry, EntryKind, FileContent, MAX_ENTRIES, MAX_IMAGE,",
                ),
                line(98, "        if entries.len() >= MAX_ENTRIES {"),
            ],
        },
        GrepFile {
            path: "crates/ftll-ui/src/files/mod.rs".into(),
            matches: vec![line(
                136,
                "                    name: format!(\"Only the first {} entries are listed\", files::MAX_ENTRIES),",
            )],
        },
    ];
    s.files.search.take(&files);
    s.files.search.done = Some(GrepDone {
        searched: 1_204,
        skipped: 3,
        stopped: None,
        partial: false,
    });
}

/// Go to file with a query typed and its matches.
pub fn goto(s: &mut State) {
    tree(s);
    s.files.goto.open = true;
    s.files.goto.query = TextEdit::new("files");
    // The name's `files`, as the matcher marks it.
    let found = |path: &str| {
        let at = path.rfind("files").unwrap_or(0) as u32;
        FileMatch {
            path: path.into(),
            directory: false,
            positions: (at..at + 5).collect(),
        }
    };
    s.files.goto.answered(
        "files".into(),
        vec![
            found("crates/ftll-protocol/src/files.rs"),
            found("crates/ftll-ui/src/files/mod.rs"),
            found("crates/ftll-ui/src/files/view.rs"),
            found("crates/ftll-satellite/src/files/index.rs"),
            found("crates/ftll-satellite/src/files/grep.rs"),
            found("crates/ftll-satellite/tests/it/files.rs"),
        ],
        1_204,
        true,
    );
}
