//! First contact and interrupted work.
use super::*;
use crate::thread::scenes::{Script, reply, user};

pub fn connecting(s: &mut State) {
    crate::connection::scene_connecting(s);
    // The snapshot holds the pending dial. The timeout has its own scene.
    s.first_contact = crate::home::FirstContact::Waiting(f64::INFINITY);
    s.machines.commander_route = Some("iroh · 3f9c2a7be01d…".into());
    s.outbox = Some(std::sync::Arc::new(super::motion::Asked::default()));
}

pub fn unavailable(s: &mut State) {
    connecting(s);
    s.first_contact = crate::home::FirstContact::Unreachable;
}

fn pending_search(s: &mut State, query: &str) {
    crate::search::scenes::background(s);
    s.sidebar.view = crate::sidebar::View::Search;
    s.sidebar.search.query = rune::TextEdit::new(query);
    s.sidebar.search.sent = query.into();
    s.sidebar.search.pending = Some("search-1".into());
}

pub fn searching(s: &mut State) {
    pending_search(s, "worktree");
}

pub fn no_matches(s: &mut State) {
    pending_search(s, "evnt");
    s.sidebar.search.recent = vec!["worktree".into(), "event".into()];
    s.apply(Update::Replied {
        request: "search-1".into(),
        reply: ftll_protocol::Reply::SearchResults {
            query: "evnt".into(),
            hits: Vec::new(),
        },
    });
}

pub fn pulls_loading(s: &mut State) {
    projects(s);
    let project = &mut s.store.shell.projects[0];
    project.git = Some(true);
    project.remote = Some("https://github.com/dan/ftll.git".into());
    project.repo = ftll_protocol::repos::RepoKey::parse("github.com/dan/ftll");
    let id = project.id.clone();
    s.open_pulls(id);
    s.notice = None;
    s.pulls.listing = Some("pull-list".into());
}

pub fn pulls_empty(s: &mut State) {
    pulls_loading(s);
    s.pulls.listing = None;
    s.pulls.listed = true;
}

pub fn issues_empty(s: &mut State) {
    pulls_empty(s);
    s.pulls.kind = crate::pulls::Kind::Issues;
    s.pulls.issues.listed = true;
}

pub fn pulls_filtered(s: &mut State) {
    pulls_empty(s);
    s.pulls.searched = "author:lee label:desktop".into();
    s.pulls.query = rune::TextEdit::new(&s.pulls.searched);
}

pub fn issues_filtered(s: &mut State) {
    issues_empty(s);
    s.pulls.issues.searched = "author:lee label:desktop".into();
    s.pulls.issues.query = rune::TextEdit::new(&s.pulls.issues.searched);
}

pub fn model_none(s: &mut State) {
    crate::composer::scenes::models(s);
    s.settings.accounts.list = Some(Vec::new());
    for catalog in s.composer.models.values_mut() {
        catalog.models.clear();
        catalog.default = None;
    }
}

pub fn model_empty(s: &mut State) {
    crate::composer::scenes::models(s);
    if let Some(crate::composer::Picker::Model { search, .. }) = &mut s.composer.picker {
        **search = rune::TextEdit::new("vision");
    }
}

pub fn provider_empty(s: &mut State) {
    crate::settings::scenes::providers(s);
    s.settings.providers.open = None;
    s.settings.providers.filter = rune::TextEdit::new("Northstar");
}

pub fn settings_empty(s: &mut State) {
    crate::settings::scenes::general(s);
    s.settings.query = Some(rune::TextEdit::new("shell theme"));
}

pub fn palette_empty(s: &mut State) {
    crate::palette::scenes::empty(s);
    s.palette.query = rune::TextEdit::new("tablet layout");
    s.search_ui.palette_sent = "tablet layout".into();
    s.search_ui.palette_pending = Some("palette-1".into());
    s.apply(Update::Replied {
        request: "palette-1".into(),
        reply: ftll_protocol::Reply::SearchResults {
            query: "tablet layout".into(),
            hits: Vec::new(),
        },
    });
    s.palette_refresh();
}

pub fn no_threads(s: &mut State) {
    connected(s);
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            seq: Seq(1),
            projects: vec![project("p-ftll", "ftll")],
            threads: Vec::new(),
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
        }),
    });
}

pub fn fresh(s: &mut State) {
    Script::default().apply(s, "New thread");
    let id = s.selected.as_ref().unwrap();
    s.store.threads.get_mut(id).unwrap().thread.machine = Some("studio".into());
    status(s, ThreadStatus::Idle);
}

pub fn machines_loading(s: &mut State) {
    empty(s);
    s.open_machines();
}

pub fn no_machines(s: &mut State) {
    machines_loading(s);
    home_machine(s);
}

pub(crate) fn home_machine(s: &mut State) {
    let mut fleet = crate::machines::scenes::fleet();
    fleet.machines.truncate(1);
    fleet.devices.clear();
    let home = &mut fleet.machines[0];
    home.machine.load = Some(ftll_protocol::machine::Load {
        running_runs: 0,
        running_threads: 0,
    });
    home.history.clear();
    crate::machines::scenes::with_fleet(s, fleet);
}

pub fn commander_only(s: &mut State) {
    machines_loading(s);
    empty_fleet(s);
}

pub(crate) fn empty_fleet(s: &mut State) {
    crate::machines::scenes::with_fleet(
        s,
        ftll_protocol::machine::Fleet {
            commander: crate::scenes::EXAMPLE_HOST.into(),
            admin: true,
            ..Default::default()
        },
    );
}

fn status(s: &mut State, status: ThreadStatus) {
    let id = s.selected.as_ref().unwrap();
    let now = s.sidebar.now();
    let view = s.store.threads.get_mut(id).unwrap();
    view.thread.updated_at = now;
    view.thread.created_at = now;
    view.thread.status = status;
    view.thread.sidebar.finished = view.runs.len() as u64;
    let thread = s.store.shell.threads.iter_mut().find(|t| t.id == *id).unwrap();
    *thread = view.thread.clone();
}

fn failed(s: &mut State, why: &str, partial: bool) {
    let mut script = Script::default();
    script.run("r1", RunStatus::Failed).item(
        "u1",
        ItemStatus::Completed,
        user("Where do streamed text deltas get coalesced?"),
    );
    if partial {
        script.item(
            "a1",
            ItemStatus::Completed,
            reply("I found the event pump in `ftll-opencode`. I’ll check when it flushes pending text."),
        );
    }
    script
        .item(
            "e1",
            ItemStatus::Failed,
            TurnItemBody::Error { message: why.into() },
        )
        .apply_folded(s, "Stream replies into the transcript");
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Event(ftll_protocol::EventRecord {
            seq: Seq(101),
            at: s.sidebar.now(),
            event: ftll_protocol::Event::RunFinished {
                thread: "t-stream".into(),
                run: "r1".into(),
                outcome: ftll_protocol::RunOutcome::Failed { message: why.into() },
            },
        }),
    });
    status(s, ThreadStatus::Failed);
}

pub fn stopped(s: &mut State) {
    failed(
        s,
        "OpenCode stopped unexpectedly (exit status: 1); FTLL is restarting it.",
        true,
    );
}

pub fn unauthorized(s: &mut State) {
    failed(s, "The gateway returned HTTP 401: Unauthorized", false);
}

pub fn limited_unknown(s: &mut State) {
    failed(s, "The gateway returned HTTP 429: Too Many Requests", false);
}

pub fn limited(s: &mut State) {
    limited_unknown(s);
    crate::composer::scenes::exhausted(s);
}

pub fn resuming(s: &mut State) {
    limited(s);
    let at = s.reset_at().unwrap();
    let id = s.selected.as_ref().unwrap();
    let thread = s.store.shell.threads.iter_mut().find(|t| t.id == *id).unwrap();
    thread.resume_at = Some(ftll_protocol::ResumeAt {
        after: thread.sidebar.finished,
        at,
    });
}

pub fn signing_in(s: &mut State) {
    failed(s, "Sign in to ChatGPT again: your session has expired.", true);
}

pub fn continuing(s: &mut State) {
    Script::default()
        .run("r1", RunStatus::Failed)
        .item(
            "u1",
            ItemStatus::Completed,
            user("Keep the cursor in view when the diff changes."),
        )
        .item(
            "a1",
            ItemStatus::Completed,
            reply("Both panes now follow the same line. I’ll check the behavior at narrow widths."),
        )
        .item(
            "e1",
            ItemStatus::Failed,
            TurnItemBody::Error {
                message: "HTTP 429: Too Many Requests".into(),
            },
        )
        .run("r2", RunStatus::Running)
        .item("u2", ItemStatus::Completed, user("continue"))
        .apply_folded(s, "Port the diff view");
}

pub fn details(s: &mut State) {
    failed(
        s,
        "OpenCode stopped before the turn finished.
Exit status 1 · studio
Connection closed before a final response.",
        true,
    );
    s.toggle("error-details-e1");
}

pub fn disconnected(s: &mut State) {
    crate::offline::scene(s);
    s.offline.unsent = None;
    s.offline.commander = Some("Iris".into());
    s.machines.commander_route = Some("TLS · iris.local:7420".into());
    s.outbox = Some(std::sync::Arc::new(super::motion::Asked::default()));
    s.store.last_error = None;
    s.apply(Update::Disconnected {
        reason: "Could not connect to Iris: connection refused".into(),
    });
}

pub fn inbox_clear(s: &mut State) {
    projects(s);
    s.sidebar.view = crate::sidebar::View::Inbox;
    s.store.queue = Some(Default::default());
    s.enter_inbox();
}

pub fn thread_loading(s: &mut State) {
    projects(s);
    s.select("t-sqlite".into());
}

pub fn thread_unreachable(s: &mut State) {
    thread_loading(s);
    s.apply(Update::Unavailable {
        topic: Topic::Thread("t-sqlite".into()),
        error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::Unreachable, "Can’t reach studio."),
    });
}

pub fn thread_missing(s: &mut State) {
    thread_loading(s);
    s.apply(Update::Unavailable {
        topic: Topic::Thread("t-sqlite".into()),
        error: ftll_protocol::RpcError::new(
            ftll_protocol::ErrorCode::NotFound,
            "The thread is no longer available on studio.",
        ),
    });
}

pub fn accounts_empty(s: &mut State) {
    crate::settings::scenes::accounts(s);
    s.settings.accounts.list = Some(vec![]);
}

pub fn accounts_failed(s: &mut State) {
    accounts_empty(s);
    s.settings.accounts.list = None;
    s.settings.accounts.error = Some("The construct didn’t answer in time.".into());
}

fn files(s: &mut State, dir: crate::files::Dir) {
    fresh(s);
    s.git.open = true;
    s.git.tab = crate::git::Tab::Files;
    crate::files::poll(s, &mut rune::Tx::default());
    s.files.dirs.insert(String::new(), dir);
}

pub fn files_loading(s: &mut State) {
    files(s, crate::files::Dir::Loading);
    s.store.fleet = Some(crate::machines::scenes::fleet());
}

pub fn files_empty(s: &mut State) {
    crate::files::scenes::tree(s);
    s.files.dirs.insert(
        "docs".into(),
        crate::files::Dir::Loaded {
            entries: vec![],
            truncated: false,
        },
    );
    s.files_toggle_dir("docs");
}

pub fn files_unavailable(s: &mut State) {
    files(
        s,
        crate::files::Dir::Failed("studio went offline before the folder finished loading.".into()),
    );
}

pub fn files_error(s: &mut State) {
    files(s, crate::files::Dir::MissingRoot);
}

/// Try a failed watch again. A missing thread sends the reader back to
/// the list, while an unreachable machine allows another attempt.
pub fn retry_thread(s: &mut State) {
    use crate::motion::{Feed, Step};
    use ftll_protocol::{ErrorCode, RpcError};
    thread_loading(s);
    s.outbox = Some(std::sync::Arc::new(crate::scenes::motion::Asked::default()));
    let unavailable = |code, message: &str| {
        Step::update(Update::Unavailable {
            topic: Topic::Thread("t-sqlite".into()),
            error: RpcError::new(code, message),
        })
    };
    s.motion.play(Feed::new(vec![
        (0.4, unavailable(ErrorCode::Unreachable, "Can’t reach studio.")),
        (1.1, Step::Act(State::retry_load)),
        (
            1.8,
            unavailable(
                ErrorCode::NotFound,
                "The thread is no longer available on studio.",
            ),
        ),
    ]));
}
