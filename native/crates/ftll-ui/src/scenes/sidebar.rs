//! Sidebar scenes: every status, a context menu, search results, the archived list and a toast.

use ftll_client::{Topic, Update};
use ftll_protocol::{
    Abilities, Command, Placement, Project, ProjectSidebar, Reply, RequestId, SearchHit, Seq, Shelf,
    ShellSnapshot, StreamItem, Thread, ThreadSidebar, ThreadStatus,
};

use super::connected;
use crate::app::State;
use crate::sidebar::{MenuState, PendingUndo, Target, Toast};
use crate::widgets::MenuAt;

fn project(id: &str, name: &str, sidebar: ProjectSidebar) -> Project {
    Project {
        trust: Default::default(),
        id: id.into(),
        name: name.into(),
        path: format!("/Users/you/src/{name}"),
        created_at: 0,
        sidebar,
        checkouts: Vec::new(),
        git: None,
        remote: None,
        repo: None,
    }
}

fn thread(
    id: &str,
    project: &str,
    title: &str,
    status: ThreadStatus,
    shelf: Shelf,
    unread: bool,
    at: i64,
) -> Thread {
    Thread {
        group: None,
        runtime_mode: Default::default(),
        grants: Vec::new(),
        project_config: true,
        id: id.into(),
        project: project.into(),
        title: title.into(),
        backend: "opencode".into(),
        model: Some("opencode/big-pickle".into()),
        variant: None,
        status,
        created_at: 0,
        // `at` orders the fixture's activity, newest highest, seven minutes apart.
        updated_at: super::SCENE_EPOCH + at * 7 * 60_000,
        workspace: None,
        pr: None,
        issue: None,
        sidebar: ThreadSidebar {
            shelf,
            unread,
            finished: u64::from(unread),
            can: Abilities {
                generate_title: true,
                fork: true,
                predates_forks: false,
            },
            ..ThreadSidebar::default()
        },
        machine: None,
        resume_at: None,
        forked_from: None,
    }
}

/// Threads in every status and shelf across three projects and a scratch folder.
pub fn statuses(s: &mut State) {
    use Shelf::{Active, Archived, Pinned, Settled};
    use ThreadStatus::{Failed, Idle, Interrupted, NeedsApproval, NeedsInput, Running};
    connected(s);
    let pinned = ProjectSidebar {
        pinned: true,
        ..ProjectSidebar::default()
    };
    let scratch = ProjectSidebar {
        scratch: true,
        ..ProjectSidebar::default()
    };
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
            seq: Seq(40),
            projects: vec![
                project("p-ftll", "ftll", pinned),
                project("p-site", "marketing-site", ProjectSidebar::default()),
                project("p-rune", "rune", ProjectSidebar::default()),
                project("p-scratch", "2026-12-08-1a2b3c4d", scratch),
            ],
            threads: vec![
                thread("t-pin", "p-ftll", "Release checklist", Idle, Pinned, false, 1),
                thread(
                    "t-run",
                    "p-ftll",
                    "Stream replies into the transcript",
                    Running,
                    Active,
                    false,
                    90,
                ),
                thread(
                    "t-approve",
                    "p-ftll",
                    "Run the migration on staging",
                    NeedsApproval,
                    Active,
                    false,
                    80,
                ),
                thread(
                    "t-input",
                    "p-ftll",
                    "Which icon set should we use?",
                    NeedsInput,
                    Active,
                    false,
                    70,
                ),
                thread(
                    "t-fail",
                    "p-ftll",
                    "Bump wgpu and fix the build",
                    Failed,
                    Active,
                    false,
                    60,
                ),
                thread(
                    "t-unread",
                    "p-ftll",
                    "Explain the event log",
                    Idle,
                    Active,
                    true,
                    50,
                ),
                thread(
                    "t-stop",
                    "p-ftll",
                    "Profile the scroll path",
                    Interrupted,
                    Active,
                    false,
                    40,
                ),
                thread(
                    "t-idle",
                    "p-ftll",
                    "Split the protocol into modules",
                    Idle,
                    Active,
                    false,
                    30,
                ),
                thread(
                    "t-zzz",
                    "p-ftll",
                    "Try the new font stack",
                    Idle,
                    Shelf::Snoozed { until: None },
                    false,
                    20,
                ),
                thread(
                    "t-done1",
                    "p-ftll",
                    "Add the folder picker",
                    Idle,
                    Settled,
                    false,
                    10,
                ),
                thread(
                    "t-done2",
                    "p-ftll",
                    "Write the architecture doc",
                    Idle,
                    Settled,
                    false,
                    9,
                ),
                thread(
                    "t-copy",
                    "p-site",
                    "Tighten the landing page copy",
                    Idle,
                    Active,
                    true,
                    85,
                ),
                thread("t-hero", "p-site", "Hero image variants", Idle, Active, false, 25),
                thread("t-old", "p-site", "Old pricing table", Idle, Archived, false, 5),
                thread(
                    "t-rune",
                    "p-rune",
                    "Text shaping cache",
                    Running,
                    Active,
                    false,
                    75,
                ),
                thread(
                    "t-scratch",
                    "p-scratch",
                    "Quick regex question",
                    Idle,
                    Active,
                    false,
                    65,
                ),
            ],
        }),
    });
    s.selected = Some("t-unread".into());
}

pub fn filtered(s: &mut State) {
    statuses(s);
    for thread in &mut s.store.shell.threads {
        let (title, machine) = match thread.id.0.as_str() {
            "t-run" => ("Port the diff view", "stapler"),
            "t-hero" => ("Compare the image diff", "forge"),
            "t-rune" => ("Measure the diff on Metal", "forge"),
            _ => continue,
        };
        thread.title = title.into();
        thread.machine = Some(machine.into());
    }
    s.selected = Some("t-run".into());
    s.sidebar.filter = Some(rune::TextEdit::new("diff"));
    s.sidebar.list = Default::default();
}

pub fn menu(s: &mut State) {
    statuses(s);
    s.sidebar.menu = Some(MenuState::new(
        Target::Thread("t-unread".into()),
        MenuAt::Point(150.0, 300.0),
    ));
}

/// The menu of a thread whose messages predate recorded backend ids: no Fork, and why.
pub fn menu_before_forks(s: &mut State) {
    menu(s);
    for thread in &mut s.store.shell.threads {
        thread.sidebar.can = Abilities {
            generate_title: true,
            fork: false,
            predates_forks: true,
        };
    }
}

pub fn search(s: &mut State) {
    statuses(s);
    s.sidebar.view = crate::sidebar::View::Search;
    s.sidebar.search.query = rune::TextEdit::new("event");
    s.sidebar.search.sent = "event".into();
    s.sidebar.search.pending = Some("search-1".into());
    s.apply(Update::Replied {
        request: "search-1".into(),
        reply: Reply::SearchResults {
            query: "event".into(),
            hits: vec![
                SearchHit {
                    thread: "t-unread".into(),
                    project: "p-ftll".into(),
                    title: "Explain the event log".into(),
                    snippet: None,
                    item: None,
                    field: Default::default(),
                    marks: Vec::new(),
                    machine: None,
                    title_marks: Vec::new(),
                },
                SearchHit {
                    thread: "t-run".into(),
                    project: "p-ftll".into(),
                    title: "Stream replies into the transcript".into(),
                    snippet: Some(
                        "…each delta is an item.text_appended event, coalesced every 33 ms…".into(),
                    ),
                    item: Some("i4".into()),
                    field: Default::default(),
                    marks: Vec::new(),
                    machine: None,
                    title_marks: Vec::new(),
                },
                SearchHit {
                    thread: "t-copy".into(),
                    project: "p-site".into(),
                    title: "Tighten the landing page copy".into(),
                    snippet: Some("…the launch event is on the 12th, so the hero says…".into()),
                    item: Some("i9".into()),
                    field: Default::default(),
                    marks: Vec::new(),
                    machine: None,
                    title_marks: Vec::new(),
                },
            ],
        },
    });
    s.sidebar.search.cursor = 1;
}

pub fn archived(s: &mut State) {
    statuses(s);
    s.organize.zone = Some(jiff::tz::TimeZone::UTC);
    s.show_pane(crate::sidebar::Pane::Archived);
    for (id, project, title, day) in [
        ("t-old", "p-ftll", "Port the diff view", 10),
        ("t-rune", "p-rune", "Map the event loop", 8),
        ("t-hero", "p-site", "First boot", 7),
    ] {
        let t = s
            .store
            .shell
            .threads
            .iter_mut()
            .find(|t| t.id.as_str() == id)
            .unwrap();
        t.sidebar.shelf = Shelf::Archived;
        t.project = project.into();
        t.title = title.into();
        t.status = ThreadStatus::Idle;
        t.sidebar.placed_at = Some(1_796_083_200_000 + (day - 1) * 86_400_000);
    }
    s.selected = Some("t-old".into());
}

pub fn restore_thread(s: &mut State) {
    archived(s);
    let t = s
        .store
        .shell
        .threads
        .iter_mut()
        .find(|t| t.id.as_str() == "t-old")
        .unwrap();
    t.machine = Some("stapler".into());
    t.workspace = Some(ftll_protocol::Workspace {
        path: "/work/diff-view".into(),
        worktree: true,
        parked: Some("ftll/diff-view".into()),
        repositories: vec![],
    });
    s.ask_restore("t-old".into());
}

pub fn archive_thread(s: &mut State) {
    statuses(s);
    s.ask_archive("t-hero".into());
}

pub fn toast(s: &mut State) {
    statuses(s);
    let request = RequestId::from("scene-archive");
    s.sidebar.undos.insert(
        request.clone(),
        PendingUndo {
            thread: "t-hero".into(),
            restore: Some(Command::ThreadRestore {
                thread: "t-hero".into(),
                place: Placement::default(),
                revision: 1,
            }),
            asked: false,
        },
    );
    let mut toast = Toast::new("Thread archived", Some(request));
    toast.detail = Some("Hero image variants".into());
    s.sidebar.toast = Some(toast);
}

pub fn confirm(s: &mut State) {
    statuses(s);
    s.sidebar.confirm_delete = Some("t-fail".into());
}

pub fn rename(s: &mut State) {
    statuses(s);
    s.start_rename("t-idle".into());
}

/// S3: the statuses, forty more threads settled, and the Settled fold open: it scrolls past six
/// rows and builds only those in view.
pub fn settled_open(s: &mut State) {
    statuses(s);
    let mut threads = s.store.shell.threads.clone();
    let topics = [
        "Tidy the release notes",
        "Rename the event fields",
        "Check the relay port",
        "Draft the pairing copy",
        "Measure the cold start",
    ];
    for n in 0..40 {
        let title = format!("{} {}", topics[n % topics.len()], n / topics.len() + 1);
        threads.push(thread(
            &format!("t-settled-{n}"),
            "p-ftll",
            &title,
            ThreadStatus::Idle,
            Shelf::Settled,
            false,
            8 - n as i64,
        ));
    }
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
            seq: Seq(41),
            projects: s.store.shell.projects.clone(),
            threads,
        }),
    });
    s.toggle_fold(crate::sidebar::layout::Fold::Settled);
}
