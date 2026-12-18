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
        login: Default::default(),
        activity: None,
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

pub fn menu(s: &mut State) {
    statuses(s);
    let thread = s
        .store
        .shell
        .threads
        .iter_mut()
        .find(|t| t.id.0 == "t-unread")
        .unwrap();
    thread.id = "t-stream".into();
    thread.title = "Port the diff view".into();
    let diff = thread.clone();
    show_diff(s, diff);
    s.sidebar.menu = Some(MenuState::new(
        Target::Thread("t-stream".into()),
        MenuAt::Point(257., 218.),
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
    crate::organize::scenes::pin_clock(s);
    let mut diff = thread(
        "t-stream",
        "p-ftll",
        "Port the diff view",
        ThreadStatus::Idle,
        Shelf::Archived,
        false,
        0,
    );
    diff.machine = Some(super::EXAMPLE_HOST.into());
    diff.workspace = Some(Box::new(ftll_protocol::git::Workspace {
        worktree: true,
        path: "/Users/you/.ftll/worktrees/ftll/diff-view".into(),
        parked: Some("ftll/diff-view".into()),
        repositories: Vec::new(),
    }));
    let day = 86_400_000;
    diff.sidebar.placed_at = Some(crate::organize::scenes::NOW - day);
    let mut map = thread(
        "t-map",
        "p-rune",
        "Map the event loop",
        ThreadStatus::Idle,
        Shelf::Archived,
        false,
        0,
    );
    map.sidebar.placed_at = Some(crate::organize::scenes::NOW - 3 * day);
    let mut boot = thread(
        "t-boot",
        "p-boat",
        "First boot",
        ThreadStatus::Idle,
        Shelf::Archived,
        false,
        0,
    );
    boot.sidebar.placed_at = Some(crate::organize::scenes::NOW - 4 * day);
    connected(s);
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            seq: Seq(10),
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
            projects: ["ftll", "rune", "boat"]
                .into_iter()
                .map(|name| project(&format!("p-{name}"), name, Default::default()))
                .collect(),
            threads: vec![diff.clone(), map, boot],
        }),
    });
    s.show_pane(crate::sidebar::Pane::Archived);
    show_diff(s, diff);
}

fn show_diff(s: &mut State, diff: Thread) {
    use super::item;
    use ftll_protocol::{ItemStatus::Completed, Run, RunStatus, ThreadSnapshot, TurnItemBody};

    s.selected = Some(diff.id.clone());
    let reply = |text: &str| TurnItemBody::AssistantMessage {
        text: text.into(),
        streaming: false,
    };
    let path = "native/crates/ftll-ui/src/git/panel.rs";
    let items = vec![
        item(
            "i1",
            0,
            Completed,
            TurnItemBody::UserMessage {
                text: "Keep the cursor in view when the diff changes.".into(),
                attachments: vec![],
            },
        ),
        item(
            "i2",
            1,
            Completed,
            reply(
                "I found the jump in the split view. The two panes restore their positions separately after a resize.",
            ),
        ),
        item(
            "i3",
            2,
            Completed,
            TurnItemBody::Tool {
                name: "read".into(),
                input: serde_json::json!({"path": path}),
                output: Some("let cursor = split.cursor();".into()),
                images: Vec::new(),
                metadata: serde_json::Value::Null,
            },
        ),
        item(
            "i4",
            3,
            Completed,
            super::hill::patch(path, &[("left.restore();", "split.restore(cursor);")], 38, 12),
        ),
        item(
            "i5",
            4,
            Completed,
            reply("Both panes now follow the same line. I’ll check the behavior at narrow widths."),
        ),
    ];
    s.apply(Update::Stream {
        topic: Topic::Thread(diff.id.clone()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(10),
            thread: diff,
            runs: vec![Run {
                login: None,
                id: "r1".into(),
                thread: "t-stream".into(),
                status: RunStatus::Completed,
                started_at: 0,
                ended_at: Some(1),
            }],
            items,
            log: None,
            queue: vec![],
            usage: None,
            session_from: None,
            undelivered: vec![],
        }),
    });
}

pub fn restore(s: &mut State) {
    archived(s);
    s.ask_restore("t-stream".into());
}

pub fn toast(s: &mut State) {
    statuses(s);
    let archived = s
        .store
        .shell
        .threads
        .iter_mut()
        .find(|t| t.id.0 == "t-hero")
        .unwrap();
    archived.sidebar.shelf = Shelf::Archived;
    s.sidebar.list = Default::default();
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
    let mut toast = Toast::new("Archived", Some(request));
    toast.archive_title = Some(archived.title.clone());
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
    super::streaming(s);
    statuses(s);
    let mut threads = s.store.shell.threads.clone();
    if let Some(running) = threads.iter_mut().find(|t| t.id.0 == "t-run") {
        running.id = "t-stream".into();
        s.selected = Some(running.id.clone());
    }
    let topics = [
        "Restore the last tab",
        "Extract status dots",
        "Fix a cursor jump",
        "Remove sidebar flicker",
        "Record startup time",
        "Render Markdown",
        "Set up worktrees",
        "Add CI logs",
        "Archive completed runs",
    ];
    let now = s.sidebar.now();
    for (i, t) in threads
        .iter_mut()
        .filter(|t| t.sidebar.shelf == Shelf::Settled)
        .enumerate()
    {
        t.updated_at = now - (41 + i as i64) * 86_400_000;
    }
    for n in 0..40 {
        let title = topics
            .get(n)
            .map_or_else(|| format!("Tidy release notes {n}"), |t| (*t).into());
        let mut row = thread(
            &format!("t-settled-{n}"),
            "p-ftll",
            &title,
            ThreadStatus::Idle,
            Shelf::Settled,
            false,
            0,
        );
        row.updated_at = now - (n as i64 + 1) * 86_400_000;
        threads.push(row);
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

/// A running thread in a named group stays with the group, even with Working enabled.
pub fn grouped(s: &mut State) {
    use ThreadStatus::{Idle, NeedsApproval, Running};
    connected(s);
    let iris = super::EXAMPLE_HOST;
    let threads: Vec<_> = [
        ("t-stream", "p-ftll", "Port the diff view", Running, iris),
        ("t-metal", "p-rune", "Measure text on Metal", Running, "forge"),
        ("t-build", "p-boat", "Build the base image", Running, "forge"),
        ("t-pair", "p-ftll", "Pair a new machine", NeedsApproval, iris),
        ("t-cache", "p-ftll", "Cache the file tree", Idle, iris),
        ("t-relay", "p-ftll", "Reconnect over relay", Idle, "studio"),
        ("t-caret", "p-rune", "Fix the caret on resize", Idle, "forge"),
        ("t-clip", "p-rune", "Clip rounded corners", Idle, iris),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (id, project, title, status, machine))| {
        let mut row = thread(id, project, title, status, Shelf::Active, false, 10 - i as i64);
        row.machine = Some(machine.into());
        if matches!(id, "t-build" | "t-pair") {
            row.group = Some("Launch week".into());
        }
        row
    })
    .collect();
    let diff = threads[0].clone();
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            seq: Seq(10),
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
            projects: ["ftll", "rune", "boat"]
                .into_iter()
                .map(|name| project(&format!("p-{name}"), name, Default::default()))
                .collect(),
            threads,
        }),
    });
    s.sidebar.working = true;
    show_diff(s, diff);
}

pub fn filtered(s: &mut State) {
    grouped(s);
    for t in &mut s.store.shell.threads {
        match t.id.as_str() {
            "t-relay" => t.title = "Diff keyboard shortcuts".into(),
            "t-metal" => t.title = "Measure diff rows".into(),
            _ => {}
        }
    }
    s.show_pane(crate::sidebar::Pane::Filter);
    s.sidebar.filter = rune::TextEdit::new("diff");
}

pub fn project_details(s: &mut State) {
    grouped(s);
    let project = &mut s.store.shell.projects[0];
    project.name = "FTLL desktop".into();
    project.remote = Some("git@github.com:dan/ftll.git".into());
    project.path = "~/Developer/ftll".into();
    s.project_details("p-ftll".into());
}

pub fn repo_menu(s: &mut State) {
    grouped(s);
    s.sidebar.menu = Some(MenuState::new(
        Target::Project("p-ftll".into()),
        MenuAt::Point(235., 180.),
    ));
}

pub fn projects(s: &mut State, query: &str) {
    use crate::organize::scenes::{NOW, pin_clock};
    use ftll_protocol::placement::Checkout;
    grouped(s);
    pin_clock(s);
    s.sidebar.clock = Some(NOW);
    let shell = &mut s.store.shell;
    let mut orbit = project("p-orbit", "orbit", Default::default());
    orbit.sidebar.archived = true;
    orbit.sidebar.archived_at = Some(NOW - 3 * 86_400_000);
    shell.projects.push(orbit);
    for project in &mut shell.projects {
        let (machine, minutes) = match project.id.as_str() {
            "p-rune" => ("studio", 8),
            "p-boat" => (super::EXAMPLE_HOST, 14),
            _ => (super::EXAMPLE_HOST, 0),
        };
        project.checkouts.push(Checkout {
            machine: machine.into(),
            path: project.path.clone(),
        });
        for t in shell.threads.iter_mut().filter(|t| t.project == project.id) {
            t.machine = Some(machine.into());
            t.updated_at = NOW - minutes * 60_000;
        }
    }
    crate::organize::projects::scene(s, query);
}

pub fn project_edit(s: &mut State) {
    projects(s, "");
    s.store.shell.projects[0].name = "FTLL desktop".into();
    s.edit_identity("p-ftll".into());
}
