//! The right panel's Files tab, Go to file (⌘P) and Search in files (⌘⇧F).
//!
//! Nothing here touches a disk: the tree, the viewer's reads, saves, file search and content
//! search are `files.*` commands and a `subscribe_grep` subscription to the machine that has the
//! thread's checkout, through the commander. Every reply is bound to the thread it was asked for
//! ([`FilesUi::generation`], bumped when the selection changes) and, for the viewer, to the open
//! file's own generation; a late reply for anything else is dropped. A search's batches are
//! bound to the search that asked, and a new query stops the old search on the machine.
//!
//! - [`view`]: the tab: the lazily loaded tree, the search box and its streamed results.
//! - [`viewer`]: one file: code (highlighted off the UI thread, drawn in chunks so a frame costs
//!   what is on screen), Markdown rendered, images, and polite refusals; "Open in" and a small
//!   edit with a hash check.
//! - [`goto`]: Go to file, over the window.

use crate::i18n::Translate;
mod folder;
pub mod goto;
pub mod keys;
pub mod scenes;
pub mod view;
pub mod viewer;

#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap};

use ftll_client::{Topic, Update};
use ftll_protocol::files::{self, Editor, Entry, EntryKind, GrepDone, GrepFile, GrepQuery, MAX_QUERY, Scope};
use ftll_protocol::{Command, ErrorCode, Reply, RequestId, RpcError, StreamItem, ThreadId};
use rune::{TextEdit, Tx};

use crate::app::State;
use crate::git::Tab;

/// One folder of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dir {
    Loading,
    Loaded { entries: Vec<Entry>, truncated: bool },
    MissingRoot,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RowNote {
    Truncated,
    Loading,
    Failed(String),
}

/// A row of the tree as drawn: the visible entries of every open folder, in order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Row {
    /// Relative, `/`-separated.
    pub path: String,
    pub name: String,
    pub depth: u16,
    pub kind: EntryKind,
    pub ignored: bool,
    pub open: bool,
    /// A non-interactive status row, one level below its folder.
    pub note: Option<RowNote>,
}

/// One drawn line of the results: a file's header, or one of its matched lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    File(usize),
    Line(usize, usize),
}

/// Search in files: the query, its options, and what came back.
#[derive(Default)]
pub struct Search {
    pub query: TextEdit,
    /// The panel starts on names. The Search in files shortcut goes straight to contents.
    pub contents: bool,
    pub names: Vec<files::FileMatch>,
    pub regex: bool,
    pub case_sensitive: bool,
    /// The search running now; its batches are the only ones taken.
    pub active: Option<RequestId>,
    /// What the results are for.
    pub searched: Option<GrepQuery>,
    pub files: Vec<GrepFile>,
    /// The rows the results draw, kept with `files`.
    pub hits: Vec<Hit>,
    pub done: Option<GrepDone>,
    pub error: Option<String>,
    /// Bumped whenever the results change, for the list's memo.
    pub version: u64,
}

/// What a request was for, so its reply lands where it belongs.
#[derive(Debug, Clone)]
enum Pending {
    List {
        generation: u64,
        dir: String,
    },
    Read {
        generation: u64,
        file: u64,
    },
    Write {
        generation: u64,
        file: u64,
        text: String,
    },
    Names {
        generation: u64,
        version: u64,
    },
    Find {
        generation: u64,
        query: String,
    },
    Editors {
        generation: u64,
    },
    Open {
        generation: u64,
    },
}

#[derive(Default)]
pub struct FilesUi {
    /// The thread the tab works on: the selected one, followed in [`poll`].
    thread: Option<ThreadId>,
    /// Bumped when the thread changes: replies asked for the old one are dropped.
    pub generation: u64,
    pub dirs: HashMap<String, Dir>,
    pub expanded: BTreeSet<String>,
    pub collapsed: bool,
    /// The last folder opened. A late result for another branch only updates its row.
    inspecting: Option<String>,
    pub last_path: Option<String>,
    /// The tree's rows, built again when a folder loads or opens.
    pub rows: Vec<Row>,
    pub rows_version: u64,
    pub viewer: Option<viewer::Viewer>,
    /// The viewer's file generations, so each open or reload is a new one.
    next_file: u64,
    pub search: Search,
    pub goto: goto::Goto,
    /// The editors the thread's machine has, once it said.
    pub editors: Option<Vec<Editor>>,
    pub open_in: bool,
    /// The editor last opened in: the Open in button's default.
    pub favorite: Option<String>,
    /// A line about the last thing that didn't work (an editor that didn't open).
    pub notice: Option<String>,
    pending: HashMap<RequestId, Pending>,
    pub(crate) work: viewer::Work,
}

impl Search {
    /// Takes a batch's files, adding their rows.
    pub fn take(&mut self, files: &[GrepFile]) {
        for file in files {
            let f = self.files.len();
            self.hits.push(Hit::File(f));
            self.hits.extend((0..file.matches.len()).map(|m| Hit::Line(f, m)));
            self.files.push(file.clone());
        }
        self.version += 1;
    }

    /// The row key of hit `i`: a file's path, or its path and line.
    pub fn key(&self, i: usize) -> String {
        match self.hits.get(i) {
            Some(Hit::File(f)) => format!("hit-file-{}", self.files[*f].path),
            Some(Hit::Line(f, m)) => {
                format!("hit-{}-{}", self.files[*f].path, self.files[*f].matches[*m].line)
            }
            None => format!("hit-gone-{i}"),
        }
    }
}

impl FilesUi {
    pub(crate) fn open_in_editors(&self) -> Option<&[Editor]> {
        self.editors
            .as_deref()
            .filter(|_| self.open_in && self.viewer.is_some())
    }

    pub fn set_waker(&mut self, waker: rune::Waker) {
        self.work.set_waker(waker);
    }

    /// The tree's rows from what has loaded: every open folder's entries under it.
    fn rebuild_rows(&mut self) {
        fn status(dir: &str, depth: u16, note: RowNote) -> Row {
            Row {
                // Entries never end in a slash. A file named “…” is still a real entry.
                path: format!("{dir}/"),
                name: String::new(),
                depth,
                kind: EntryKind::Dir,
                ignored: false,
                open: false,
                note: Some(note),
            }
        }
        fn walk(ui: &FilesUi, dir: &str, depth: u16, rows: &mut Vec<Row>) {
            let Some(Dir::Loaded { entries, truncated }) = ui.dirs.get(dir) else {
                return;
            };
            for entry in entries {
                let path = if dir.is_empty() {
                    entry.name.clone()
                } else {
                    format!("{dir}/{}", entry.name)
                };
                let open = entry.kind == EntryKind::Dir && ui.expanded.contains(&path);
                let note = match (open, ui.dirs.get(&path)) {
                    (true, Some(Dir::Loading) | None) => Some(RowNote::Loading),
                    (true, Some(Dir::Failed(message))) => Some(RowNote::Failed(message.clone())),
                    _ => None,
                };
                rows.push(Row {
                    path: path.clone(),
                    name: entry.name.clone(),
                    depth,
                    kind: entry.kind,
                    ignored: entry.ignored,
                    open,
                    note: None,
                });
                if let Some(note) = note {
                    rows.push(status(&path, depth + 1, note));
                } else if open {
                    walk(ui, &path, depth + 1, rows);
                }
            }
            if *truncated {
                rows.push(status(dir, depth, RowNote::Truncated));
            }
        }
        let mut rows = Vec::new();
        walk(self, "", 0, &mut rows);
        if rows != self.rows {
            self.rows = rows;
            self.rows_version += 1;
        }
    }
}

impl State {
    /// A root listing replaces the visible loading message. Background reads
    /// and nested folders leave the rest of the window alone.
    pub(crate) fn shows_root_listing(&self, request: &RequestId) -> bool {
        self.git.open
            && self.git.tab == Tab::Files
            && self.selected.is_some()
            && self.files.thread == self.selected
            && self.files.viewer.is_none()
            && self.files.search.query.text.trim().is_empty()
            && matches!(self.files.pending.get(request),
                Some(Pending::List { generation, dir }) if *generation == self.files.generation && dir.is_empty())
    }

    /// The scope the tab works in: the selected thread's checkout.
    pub fn files_scope(&self) -> Option<Scope> {
        self.files.thread.clone().map(Scope::Thread)
    }

    fn files_send(&mut self, command: files::Command, pending: Pending) -> Option<RequestId> {
        let outbox = self.outbox.clone()?;
        let id = outbox.send(Command::Files(command));
        self.files.pending.insert(id.clone(), pending);
        Some(id)
    }

    /// Another thread selected: everything shown was the old one's.
    fn files_follow_selection(&mut self) -> bool {
        if self.files.thread == self.selected {
            return false;
        }
        self.files_stop_search();
        let generation = self.files.generation + 1;
        let favorite = self.files.favorite.take();
        let work = std::mem::take(&mut self.files.work);
        self.files = FilesUi {
            thread: self.selected.clone(),
            generation,
            // The highlighter and preview cache survive a switch. Never reuse a file id.
            next_file: self.files.next_file,
            favorite,
            work,
            ..FilesUi::default()
        };
        true
    }

    /// Loads folder `dir` (`""` is the checkout) unless it has loaded or is loading.
    pub fn files_load(&mut self, dir: &str) {
        if self.files.dirs.contains_key(dir) {
            return;
        }
        let Some(scope) = self.files_scope() else { return };
        let generation = self.files.generation;
        let sent = self.files_send(
            files::Command::List {
                scope,
                dir: dir.to_owned(),
            },
            Pending::List {
                generation,
                dir: dir.to_owned(),
            },
        );
        if sent.is_some() {
            self.files.dirs.insert(dir.to_owned(), Dir::Loading);
        }
    }

    /// Opens or closes folder `path` in the tree, loading it the first time.
    pub fn files_toggle_dir(&mut self, path: &str) {
        if self.files.expanded.remove(path) {
            self.files.inspecting = None;
        } else {
            self.files.inspecting = Some(path.to_owned());
            self.files.expanded.insert(path.to_owned());
            self.files_load(path);
        }
        self.files.rebuild_rows();
    }

    /// Opens the Files tab on `path`, at `line` when given.
    pub fn files_open(&mut self, path: &str, line: Option<u32>) {
        self.files_follow_selection();
        if !self.git.open || self.git.tab != Tab::Files {
            self.git.open = true;
            self.git.tab = Tab::Files;
        }
        let Some(scope) = self.files_scope() else { return };
        self.files.inspecting = None;
        self.files.last_path = Some(path.to_owned());
        self.files.next_file += 1;
        let file = self.files.next_file;
        self.files.viewer = Some(viewer::Viewer::loading(path, file, line));
        self.files.open_in = false;
        self.files.notice = None;
        let generation = self.files.generation;
        self.files_send(
            files::Command::Read {
                scope: scope.clone(),
                path: path.to_owned(),
            },
            Pending::Read { generation, file },
        );
        if self.files.editors.is_none() {
            self.files.editors = Some(Vec::new());
            self.files_send(files::Command::Editors { scope }, Pending::Editors { generation });
        }
    }

    /// Back from the viewer to the tree (or the search results).
    pub fn files_close_viewer(&mut self) {
        self.files.viewer = None;
        self.files.open_in = false;
    }

    /// Reads the open file again, dropping an edit.
    pub fn files_reload(&mut self) {
        let Some(viewer) = &self.files.viewer else { return };
        let (path, line) = (viewer.path.clone(), viewer.line);
        self.files_open(&path, line);
    }

    /// Starts editing the open file, when it is text small enough to save here.
    pub fn files_edit(&mut self, tx: &mut Tx) {
        let Some(viewer) = &mut self.files.viewer else {
            return;
        };
        if !viewer.editable() {
            return;
        }
        viewer.edit = Some(TextEdit::new(viewer.text.as_deref().unwrap_or_default()));
        viewer.save_error = None;
        tx.focus(viewer::EDITOR, true);
    }

    pub fn files_cancel_edit(&mut self) {
        if let Some(viewer) = &mut self.files.viewer
            && viewer.saving.is_none()
        {
            viewer.edit = None;
            self.files.notice = None;
            viewer.save_error = None;
        }
    }

    /// Saves the edit if the file is still what was read: the machine checks its hash.
    pub fn files_save(&mut self) {
        let Some(scope) = self.files_scope() else { return };
        let Some(viewer) = &self.files.viewer else { return };
        let (Some(edit), None) = (&viewer.edit, &viewer.saving) else {
            return;
        };
        let command = files::Command::Write {
            scope,
            path: viewer.path.clone(),
            text: edit.text.clone(),
            base: viewer.hash.clone(),
        };
        let pending = Pending::Write {
            generation: self.files.generation,
            file: viewer.file,
            text: edit.text.clone(),
        };
        let id = self.files_send(command, pending);
        if let Some(viewer) = &mut self.files.viewer {
            viewer.saving = id;
            viewer.save_error = None;
        }
    }

    /// Opens the viewer's file in `editor` on its machine.
    pub fn files_open_in(&mut self, editor: String) {
        let Some(scope) = self.files_scope() else { return };
        let Some(viewer) = &self.files.viewer else { return };
        let command = files::Command::Open {
            scope,
            path: viewer.path.clone(),
            editor: editor.clone(),
            line: viewer.line,
        };
        self.files.favorite = Some(editor);
        self.files.open_in = false;
        self.files.notice = None;
        let generation = self.files.generation;
        self.files_send(command, Pending::Open { generation });
    }

    /// The editor Open in uses: the one Settings names when the machine has it, else the last
    /// one opened in, else the first the machine has.
    pub fn files_favorite(&self) -> Option<&Editor> {
        let editors = self.files.editors.as_ref()?;
        let chosen = crate::settings::device_str(self, "editor.default");
        editors
            .iter()
            .find(|e| e.id == chosen)
            .or_else(|| {
                self.files
                    .favorite
                    .as_ref()
                    .and_then(|id| editors.iter().find(|e| &e.id == id))
            })
            .or_else(|| editors.first())
    }

    // Search in files

    /// Searches for what the field says now, stopping the search before it. An empty query
    /// clears the results.
    pub fn files_search(&mut self) {
        let pattern = self.files.search.query.text.trim();
        let query = GrepQuery {
            pattern: pattern.chars().take(MAX_QUERY).collect(),
            regex: self.files.search.regex,
            case_sensitive: self.files.search.case_sensitive,
        };
        let same = match &self.files.search.searched {
            Some(searched) => searched == &query,
            None => pattern.is_empty(),
        };
        if same {
            return;
        }
        self.files_stop_search();
        let search = &mut self.files.search;
        search.names.clear();
        search.files.clear();
        search.hits.clear();
        search.done = None;
        search.error = None;
        search.version += 1;
        if query.pattern.is_empty() {
            search.searched = None;
            return;
        }
        search.searched = Some(query.clone());
        let (Some(scope), Some(outbox)) = (self.files_scope(), self.outbox.clone()) else {
            return;
        };
        if !self.files.search.contents {
            let pending = Pending::Names {
                generation: self.files.generation,
                version: self.files.search.version,
            };
            self.files.search.active = self.files_send(
                files::Command::Find {
                    scope,
                    query: query.pattern,
                    limit: goto::RESULTS,
                },
                pending,
            );
            return;
        }
        match outbox.grep(scope, query) {
            Some(id) => self.files.search.active = Some(id),
            None => {
                self.files.search.error = Some(self.tr("Search isn't available on this connection.").into())
            }
        }
    }

    /// Stops the running search on the machine; nothing more is taken from it.
    pub fn files_stop_search(&mut self) {
        if let Some(id) = self.files.search.active.take()
            && self.files.search.contents
            && let Some(outbox) = &self.outbox
        {
            outbox.stop_grep(id);
        }
    }

    pub fn files_search_mode(&mut self, contents: bool) {
        if self.files.search.contents != contents {
            self.files_stop_search();
            self.files.search.contents = contents;
            self.files.search.searched = None;
            self.files_search();
        }
    }

    pub fn files_toggle_regex(&mut self) {
        self.files.search.regex = !self.files.search.regex;
        self.files_search();
    }

    pub fn files_toggle_case(&mut self) {
        self.files.search.case_sensitive = !self.files.search.case_sensitive;
        self.files_search();
    }

    /// Keep a file draft in view when a search shortcut would replace it.
    pub(crate) fn files_editing(&mut self) -> bool {
        if !self.files.viewer.as_ref().is_some_and(|v| v.edit.is_some()) {
            return false;
        }
        self.git.open = true;
        self.git.tab = Tab::Files;
        self.files.notice = Some(localized!(
            self,
            "Save or discard your changes first.",
            "Guarda o descarta los cambios primero."
        ));
        true
    }

    /// ⌘⇧F: the Files tab with its search field focused.
    pub fn files_show_search(&mut self, tx: &mut Tx) {
        if self.selected.is_none() {
            return;
        }
        self.files_follow_selection();
        self.git.open = true;
        self.git.tab = Tab::Files;
        if self.files_editing() {
            return;
        }
        self.files_close_viewer();
        self.files_search_mode(true);
        tx.focus(view::SEARCH_FIELD, true);
    }

    /// Notes what an update means for the Files tab, before the store applies it.
    /// Return true when the folder already shows the error in place.
    pub fn files_update(&mut self, update: &Update) -> bool {
        match update {
            Update::Replied { request, reply } => {
                if let Some(pending) = self.files.pending.remove(request) {
                    self.files_replied(pending, Ok(reply));
                }
            }
            Update::Failed { request, error, .. } => {
                if let Some(pending) = self.files.pending.remove(request) {
                    let listing = matches!(pending, Pending::List { .. });
                    self.files_replied(pending, Err(error));
                    return listing;
                } else if self.files.search.active.as_ref() == Some(request) {
                    self.files.search.active = None;
                    self.files.search.error = Some(error.message.clone());
                    self.files.search.version += 1;
                }
            }
            Update::Stream {
                topic: Topic::Grep(id),
                item: StreamItem::Grep(batch),
            } if self.files.search.active.as_ref() == Some(id) => {
                let search = &mut self.files.search;
                search.take(&batch.files);
                if let Some(done) = &batch.done {
                    search.done = Some(done.clone());
                    search.active = None;
                }
                search.version += 1;
            }
            _ => {}
        }
        false
    }

    fn files_replied(&mut self, pending: Pending, outcome: Result<&Reply, &RpcError>) {
        let language = self.keys.remembered.language;
        let current = self.files.generation;
        match pending {
            Pending::List { generation, dir } if generation == current => {
                let dir_state = match outcome {
                    Ok(Reply::Workspace(files::Reply::Entries {
                        entries, truncated, ..
                    })) => Dir::Loaded {
                        entries: entries.clone(),
                        truncated: *truncated,
                    },
                    Ok(other) => Dir::Failed(localized!(
                        language,
                        "Unexpected answer: {other:?}",
                        "Respuesta inesperada: {other:?}"
                    )),
                    Err(error) if dir.is_empty() && error.code == ErrorCode::NotFound => Dir::MissingRoot,
                    Err(error) => Dir::Failed(error.message.clone()),
                };
                self.files.dirs.insert(dir, dir_state);
                self.files.rebuild_rows();
            }
            Pending::Read { generation, file } if generation == current => {
                let Some(viewer) = self.files.viewer.as_mut().filter(|v| v.file == file) else {
                    return;
                };
                match outcome {
                    Ok(Reply::Workspace(files::Reply::Content { file: content })) => {
                        viewer.loaded(content.clone(), &mut self.files.work);
                    }
                    Ok(other) => viewer.failed(localized!(
                        language,
                        "Unexpected answer: {other:?}",
                        "Respuesta inesperada: {other:?}"
                    )),
                    Err(error) => viewer.failed(error.message.clone()),
                }
            }
            Pending::Names { generation, version }
                if generation == current && version == self.files.search.version =>
            {
                let search = &mut self.files.search;
                search.active = None;
                match outcome {
                    Ok(Reply::Workspace(files::Reply::Found { matches, .. })) => {
                        search.names = matches.clone();
                    }
                    Err(error) => search.error = Some(error.message.clone()),
                    Ok(_) => search.error = Some(language.tr("Couldn't list this folder").into()),
                }
                search.version += 1;
            }
            Pending::Write {
                generation,
                file,
                text,
            } if generation == current => {
                let Some(viewer) = self.files.viewer.as_mut().filter(|v| v.file == file) else {
                    return;
                };
                viewer.saving = None;
                match outcome {
                    Ok(Reply::Workspace(files::Reply::Written { hash, size })) => {
                        // A slow save can finish after another keystroke. Only close the draft
                        // that we wrote, and give a newer one the acknowledged base hash.
                        if viewer.edit.as_ref().is_some_and(|edit| edit.text == text) {
                            viewer.edit = None;
                            self.files.notice = None;
                        }
                        viewer.saved(text, hash.clone(), *size, &mut self.files.work);
                    }
                    Ok(other) => {
                        viewer.save_error = Some(localized!(
                            language,
                            "Unexpected answer: {other:?}",
                            "Respuesta inesperada: {other:?}"
                        ))
                    }
                    Err(error) if error.code == ErrorCode::Conflict => {
                        viewer.save_error = Some(error.message.clone());
                    }
                    Err(error) => {
                        viewer.save_error = Some(localized!(
                            language,
                            "Couldn't save: {}",
                            "No se pudo guardar: {}",
                            error.message
                        ))
                    }
                }
            }
            Pending::Find { generation, query } if generation == current => match outcome {
                Ok(Reply::Workspace(files::Reply::Found {
                    matches,
                    indexed,
                    complete,
                })) => self
                    .files
                    .goto
                    .answered(query, matches.clone(), *indexed, *complete),
                Ok(_) => {}
                Err(error) => self.files.goto.failed(query, error.message.clone()),
            },
            Pending::Editors { generation } if generation == current => {
                self.files.editors = match outcome {
                    Ok(Reply::Workspace(files::Reply::Editors { editors })) => Some(editors.clone()),
                    _ => Some(Vec::new()),
                };
            }
            Pending::Open { generation } if generation == current => {
                if let Err(error) = outcome {
                    self.files.notice = Some(localized!(
                        language,
                        "Couldn't open it: {}",
                        "No se pudo abrir: {}",
                        error.message
                    ));
                }
            }
            // For a thread no longer shown.
            _ => {}
        }
    }

    /// Asks for files matching the Go to file query, when it changed since the last ask.
    fn files_find(&mut self) {
        let query = self.files.goto.query.text.trim().to_owned();
        if self.files.goto.asked.as_deref() == Some(query.as_str()) {
            return;
        }
        let Some(scope) = self.files_scope() else { return };
        self.files.goto.asked = Some(query.clone());
        let generation = self.files.generation;
        self.files_send(
            files::Command::Find {
                scope,
                query: query.clone(),
                limit: goto::RESULTS,
            },
            Pending::Find { generation, query },
        );
    }
}

/// Every frame: follow the selection, load what the open tab needs, ask Go to file's query and
/// the search's, and take finished highlights. True when anything changed.
pub fn poll(s: &mut State, _: &mut Tx) -> bool {
    let mut changed = s.files_follow_selection();
    let showing = s.git.open && s.git.tab == Tab::Files && s.selected.is_some();
    if showing && !s.files.dirs.contains_key("") {
        // Only a listing that went out changes anything; with no connection, nothing does.
        s.files_load("");
        changed |= s.files.dirs.contains_key("");
    }
    if s.files.goto.open {
        s.files_find();
    }
    if showing {
        let before = s.files.search.version;
        s.files_search();
        changed |= before != s.files.search.version;
    }
    changed | s.files.work.poll(s.files.viewer.as_mut())
}

/// The Files keys: in Go to file, arrows choose and return opens; in the viewer, ⌘S saves an
/// edit and escape leaves it.
pub fn on_key(s: &mut State, key: &rune::KeyEvent, tx: &mut Tx) -> bool {
    if s.files.goto.open {
        return goto::on_key(s, key, tx);
    }
    let editing = s.files.viewer.as_ref().is_some_and(|v| v.edit.is_some());
    if editing && s.git.open && s.git.tab == Tab::Files {
        match key.key {
            rune::Key::Command('s') => {
                s.files_save();
                return true;
            }
            rune::Key::Escape => {
                s.files_cancel_edit();
                return true;
            }
            _ => {}
        }
    }
    if s.files.open_in && key.key == rune::Key::Escape {
        s.files.open_in = false;
        return true;
    }
    false
}
