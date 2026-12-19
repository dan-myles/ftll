//! Snapshots of source control: the diff pane in each kind, split, find, the commit list, the
//! branch picker, the workspace menu, the worktree question, and a 20,000-line diff.

use ftll_client::{Topic, Update};
use ftll_protocol::git::{Commit, Diff, DiffFile, DiffKind, FileChange, GitRef, GitStatus, WorktreeInfo};
use ftll_protocol::{Reply, RequestId, StreamItem};

use super::{Choice, Menu, Picker, Remove, Tab};
use crate::app::State;

const THREAD: &str = "t-stream";

/// The patch the thread's latest turn made, as `git diff` prints it.
pub const PATCH: &str = "\
diff --git a/crates/ftll-commander/src/outbox.rs b/crates/ftll-commander/src/outbox.rs
index 1111111..2222222 100644
--- a/crates/ftll-commander/src/outbox.rs
+++ b/crates/ftll-commander/src/outbox.rs
@@ -39,12 +39,19 @@ use crate::decision::{Answer, DecisionId};

 impl Outbox {
-    pub fn answer(&mut self, id: DecisionId, a: Answer) {
-        self.pending.remove(&id);
+    pub fn answer(&mut self, id: DecisionId, a: Answer) -> Effects {
+        let Some(asked) = self.pending.remove(&id) else {
+            return Effects::none();
+        };
+        Effects::one(Effect::Deliver {
+            to: asked.from,
+            answer: a,
+        })
     }

     pub fn pending(&self) -> impl Iterator<Item = &Decision> {
         self.pending.values()
     }
 }
diff --git a/crates/ftll-commander/src/captain.rs b/crates/ftll-commander/src/captain.rs
index 3333333..4444444 100644
--- a/crates/ftll-commander/src/captain.rs
+++ b/crates/ftll-commander/src/captain.rs
@@ -115,7 +115,9 @@ impl Captain {
     fn on(&mut self, event: Event) {
         match event {
-            Event::Answered { .. } => {}
+            Event::Answered { decision, answer } => {
+                self.resume(decision, answer)
+            }
             Event::Asked(decision) => self.ask(decision),
         }
     }
diff --git a/crates/ftll-protocol/src/decision.rs b/crates/ftll-protocol/src/decision.rs
index 5555555..6666666 100644
--- a/crates/ftll-protocol/src/decision.rs
+++ b/crates/ftll-protocol/src/decision.rs
@@ -8,4 +8,6 @@ pub struct Decision {
     pub id: DecisionId,
     pub question: String,
+    /// The captain that asked, so an answer finds it after a restart.
+    pub asked_by: CaptainId,
 }
diff --git a/docs/old-outbox.md b/docs/outbox.md
similarity index 92%
rename from docs/old-outbox.md
rename to docs/outbox.md
index 7777777..8888888 100644
--- a/docs/old-outbox.md
+++ b/docs/outbox.md
@@ -1,3 +1,3 @@
-# Outbox (draft)
+# Outbox

 Answers go back to whoever asked.
diff --git a/assets/outbox-flow.png b/assets/outbox-flow.png
new file mode 100644
index 0000000..9999999
Binary files /dev/null and b/assets/outbox-flow.png differ
";

pub(crate) fn status(branch: &str, worktree: bool) -> GitStatus {
    GitStatus {
        workspace: if worktree {
            "/Users/you/.ftll/worktrees/ftll/outbox-answers".into()
        } else {
            "/Users/you/src/ftll".into()
        },
        worktree,
        repo: true,
        branch: Some(branch.into()),
        head: Some("1f2e3d4".into()),
        upstream: Some(format!("origin/{branch}")),
        ahead: 2,
        behind: 0,
        staged: 0,
        unstaged: 3,
        untracked: 1,
        conflicted: 0,
        base: Some("origin/main".into()),
        at: 0,
        remote: Some("origin".into()),
        ahead_of_base: Some(2),
        checkouts: Vec::new(),
    }
}

/// Cuts a multi-file patch into the files a satellite would send.
pub fn files(patch: &str) -> Vec<DiffFile> {
    let mut out: Vec<DiffFile> = Vec::new();
    let mut current = String::new();
    let push = |current: &mut String, out: &mut Vec<DiffFile>| {
        if current.is_empty() {
            return;
        }
        let parsed = rune_kit::diff::parse(current).into_iter().next();
        let (path, old_path, change, binary, adds, dels) = match &parsed {
            Some(f) => (
                f.path().to_owned(),
                f.old_path.clone().filter(|o| Some(o) != f.new_path.as_ref()),
                match f.status {
                    rune_kit::diff::FileStatus::Added => FileChange::Added,
                    rune_kit::diff::FileStatus::Deleted => FileChange::Deleted,
                    rune_kit::diff::FileStatus::Renamed => FileChange::Renamed,
                    rune_kit::diff::FileStatus::Copied => FileChange::Copied,
                    rune_kit::diff::FileStatus::Modified => FileChange::Modified,
                },
                f.binary,
                f.additions() as u32,
                f.deletions() as u32,
            ),
            None => (String::new(), None, FileChange::Modified, false, 0, 0),
        };
        out.push(DiffFile {
            path,
            old_path,
            change,
            binary,
            additions: adds,
            deletions: dels,
            patch: Some(std::mem::take(current)),
        });
    };
    for line in patch.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            push(&mut current, &mut out);
        }
        current.push_str(line);
    }
    push(&mut current, &mut out);
    out
}

/// The streaming thread, with its status and the panel open on `choice`'s diff of `patch`.
fn with_diff(s: &mut State, choice: Option<Choice>, kind: DiffKind, from: &str, to: &str, patch: &str) {
    crate::scenes::streaming(s);
    s.apply(Update::Stream {
        topic: Topic::Thread(THREAD.into()),
        item: StreamItem::Git(status("feat/outbox-delivery", false)),
    });
    s.git.open = true;
    s.git.tab = Tab::Diff;
    s.git_follow_selection();
    s.git.chosen = choice;
    let diff = Diff {
        kind,
        from: from.into(),
        to: to.into(),
        files: files(patch),
        blob: None,
    };
    s.git_set(THREAD.into(), &diff, None);
}

/// The last uncommitted diff, retained after closing Changes.
pub(crate) fn working_tree(s: &mut State, patch: &str) {
    s.git_follow_selection();
    s.git.chosen = Some(Choice::Uncommitted);
    s.git_set(
        THREAD.into(),
        &Diff {
            kind: DiffKind::Uncommitted,
            from: "HEAD".into(),
            to: "Working tree".into(),
            files: files(patch),
            blob: None,
        },
        None,
    );
}

fn latest_run(s: &State) -> ftll_protocol::RunId {
    s.thread()
        .and_then(|v| v.runs.last())
        .map(|r| r.id.clone())
        .unwrap_or_else(|| "r1".into())
}

pub fn diff_turn(s: &mut State) {
    crate::scenes::streaming(s);
    let run = latest_run(s);
    with_diff(s, None, DiffKind::Turn { run }, "Start of turn", "Now", PATCH);
}

pub fn diff_split(s: &mut State) {
    diff_turn(s);
    s.set_split(true);
}

pub fn diff_uncommitted(s: &mut State) {
    with_diff(
        s,
        Some(Choice::Uncommitted),
        DiffKind::Uncommitted,
        "HEAD",
        "Working tree",
        PATCH,
    );
}

pub fn diff_branch(s: &mut State) {
    with_diff(
        s,
        Some(Choice::Branch),
        DiffKind::Branch,
        "origin/main",
        "Working tree",
        PATCH,
    );
}

pub fn diff_find(s: &mut State) {
    diff_turn(s);
    s.open_diff_find();
    if let Some(find) = &mut s.git.find {
        find.query = rune::TextEdit::new("answer");
    }
    // As Return would, without a frame to scroll in.
    let found = super::search(&s.git.diff, "answer");
    if let Some(find) = &mut s.git.find {
        for (i, (file, at, range)) in found.into_iter().enumerate() {
            find.by_line
                .entry((file, at.side, at.line))
                .or_default()
                .push((range, i));
            find.hits.push((file, at));
        }
        find.current = 1;
        find.searched = Some(("answer".into(), s.git.generation));
    }
}

pub fn diff_commits(s: &mut State) {
    with_diff(s, Some(Choice::Commits), DiffKind::Uncommitted, "", "", "");
    s.git.shown = None;
    let commit = |n: usize, subject: &str, author: &str| Commit {
        sha: format!("{n:040x}"),
        short: format!("{:07x}", 0x1f2e3d4 + n),
        subject: subject.into(),
        author: author.into(),
        at: 0,
    };
    s.git.commits = Some(vec![
        commit(3, "Answers in the outbox reach the captain that asked", "Ada"),
        commit(2, "Record who asked each decision", "Ada"),
        commit(1, "Outbox: a queue of decisions waiting on you", "Bob"),
    ]);
    s.git.load = super::Load::Shown;
}

pub fn diff_commit(s: &mut State) {
    diff_commits(s);
    let commit = &s.git.commits.as_ref().unwrap()[0];
    let sha = commit.sha.clone();
    s.git.chosen = Some(Choice::Commit {
        sha: sha.clone(),
        subject: commit.subject.clone(),
    });
    s.git_set(
        THREAD.into(),
        &Diff {
            kind: DiffKind::Commit { sha },
            from: "Parent".into(),
            to: "1f2e3d7".into(),
            files: files(PATCH),
            blob: None,
        },
        None,
    );
}

pub fn diff_empty(s: &mut State) {
    with_diff(
        s,
        Some(Choice::Uncommitted),
        DiffKind::Uncommitted,
        "HEAD",
        "Working tree",
        "",
    );
}

/// A 20,000-line diff over 40 files, for the frame budget.
pub fn large_patch(lines: usize, files: usize) -> String {
    let mut patch = String::new();
    let per = lines / files;
    for f in 0..files {
        patch.push_str(&format!(
            "diff --git a/src/gen/file_{f}.rs b/src/gen/file_{f}.rs\nindex 1111111..2222222 100644\n--- a/src/gen/file_{f}.rs\n+++ b/src/gen/file_{f}.rs\n@@ -1,{per} +1,{per} @@\n"
        ));
        for n in 0..per {
            if n % 3 == 0 {
                patch.push_str(&format!("-    let value_{n} = compute({n}, \"old\");\n"));
                patch.push_str(&format!("+    let value_{n} = compute({n}, \"new\").await?;\n"));
            } else {
                patch.push_str(&format!("     context_line({n});\n"));
            }
        }
    }
    patch
}

pub fn diff_large(s: &mut State) {
    let patch = large_patch(20_000, 40);
    with_diff(
        s,
        Some(Choice::Branch),
        DiffKind::Branch,
        "origin/main",
        "Working tree",
        &patch,
    );
}

fn picker_refs() -> Vec<GitRef> {
    let r = |name: &str, remote: bool, current: bool, worktree: bool| GitRef {
        name: name.into(),
        remote: remote.then(|| "origin".into()),
        current,
        worktree: worktree.then(|| "/Users/you/.ftll/worktrees/ftll/parity".into()),
        tracking: (!remote && !current && !worktree).then_some(ftll_protocol::git::Tracking {
            ahead: if name == "main" { 0 } else { 2 },
            behind: 0,
        }),
        upstream: (!remote && !current && !worktree).then(|| format!("origin/{name}")),
        at: 0,
    };
    vec![
        r("feat/outbox-delivery", false, true, false),
        r("main", false, false, false),
        r("ftll/parity", false, false, true),
        r("fix/captain-restart", false, false, false),
        r("origin/feat/terminal", true, false, false),
    ]
}

pub fn branch_picker(s: &mut State) {
    diff_uncommitted(s);
    s.git.picker = Some(Picker {
        refs: picker_refs(),
        cursor: 0,
        answered: Some(String::new()),
        ..Picker::default()
    });
}

pub fn branch_failed(s: &mut State) {
    branch_picker(s);
    let p = s.git.picker.as_mut().unwrap();
    p.refs.clear();
    p.failed = true;
}

pub fn branch_create(s: &mut State) {
    branch_picker(s);
    s.begin_branch();
    let draft = s.git.picker.as_mut().unwrap().draft.as_mut().unwrap();
    draft.name = rune::TextEdit::new("ftll/shared-anchor");
    draft.from = Some("main".into());
}

pub fn branch_conflict(s: &mut State) {
    branch_picker(s);
    let p = s.git.picker.as_mut().unwrap();
    p.blocked = Some("main".into());
    p.edits.count = 1;
    p.edits.files = vec![("git/panel.rs".into(), 2, 1)];
}

/// A new thread with nothing sent yet, its workspace menu open with a previous worktree.
pub fn workspace_menu(s: &mut State) {
    crate::scenes::projects(s);
    let project = s.store.shell.projects[0].id.clone();
    let thread = s
        .store
        .shell
        .threads
        .iter()
        // An idle thread: a running one would show its thinking strip.
        .find(|t| t.project == project && t.status == ftll_protocol::ThreadStatus::Idle)
        .map(|t| t.id.clone());
    if let Some(thread) = thread {
        s.select(thread.clone());
        s.apply(Update::Stream {
            topic: Topic::Thread(thread.clone()),
            item: StreamItem::Thread(ftll_protocol::ThreadSnapshot {
                seq: ftll_protocol::Seq(1),
                thread: s.store.shell.thread(&thread).cloned().unwrap(),
                runs: vec![],
                items: vec![],
                log: None,
                queue: vec![],
                usage: None,
                session_from: None,
                undelivered: vec![],
            }),
        });
        s.apply(Update::Stream {
            topic: Topic::Thread(thread),
            item: StreamItem::Git(status("main", false)),
        });
        s.git_follow_selection();
    }
    s.git.worktrees = vec![
        WorktreeInfo {
            path: "/Users/you/src/ftll".into(),
            branch: Some("main".into()),
            head: None,
            main: true,
            ours: false,
        },
        WorktreeInfo {
            path: "/Users/you/.ftll/worktrees/ftll/parity".into(),
            branch: Some("ftll/parity".into()),
            head: None,
            main: false,
            ours: true,
        },
    ];
    s.git.menu = Some(Menu::Workspace);
}

/// Deleting a thread alone in its worktree: the question.
pub fn worktree_question(s: &mut State) {
    diff_uncommitted(s);
    s.git.remove = Some(Remove::Ask {
        thread: THREAD.into(),
        path: "/Users/you/.ftll/worktrees/ftll/outbox-answers".into(),
    });
}

pub fn worktree_dirty(s: &mut State) {
    worktree_question(s);
    s.git.remove_edits.count = 2;
    s.git.remove_edits.files = vec![
        ("git/panel.rs".into(), 2, 1),
        ("git/panel_tests.rs".into(), 36, 11),
    ];
    s.git.remove = Some(Remove::Dirty {
        thread: THREAD.into(),
        path: "/Users/you/.ftll/worktrees/ftll/outbox-answers".into(),
    });
}

/// A thread in a worktree: the bar shows its folder and branch.
pub fn worktree_bar(s: &mut State) {
    crate::scenes::streaming(s);
    s.apply(Update::Stream {
        topic: Topic::Thread(THREAD.into()),
        item: StreamItem::Git(status("ftll/outbox-answers", true)),
    });
}

/// A reply the panel asked for, as a recorder would see it land.
pub fn reply(s: &mut State, request: &str, reply: Reply) {
    s.apply(Update::Replied {
        request: RequestId(request.into()),
        reply,
    });
}

pub fn grouped(s: &mut State) {
    worktree_bar(s);
    crate::machines::scenes::with_fleet(s, crate::machines::scenes::fleet());
    s.apply(Update::Stream {
        topic: Topic::Thread(THREAD.into()),
        item: StreamItem::Git(GitStatus {
            workspace: "/worktrees/group".into(),
            worktree: true,
            repo: true,
            unstaged: 1,
            checkouts: [("crates/ftll", "ftll/diff-view", 1), ("apps/website", "main", 0)]
                .into_iter()
                .map(|(folder, branch, changed)| ftll_protocol::git::CheckoutStatus {
                    folder: folder.into(),
                    branch: Some(branch.into()),
                    head: None,
                    repo: true,
                    changed,
                })
                .collect(),
            ..Default::default()
        }),
    });
    let t = s
        .store
        .shell
        .threads
        .iter_mut()
        .find(|t| t.id.as_str() == THREAD)
        .unwrap();
    t.machine = Some("studio".into());
    t.workspace = Some(Box::new(ftll_protocol::git::Workspace {
        worktree: true,
        parked: None,
        path: "/worktrees/group".into(),
        repositories: vec![
            ftll_protocol::git::Repository {
                project: t.project.clone(),
                folder: "crates/ftll".into(),
            },
            ftll_protocol::git::Repository {
                project: "p-site".into(),
                folder: "apps/website".into(),
            },
        ],
    }));
}

pub fn repositories(s: &mut State) {
    grouped(s);
    let relay = s
        .store
        .shell
        .threads
        .iter_mut()
        .find(|t| t.id.as_str() == "t-sqlite")
        .unwrap();
    relay.machine = Some("studio".into());
    relay.workspace = Some(Box::new(ftll_protocol::git::Workspace {
        path: "/Users/you/.ftll/worktrees/ftll/relay".into(),
        worktree: true,
        parked: None,
        repositories: Vec::new(),
    }));
    s.open_repositories();
    s.notice = None;
    let page = s.git.overview.as_mut().unwrap();
    page.counts = vec![(38, 12, 2), (0, 0, 0)];
    page.worktrees = vec![WorktreeInfo {
        path: "/Users/you/.ftll/worktrees/ftll/relay".into(),
        branch: Some("ftll/relay".into()),
        head: None,
        main: false,
        ours: true,
    }];
}
