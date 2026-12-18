//! The `hill` scene: the design's benchmark. A full window of real content at the size it is
//! judged at (1440 by 904): a dozen threads in three projects, a finished turn that read, ran and
//! edited four files, a follow-up, and a reply still streaming.

use ftll_client::{Topic, Update};
use ftll_protocol::{
    Abilities, FilePatch, ItemStatus, Project, ProjectSidebar, Run, RunStatus, Seq, Shelf, ShellSnapshot,
    StreamItem, Thread, ThreadSidebar, ThreadSnapshot, ThreadStatus, TokenUsage, TurnItem, TurnItemBody,
};
use serde_json::json;

use super::connected;
use crate::app::State;

/// The window the scene is judged at.
pub const WINDOW: (f32, f32) = (1440.0, 904.0);

const SELECTED: &str = "t-hill";
/// Where the scene's clock stands: the first run started here.
const T0: i64 = 1_765_000_000_000;

fn project(id: &str, name: &str) -> Project {
    Project {
        id: id.into(),
        name: name.into(),
        path: format!("/Users/you/src/{name}"),
        created_at: 0,
        sidebar: ProjectSidebar::default(),
        checkouts: Vec::new(),
        trust: Default::default(),
        git: None,
        remote: None,
        repo: None,
    }
}

fn thread(id: &str, project: &str, title: &str, status: ThreadStatus, shelf: Shelf, at: i64) -> Thread {
    Thread {
        group: None,
        id: id.into(),
        project: project.into(),
        title: title.into(),
        backend: "opencode".into(),
        model: Some("opencode/big-pickle".into()),
        status,
        created_at: 0,
        updated_at: T0 - at * 60_000,
        sidebar: ThreadSidebar {
            shelf,
            can: Abilities {
                generate_title: true,
                fork: true,
                predates_forks: false,
            },
            ..ThreadSidebar::default()
        },
        workspace: None,
        pr: None,
        issue: None,
        machine: None,
        runtime_mode: Default::default(),
        grants: Vec::new(),
        project_config: true,
        variant: Default::default(),
        resume_at: None,
        login: Default::default(),
        activity: None,
        forked_from: None,
    }
}

fn in_worktree(mut t: Thread, name: &str) -> Thread {
    t.workspace = Some(Box::new(ftll_protocol::git::Workspace {
        path: format!("/Users/you/.ftll/worktrees/ftll/{name}"),
        worktree: true,
        parked: None,
        repositories: Vec::new(),
    }));
    t
}

fn threads() -> Vec<Thread> {
    use Shelf::{Active, Pinned, Settled, Snoozed};
    use ThreadStatus::{Failed, Idle, NeedsApproval, Running};
    let mut unread = thread(
        "t-fold",
        "p-ftll",
        "Fold finished turns behind their time",
        Idle,
        Active,
        12,
    );
    unread.sidebar.unread = true;
    unread.sidebar.finished = 1;
    vec![
        thread(
            "t-marks",
            "p-ftll",
            "Pixel status marks for every state",
            Idle,
            Pinned,
            300,
        ),
        in_worktree(
            thread(
                SELECTED,
                "p-ftll",
                "Hill-climb the app against the reference",
                Running,
                Active,
                0,
            ),
            "design-hillclimb",
        ),
        thread(
            "t-stage",
            "p-ftll",
            "Run the migration on staging",
            NeedsApproval,
            Active,
            3,
        ),
        unread,
        thread(
            "t-wgpu",
            "p-ftll",
            "Bump wgpu and fix the build",
            Failed,
            Active,
            40,
        ),
        thread("t-sqlite", "p-ftll", "Event log in SQLite", Idle, Active, 180),
        thread(
            "t-proto",
            "p-ftll",
            "Split the protocol into modules",
            Idle,
            Active,
            900,
        ),
        thread(
            "t-scroll",
            "p-ftll",
            "Profile the scroll path",
            Idle,
            Snoozed { until: None },
            2000,
        ),
        thread("t-old1", "p-ftll", "Reconnect after sleep", Idle, Settled, 3000),
        thread("t-atlas", "p-kit", "Icon atlas at 1x and 2x", Running, Active, 1),
        thread(
            "t-ime",
            "p-kit",
            "IME preedit in single-line fields",
            Idle,
            Active,
            600,
        ),
        thread(
            "t-copy",
            "p-site",
            "Tighten the landing page copy",
            Idle,
            Active,
            1500,
        ),
        thread("t-hero", "p-site", "Hero image variants", Idle, Active, 2900),
    ]
}

fn item(id: &str, run: &str, ordinal: u64, at: (i64, i64), body: TurnItemBody) -> TurnItem {
    TurnItem {
        id: id.into(),
        thread: SELECTED.into(),
        run: Some(run.into()),
        ordinal,
        status: ItemStatus::Completed,
        body,
        parent: None,
        started_at: Some(T0 + at.0),
        ended_at: Some(T0 + at.1),
    }
}

fn tool(name: &str, input: serde_json::Value) -> TurnItemBody {
    TurnItemBody::Tool {
        name: name.into(),
        input,
        output: Some(String::new()),
        images: vec![],
        metadata: serde_json::Value::Null,
    }
}

pub(super) fn patch(path: &str, lines: &[(&str, &str)], additions: u32, deletions: u32) -> TurnItemBody {
    let mut text = format!("--- {path}\n+++ {path}\n@@ -12,6 +12,6 @@\n");
    for (sign, line) in lines {
        text.push_str(&format!("{sign}{line}\n"));
    }
    TurnItemBody::FileChange {
        path: path.into(),
        diffs: vec![FilePatch {
            path: path.into(),
            patch: text,
            additions,
            deletions,
        }],
    }
}

fn items() -> Vec<TurnItem> {
    let mut items = vec![
        item(
            "u1",
            "r1",
            0,
            (0, 0),
            TurnItemBody::UserMessage {
                text: "Sidebar rows read heavy next to the reference. Tighten the type scale and give every action an icon.".into(),
                attachments: Default::default(),
            },
        ),
        item(
            "k1",
            "r1",
            1,
            (1_000, 9_000),
            TurnItemBody::Reasoning {
                text: "Rows are 30 pt with 13 pt text; the reference sits nearer 28.".into(),
                streaming: false,
            },
        ),
        item(
            "x1",
            "r1",
            2,
            (9_000, 9_400),
            tool("read", json!({"path": "crates/ftll-design/src/theme/text.rs"})),
        ),
        item(
            "x2",
            "r1",
            3,
            (9_400, 10_100),
            tool("grep", json!({"pattern": "size::ROW", "path": "crates"})),
        ),
        item(
            "x3",
            "r1",
            4,
            (10_100, 10_300),
            tool("read", json!({"path": "crates/ftll-ui/src/sidebar/threads.rs"})),
        ),
        item(
            "f1",
            "r1",
            5,
            (30_000, 31_000),
            patch(
                "crates/ftll-design/src/theme/mod.rs",
                &[(" ", "pub mod size {"), ("-", "    pub const ROW: f32 = 30.0;"), ("+", "    pub const ROW: f32 = 28.0;"), (" ", "}")],
                1,
                1,
            ),
        ),
        item(
            "f2",
            "r1",
            6,
            (60_000, 61_000),
            patch(
                "crates/ftll-design/src/theme/icon.rs",
                &[("+", "pub const SIZE: f32 = 16.0;"), ("+", "pub const SMALL: f32 = 14.0;")],
                172,
                0,
            ),
        ),
        item(
            "f3",
            "r1",
            7,
            (120_000, 121_000),
            patch(
                "crates/ftll-ui/src/sidebar/threads.rs",
                &[("-", "pub const INDENT: f32 = space::X5 + 2.0;"), ("+", "pub const INDENT: f32 = space::X2;")],
                38,
                54,
            ),
        ),
        item(
            "f4",
            "r1",
            8,
            (200_000, 201_000),
            patch(
                "docs/DESIGN.md",
                &[("+", "Section labels are quiet and in sentence case.")],
                24,
                9,
            ),
        ),
        item(
            "x4",
            "r1",
            9,
            (300_000, 382_000),
            TurnItemBody::CommandExecution {
                command: "cargo test -p ftll-ui".into(),
                output: Some("test result: ok. 214 passed; 0 failed".into()),
                exit_code: Some(0),
            },
        ),
        item(
            "a1",
            "r1",
            10,
            (383_000, 394_000),
            TurnItemBody::AssistantMessage {
                text: "Rows are 28 pt now and every action carries an icon from one thin-stroke set, so the sidebar fits two more threads before it scrolls.\n\n\
                       - Section labels are quiet sentence case instead of tracked capitals.\n\
                       - Icons are drawn once per size into the glyph atlas, so they cost nothing a frame.\n\
                       - `cargo test -p ftll-ui` passes, 214 tests.\n\n\
                       The gallery hasn't been re-rendered yet."
                    .into(),
                streaming: false,
            },
        ),
        item(
            "s1",
            "r1",
            11,
            (394_000, 394_000),
            TurnItemBody::Usage {
                usage: TokenUsage {
                    input: 18_204,
                    output: 2_310,
                    reasoning: 410,
                    cache_read: 96_118,
                    cache_write: 0,
                    cost: 0.0,
                },
            },
        ),
        item(
            "u2",
            "r2",
            12,
            (400_000, 400_000),
            TurnItemBody::UserMessage {
                text: "Where do the icons get rasterised, and does that cost anything per frame?".into(),
                attachments: Default::default(),
            },
        ),
        item(
            "x5",
            "r2",
            13,
            (401_000, 401_600),
            tool("grep", json!({"pattern": "fn icon", "path": "rune/src"})),
        ),
    ];
    let mut streaming = item(
        "a2",
        "r2",
        14,
        (402_000, 402_000),
        TurnItemBody::AssistantMessage {
            text: "Once per size and colour. `rune::icon` draws through the same atlas as glyphs, so after the first frame an icon is one textured quad and".into(),
            streaming: true,
        },
    );
    streaming.status = ItemStatus::Running;
    streaming.ended_at = None;
    items.push(streaming);
    items
}

pub fn hill(s: &mut State) {
    connected(s);
    let mut threads = threads();
    // Pull requests, as G2 syncs them: one open with checks running, one draft, one whose checks
    // fail, one merged.
    {
        use ftll_protocol::git::{PrChecks, PrState, ThreadPr};
        for (id, number, state, checks) in [
            (SELECTED, 193, PrState::Open, PrChecks::Pending),
            ("t-stage", 188, PrState::Draft, PrChecks::None),
            ("t-copy", 42, PrState::Open, PrChecks::Failing),
            ("t-atlas", 31, PrState::Merged, PrChecks::Passing),
        ] {
            if let Some(t) = threads.iter_mut().find(|t| t.id.as_str() == id) {
                t.pr = Some(ThreadPr {
                    number,
                    state,
                    checks,
                    ..ThreadPr::default()
                });
            }
        }
    }
    let selected = threads.iter().find(|t| t.id.as_str() == SELECTED).cloned();
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            seq: Seq(40),
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
            projects: vec![
                project("p-ftll", "ftll"),
                project("p-kit", "rune-kit"),
                project("p-site", "website"),
            ],
            threads,
        }),
    });
    s.selected = Some(SELECTED.into());
    // The threads opened this session: the titlebar's tabs while the sidebar is closed.
    s.sidebar.tabs = ["t-marks", SELECTED, "t-stage", "t-atlas", "t-fold", "t-copy"]
        .into_iter()
        .map(Into::into)
        .collect();
    s.sidebar.clock = Some(T0 + 402_000);
    // Use the same frame as a fresh install.
    s.appearance.look = crate::APP_LOOK;
    s.orchestrators = vec![
        crate::sidebar::orchestrators::Orchestrator {
            id: "parity".into(),
            name: "Parity".into(),
            goal: "T3 Code parity, CORE rows".into(),
            agents: 12,
            waiting: 1,
            paused: false,
            running: true,
            captain: None,
            // Hub finish (H11)
            unread: 0,
        },
        crate::sidebar::orchestrators::Orchestrator {
            id: "perf".into(),
            name: "Frame budget".into(),
            goal: "p99 under 2 ms in every scene".into(),
            agents: 3,
            waiting: 0,
            paused: false,
            running: true,
            captain: None,
            // Hub finish (H11)
            unread: 0,
        },
    ];
    let Some(thread) = selected else { return };
    s.apply(Update::Stream {
        topic: Topic::Thread(SELECTED.into()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(40),
            thread,
            runs: vec![
                Run {
                    login: None,
                    id: "r1".into(),
                    thread: SELECTED.into(),
                    status: RunStatus::Completed,
                    started_at: T0,
                    ended_at: Some(T0 + 394_000),
                },
                Run {
                    login: None,
                    id: "r2".into(),
                    thread: SELECTED.into(),
                    status: RunStatus::Running,
                    started_at: T0 + 400_000,
                    ended_at: None,
                },
            ],
            items: items(),
            log: None,
            queue: Default::default(),
            session_from: Default::default(),
            undelivered: Default::default(),
            usage: Default::default(),
        }),
    });
}

/// The benchmark over each backdrop the v3.2 tournament judged (docs/DESIGN.md §16).
fn over(s: &mut State, b: ftll_design::theme::backdrop::Backdrop) {
    hill(s);
    s.appearance.look.backdrop = Some(b);
}

pub fn nebula(s: &mut State) {
    over(s, ftll_design::theme::backdrop::Backdrop::Nebula);
}

pub fn horizon(s: &mut State) {
    over(s, ftll_design::theme::backdrop::Backdrop::Horizon);
}

pub fn streaks(s: &mut State) {
    over(s, ftll_design::theme::backdrop::Backdrop::Streaks);
}

pub fn rise(s: &mut State) {
    over(s, ftll_design::theme::backdrop::Backdrop::Rise);
}

/// The benchmark under each frost the v3.2 tournament judged.
fn frosted_by(s: &mut State, f: ftll_design::theme::backdrop::Frost) {
    hill(s);
    s.appearance.look.frost = f;
}

pub fn frost_grain(s: &mut State) {
    frosted_by(s, ftll_design::theme::backdrop::Frost::Grain);
}

pub fn frost_soft(s: &mut State) {
    frosted_by(s, ftll_design::theme::backdrop::Frost::Soft);
}

pub fn frost_pixel(s: &mut State) {
    frosted_by(s, ftll_design::theme::backdrop::Frost::Pixel);
}

/// The benchmark with the Settings sheet open.
pub fn settings(s: &mut State) {
    hill(s);
    s.sidebar.settings = true;
}

/// The L frame's variants the v4 round judged (docs/DESIGN.md §17).
pub fn l_content(s: &mut State) {
    hill(s);
    s.appearance.look.title = ftll_design::window::TitlePlace::Content;
}

pub fn l_frost(s: &mut State) {
    hill(s);
    s.appearance.look.chrome = ftll_design::window::ChromeMaterial::Frost;
}

pub fn l_separate(s: &mut State) {
    hill(s);
    s.appearance.look.inset = ftll_design::window::Inset::Separate;
}

/// The benchmark with rows that have nothing else to say drawn on two lines, the time first.
pub fn rows_time_left(s: &mut State) {
    hill(s);
    s.sidebar.bare = crate::sidebar::threads::Bare::TimeLeft;
}

/// The benchmark under each section style the v4 round judged.
fn sections_as(s: &mut State, style: crate::sidebar::SectionStyle) {
    hill(s);
    s.sidebar.section_style = style;
}

pub fn sections_plain(s: &mut State) {
    sections_as(s, crate::sidebar::SectionStyle::Plain);
}

pub fn sections_icon(s: &mut State) {
    sections_as(s, crate::sidebar::SectionStyle::Icon);
}

pub fn sections_chevron(s: &mut State) {
    sections_as(s, crate::sidebar::SectionStyle::Chevron);
}

pub fn sections_rule(s: &mut State) {
    sections_as(s, crate::sidebar::SectionStyle::Rule);
}

/// The benchmark with the sidebar closed: the open threads as tabs across the titlebar.
pub fn closed(s: &mut State) {
    hill(s);
    s.sidebar.closed = true;
}

/// The benchmark on the Inbox: what waits on you, across projects and swarms.
pub fn inbox(s: &mut State) {
    hill(s);
    s.sidebar.view = crate::sidebar::View::Inbox;
}

/// The benchmark on Search, with a query typed.
pub fn search(s: &mut State) {
    hill(s);
    s.sidebar.view = crate::sidebar::View::Search;
}

/// The benchmark grouped by time.
pub fn by_time(s: &mut State) {
    hill(s);
    s.sidebar.grouping = crate::sidebar::layout::Grouping::Time;
}

/// The benchmark in each sidebar treatment the v3.1 tournament judged (docs/DESIGN.md §14).
fn with(s: &mut State, frame: ftll_design::window::Frame, selection: crate::appearance::Selection) {
    hill(s);
    s.appearance.look = Default::default();
    s.appearance.look.frame = frame;
    s.appearance.selection = selection;
}

pub fn flush(s: &mut State) {
    with(
        s,
        ftll_design::window::Frame::Flush,
        crate::appearance::Selection::Fill,
    );
}

pub fn tinted(s: &mut State) {
    with(
        s,
        ftll_design::window::Frame::Tinted,
        crate::appearance::Selection::Fill,
    );
}

pub fn float(s: &mut State) {
    with(
        s,
        ftll_design::window::Frame::FloatSidebar,
        crate::appearance::Selection::Fill,
    );
}

pub fn float_both(s: &mut State) {
    with(
        s,
        ftll_design::window::Frame::FloatBoth,
        crate::appearance::Selection::Fill,
    );
}

pub fn float_outline(s: &mut State) {
    with(
        s,
        ftll_design::window::Frame::FloatSidebar,
        crate::appearance::Selection::Outline,
    );
}

pub fn float_both_lift(s: &mut State) {
    with(
        s,
        ftll_design::window::Frame::FloatBoth,
        crate::appearance::Selection::Lift,
    );
}

/// The benchmark with a glass sidebar, its blur emulated over `wall` (a snapshot can't capture
/// the OS's material).
fn glass(
    s: &mut State,
    glass: ftll_design::theme::wallpaper::Glass,
    wall: ftll_design::theme::wallpaper::Wallpaper,
) {
    hill(s);
    s.appearance.look.frame = ftll_design::window::Frame::FloatSidebar;
    s.appearance.look.glass = glass;
    s.appearance.look.emulate = Some(wall);
}

pub fn frosted(s: &mut State) {
    use ftll_design::theme::wallpaper::{Glass, Wallpaper};
    glass(s, Glass::Frosted, Wallpaper::Colourful);
}

pub fn smoked(s: &mut State) {
    use ftll_design::theme::wallpaper::{Glass, Wallpaper};
    glass(s, Glass::Smoked, Wallpaper::Colourful);
}

pub fn clear(s: &mut State) {
    use ftll_design::theme::wallpaper::{Glass, Wallpaper};
    glass(s, Glass::Clear, Wallpaper::Colourful);
}

pub fn frosted_dark_wall(s: &mut State) {
    use ftll_design::theme::wallpaper::{Glass, Wallpaper};
    glass(s, Glass::Frosted, Wallpaper::Dark);
}

pub fn smoked_dark_wall(s: &mut State) {
    use ftll_design::theme::wallpaper::{Glass, Wallpaper};
    glass(s, Glass::Smoked, Wallpaper::Dark);
}

pub fn clear_dark_wall(s: &mut State) {
    use ftll_design::theme::wallpaper::{Glass, Wallpaper};
    glass(s, Glass::Clear, Wallpaper::Dark);
}

/// Home: the hill's threads with none open, what waits, what runs and the latest.
pub fn home(s: &mut State) {
    hill(s);
    s.selected = None;
}

/// The Inbox snapshot includes the swarm question and the staging approval.
pub fn home_review(s: &mut State) {
    home(s);
    s.orchestrators[0].name = "ftll swarm".into();
    for t in &mut s.store.shell.threads {
        if t.id.as_str() == "t-stage" {
            t.machine = Some("studio".into());
        }
        if t.status == ThreadStatus::Running {
            let (machine, line) = if t.id.as_str() == SELECTED {
                ("studio", "Reading panel.rs")
            } else {
                ("forge", "Running cargo test")
            };
            t.machine = Some(machine.into());
            t.activity = Some(line.into());
        }
    }
    crate::queue::scenes::home_requests(s);
}

pub fn new_thread(s: &mut State) {
    hill(s);
    let new = thread(
        "t-new",
        "p-ftll",
        "New thread",
        ThreadStatus::Idle,
        Shelf::Active,
        0,
    );
    s.selected = Some(new.id.clone());
    s.store.shell.threads.insert(0, new.clone());
    for t in &mut s.store.shell.threads {
        t.machine = Some("studio".into());
        s.store.git.insert(
            t.id.clone(),
            crate::git::scenes::status(
                if t.workspace.is_some() { "files" } else { "main" },
                t.workspace.is_some(),
            ),
        );
    }
    s.apply(Update::Stream {
        topic: Topic::Thread(new.id.clone()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(41),
            thread: new,
            runs: Vec::new(),
            items: Vec::new(),
            log: None,
            queue: Vec::new(),
            session_from: None,
            undelivered: Vec::new(),
            usage: None,
        }),
    });
}
