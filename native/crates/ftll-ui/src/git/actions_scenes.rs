//! Snapshots of git actions: the actions menu, the message sheet (written and being written), the
//! Pull request tab with a pull request and without, Work on a pull request, and the menu on a
//! machine without the GitHub CLI.

use ftll_client::{Topic, Update};
use ftll_protocol::git::{Forge, GitAction, GitStatus, PrChecks, PrInfo, PrReview, PrState, ThreadPr};
use ftll_protocol::{StreamItem, ThreadId};
use rune::TextEdit;

use super::Tab;
use super::actions::{Sheet, Work};
use crate::app::State;

const THREAD: &str = "t-stream";

/// A feature branch with three files changed and two commits pushed.
pub fn status() -> GitStatus {
    GitStatus {
        workspace: "/Users/you/.ftll/worktrees/ftll/outbox-answers".into(),
        worktree: true,
        repo: true,
        branch: Some("ftll/outbox-answers".into()),
        head: Some("1f2e3d4".into()),
        upstream: Some("origin/ftll/outbox-answers".into()),
        ahead: 0,
        behind: 0,
        staged: 0,
        unstaged: 3,
        untracked: 0,
        conflicted: 0,
        base: Some("origin/main".into()),
        at: 0,
        remote: Some("origin".into()),
        ahead_of_base: Some(2),
        checkouts: Vec::new(),
    }
}

pub fn pr(checks: PrChecks, watch: bool) -> ThreadPr {
    ThreadPr {
        number: 128,
        url: "https://github.com/you/ftll/pull/128".into(),
        state: PrState::Open,
        checks,
        review: PrReview::ChangesRequested,
        title: "Deliver answers through the outbox".into(),
        head: "ftll/outbox-answers".into(),
        base: "main".into(),
        watch,
        ..Default::default()
    }
}

/// The streaming thread on a feature branch, its machine signed in to GitHub.
fn base(s: &mut State, forge: Forge) {
    crate::scenes::streaming(s);
    s.apply(Update::Stream {
        topic: Topic::Thread(THREAD.into()),
        item: StreamItem::Git(status()),
    });
    s.git.actions.forge.insert(THREAD.into(), forge);
}

fn ready() -> Forge {
    Forge::Ready {
        login: Some("you".into()),
    }
}

/// Links `pr` to the scene's thread, in the shell and the open view, as a `thread.pr_linked`
/// event would.
pub fn link(s: &mut State, pr: Option<ThreadPr>) {
    let id: ThreadId = THREAD.into();
    if let Some(t) = s.store.shell.threads.iter_mut().find(|t| t.id == id) {
        t.pr = pr.clone();
    }
    if let Some(v) = s.store.threads.get_mut(&id) {
        v.thread.pr = pr;
    }
}

pub fn no_gh(s: &mut State) {
    base(s, Forge::Missing);
    s.git.actions.menu = true;
}

fn sheet_of(action: GitAction) -> Sheet {
    let mut sheet = Sheet::new(THREAD.into(), action);
    sheet.subject = TextEdit::new("Deliver answers through the outbox");
    sheet.body =
        TextEdit::new("- Outbox::answer returns the effects to deliver\n- the captain resumes on an answer");
    sheet.title = TextEdit::new("Deliver answers through the outbox");
    sheet.pr_body = TextEdit::new(
        "## Summary\n- Answers reach the captain that asked, also after a restart\n\n## Testing\n- cargo test -p ftll-commander",
    );
    sheet
}

pub fn sheet(s: &mut State) {
    base(s, ready());
    s.git.actions.sheet = Some(sheet_of(GitAction::CommitPushPr));
}

pub fn push_hooks(s: &mut State) {
    push_preview(s);
    let sheet = s.git.actions.sheet.as_mut().unwrap();
    sheet.hooks = Some(ftll_protocol::git::PushHooks {
        preview: sheet.preview.clone(),
        project: "p-ftll".into(),
        thread: Some("t-stream".into()),
        destination: "origin/ftll/diff-view".into(),
        names: vec![".git/hooks/pre-push".into()],
        digest: "a".repeat(64),
    });
}

pub fn hook_preview(s: &mut State) {
    push_hooks(s);
    s.git.actions.sheet.as_mut().unwrap().remember_hooks = true;
    s.git.actions.hook_preview = Some((
        "a".repeat(64),
        0,
        "#!/bin/sh\ncargo fmt --all --check && cargo test".into(),
    ));
}

const UNAVAILABLE: &str =
    "opencode/big-pickle can't write drafts. Pick a text model, or finish this one by hand.";

pub fn unavailable(s: &mut State) {
    base(s, ready());
    let mut sheet = Sheet::new(THREAD.into(), GitAction::CommitPushPr);
    sheet.subject = TextEdit::new("Deliver answers through the outbox");
    sheet.unwritten = Some(UNAVAILABLE.into());
    s.git.actions.sheet = Some(sheet);
}

pub fn title_unavailable(s: &mut State) {
    crate::scenes::streaming(s);
    s.sidebar.title_error = Some((THREAD.into(), UNAVAILABLE.into()));
}

pub fn text_model(s: &mut State) {
    unavailable(s);
    let mut values = ftll_protocol::settings::Values::default();
    values.put(
        "models.text",
        ftll_protocol::settings::Level::Global,
        Some("opencode/big-pickle".into()),
    );
    s.settings.commander = Some(values);
    s.open_text_model(&THREAD.into());
}

pub fn sheet_writing(s: &mut State) {
    commit_changes(s);
    let sheet = s.git.actions.sheet.as_mut().unwrap();
    sheet.subject.clear();
    sheet.writing = true;
}

pub fn pr_tab(s: &mut State) {
    base(s, ready());
    link(s, Some(pr(PrChecks::Failing, true)));
    s.git.open = true;
    s.git.tab = Tab::Pr;
}

pub(super) fn github(s: &mut State) {
    let id = s.selected_project().unwrap();
    let project = s.store.shell.projects.iter_mut().find(|p| p.id == id).unwrap();
    project.remote = Some("https://github.com/you/ftll.git".into());
    project.repo = project
        .remote
        .as_deref()
        .and_then(ftll_protocol::repos::RepoKey::remote);
}

pub fn pr_details(s: &mut State) {
    use ftll_protocol::git::ThreadCheck;
    use ftll_protocol::pulls::CheckOutcome;
    pr_tab(s);
    github(s);
    let now = s.sidebar.now();
    let check = |name: &str, seconds: i64, outcome: CheckOutcome| ThreadCheck {
        name: name.into(),
        started: Some(now - seconds * 1000),
        completed: (outcome == CheckOutcome::Passed).then_some(now),
        outcome,
    };
    link(
        s,
        Some(ThreadPr {
            title: "Keep the active diff line in view".into(),
            number: 92,
            url: "https://github.com/you/ftll/pull/92".into(),
            head: "ftll/diff-view".into(),
            review: PrReview::None,
            requested: vec!["ana".into()],
            check_rows: vec![
                check("macOS tests", 204, CheckOutcome::Passed),
                check("Lint", 52, CheckOutcome::Passed),
                check("Release budget", 48, CheckOutcome::Pending),
            ],
            ..pr(PrChecks::Pending, false)
        }),
    );
}

pub fn create_pr(s: &mut State) {
    pr_tab_empty(s);
    let mut sheet = sheet_of(GitAction::CreatePr);
    sheet.base = TextEdit::new("main");
    sheet.default_base = "main".into();
    sheet.title = TextEdit::new("Keep the active diff line in view");
    sheet.pr_body = TextEdit::new("Share a scroll anchor between the two panes.");
    s.git.actions.sheet = Some(sheet);
}

pub fn pr_unavailable(s: &mut State) {
    base(s, Forge::SignedOut);
    link(s, None);
    s.git.open = true;
    s.git.tab = Tab::Pr;
}

pub fn pr_tab_empty(s: &mut State) {
    base(s, ready());
    link(s, None);
    s.git.open = true;
    s.git.tab = Tab::Pr;
}

pub fn work_on_pr(s: &mut State) {
    base(s, ready());
    let project = s.selected_project().unwrap_or_else(|| "p1".into());
    s.git.actions.work = Some(Work {
        field: TextEdit::new("128"),
        found: Some(PrInfo {
            number: 128,
            url: "https://github.com/you/ftll/pull/128".into(),
            title: "Deliver answers through the outbox".into(),
            state: PrState::Open,
            head: "ftll/outbox-answers".into(),
            base: "main".into(),
            author: Some("ana".into()),
            body: String::new(),
            same_repo: true,
            additions: 42,
            deletions: 7,
            files: 3,
        }),
        ..Work::new(project)
    });
}

pub(crate) fn outgoing() -> Box<ftll_protocol::git::PushPreview> {
    use ftll_protocol::git::{OutgoingCommit, PushPreview};
    let commits = [
        ("54bd2e3", "Keep the active line in view", 2, 1),
        ("b7c319e", "Cover narrow panes", 36, 11),
    ]
    .into_iter()
    .map(|(short, subject, additions, deletions)| OutgoingCommit {
        short: short.into(),
        subject: subject.into(),
        author: "dan".into(),
        additions,
        deletions,
    })
    .collect();
    Box::new(PushPreview {
        source: "ftll/diff-view".into(),
        destination: "origin/ftll/diff-view".into(),
        count: 2,
        files: 2,
        commits,
        digest: "b".repeat(64),
    })
}

pub(crate) fn host(s: &mut State, thread: &str) {
    let fleet = crate::machines::scenes::fleet();
    let row = s
        .store
        .shell
        .threads
        .iter_mut()
        .find(|t| t.id.as_str() == thread)
        .unwrap();
    row.machine.clone_from(&fleet.home);
    if let Some(view) = s.store.threads.get_mut(&row.id) {
        view.thread.machine.clone_from(&fleet.home);
    }
    crate::machines::scenes::with_fleet(s, fleet);
}

fn changes(s: &mut State, forge: Forge) {
    crate::scenes::streaming(s);
    host(s, THREAD);
    s.git.actions.forge.insert(THREAD.into(), forge);
    let mut status = super::scenes::status("ftll/diff-view", false);
    status.unstaged = 2;
    status.untracked = 0;
    s.store.git.insert(THREAD.into(), status);
    s.git.open = true;
    s.git.tab = Tab::Diff;
    s.git_follow_selection();
    s.git.chosen = Some(super::Choice::Uncommitted);
    let diff = ftll_protocol::git::Diff {
        kind: ftll_protocol::git::DiffKind::Uncommitted,
        from: "HEAD".into(),
        to: "Working tree".into(),
        files: super::scenes::files(
            "diff --git a/git/panel.rs b/git/panel.rs
--- a/git/panel.rs
+++ b/git/panel.rs
@@ -121,7 +121,8 @@
 // Restore both panes together
 fn restore_anchor(view: &mut Diff) {
     let line = view.active_line();
     let top = view.top();
     // Keep the active line visible.
-    view.left.scroll_to(top);
+    let anchor = top.min(line);
+    view.scroll_to(anchor);
 }
diff --git a/git/panel_tests.rs b/git/panel_tests.rs
--- a/git/panel_tests.rs
+++ b/git/panel_tests.rs
@@ -1,3 +1,5 @@
 fn keep_anchor() {
-    assert_eq!(view.left.top(), 4);
+    view.resize(560.);
+    assert_eq!(view.left.top(), 4);
+    assert_eq!(view.right.top(), 4);
 }
",
        ),
        blob: None,
    };
    s.git_set(THREAD.into(), &diff, None);
}

pub(crate) fn review_changes(s: &mut State) {
    changes(s, ready());
}

pub fn actions_menu(s: &mut State) {
    changes(s, ready());
    s.git.actions.menu = true;
}

pub fn push_preview(s: &mut State) {
    changes(s, ready());
    let mut sheet = Sheet::new(THREAD.into(), GitAction::Push);
    sheet.preview = Some(outgoing());
    s.git.actions.sheet = Some(sheet);
}

pub fn connect(s: &mut State) {
    changes(s, Forge::SignedOut);
    s.git_connect();
}

pub fn commit_changes(s: &mut State) {
    changes(s, ready());
    let mut sheet = Sheet::new(THREAD.into(), GitAction::Commit);
    sheet.subject = TextEdit::new("Keep the active diff line in view");
    sheet.files = [("git/panel.rs", 2, 1), ("git/panel_tests.rs", 3, 1)]
        .into_iter()
        .map(|(path, additions, deletions)| super::actions::CommitFile {
            path: path.into(),
            old: None,
            additions,
            deletions,
            checked: true,
        })
        .collect();
    s.git.actions.sheet = Some(sheet);
}

pub(crate) fn ready_to_merge(s: &mut State, files: Vec<ftll_protocol::git::DiffFile>) {
    use ftll_protocol::git::ThreadCheck;
    use ftll_protocol::pulls::{CheckOutcome, File, Mergeable};
    github(s);
    let thread: ThreadId = THREAD.into();
    s.git.actions.forge.insert(thread.clone(), ready());
    let mut linked = pr(PrChecks::Passing, false);
    linked.review = PrReview::Approved;
    linked.title = "Show the first reply token immediately".into();
    linked.head = "feat/first-token".into();
    linked.check_rows = ["Formatting", "Clippy", "Tests"]
        .map(|name| ThreadCheck {
            name: name.into(),
            outcome: CheckOutcome::Passed,
            started: None,
            completed: None,
        })
        .into();
    link(s, Some(linked.clone()));
    let mut page = crate::pulls::scenes::page();
    page.row.number = linked.number;
    page.row.head = linked.head.clone();
    page.row.base = linked.base.clone();
    page.row.title = linked.title.clone();
    page.row.state = linked.state;
    page.row.checks = linked.checks;
    page.row.review = linked.review;
    page.url = linked.url.clone();
    page.body = concat!(
        "Send the first text delta of each run immediately. ",
        "Keep batching later deltas every 33 ms to limit redraws."
    )
    .into();
    page.mergeable = Mergeable::Clean;
    page.files = files
        .into_iter()
        .map(|f| File {
            path: f.path,
            change: f.change,
            additions: f.additions,
            deletions: f.deletions,
        })
        .collect();
    page.row.additions = page.files.iter().map(|f| f.additions).sum();
    page.row.deletions = page.files.iter().map(|f| f.deletions).sum();
    page.requested.clear();
    page.remarks.clear();
    page.checks = linked
        .check_rows
        .iter()
        .map(|c| ftll_protocol::pulls::Check {
            name: c.name.clone(),
            outcome: c.outcome,
            started: c.started,
            completed: c.completed,
            summary: None,
            url: None,
        })
        .collect();
    s.git.open = true;
    s.git.tab = Tab::Pr;
    s.git.inspector = Some(super::inspector::Inspector {
        thread,
        project: s.current_project().unwrap(),
        link: linked,
        reading: None,
        page: Some(Box::new(page)),
    });
}
