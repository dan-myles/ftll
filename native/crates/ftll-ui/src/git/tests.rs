//! Source control driven like a user on a headless runtime: open the panel, switch diff kinds,
//! split, find, keys, the branch picker, moving a new thread to a worktree, and deleting a
//! thread alone in its worktree.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use ftll_client::{Outbox, Topic, Update};
use ftll_protocol::git::{DIRTY_WORKTREE, Diff, DiffKind, GitRef, GitStatus, Workspace, WorkspaceChoice};
use ftll_protocol::{Command, ErrorCode, Reply, RequestId, RpcError, StreamItem, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime, TextEdit};
use rune_kit::diff::DiffMode;

use super::{Choice, Load, Remove, scenes};
use crate::app::{self, State};
use crate::view;

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<(RequestId, Command)>>,
    next: Mutex<u64>,
}

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut next = self.next.lock().unwrap();
        *next += 1;
        let id = RequestId(format!("r{next}"));
        self.sent.lock().unwrap().push((id.clone(), command));
        id
    }

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}
}

impl Recorder {
    fn take(&self) -> Vec<(RequestId, Command)> {
        std::mem::take(&mut self.sent.lock().unwrap())
    }

    /// The last command sent that `pick` accepts, with its id.
    fn last(&self, pick: impl Fn(&Command) -> bool) -> Option<(RequestId, Command)> {
        self.take().into_iter().rev().find(|(_, c)| pick(c))
    }
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1440.0, 900.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    (rt, recorder)
}

fn frame(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    frame(rt);
}

fn key(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    frame(rt);
}

fn cmd() -> Mods {
    Mods {
        cmd: true,
        ..Mods::default()
    }
}

fn reply(rt: &mut Runtime<State>, id: &RequestId, reply: Reply) {
    let update = Update::Replied {
        request: id.clone(),
        reply,
    };
    rt.update(move |s, _| s.apply(update));
    frame(rt);
}

fn fail(rt: &mut Runtime<State>, id: &RequestId, code: ErrorCode, message: &str) {
    let update = Update::Failed {
        request: id.clone(),
        command: None,
        error: RpcError::new(code, message),
    };
    rt.update(move |s, _| s.apply(update));
    frame(rt);
}

fn diff_of(kind: DiffKind, patch: &str) -> Reply {
    Reply::Diff {
        diff: Box::new(Diff {
            kind,
            from: "Start of turn".into(),
            to: "Now".into(),
            files: scenes::files(patch),
            blob: None,
        }),
    }
}

fn status(s: &mut State) {
    s.apply(Update::Stream {
        topic: Topic::Thread("t-stream".into()),
        item: StreamItem::Git(GitStatus {
            workspace: "/Users/you/src/ftll".into(),
            repo: true,
            branch: Some("main".into()),
            ..GitStatus::default()
        }),
    });
}

fn streaming_with_status(s: &mut State) {
    crate::scenes::streaming(s);
    status(s);
}

#[test]
fn mod_d_opens_the_panel_on_the_latest_turn_and_shows_its_diff() {
    let (mut rt, sent) = runtime(streaming_with_status);
    assert!(rt.find(super::panel::PANEL).is_none());
    key(&mut rt, Key::Command('d'), cmd());
    assert!(rt.find(super::panel::PANEL).is_some());
    let (id, command) = sent
        .last(|c| matches!(c, Command::GitDiff { .. }))
        .expect("a diff asked");
    assert_eq!(
        command,
        Command::GitDiff {
            thread: "t-stream".into(),
            diff: DiffKind::Turn { run: "r1".into() },
        }
    );
    assert!(rt.find("diff-note").is_some(), "loading until it answers");
    reply(
        &mut rt,
        &id,
        diff_of(DiffKind::Turn { run: "r1".into() }, scenes::PATCH),
    );
    assert_eq!(rt.state.git.load, Load::Shown);
    assert_eq!(rt.state.git.diff.files().len(), 5);
    assert!(rt.find("diff-stat").is_some());
    let shown = rt.state.git.shown.as_ref().unwrap();
    assert_eq!((shown.files, shown.additions, shown.deletions), (5, 14, 4));
    // mod+D again closes it.
    key(&mut rt, Key::Command('d'), cmd());
    assert!(rt.find(super::panel::PANEL).is_none());
}

#[test]
fn switching_kinds_asks_again_and_drops_the_answer_to_the_old_kind() {
    let (mut rt, sent) = runtime(streaming_with_status);
    key(&mut rt, Key::Command('d'), cmd());
    let (turn, _) = sent.last(|c| matches!(c, Command::GitDiff { .. })).unwrap();
    press(&mut rt, "diff-turn");
    press(&mut rt, "diff-kind-Uncommitted");
    // The turn's diff answers late: it is for a choice no longer shown.
    reply(
        &mut rt,
        &turn,
        diff_of(DiffKind::Turn { run: "r1".into() }, scenes::PATCH),
    );
    assert_eq!(rt.state.git.shown, None);
    frame(&mut rt);
    let (id, command) = sent.last(|c| matches!(c, Command::GitDiff { .. })).unwrap();
    assert!(matches!(
        command,
        Command::GitDiff {
            diff: DiffKind::Uncommitted,
            ..
        }
    ));
    reply(&mut rt, &id, diff_of(DiffKind::Uncommitted, scenes::PATCH));
    assert_eq!(rt.state.git.shown.as_ref().unwrap().kind, DiffKind::Uncommitted);

    press(&mut rt, "diff-turn");
    press(&mut rt, "diff-kind-Branch");
    frame(&mut rt);
    assert!(
        sent.last(|c| matches!(
            c,
            Command::GitDiff {
                diff: DiffKind::Branch,
                ..
            }
        ))
        .is_some()
    );

    // Commits list, then one commit's diff, then back.
    press(&mut rt, "diff-turn");
    press(&mut rt, "diff-kind-Commits");
    frame(&mut rt);
    let (id, _) = sent
        .last(|c| matches!(c, Command::GitCommits { .. }))
        .expect("commits asked");
    let commit = ftll_protocol::git::Commit {
        sha: "a".repeat(40),
        short: "aaaaaaa".into(),
        subject: "Answers reach the captain".into(),
        author: "Ada".into(),
        at: 0,
    };
    reply(
        &mut rt,
        &id,
        Reply::Commits {
            commits: vec![commit],
        },
    );
    press(&mut rt, "commit-aaaaaaa");
    frame(&mut rt);
    let (_, command) = sent.last(|c| matches!(c, Command::GitDiff { .. })).unwrap();
    assert!(matches!(
        command,
        Command::GitDiff {
            diff: DiffKind::Commit { .. },
            ..
        }
    ));
    assert!(rt.find("diff-commits-back").is_some());
    press(&mut rt, "diff-commits-back");
    assert_eq!(rt.state.git.chosen, Some(Choice::Commits));
}

#[test]
fn another_thread_selected_drops_a_diff_asked_for_the_first() {
    let (mut rt, sent) = runtime(streaming_with_status);
    key(&mut rt, Key::Command('d'), cmd());
    let (id, _) = sent.last(|c| matches!(c, Command::GitDiff { .. })).unwrap();
    rt.update(|s, _| s.select("t-sqlite".into()));
    frame(&mut rt);
    reply(
        &mut rt,
        &id,
        diff_of(DiffKind::Turn { run: "r1".into() }, scenes::PATCH),
    );
    assert_eq!(
        rt.state.git.shown, None,
        "the old thread's diff never shows on this one"
    );
}

#[test]
fn split_and_unified_toggle() {
    let (mut rt, _) = runtime(scenes::diff_turn);
    assert_eq!(rt.state.git.diff.mode(), DiffMode::Unified);
    press(&mut rt, "diff-mode-Split");
    assert_eq!(rt.state.git.diff.mode(), DiffMode::Split);
    for _ in 0..30 {
        frame(&mut rt);
    }
    let elements = rt.elements();
    let [x, _, width, _] = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("diff-content"))
        .unwrap()
        .rect;
    let mid = x + width / 2.;
    for (tail, left, right) in [("a: Answer) {", x, mid), ("-> Effects {", mid, x + width)] {
        let [start, _, w, h] = elements
            .iter()
            .find(|e| {
                !e.exiting
                    && e.text
                        .as_deref()
                        .is_some_and(|line| line.contains("pub fn answer") && line.ends_with(tail))
            })
            .unwrap()
            .rect;
        assert!(
            start >= left && start + w <= right + 1. && h > 35.,
            "{tail} must wrap inside its half at 1440 pt, got {start} {w} {h} in {left}..{right}"
        );
    }
    press(&mut rt, "diff-mode-Unified");
    assert_eq!(rt.state.git.diff.mode(), DiffMode::Unified);
}

#[test]
fn empty_diffs_keep_navigation_without_counts_or_line_controls() {
    let (mut rt, sent) = runtime(scenes::diff_empty);
    assert!(rt.find("diff-note").is_some() && rt.find("diff-refresh").is_some());
    for key in [
        "diff-stat",
        "diff-mode-Unified",
        "diff-mode-Split",
        "diff-find-open",
    ] {
        assert!(rt.find(key).is_none(), "{key}");
    }
    press(&mut rt, "diff-view-branch");
    assert!(
        sent.last(|c| matches!(
            c,
            Command::GitDiff {
                diff: DiffKind::Branch,
                ..
            }
        ))
        .is_some()
    );
}

#[test]
fn diff_find_reports_nonoverlapping_byte_ranges_on_both_sides() {
    use rune_kit::diff::{DiffState, FileDiff, LineRef, Side};

    let diff = DiffState::new(vec![FileDiff::between(
        Some("a".into()),
        Some("a".into()),
        "AaAaA\n",
        "🦀 aA ÉÉ\nlong repeated prefix long repeated prefix\n",
    )]);
    let old = LineRef::new(Side::Old, 1);
    let new = LineRef::new(Side::New, 1);
    assert_eq!(
        super::search(&diff, "aA"),
        [(0, old, 0..2), (0, old, 2..4), (0, new, 5..7)]
    );
    assert_eq!(super::search(&diff, "éé"), [(0, new, 8..12)]);
    assert_eq!(
        super::search(&diff, "LONG repeated prefix long repeated prefix"),
        [(0, LineRef::new(Side::New, 2), 0..41)]
    );
    assert!(super::search(&diff, "").is_empty());
}

#[test]
fn find_marks_matches_steps_through_them_and_escape_closes_it() {
    let (mut rt, _) = runtime(scenes::diff_turn);
    press(&mut rt, "diff-find-open");
    assert!(rt.find("diff-find").is_some());
    rt.state.git.find.as_mut().unwrap().query = TextEdit::new("Answered");
    frame(&mut rt);
    press(&mut rt, "diff-find-next");
    let find = rt.state.git.find.as_ref().unwrap();
    assert_eq!(find.hits.len(), 2, "the removed line and the added one");
    assert_eq!(find.current, 0);
    let (file, at) = find.hits[0];
    assert_eq!(rt.state.git.marks(file, at).len(), 1);
    press(&mut rt, "diff-find-next");
    assert_eq!(rt.state.git.find.as_ref().unwrap().current, 1);
    press(&mut rt, "diff-find-prev");
    assert_eq!(rt.state.git.find.as_ref().unwrap().current, 0);
    press(&mut rt, "diff-find-input-clear");
    assert!(rt.state.git.marks(file, at).is_empty());
    // Focus is in the find field, inside the panel: Escape closes find, not the panel.
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.git.find.is_none());
    assert!(rt.state.git.open);
}

#[test]
fn keys_move_through_files_and_hunks_in_the_focused_diff() {
    let (mut rt, _) = runtime(scenes::diff_large);
    let settle = |rt: &mut Runtime<State>| {
        for _ in 0..30 {
            frame(rt);
        }
    };
    settle(&mut rt);
    rt.update(|_, tx| tx.focus(super::panel::DIFF, false));
    settle(&mut rt);
    assert_eq!(rt.state.git.diff.visible_file(), 0);
    key(&mut rt, Key::Text("]".into()), Mods::default());
    settle(&mut rt);
    assert_eq!(rt.state.git.diff.visible_file(), 1, "] moves to the next file");
    key(&mut rt, Key::Text("]".into()), Mods::default());
    settle(&mut rt);
    assert_eq!(rt.state.git.diff.visible_file(), 2);
    key(&mut rt, Key::Text("[".into()), Mods::default());
    settle(&mut rt);
    assert_eq!(rt.state.git.diff.visible_file(), 1, "[ moves back");
}

#[test]
fn find_wraps_back_to_a_collapsed_file_beyond_the_preview() {
    let (mut rt, _) = runtime(scenes::diff_large);
    rt.update(|s, _| {
        s.set_split(true);
        s.open_diff_find();
        s.git.diff.set_collapsed(39, true);
        s.git.find.as_mut().unwrap().query = TextEdit::new("context_line(499)");
    });
    frame(&mut rt);
    press(&mut rt, "diff-find-next");
    press(&mut rt, "diff-find-prev");
    assert!(!rt.state.git.diff.collapsed(39));
    assert_eq!(rt.state.git.find.as_ref().unwrap().current, 39);
    let (x, y) = rt.find("df39.c500").expect("last match mounted");
    assert!(rt.contains("git-diff", x, y), "last match outside the diff");
    press(&mut rt, "diff-find-next");
    assert_eq!(rt.state.git.find.as_ref().unwrap().current, 0);
    let (x, y) = rt.find("df0.c500").expect("first match mounted");
    assert!(rt.contains("git-diff", x, y), "first match outside the diff");
}

#[test]
fn the_branch_picker_lists_switches_and_makes_branches() {
    let (mut rt, sent) = runtime(streaming_with_status);
    press(&mut rt, "git-branch");
    let (id, command) = sent
        .last(|c| matches!(c, Command::GitRefs { .. }))
        .expect("refs asked");
    assert!(matches!(command, Command::GitRefs { query: None, .. }));
    sent.take();
    fail(&mut rt, &id, ErrorCode::Unreachable, "offline");
    key(&mut rt, Key::Enter, Mods::default());
    assert!(
        sent.take().is_empty(),
        "a failed lookup waits for an explicit retry"
    );
    press(&mut rt, "branch-retry");
    let (id, _) = sent.last(|c| matches!(c, Command::GitRefs { .. })).unwrap();
    let r = |name: &str, current: bool| GitRef {
        name: name.into(),
        remote: None,
        current,
        worktree: None,
        tracking: None,
        upstream: None,
        at: 0,
    };
    reply(
        &mut rt,
        &id,
        Reply::GitRefs {
            refs: vec![r("main", true), r("feat/a", false)],
            truncated: false,
        },
    );
    assert!(rt.find("branch-1").is_some());
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    let (switch, command) = sent
        .last(|c| matches!(c, Command::GitSwitch { .. }))
        .expect("a switch");
    assert_eq!(
        command,
        Command::GitSwitch {
            thread: "t-stream".into(),
            branch: "feat/a".into()
        }
    );
    reply(&mut rt, &switch, Reply::Accepted);
    assert!(rt.state.git.picker.is_none(), "a switch closes the picker");

    // Typing a name no branch has offers to make it.
    press(&mut rt, "git-branch");
    let (id, _) = sent
        .last(|c| matches!(c, Command::GitRefs { .. }))
        .expect("refs asked");
    reply(
        &mut rt,
        &id,
        Reply::GitRefs {
            refs: vec![r("main", true)],
            truncated: false,
        },
    );
    // Typing asks again once the list answers what was there before.
    rt.state.git.picker.as_mut().unwrap().query = TextEdit::new("fix/new thing");
    frame(&mut rt);
    let (id, command) = sent
        .last(|c| matches!(c, Command::GitRefs { .. }))
        .expect("refs asked again");
    assert!(matches!(command, Command::GitRefs { query: Some(q), .. } if q == "fix/new thing"));
    reply(
        &mut rt,
        &id,
        Reply::GitRefs {
            refs: vec![],
            truncated: false,
        },
    );
    assert!(rt.find("branch-create").is_some());
    press(&mut rt, "branch-query-clear");
    assert!(rt.find("branch-create").is_none());
    key(&mut rt, Key::Enter, Mods::default());
    let reset = sent.take();
    assert!(
        !reset
            .iter()
            .any(|(_, c)| matches!(c, Command::GitBranchCreate { .. } | Command::GitSwitch { .. }))
    );
    let (id, _) = reset
        .iter()
        .find(|(_, c)| matches!(c, Command::GitRefs { query: None, .. }))
        .unwrap();
    reply(
        &mut rt,
        id,
        Reply::GitRefs {
            refs: vec![r("main", true)],
            truncated: false,
        },
    );
    key(&mut rt, Key::Text("fix/new thing".into()), Mods::default());
    let (id, _) = sent.last(|c| matches!(c, Command::GitRefs { .. })).unwrap();
    reply(
        &mut rt,
        &id,
        Reply::GitRefs {
            refs: Vec::new(),
            truncated: false,
        },
    );
    key(&mut rt, Key::Enter, Mods::default());
    assert!(rt.find("branch-name").is_some());
    press(&mut rt, "branch-base");
    let (id, _) = sent.last(|c| matches!(c, Command::GitRefs { .. })).unwrap();
    reply(
        &mut rt,
        &id,
        Reply::GitRefs {
            refs: vec![r("feat/a", true), r("main", false)],
            truncated: false,
        },
    );
    press(&mut rt, "branch-1");
    press(&mut rt, "branch-switch");
    press(&mut rt, "branch-confirm");
    let (_, command) = sent
        .last(|c| matches!(c, Command::GitBranchCreate { .. }))
        .expect("a create");
    assert!(
        matches!(command, Command::GitBranchCreate { name, from:Some(base),stay:true,.. } if name == "fix/new-thing" && base=="main")
    );
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.git.picker.is_none());
}

#[test]
fn a_refused_switch_opens_the_edited_files_and_the_worktree_bar_opens_files() {
    let (mut rt, sent) = runtime(scenes::branch_picker);
    let elements = rt.elements();
    let bounds = |key: &str| {
        elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap()
            .rect
    };
    let [_, list, _, height] = bounds("branch-scroll");
    let [_, create, _, row] = bounds("branch-create");
    assert!(
        create >= list + height - 1. && create + row <= 900.,
        "Create stays outside the scrolling branch list"
    );
    press(&mut rt, "branch-1");
    let (id, _) = sent.last(|c| matches!(c, Command::GitSwitch { .. })).unwrap();
    fail(
        &mut rt,
        &id,
        ErrorCode::Conflict,
        ftll_protocol::git::DIRTY_SWITCH,
    );
    assert!(rt.find("branch-conflict").is_some());
    press(&mut rt, "branch-review");
    assert!(rt.state.git.picker.is_none());
    assert_eq!(rt.state.git_choice(), Choice::Uncommitted);
    let (mut rt, _) = runtime(scenes::worktree_bar);
    press(&mut rt, "worktree-open");
    assert!(rt.state.git.open && rt.state.git.tab == super::Tab::Files);
}

#[test]
fn a_new_thread_moves_to_a_new_worktree_keeping_its_draft() {
    let (mut rt, sent) = runtime(scenes::workspace_menu);
    rt.state.composer.set_draft("half a thought");
    let old = rt.state.selected.clone().unwrap();
    let project = rt.state.selected_project().unwrap();
    frame(&mut rt);
    assert!(rt.find("workspace-new").is_some());
    press(&mut rt, "workspace-new");
    let (id, command) = sent
        .last(|c| matches!(c, Command::ThreadCreate { .. }))
        .expect("a create");
    assert!(matches!(
        command,
        Command::ThreadCreate {
            workspace: WorkspaceChoice::NewWorktree { base: None },
            ..
        }
    ));
    let mut thread = rt.state.store.shell.thread(&old).cloned().unwrap();
    thread.id = "t-new".into();
    thread.workspace = Some(Box::new(Workspace {
        path: "/Users/you/.ftll/worktrees/ftll/thread-1".into(),
        worktree: true,
        parked: None,
        repositories: Vec::new(),
    }));
    reply(&mut rt, &id, Reply::Thread { thread });
    assert_eq!(rt.state.selected, Some("t-new".into()));
    assert_eq!(rt.state.composer.draft.text, "half a thought");
    let deleted = sent.last(|c| matches!(c, Command::ThreadDelete { .. }));
    assert_eq!(
        deleted.map(|(_, c)| c),
        Some(Command::ThreadDelete { thread: old })
    );
    // New threads in this project now start in a worktree too.
    assert_eq!(
        rt.state.new_thread_workspace(&project),
        WorkspaceChoice::NewWorktree { base: None }
    );
    // F3: and after a relaunch, from what the window kept; other projects keep the device's.
    let kept = crate::keys::Remembered::parse(&rt.state.keys.remembered.write());
    let mut relaunched = crate::app::State::default();
    relaunched.remember(kept);
    assert_eq!(
        relaunched.new_thread_workspace(&project),
        WorkspaceChoice::NewWorktree { base: None }
    );
    assert_eq!(
        relaunched.new_thread_workspace(&"p-other".into()),
        WorkspaceChoice::Local
    );
}

#[test]
fn moving_a_draft_keeps_its_machine_and_a_late_reply_cannot_discard_context() {
    let (mut rt, sent) = runtime(scenes::workspace_menu);
    let old = rt.state.selected.clone().unwrap();
    let mut current = rt.state.store.shell.thread(&old).cloned().unwrap();
    current.machine = Some("studio".into());
    *rt.state
        .store
        .shell
        .threads
        .iter_mut()
        .find(|t| t.id == old)
        .unwrap() = current.clone();
    rt.state.composer.set_draft("Review the result");
    press(&mut rt, "workspace-new");
    use ftll_protocol::placement::{Command as Placement, Place};
    let (id, command) = sent
        .last(|c| matches!(c, Command::Placement(Placement::ThreadCreate { .. })))
        .unwrap();
    assert!(
        matches!(command,Command::Placement(Placement::ThreadCreate {on:Place::Machine{machine},..}) if machine.as_str()=="studio")
    );
    rt.state.composer.mentions.push("config.toml".into());
    current.id = "another".into();
    reply(&mut rt, &id, Reply::Thread { thread: current });
    assert_eq!(rt.state.selected.as_ref(), Some(&old));
    assert_eq!(rt.state.composer.draft.text, "Review the result");
    assert_eq!(rt.state.composer.mentions, ["config.toml"]);
    assert!(sent.last(|c| matches!(c, Command::ThreadDelete { .. })).is_none());
}

#[test]
fn a_thread_with_messages_keeps_its_workspace() {
    let (mut rt, sent) = runtime(streaming_with_status);
    press(&mut rt, "git-workspace");
    assert!(rt.find("workspace-new").is_none(), "only an explanation");
    assert!(
        sent.take()
            .iter()
            .all(|(_, c)| !matches!(c, Command::ThreadCreate { .. }))
    );
}

fn alone_in_a_worktree(s: &mut State) {
    streaming_with_status(s);
    let thread = s
        .store
        .shell
        .threads
        .iter_mut()
        .find(|t| t.id.as_str() == "t-sqlite")
        .unwrap();
    thread.workspace = Some(Box::new(Workspace {
        path: "/Users/you/.ftll/worktrees/ftll/sqlite".into(),
        worktree: true,
        parked: None,
        repositories: Vec::new(),
    }));
}

#[test]
fn deleting_a_thread_alone_in_its_worktree_asks_and_never_discards_work_unasked() {
    let (mut rt, sent) = runtime(alone_in_a_worktree);
    rt.update(|s, _| s.ask_delete("t-sqlite".into()));
    frame(&mut rt);
    press(&mut rt, "confirm-delete-yes");
    assert!(matches!(rt.state.git.remove, Some(Remove::Ask { .. })));
    // Git actions: asking whether the machine can open pull requests is a read.
    assert!(
        sent.take()
            .iter()
            .all(|(_, c)| matches!(c, Command::GitForge { .. })
                // Projects and scripts: its scripts and clones, also reads.
                || matches!(c, Command::Repo(r) if r.is_read())),
        "nothing is deleted before the answer"
    );
    assert!(rt.find("worktree-delete").is_none());
    press(&mut rt, "worktree-toggle");
    press(&mut rt, "worktree-delete");
    let (id, command) = sent
        .last(|c| matches!(c, Command::GitWorktreeRemove { .. }))
        .unwrap();
    assert_eq!(
        command,
        Command::GitWorktreeRemove {
            thread: "t-sqlite".into(),
            force: false
        }
    );
    fail(&mut rt, &id, ErrorCode::Conflict, DIRTY_WORKTREE);
    assert!(matches!(rt.state.git.remove, Some(Remove::Dirty { .. })));
    let reads = sent.take();
    assert!(
        matches!(reads.as_slice(),[(_,Command::GitDiff {thread,diff:DiffKind::Uncommitted})] if thread.as_str()=="t-sqlite"),
        "the thread stays until the second answer"
    );
    reply(
        &mut rt,
        &reads[0].0,
        diff_of(DiffKind::Uncommitted, scenes::PATCH),
    );
    assert!(rt.find("worktree-edit-0").is_some());
    press(&mut rt, "worktree-delete");
    let (id, command) = sent
        .last(|c| matches!(c, Command::GitWorktreeRemove { .. }))
        .unwrap();
    assert_eq!(
        command,
        Command::GitWorktreeRemove {
            thread: "t-sqlite".into(),
            force: true
        }
    );
    reply(&mut rt, &id, Reply::Accepted);
    let deleted = sent.last(|c| matches!(c, Command::ThreadDelete { .. }));
    assert_eq!(
        deleted.map(|(_, c)| c),
        Some(Command::ThreadDelete {
            thread: "t-sqlite".into()
        })
    );
    assert!(rt.state.git.remove.is_none());
}

#[test]
fn keeping_the_worktree_deletes_only_the_thread_and_cancel_deletes_nothing() {
    let (mut rt, sent) = runtime(alone_in_a_worktree);
    rt.update(|s, _| s.ask_delete("t-sqlite".into()));
    frame(&mut rt);
    press(&mut rt, "confirm-delete-yes");
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.git.remove.is_none());
    // Git actions: asking whether the machine can open pull requests is a read.
    assert!(
        sent.take()
            .iter()
            .all(|(_, c)| matches!(c, Command::GitForge { .. })
                // Projects and scripts: its scripts and clones, also reads.
                || matches!(c, Command::Repo(r) if r.is_read())),
        "cancel deletes nothing"
    );

    rt.update(|s, _| s.ask_delete("t-sqlite".into()));
    frame(&mut rt);
    press(&mut rt, "confirm-delete-yes");
    press(&mut rt, "worktree-keep");
    let commands: Vec<_> = sent.take().into_iter().map(|(_, c)| c).collect();
    assert_eq!(
        commands,
        [Command::ThreadDelete {
            thread: "t-sqlite".into()
        }]
    );
}

#[test]
fn a_changed_status_reloads_a_live_diff() {
    let (mut rt, sent) = runtime(streaming_with_status);
    key(&mut rt, Key::Command('d'), cmd());
    press(&mut rt, "diff-turn");
    press(&mut rt, "diff-kind-Uncommitted");
    frame(&mut rt);
    let (id, _) = sent.last(|c| matches!(c, Command::GitDiff { .. })).unwrap();
    reply(&mut rt, &id, diff_of(DiffKind::Uncommitted, scenes::PATCH));
    rt.update(|s, _| {
        s.apply(Update::Stream {
            topic: Topic::Thread("t-stream".into()),
            item: StreamItem::Git(GitStatus {
                workspace: "/Users/you/src/ftll".into(),
                repo: true,
                branch: Some("main".into()),
                untracked: 1,
                ..GitStatus::default()
            }),
        })
    });
    frame(&mut rt);
    frame(&mut rt);
    let again = sent.last(|c| {
        matches!(
            c,
            Command::GitDiff {
                diff: DiffKind::Uncommitted,
                ..
            }
        )
    });
    assert!(again.is_some(), "the uncommitted diff is read again");
}

/// Scrolling a 20,000-line diff: only what is on screen is built. Run in release for the frame
/// numbers: `cargo test --release -p ftll-ui scrolling_a_20k -- --nocapture`.
#[test]
fn scrolling_a_20k_line_diff_stays_within_the_frame_budget() {
    let (mut rt, _) = runtime(scenes::diff_large);
    // The run ends, so only the diff moves: no thinking strip in the measure.
    rt.update(|s, _| {
        s.apply(Update::Stream {
            topic: Topic::Thread("t-stream".into()),
            item: StreamItem::Event(ftll_protocol::EventRecord {
                seq: ftll_protocol::Seq(100),
                at: 0,
                event: ftll_protocol::Event::RunFinished {
                    thread: "t-stream".into(),
                    run: "r1".into(),
                    outcome: ftll_protocol::RunOutcome::Completed,
                },
            }),
        })
    });
    let preview: usize = rt
        .state
        .git
        .diff
        .files()
        .iter()
        .flat_map(|f| &f.hunks)
        .map(|h| h.lines.len())
        .sum();
    assert_eq!(preview, super::preview::LIMIT);
    press(&mut rt, "diff-more");
    assert_eq!(rt.state.git.diff.files().len(), 40);
    let lines: usize = rt
        .state
        .git
        .diff
        .files()
        .iter()
        .map(|f| f.hunks.iter().map(|h| h.lines.len()).sum::<usize>())
        .sum();
    assert!(lines >= 20_000, "{lines} lines");
    for _ in 0..10 {
        frame(&mut rt);
    }
    let built = rt.elements().len();
    assert!(
        built < 3_000,
        "only rows near the viewport are built ({built} elements)"
    );
    let mut p99s = [0.0; 3];
    let speeds = [
        (0.0, "at rest"),
        (40.0, "40 pt a frame"),
        (120.0, "120 pt a frame"),
        (400.0, "400 pt a frame"),
    ];
    for (i, (speed, name)) in speeds.into_iter().enumerate() {
        // Debug builds assert no timing, so the fast tier scrolls a tenth as far.
        let frames = crate::tier::pick(60, 600);
        let mut samples = Vec::new();
        for n in 0..frames {
            let dy = if n < frames / 2 { speed } else { -speed };
            if speed > 0.0 {
                rt.wheel(1200.0, 500.0, dy);
            }
            let started = Instant::now();
            frame(&mut rt);
            samples.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        samples.sort_by(f64::total_cmp);
        let p50 = samples[samples.len() / 2];
        let p95 = samples[samples.len() * 95 / 100];
        let p99 = samples[samples.len() * 99 / 100];
        let max = samples[samples.len() - 1];
        println!(
            "20k-line diff in the app, {name}: p50 {p50:.3} ms, p95 {p95:.3} ms, p99 {p99:.3} ms, max {max:.3} ms over {frames} frames"
        );
        if i > 0 {
            p99s[i - 1] = p99;
        }
    }
    if !cfg!(debug_assertions) {
        // The app adds nothing to what rune-kit's diff view costs alone, measured here under the
        // same load; the 2 ms budget itself is in the report's release numbers.
        let floor = bare_diff_view_p99();
        for (app, bare) in p99s.iter().zip(floor) {
            assert!(
                *app <= bare * 1.5 + 0.5,
                "the panel's p99 {app:.3} ms is well over the bare view's {bare:.3} ms"
            );
        }
    }
}

/// The floor: rune-kit's `DiffView` alone on the same diff, in the same look, no app around it.
/// Returns p99 frame times at 40, 120 and 400 pt a frame.
fn bare_diff_view_p99() -> [f64; 3] {
    struct Bare {
        diff: rune_kit::diff::DiffState,
    }
    fn view(s: &Bare, _: &mut rune::Cx<Bare>) -> rune::El {
        let th = crate::theme::Theme::new(true);
        crate::theme::kit::diff_view(&th, "bare", |s: &Bare| &s.diff, |s: &mut Bare| &mut s.diff)
            .build(s, &crate::theme::kit::kit(&th))
    }
    let files = rune_kit::diff::parse(&scenes::large_patch(20_000, 40));
    let state = Bare {
        diff: rune_kit::diff::DiffState::new(files),
    };
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (460.0, 852.0), env);
    rt.frame(0.0);
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    let mut out = [0.0; 3];
    for (i, speed) in [40.0, 120.0, 400.0].into_iter().enumerate() {
        let mut samples = Vec::new();
        for n in 0..600 {
            rt.wheel(200.0, 400.0, if n < 300 { speed } else { -speed });
            let started = Instant::now();
            rt.frame(1.0 / 60.0);
            samples.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        samples.sort_by(f64::total_cmp);
        out[i] = samples[594];
        println!(
            "bare rune-kit DiffView, {speed} pt a frame: p50 {:.3} ms, p95 {:.3} ms, p99 {:.3} ms",
            samples[300], samples[570], samples[594]
        );
    }
    out
}

#[test]
fn grouped_workspace_lists_folders_and_only_offers_combined_diffs() {
    let (mut rt, sent) = runtime(scenes::grouped);
    let bar = rt.state.git_bar().unwrap();
    assert_eq!(bar.workspace, "2 repositories");
    assert!(!bar.movable && bar.branch.is_none() && rt.state.action_facts().is_none());
    press(&mut rt, "git-workspace");
    assert!(rt.state.git.menu.is_some());
    assert!(
        !sent
            .take()
            .iter()
            .any(|(_, c)| matches!(c, Command::GitWorktrees { .. }))
    );
    key(&mut rt, Key::Escape, Mods::default());
    key(&mut rt, Key::Command('d'), cmd());
    assert!(rt.find("diff-kind").is_some());
    press(&mut rt, "diff-turn");
    assert!(rt.find("diff-kind-Uncommitted").is_some());
    assert!(rt.find("diff-kind-Branch").is_none());
    assert!(rt.find("diff-kind-Commits").is_none());
}

#[test]
fn repositories_keep_the_group_private_and_ignore_a_closed_pages_reply() {
    let (mut rt, sent) = runtime(scenes::grouped);
    press(&mut rt, "git-workspace");
    press(&mut rt, "git-repositories");
    let (old, _) = sent
        .last(|c| {
            matches!(
                c,
                Command::GitDiff {
                    diff: DiffKind::Uncommitted,
                    ..
                }
            )
        })
        .unwrap();
    assert!(rt.find("worktree-current-1").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.git.overview.is_none());
    press(&mut rt, "git-workspace");
    press(&mut rt, "git-repositories");
    let (new, _) = sent.last(|c| matches!(c, Command::GitDiff { .. })).unwrap();
    let patch = "diff --git a/apps/website/a.rs b/apps/website/a.rs\n--- a/apps/website/a.rs\n+++ b/apps/website/a.rs\n@@ -1 +1 @@\n-first\n+last\n";
    reply(&mut rt, &new, diff_of(DiffKind::Uncommitted, patch));
    reply(&mut rt, &old, diff_of(DiffKind::Uncommitted, ""));
    assert_eq!(
        rt.state.git.overview.as_ref().unwrap().counts,
        [(0, 0, 0), (1, 1, 1)]
    );
    press(&mut rt, "repositories-add");
    assert_eq!(rt.state.settings.page, ftll_protocol::settings::Page::Worktrees);
    assert!(matches!(
        rt.state.settings.context,
        ftll_protocol::settings::Level::Project { .. }
    ));
}

#[test]
fn opening_another_worktree_keeps_the_original_thread_and_defaults() {
    let (mut rt, sent) = runtime(scenes::repositories);
    press(&mut rt, "worktree-open-0");
    assert_eq!(rt.state.selected.as_ref().unwrap().as_str(), "t-sqlite");
    assert!(!sent.take().iter().any(|(_, c)| matches!(
        c,
        Command::Placement(ftll_protocol::placement::Command::ThreadCreate { .. })
    )));
    let (mut rt, sent) = runtime(|s| {
        scenes::worktree_bar(s);
        s.store
            .shell
            .threads
            .iter_mut()
            .find(|t| t.id.as_str() == "t-stream")
            .unwrap()
            .machine = Some("Iris".into());
        s.open_repositories();
        s.git
            .overview
            .as_mut()
            .unwrap()
            .worktrees
            .push(ftll_protocol::git::WorktreeInfo {
                path: "/Users/you/.ftll/worktrees/ftll/relay".into(),
                branch: Some("ftll/relay".into()),
                head: None,
                main: false,
                ours: true,
            });
    });
    press(&mut rt, "worktree-open-0");
    let requests = sent.take();
    assert!(requests.iter().any(
        |(_, c)| matches!(c,Command::Placement(ftll_protocol::placement::Command::ThreadCreate {
        workspace:WorkspaceChoice::Worktree {path},on:ftll_protocol::placement::Place::Machine {machine},..
    }) if path.ends_with("/relay") && machine.as_str()=="Iris")
    ));
    assert!(
        !requests
            .iter()
            .any(|(_, c)| matches!(c, Command::ThreadDelete { .. }))
    );
    assert!(rt.state.git.defaults.is_empty());
}

#[test]
fn uncommitted_actions_open_a_line_comment_or_an_editable_commit() {
    let (mut rt, _) = runtime(scenes::diff_uncommitted);
    press(&mut rt, "diff-review");
    assert!(rt.state.scripts.review.draft.is_some());
    rt.update(|s, _| s.review_cancel());
    frame(&mut rt);
    press(&mut rt, "diff-commit");
    assert!(rt.state.git.actions.sheet.is_some());
}
