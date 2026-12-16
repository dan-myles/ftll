//! The Files panel driven like a user on a headless runtime: ⌘P to a file, a content search that
//! streams and stops for a new query, the tree's lazy folders, a stale save refused, and the
//! panel's tab and width kept across launches.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Topic, Update};
use ftll_protocol::files::{
    self, Body, Entry, EntryKind, FileContent, FileMatch, GrepBatch, GrepDone, GrepFile, GrepLine, GrepQuery,
    Scope,
};
use ftll_protocol::{Command, ErrorCode, Reply, RequestId, RpcError, StreamItem, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::app::{self, State};
use crate::git::Tab;
use crate::keys::{Files, Remembered};
use crate::{scenes, view};

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<(RequestId, Command)>>,
    greps: Mutex<Vec<(RequestId, GrepQuery)>>,
    stopped: Mutex<Vec<RequestId>>,
    next: Mutex<u64>,
}

impl Recorder {
    fn id(&self) -> RequestId {
        let mut next = self.next.lock().unwrap();
        *next += 1;
        RequestId(format!("r{next}"))
    }

    /// The file commands sent since the last call.
    fn files(&self) -> Vec<(RequestId, files::Command)> {
        std::mem::take(&mut *self.sent.lock().unwrap())
            .into_iter()
            .filter_map(|(id, c)| match c {
                Command::Files(c) => Some((id, c)),
                _ => None,
            })
            .collect()
    }
}

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let id = self.id();
        self.sent.lock().unwrap().push((id.clone(), command));
        id
    }
    fn watch(&self, _: ThreadId) {}
    fn unwatch(&self, _: ThreadId) {}
    fn grep(&self, _: Scope, query: GrepQuery) -> Option<RequestId> {
        let id = self.id();
        self.greps.lock().unwrap().push((id.clone(), query));
        Some(id)
    }
    fn stop_grep(&self, id: RequestId) {
        self.stopped.lock().unwrap().push(id);
    }
}

#[derive(Default)]
struct Saved(Mutex<Vec<String>>);

impl Files for Saved {
    fn save(&self, _: &'static str, contents: String) {
        self.0.lock().unwrap().push(contents);
    }
    fn save_now(&self, name: &'static str, contents: String) {
        self.save(name, contents);
    }
}

fn runtime() -> (Runtime<State>, Arc<Recorder>, Arc<Saved>) {
    let recorder = Arc::new(Recorder::default());
    let saved = Arc::new(Saved::default());
    let mut state = State::default();
    scenes::streaming(&mut state);
    state.outbox = Some(recorder.clone());
    state.keys.files = Some(saved.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1440.0, 900.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    (rt, recorder, saved)
}

fn frame(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
}

fn key(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    frame(rt);
}

fn typed(rt: &mut Runtime<State>, text: &str) {
    key(rt, Key::Text(text.into()), Mods::default());
}

fn chord(rt: &mut Runtime<State>, c: char, shift: bool, alt: bool) {
    key(
        rt,
        Key::Command(c),
        Mods {
            cmd: true,
            shift,
            alt,
            ..Mods::default()
        },
    );
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    frame(rt);
}

fn reply(rt: &mut Runtime<State>, id: &RequestId, reply: files::Reply) {
    let update = Update::Replied {
        request: id.clone(),
        reply: Reply::Workspace(reply),
    };
    rt.update(move |s, _| s.apply(update));
    frame(rt);
}

fn content(path: &str, text: &str) -> files::Reply {
    files::Reply::Content {
        file: FileContent {
            path: path.into(),
            size: text.len() as u64,
            hash: format!("hash-of-{path}"),
            body: Body::Text { text: text.into() },
        },
    }
}

#[test]
fn transcript_links_open_the_selected_checkout_without_discarding_an_edit() {
    let (mut rt, recorder, _) = runtime();
    let thread = rt.state.selected.clone().unwrap();
    rt.update(|s, tx| s.open_link("src/main.rs#L901", tx));
    frame(&mut rt);
    assert!(rt.state.git.open && rt.state.git.tab == Tab::Files);
    assert_eq!(rt.state.files.viewer.as_ref().unwrap().line, Some(901));
    let (read, _) = recorder.files().into_iter().find(|(_, command)| matches!(command,
        files::Command::Read { scope: Scope::Thread(id), path } if *id == thread && path == "src/main.rs"
    )).expect("read the linked file in the thread's checkout");
    assert!(rt.take_copy_request().is_none());
    reply(&mut rt, &read, content("src/main.rs", &"// line\n".repeat(1024)));
    frame(&mut rt);
    assert!(rt.find("chunk-7").is_some(), "line 901 is in the eighth chunk");
    assert!(rt.find("chunk-0").is_none());
    press(&mut rt, "files-edit");
    typed(&mut rt, "// draft\n");
    rt.update(|s, tx| s.open_link("ftll-file:src/lib.rs:1", tx));
    frame(&mut rt);
    let viewer = rt.state.files.viewer.as_ref().unwrap();
    assert_eq!(viewer.path, "src/main.rs");
    assert!(viewer.edit.as_ref().unwrap().text.contains("// draft"));
    assert!(
        rt.state
            .transcript
            .toast
            .as_deref()
            .unwrap()
            .contains("Save or cancel")
    );
    assert!(recorder.files().is_empty());
}

#[test]
fn cmd_p_finds_a_file_and_opens_it_in_the_panel() {
    let (mut rt, recorder, _) = runtime();
    chord(&mut rt, 'p', false, false);
    assert!(rt.state.files.goto.open);
    assert!(
        rt.find("goto").is_some(),
        "Go to file opens in the frame ⌘P was pressed"
    );
    typed(&mut rt, "old");
    press(&mut rt, "palette-query-clear");
    assert!(rt.state.files.goto.query.text.is_empty());
    typed(&mut rt, "o");
    typed(&mut rt, "rch");
    let asked = recorder.files();
    let finds: Vec<(&RequestId, &str)> = asked
        .iter()
        .filter_map(|(id, c)| match c {
            files::Command::Find { query, .. } => Some((id, query.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        finds.last().map(|f| f.1),
        Some("orch"),
        "each keystroke asks: {finds:?}"
    );
    let (first, latest) = (finds[1].0.clone(), finds.last().unwrap().0.clone());
    let found = |paths: &[&str]| files::Reply::Found {
        matches: paths
            .iter()
            .map(|p| FileMatch {
                path: (*p).into(),
                directory: false,
                positions: vec![],
            })
            .collect(),
        indexed: 3,
        complete: true,
    };
    reply(
        &mut rt,
        &latest,
        found(&["src/orchestrator.rs", "src/orch/mod.rs"]),
    );
    // A late answer to an earlier keystroke doesn't replace it.
    reply(&mut rt, &first, found(&["src/other.rs"]));
    assert_eq!(rt.state.files.goto.found[0].path, "src/orchestrator.rs");
    assert!(rt.find("goto-src/orchestrator.rs").is_some());
    key(&mut rt, Key::Enter, Mods::default());
    assert!(!rt.state.files.goto.open);
    assert!(rt.state.git.open && rt.state.git.tab == Tab::Files);
    let read = recorder
        .files()
        .into_iter()
        .find(|(_, c)| matches!(c, files::Command::Read { path, .. } if path == "src/orchestrator.rs"))
        .expect("the file is read");
    reply(&mut rt, &read.0, content("src/orchestrator.rs", "fn main() {}\n"));
    assert!(rt.find("files-viewer").is_some());
    assert!(rt.find("files-path").is_some());
    assert!(rt.find("chunk-0").is_some(), "the code is drawn");
}

#[test]
fn the_panel_switches_between_name_and_content_search_without_reusing_stale_hits() {
    let (mut rt, recorder, _) = runtime();
    chord(&mut rt, 'f', false, true);
    let root = recorder.files();
    let [(request, files::Command::List { .. })] = root.as_slice() else {
        panic!("the root listing");
    };
    reply(
        &mut rt,
        request,
        files::Reply::Entries {
            dir: String::new(),
            entries: vec![Entry {
                name: "src".into(),
                kind: EntryKind::Dir,
                size: 0,
                ignored: false,
            }],
            truncated: false,
        },
    );
    press(&mut rt, "files-goto");
    assert!(rt.state.files.goto.open);
    key(&mut rt, Key::Escape, Mods::default());
    press(&mut rt, "files-search-input");
    typed(&mut rt, "src");
    let find = || {
        recorder
            .files()
            .into_iter()
            .find_map(|(id, cmd)| match cmd {
                files::Command::Find { query, .. } if query == "src" => Some(id),
                _ => None,
            })
            .unwrap()
    };
    let old = find();
    press(&mut rt, "files-mode-Contents");
    assert_eq!(recorder.greps.lock().unwrap().last().unwrap().1.pattern, "src");
    press(&mut rt, "files-mode-Files");
    let current = find();
    assert_eq!(recorder.stopped.lock().unwrap().len(), 1);
    let found = |path: &str| files::Reply::Found {
        matches: vec![FileMatch {
            path: path.into(),
            directory: true,
            positions: vec![],
        }],
        indexed: 2,
        complete: true,
    };
    reply(&mut rt, &old, found("src-old"));
    assert!(rt.find("files-name-src-old").is_none());
    reply(&mut rt, &current, found("src"));
    press(&mut rt, "files-name-src");
    assert!(rt.state.files.search.query.text.is_empty());
    assert!(rt.state.files.expanded.contains("src"));
    assert!(
        recorder
            .files()
            .iter()
            .any(|(_, cmd)| matches!(cmd, files::Command::List { dir, .. } if dir == "src"))
    );
}

#[test]
fn a_content_search_streams_results_and_a_new_query_stops_the_old_one() {
    let (mut rt, recorder, _) = runtime();
    chord(&mut rt, 'f', true, false);
    assert!(rt.state.git.open && rt.state.git.tab == Tab::Files);
    typed(&mut rt, "unused");
    press(&mut rt, "files-search-input-clear");
    assert!(rt.state.files.search.active.is_none());
    assert_eq!(recorder.stopped.lock().unwrap().len(), 1);
    recorder.stopped.lock().unwrap().clear();
    typed(&mut rt, "needle");
    let first = recorder
        .greps
        .lock()
        .unwrap()
        .last()
        .cloned()
        .expect("a search started");
    assert_eq!(first.1.pattern, "needle");
    let batch = |path: &str, done: bool| {
        StreamItem::Grep(Box::new(GrepBatch {
            files: vec![GrepFile {
                path: path.into(),
                matches: vec![GrepLine {
                    line: 3,
                    text: "let needle = 1;".into(),
                    ranges: vec![(4, 10)],
                }],
            }],
            done: done.then_some(GrepDone {
                searched: 10,
                skipped: 0,
                stopped: None,
                partial: false,
            }),
        }))
    };
    let stream = |rt: &mut Runtime<State>, id: &RequestId, item: StreamItem| {
        let update = Update::Stream {
            topic: Topic::Grep(id.clone()),
            item,
        };
        rt.update(move |s, _| s.apply(update));
        frame(rt);
    };
    stream(&mut rt, &first.0, batch("src/a.rs", false));
    assert!(
        rt.find("hit-file-src/a.rs").is_some(),
        "results show as they come"
    );
    assert!(rt.find("hit-src/a.rs-3").is_some());

    // Typing on stops the first search and starts another; the first's late batch is dropped.
    typed(&mut rt, "s");
    assert_eq!(*recorder.stopped.lock().unwrap(), std::slice::from_ref(&first.0));
    let second = recorder.greps.lock().unwrap().last().cloned().unwrap();
    assert_eq!(second.1.pattern, "needles");
    stream(&mut rt, &first.0, batch("src/stale.rs", true));
    assert!(rt.find("hit-file-src/stale.rs").is_none());
    stream(&mut rt, &second.0, batch("src/b.rs", true));
    assert!(rt.find("hit-file-src/b.rs").is_some());
    assert!(rt.state.files.search.active.is_none(), "the last batch ends it");

    // A line of the results opens the file at that line.
    press(&mut rt, "hit-src/b.rs-3");
    let read = recorder
        .files()
        .into_iter()
        .find(|(_, c)| matches!(c, files::Command::Read { .. }));
    let viewer = rt.state.files.viewer.as_ref().unwrap();
    assert_eq!(viewer.line, Some(3));
    let old_file = viewer.file;
    let (old_read, _) = read.unwrap();
    rt.update(|s, _| s.open_thread("t-sqlite".into()));
    frame(&mut rt);
    rt.update(|s, _| s.files_open("src/b.rs", None));
    frame(&mut rt);
    reply(&mut rt, &old_read, content("src/b.rs", "old checkout"));
    let viewer = rt.state.files.viewer.as_ref().unwrap();
    assert_ne!(
        viewer.file, old_file,
        "late highlights cannot match the new checkout"
    );
    assert!(viewer.text.is_none(), "the old read was dropped");
}

#[test]
fn a_missing_project_root_can_be_archived_instead_of_retried() {
    let (mut rt, recorder, _) = runtime();
    chord(&mut rt, 'f', false, true);
    let (request, _) = recorder.files().remove(0);
    rt.update(move |s, _| {
        s.apply(Update::Failed {
            request,
            command: None,
            error: RpcError::new(ErrorCode::NotFound, "The folder is gone."),
        })
    });
    frame(&mut rt);
    assert!(rt.find("files-retry").is_none());
    press(&mut rt, "files-archive-project");
    assert!(
        matches!(&recorder.sent.lock().unwrap()[..], [(_, Command::ProjectArchive { project, archived: true })] if project.as_str() == "p-ftll")
    );
}

#[test]
fn the_tree_loads_each_folder_when_it_opens() {
    let (mut rt, recorder, _) = runtime();
    chord(&mut rt, 'f', false, true);
    let listed = recorder.files();
    let [(root, files::Command::List { dir, .. })] = listed.as_slice() else {
        panic!("one listing of the root: {listed:?}")
    };
    assert_eq!(dir, "");
    let request = root.clone();
    // Finish the panel entrance before the root listing answers.
    rt.settle_all();
    frame(&mut rt);
    rt.update(move |s, tx| {
        let failure = Update::Failed {
            request,
            command: None,
            error: RpcError::new(ErrorCode::Unreachable, "The machine is offline."),
        };
        crate::motion::apply(s, failure, tx);
    });
    frame(&mut rt);
    frame(&mut rt);
    let opacity = rt.presented("files-failed").unwrap().1;
    assert!(opacity > 0. && opacity < 1., "root error opacity {opacity}");
    assert!(rt.find("banner").is_none(), "the folder explains its own failure");
    press(&mut rt, "files-retry");
    assert!(rt.find("files-loading").is_some() && rt.find("files-empty").is_none());
    let retry = recorder.files();
    let [(root, files::Command::List { dir, .. })] = retry.as_slice() else {
        panic!("one retry of the root")
    };
    assert_eq!(dir, "");
    let entry = |name: &str, kind| Entry {
        name: name.into(),
        kind,
        size: 0,
        ignored: false,
    };
    reply(
        &mut rt,
        root,
        files::Reply::Entries {
            dir: String::new(),
            entries: vec![entry("src", EntryKind::Dir), entry("README.md", EntryKind::File)],
            truncated: false,
        },
    );
    assert!(rt.find("tree-src").is_some() && rt.find("tree-README.md").is_some());
    press(&mut rt, "files-root");
    assert!(rt.find("tree-src").is_none());
    press(&mut rt, "files-root");
    press(&mut rt, "files-copy-root");
    assert_eq!(
        rt.take_copy_request().unwrap().content().text(),
        rt.state
            .thread_folder(rt.state.selected.as_ref().unwrap())
            .unwrap()
    );
    assert!(recorder.files().is_empty(), "nothing loads until a folder opens");
    press(&mut rt, "tree-src");
    // A pending child must never make the next sibling look like part of src.
    rt.settle_all();
    frame(&mut rt);
    let bounds = |rt: &Runtime<State>, key: &str| rt.presented(key).unwrap().0;
    let folder = bounds(&rt, "tree-name-src");
    let loading = bounds(&rt, "tree-status");
    let sibling = bounds(&rt, "tree-name-README.md");
    assert_eq!(folder[0], sibling[0]);
    assert!(loading[0] > folder[0] && folder[1] < loading[1] && loading[1] < sibling[1]);
    let listed = recorder.files();
    let [(src, files::Command::List { dir, .. })] = listed.as_slice() else {
        panic!("one listing of src: {listed:?}")
    };
    assert_eq!(dir, "src");
    reply(
        &mut rt,
        src,
        files::Reply::Entries {
            dir: "src".into(),
            entries: vec![entry("main.rs", EntryKind::File)],
            truncated: false,
        },
    );
    assert!(rt.find("tree-src/main.rs").is_some());
    rt.settle_all();
    frame(&mut rt);
    assert!(rt.find("tree-status").is_none());
    assert_eq!(bounds(&rt, "tree-name-README.md")[0], folder[0]);
    assert!(bounds(&rt, "tree-name-src/main.rs")[0] > folder[0]);
    // Closing and opening again uses what loaded.
    press(&mut rt, "tree-src");
    assert!(rt.find("tree-src/main.rs").is_none());
    press(&mut rt, "tree-src");
    assert!(rt.find("tree-src/main.rs").is_some());
    assert!(recorder.files().is_empty());
}

#[test]
fn empty_and_failed_folders_stay_inside_the_checkout_and_can_be_retried() {
    let (mut rt, recorder, _) = runtime();
    chord(&mut rt, 'f', false, true);
    let listing = || {
        let requests = recorder.files();
        let [(id, files::Command::List { dir, .. })] = requests.as_slice() else {
            panic!("one folder request: {requests:?}");
        };
        (id.clone(), dir.clone())
    };
    let entries = |dir: &str, entries| files::Reply::Entries {
        dir: dir.into(),
        entries,
        truncated: false,
    };
    let (root, _) = listing();
    reply(&mut rt, &root, entries("", vec![]));
    assert!(rt.find("files-up").is_none());
    press(&mut rt, "files-refresh");
    let (root, dir) = listing();
    assert!(dir.is_empty());
    reply(
        &mut rt,
        &root,
        entries(
            "",
            vec![Entry {
                name: "docs".into(),
                kind: EntryKind::Dir,
                size: 0,
                ignored: false,
            }],
        ),
    );
    press(&mut rt, "tree-docs");
    let (request, _) = listing();
    rt.update(move |s, _| {
        s.apply(Update::Failed {
            request,
            command: None,
            error: RpcError::new(ErrorCode::Unreachable, "Machine offline"),
        })
    });
    frame(&mut rt);
    press(&mut rt, "files-retry");
    let (retry, dir) = listing();
    assert_eq!(dir, "docs");
    reply(&mut rt, &retry, entries("docs", vec![]));
    assert!(rt.find("files-empty").is_some());
    press(&mut rt, "files-up");
    assert!(rt.find("tree-docs").is_some());
    assert!(recorder.files().is_empty());
}

#[test]
fn a_save_with_a_stale_hash_is_refused_with_a_clear_message() {
    let (mut rt, recorder, _) = runtime();
    rt.update(|s: &mut State, _| s.files_open("src/main.rs", None));
    frame(&mut rt);
    let (read, _) = recorder
        .files()
        .into_iter()
        .find(|(_, c)| matches!(c, files::Command::Read { .. }))
        .unwrap();
    reply(&mut rt, &read, content("src/main.rs", "fn main() {}\n"));
    press(&mut rt, "files-edit");
    assert!(rt.find(super::viewer::EDITOR).is_some());
    typed(&mut rt, "// mine\n");
    chord(&mut rt, 's', false, false);
    let (save, command) = recorder
        .files()
        .into_iter()
        .find(|(_, c)| matches!(c, files::Command::Write { .. }))
        .expect("⌘S saves");
    let files::Command::Write { base, text, .. } = command else {
        unreachable!()
    };
    assert_eq!(
        base, "hash-of-src/main.rs",
        "the save names the hash it was read with"
    );
    assert!(text.contains("// mine"));
    let update = Update::Failed {
        request: save,
        command: None,
        error: RpcError::new(
            ErrorCode::Conflict,
            "This file changed on disk since you opened it.",
        ),
    };
    rt.update(move |s, _| s.apply(update));
    frame(&mut rt);
    assert!(rt.find("files-save-error").is_some(), "the refusal says why");
    assert!(rt.find("files-reload").is_some());
    let edit = rt
        .state
        .files
        .viewer
        .as_ref()
        .and_then(|v| v.edit.as_ref())
        .map(|e| e.text.clone());
    assert!(edit.is_some_and(|t| t.contains("// mine")), "the edit is kept");
}

#[test]
fn save_acknowledges_only_the_submitted_text_and_keeps_a_later_edit() {
    let (mut rt, recorder, _) = runtime();
    rt.update(|s, _| s.files_open("src/main.rs", None));
    frame(&mut rt);
    let (read, _) = recorder
        .files()
        .into_iter()
        .find(|(_, c)| matches!(c, files::Command::Read { .. }))
        .unwrap();
    reply(&mut rt, &read, content("src/main.rs", "fn main() {}"));
    press(&mut rt, "files-edit");
    typed(&mut rt, "// first");
    chord(&mut rt, 's', false, false);
    let (save, files::Command::Write { text, .. }) = recorder.files().remove(0) else {
        panic!("the first draft was sent")
    };
    typed(&mut rt, " draft");
    chord(&mut rt, 's', false, false);
    assert!(recorder.files().is_empty(), "one write at a time");
    reply(
        &mut rt,
        &save,
        files::Reply::Written {
            hash: "saved".into(),
            size: text.len() as u64,
        },
    );
    let viewer = rt.state.files.viewer.as_ref().unwrap();
    assert_eq!(viewer.text.as_deref(), Some(text.as_str()));
    assert!(viewer.edit.as_ref().unwrap().text.contains(" draft"));
    chord(&mut rt, 'p', false, false);
    assert!(!rt.state.files.goto.open);
    assert!(rt.find("files-notice").is_some());
    press(&mut rt, "files-save");
    let (_, files::Command::Write { text, base, .. }) = recorder.files().remove(0) else {
        panic!("the later draft was sent")
    };
    assert!(text.contains(" draft"));
    assert_eq!(base, "saved");
}

#[test]
fn previews_switch_between_markdown_and_source_and_fit_and_actual_size() {
    let (mut rt, recorder, _) = runtime();
    rt.update(|s, _| {
        super::scenes::markdown(s);
    });
    frame(&mut rt);
    assert!(rt.find("files-markdown").is_some());
    press(&mut rt, "files-markdown-source");
    assert!(rt.find("chunk-0").is_some());
    press(&mut rt, "files-open-in-more");
    press(&mut rt, "open-in-zed");
    assert!(recorder.files().iter().any(|(_, cmd)| matches!(cmd,
        files::Command::Open { path, editor, .. } if path == "README.md" && editor == "zed"
    )));
    rt.update(|s, _| {
        s.files.set_waker(Arc::new(|| {}));
        super::scenes::image(s);
    });
    let image = rt.state.files.viewer.as_ref().unwrap().image.as_ref().unwrap();
    let [w, h] = image.wait().unwrap();
    frame(&mut rt);
    press(&mut rt, "files-zoom-100%");
    let rect = rt.presented("files-image").unwrap().0;
    assert_eq!([rect[2], rect[3]], [w as f32, h as f32]);
    press(&mut rt, "files-zoom-Fit");
    assert!(rt.find("files-image-fit").is_some());
}

#[test]
fn tab_switching_and_reopen_last_persist_across_launches() {
    let (mut rt, _, saved) = runtime();
    chord(&mut rt, 'f', false, true);
    assert_eq!((rt.state.git.open, rt.state.git.tab), (true, Tab::Files));
    chord(&mut rt, ']', false, true);
    let after_files = rt.state.git.tab;
    assert_ne!(after_files, Tab::Files, "the next tab");
    chord(&mut rt, '[', false, true);
    assert_eq!(rt.state.git.tab, Tab::Files, "and back");
    // Closed, then reopened on the tab it last showed.
    chord(&mut rt, 'b', false, true);
    assert!(!rt.state.git.open);
    chord(&mut rt, 'b', false, true);
    assert_eq!((rt.state.git.open, rt.state.git.tab), (true, Tab::Files));
    rt.update(|s: &mut State, _| s.panel.width = Some(612.0));
    frame(&mut rt);
    let written = saved
        .0
        .lock()
        .unwrap()
        .last()
        .cloned()
        .expect("the window's file was written");
    // The next launch reads it back.
    let remembered = Remembered::parse(&written);
    let mut next = State::default();
    next.remember(remembered);
    assert_eq!(next.git.tab, Tab::Files);
    assert_eq!(next.panel.width, Some(612.0));
    assert!(!next.git.open, "a launch starts with the panel closed");
}

/// Opening a 50,000-line file: the frame after its read arrives, under 16 ms.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --lib files::tests::open_budget -- --nocapture"
)]
fn open_budget() {
    let (mut rt, recorder, _) = runtime();
    let mut text = String::new();
    for n in 0..50_000 {
        text.push_str(&format!(
            "    let value_{n} = compute({n}, \"text\"); // line {n}\n"
        ));
    }
    let mut worst = std::time::Duration::ZERO;
    for round in 0..5 {
        rt.update(|s: &mut State, _| s.files_open("src/big.rs", None));
        frame(&mut rt);
        let (read, _) = recorder
            .files()
            .into_iter()
            .find(|(_, c)| matches!(c, files::Command::Read { .. }))
            .unwrap();
        let update = Update::Replied {
            request: read,
            reply: Reply::Workspace(content("src/big.rs", &text)),
        };
        let start = std::time::Instant::now();
        rt.update(move |s, _| s.apply(update));
        frame(&mut rt);
        let took = start.elapsed();
        assert!(rt.find("chunk-0").is_some());
        if round > 0 {
            worst = worst.max(took);
        }
    }
    println!("a 50,000-line file's first frame: worst {worst:?}");
    assert!(worst < std::time::Duration::from_millis(16), "{worst:?}");
}
