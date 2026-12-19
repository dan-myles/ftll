//! The selected thread: its header, transcript and composer.
//!
//! - [`timeline`]: which items are drawn, grouped and in what rows; rebuilt only on structural
//!   change. The transcript windows those rows with `virtual_rows`.
//! - [`items`]: messages, reasoning, plans, subagents, dividers, turn ends.
//! - [`tools`]: the activity log of tool calls. [`diff`]: file changes.
//! - [`markdown`]: replies, code blocks and file links. [`links`]: what a file reference is.
//! - [`images`], [`find`]: thumbnails and zoom; find in thread.
//! - [`state`]: what the transcript remembers, and the [`Intent`]s it raises for other panes.

use crate::i18n::Translate;
pub mod diff;
pub mod find;
mod goal;
pub mod images;
pub mod items;
pub mod links;
pub mod markdown;
pub mod output;
// N2: cite a selection into the composer.
pub mod quote;
pub(crate) mod recovery;
pub mod scenes;
mod side;
pub mod state;
pub mod timeline;
pub mod tools;

pub use state::{Intent, TranscriptState};
pub use timeline::ToolVisibility;

use ftll_design::theme::{brand, code};
use ftll_protocol::TurnItemBody;
use rune::{El, GrowthSpec, Key, KeyEvent, ScrollSpec, Tx, col, el, memo, row};

use crate::app::State;
use crate::composer;
use crate::theme::parts::Tone;
use crate::theme::{self, Theme, dither, glass, icon, parts, size, space, text};
use timeline::Row;

/// Estimate a short reply as one line of prose and its leading space. This
/// keeps virtual scroll anchors close as Rune replaces estimates with measurements.
const ESTIMATED_ROW: f32 = space::X10;
/// How far a subagent's work sits in from the card above it.
const NEST_INDENT: f32 = space::X5;
const BAR_FULL: f32 = size::MEASURE;

/// Whether the thread's title row sits in the L frame's top bar rather than atop the thread. With
/// the sidebar closed the bar holds the tabs, so the row comes back down, without its title.
pub fn header_in_bar(s: &State) -> bool {
    use ftll_design::window::{Frame, TitlePlace};
    let look = s.appearance.look;
    look.frame == Frame::L && look.title == TitlePlace::Bar && !s.sidebar.show_tabs()
}

pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> El {
    view_with(s, th, window, None)
}

/// [`view`], with `tail` under the composer: the generative canvas's (G1) decision confirms.
pub fn view_with(s: &State, th: &Theme, window: (f32, f32), tail: Option<El>) -> El {
    if s.selected.is_none() {
        return crate::home::view(s, th);
    }
    if let Some(page) = &s.git.overview {
        return crate::git::repositories::view(s, th, page, window.0 - s.side_width());
    }
    let header = (!header_in_bar(s) && !s.chief_selected()).then(|| header(s, th, window, false));
    let mut thread = col()
        .key("thread")
        .grow(1.0)
        .shrink()
        .w_full()
        .on_key(|s: &mut State, key: &KeyEvent, tx: &mut Tx| on_key(s, key, tx))
        .children(header)
        .children(goal::panel(s, th));
    if let Some(find) = &s.transcript.find {
        thread = thread.child(theme::motion::screen(
            col()
                .key("find-slot")
                .w_full()
                .px(space::X6)
                .pt(space::X3)
                .items_center()
                .child(find::bar(find, th)),
        ));
    }
    let missing = s
        .selected
        .as_ref()
        .and_then(|id| s.store.unavailable.get(id))
        .is_some_and(|error| error.code == ftll_protocol::ErrorCode::NotFound);
    if !missing
        && !s.selected_archived()
        && let Some((current, project)) = new_thread(s)
    {
        thread = thread.child(start(s, th, window.1, current, project));
    } else {
        let chief = s.chief_selected();
        let brief = chief.then(|| crate::chief::brief::catch_up(s, th)).flatten();
        // The generative canvas (G1): while the decision's confirms are by the conversation, its
        // queue card would only repeat them.
        let request = (chief && brief.is_none() && tail.is_none())
            .then(|| crate::chief::brief::request(s, th))
            .flatten();
        let split = side::split(s, window);
        let from = if split {
            s.transcript.timeline.inherited_rows
        } else {
            0
        };
        let transcript = brief.unwrap_or_else(|| transcript(s, th, from, tail));
        // The generative canvas (G1): Construct's composer rides in the transcript (`transcript`).
        let footer = (!missing && !s.chief_visible()).then(|| footer(s, th, false));
        thread = if split {
            // Both columns replace the single transcript at once. Let each
            // rewrap once at its landing width as the sidebar moves.
            thread.child(theme::motion::page(
                th,
                row()
                    .key("side-panes")
                    .hold_landing_width()
                    .w_full()
                    .grow(1.)
                    .shrink()
                    .child(side::history(s, th, from))
                    .child(
                        col()
                            .key("side-conversation")
                            .w(0.)
                            .grow(534.)
                            .min_w(0.)
                            .shrink()
                            .child(side::heading(s, th))
                            .child(transcript)
                            .children(footer),
                    ),
            ))
        } else {
            let (transcript, footer) = if s.transcript.timeline.inherited_rows > 0 {
                // The split owns a second placement of this editor. Never
                // leave a fading copy behind the one that now takes input.
                (
                    theme::motion::page(th, transcript.hold_landing_width()),
                    footer.map(|editor| theme::motion::page(th, editor.hold_landing_width())),
                )
            } else {
                (transcript, footer)
            };
            thread
                .child(transcript)
                .children(request.map(|card| {
                    col()
                        .w_full()
                        .px(48.)
                        .pb(16.)
                        .items_center()
                        .child(card.max_w(size::MEASURE))
                }))
                .children(footer)
        };
    }
    thread
}

/// The open thread's title row: the title (unless the open tab already names it), its project,
/// git, its state, and the bar's icon buttons. `bare` draws it without its own ground and
/// hairline, for the L frame's top bar.
pub fn header(s: &State, th: &Theme, window: (f32, f32), bare: bool) -> El {
    let Some(id) = &s.selected else {
        return el();
    };
    let shell_thread = s.store.shell.thread(id);
    let title = s
        .thread()
        .map(|v| v.thread.title.clone())
        .or_else(|| shell_thread.map(|t| t.title.clone()))
        .unwrap_or_default();
    let project = shell_thread
        .and_then(|t| s.store.shell.projects.iter().find(|p| p.id == t.project))
        .filter(|p| !p.sidebar.scratch)
        .map(|p| p.name.clone());
    let room = window.0 - s.side_width();
    let wide = room >= BAR_FULL && !s.sidebar.compact();
    let tight = s.sidebar.compact() && (window.0 < size::SIDEBAR_FROM || room < size::MEASURE_MIN);
    let actions = s.actions_bar();
    // Keep the thread title and the switch label readable in the narrow bar.
    let project = project.filter(|_| {
        !tight
            && (s.sidebar.show_tabs()
                || room >= size::MEASURE_MIN
                || actions.as_ref().is_none_or(|a| a.autopilot.is_none()))
    });
    // Agent questions (U6): while a question or approval waits on the user, the agent is held,
    // so the bar says only that, not "Working" beside it.
    let waiting = crate::approvals::waiting_label(s);
    let label = if waiting.is_some() { None } else { s.state_label() };
    // Usage limits (U6): a thread set to resume when its limit resets isn't failed, and isn't
    // waiting on you either.
    let resuming = shell_thread.and_then(|thread| match s.sidebar.glance(thread)? {
        crate::sidebar::Glance::Resuming { at } => Some(localized!(
            th,
            "Resumes at {}",
            "Se reanuda a las {}",
            crate::sidebar::threads::clock(at)
        )),
        crate::sidebar::Glance::Paused => Some(s.reset_at().map_or_else(
            || th.tr("Paused").to_owned(),
            |at| {
                localized!(
                    th,
                    "Paused until {}",
                    "En pausa hasta las {}",
                    crate::sidebar::threads::clock(at)
                )
            },
        )),
        _ => None,
    });
    let label = if resuming.is_some() { None } else { label };
    let archived = shell_thread.is_some_and(|t| t.sidebar.shelf == ftll_protocol::Shelf::Archived);
    let bar_of = Bar {
        archived,
        title: if s.sidebar.show_tabs() {
            String::new()
        } else {
            title
        },
        thread: id.clone(),
        side_parent: shell_thread
            .and_then(|t| t.forked_from.as_deref())
            .filter(|o| o.side_chat && !side::split(s, window))
            .map(|o| {
                (
                    o.thread.clone(),
                    s.store
                        .shell
                        .thread(&o.thread)
                        .map_or(&o.title, |t| &t.title)
                        .clone(),
                )
            }),
        project,
        label,
        mode: s.transcript.timeline.mode(),
        panel: s.git.open && s.git.tab != crate::git::Tab::Terminal,
        terminal: s.git.open && s.git.tab == crate::git::Tab::Terminal,
        tight,
        machine: crate::machines::thread::of_selected(s).map(|id| {
            let name = crate::machines::name_of(s, &id);
            (name, crate::machines::is_offline(s, &id))
        }),
        moving: s.machines.mover.as_ref().is_some_and(|m| m.thread == *id),
        theme: theme::key(th),
        // git
        git: s.git_bar().map(|mut g| {
            g.compact = !wide;
            g
        }),
        // Approvals
        waiting,
        // Resume at reset (U6)
        resumes: resuming,
        // Git actions
        actions: actions.map(|mut actions| {
            if s.sidebar.compact() {
                actions.autopilot = None;
            }
            actions
        }),
        // Projects and scripts
        scripts: s.scripts_bar(),
        bare,
    };
    // The bar changes only with what it shows, so typing and streaming don't rebuild it.
    memo("thread-header", hash(&bar_of), || bar(th, bar_of))
}

/// Apply scroll reports and redraw finished images and math.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let clock = crate::fleet::poll_clock(s, now, tx);
    // Scroll reports have no input transaction. Apply the last edge in a poll
    // so even a single wheel step can ask Rune to animate the button.
    let jump = s.transcript.pending_bottom.take();
    if let Some(at) = jump {
        s.transcript.at_bottom = at;
        tx.animated();
    }
    // N2: a scene's selection, made once its text is drawn.
    if let Some((key, range)) = s.transcript.select_once.take() {
        tx.select_text(key, range);
    }
    // Images in messages (U6): sent images rows drew are asked for here, outside the view.
    s.ask_sent_images();
    // N2: math finished rendering, so the rows that drew it build again.
    let math = s.transcript.math.changed();
    let (images, sent) = s.transcript.images.poll_changes();
    if sent && tx.window_visible() && !s.motion.reduced() {
        tx.animated();
    }
    clock || images || math || jump.is_some()
}

/// mod+F finds in the thread; Escape closes the find bar or the zoomed image.
pub fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    if s.transcript.zoomed.is_some() {
        match key.key {
            Key::Escape => s.transcript.zoom(None),
            Key::Left => images::step(s, false),
            Key::Right => images::step(s, true),
            _ => return false,
        }
        return true;
    }
    if key.key == Key::Escape && s.transcript.find.is_some() {
        s.close_find();
        return true;
    }
    false
}

impl State {
    /// Opens or closes what `key` names, and redraws the rows that changes.
    pub fn toggle(&mut self, key: &str) {
        self.transcript.toggle(key);
        let view = self.selected.as_ref().and_then(|id| self.store.threads.get(id));
        self.transcript.sync(view);
    }

    /// Opens the tool filter's menu under its button in the bar.
    pub fn open_tools_menu(&mut self) {
        self.sidebar.menu = Some(crate::sidebar::MenuState::new(
            crate::sidebar::Target::Tools,
            crate::widgets::MenuAt::Below("tool-visibility".into()),
        ));
    }

    pub fn set_tool_visibility(&mut self, mode: ToolVisibility) {
        self.transcript.set_visibility(mode);
        let view = self.selected.as_ref().and_then(|id| self.store.threads.get(id));
        self.transcript.sync(view);
    }
}

/// What the thread's bar shows.
#[derive(Hash)]
struct Bar {
    archived: bool,
    title: String,
    /// The open thread, so a title of another thread cuts and a new title of this one fades.
    thread: ftll_protocol::ThreadId,
    side_parent: Option<(ftll_protocol::ThreadId, String)>,
    project: Option<String>,
    label: Option<(theme::Status, &'static str)>,
    mode: ToolVisibility,
    /// Whether the right panel is open.
    panel: bool,
    terminal: bool,
    tight: bool,
    machine: Option<(String, bool)>,
    moving: bool,
    theme: theme::ThemeKey,
    // git
    git: Option<crate::git::workspace::BarInfo>,
    /// Approvals: what waits on the user, drawn instead of the thread's state.
    waiting: Option<String>,
    // Resume at reset (U6)
    /// Its machine resumes it then: said instead of Failed, neither failed nor waiting on you.
    resumes: Option<String>,
    // Git actions
    actions: Option<crate::git::actions_view::ActionsInfo>,
    // Projects and scripts: the repository's scripts, and what of them runs.
    scripts: Option<crate::scripts::view::ScriptsInfo>,
    /// Drawn in the L frame's top bar: no ground, no hairline.
    bare: bool,
}

/// The thread's bar: the title, its project, its state when it has one, and icon buttons for
/// the tool filter and Find. A drag region, a hairline below.
fn bar(th: &Theme, b: Bar) -> El {
    let language = th.language;
    let title_style = brand::geist(15., 550., 24.);
    let natural = rune::text::measure(&b.title, &[], th.text(title_style), None).0;
    let has_title = !b.title.is_empty();
    let filtered = b.mode != ToolVisibility::All;
    let row_el = row()
        .key("thread-header")
        .window_drag()
        .w_full()
        .h(size::BAR)
        .pl(space::X5)
        .pr(space::X3)
        .gap(space::X2)
        .center_y();
    let header = if b.bare { row_el } else { glass::bar(th, row_el) }
        .children(b.project.map(|name| {
            row()
                .key("thread-project")
                .gap(space::X2)
                .center_y()
                .shrink()
                .min_w(0.0)
                .child(icon::icon(&icon::FOLDER, th.ink3))
                .child(
                    text::clipped(th, name, brand::geist(14., 500., 22.))
                        .color(th.ink3)
                        .shrink(),
                )
                .children(has_title.then(|| icon::small(&icon::CHEVRON_RIGHT, th.ink3)))
        }))
        // With the sidebar closed the open tab names the thread, so the bar doesn't repeat it.
        .children(has_title.then(|| {
            // Motion (A1): opening another thread names it at once. A rename clears the old
            // words before the new title rises on the same baseline.
            let thread = &b.thread;
            theme::motion::replace(
                row()
                    .key(format!("title-of-{thread}"))
                    .shrink()
                    .min_w(if b.tight {
                        0.
                    } else {
                        natural.min(parts::TITLE_MIN * th.text_scale)
                    })
                    .child(
                        row()
                            .key("thread-title")
                            .shrink()
                            .min_w(0.0)
                            .child(theme::motion::words(
                                th,
                                text::clipped(th, b.title.clone(), title_style)
                                    .key(format!("thread-title-words.{}", b.title))
                                    .color(th.ink)
                                    .shrink(),
                            )),
                    ),
            )
        }))
        .children(b.side_parent.map(|(parent, title)| {
            let label = localized!(language, "Side chat from {title}", "Chat paralelo de {title}");
            // Uncover the link from the title. Clear it at once when
            // opening the parent so the two names never draw together.
            theme::motion::hover(
                row()
                    .key("side-parent")
                    .role("link")
                    .label(label.clone())
                    .focusable(true)
                    .hit()
                    .shrink()
                    .min_w(0.0)
                    .h(size::CONTROL)
                    .center_y()
                    .px(space::X2)
                    .gap(space::X1)
                    .radius(theme::radius::CONTROL)
                    .child(icon::small(&icon::GIT_FORK, th.ink3))
                    .child(text::clipped(th, label, text::UI).color(th.ink2).shrink()),
                th.hover,
            )
            .motion_intent(rune::MotionIntent::CUT)
            .transition(rune::Transition::reveal(rune::Edge::Leading))
            .transition_motion(theme::motion::SNAP, rune::Anim::INSTANT)
            .on_press(move |s: &mut State| {
                if s.store.shell.thread(&parent).is_none() {
                    s.notice = Some(localized!(
                        language,
                        "\"{title}\" is gone.",
                        "«{title}» ya no está disponible."
                    ));
                } else {
                    s.open_thread(parent.clone());
                }
            })
        }));
    if b.archived {
        return header.child(el().grow(1.)).child(theme::motion::replace(
            theme::button(
                th,
                "restore-thread-open",
                &localized!(th, "Restore thread", "Restaurar hilo"),
                Tone::Primary,
            )
            .on_press(move |s: &mut State| s.ask_restore(b.thread.clone())),
        ));
    }
    header
        .children(b.label.map(|(status, label)| {
            theme::motion::words(th, row().key("thread-state"))
                .ml(space::X3)
                .gap(space::X2)
                .center_y()
                .child(if status == theme::Status::Running {
                    code::activity(th)
                } else {
                    parts::mark(th, status)
                })
                .child(
                    text::line(
                        th,
                        if status == theme::Status::Running {
                            th.tr("Running")
                        } else {
                            label
                        },
                        text::UI_STRONG,
                    )
                    .color(match status {
                        theme::Status::Running => brand::palette(th).sage,
                        theme::Status::Waiting => th.signal,
                        _ => th.status(status),
                    }),
                )
        }))
        // A usage pause or scheduled resume stays neutral.
        .children(b.resumes.map(|words| {
            theme::motion::words(th, row().key("thread-state"))
                .ml(space::X3)
                .gap(space::X2)
                .center_y()
                .child(icon::small(&icon::CLOCK, th.ink2))
                .child(theme::motion::words(
                    th,
                    text::line(th, &words, text::UI)
                        .key(format!("limit-label-{words}"))
                        .color(th.ink2),
                ))
        }))
        // Approvals: what waits on the user, unless the state already says it waits.
        .children(
            b.waiting
                .filter(|_| !matches!(b.label, Some((theme::Status::Waiting, _))))
                .map(|label| {
                    theme::motion::words(th, row().key("needs-attention"))
                        .ml(space::X3)
                        .gap(space::X2)
                        .center_y()
                        .child(parts::mark(th, theme::Status::Waiting))
                        .child(text::line(th, label, text::UI).color(th.signal))
                }),
        )
        .children(
            b.actions
                .as_ref()
                .map(|info| crate::git::actions_view::control(th, info)),
        )
        .child(el().grow(1.))
        .children(
            b.scripts
                .as_ref()
                .map(|info| crate::scripts::view::control(th, info)),
        )
        .children(
            b.git
                .as_ref()
                .filter(|g| !g.compact)
                .map(|g| crate::git::workspace::control(th, g)),
        )
        .children(b.machine.map(|(name, offline)| {
            let button = row()
                .key("thread-machine")
                .h(32.)
                .px(9.)
                .gap(7.)
                .center_y()
                .role("button")
                .label(localized!(th, "Move thread from {name}", "Mover hilo de {name}"))
                .focusable(true)
                .hit()
                .radius(brand::RADIUS_CARD)
                .child(icon::icon(
                    &icon::LAPTOP,
                    if offline { th.ink3 } else { brand::palette(th).sage },
                ))
                .help(name.clone())
                .children((!b.tight).then(|| {
                    text::clipped(th, name, brand::geist(13., 450., 22.))
                        .max_w(120.)
                        .color(th.ink)
                }))
                .children((!b.tight).then(|| icon::small(&icon::CHEVRON_DOWN, th.ink2)))
                .on_press(move |s: &mut State| s.ask_move(b.thread.clone()));
            if b.moving {
                button.fill(th.select)
            } else {
                theme::motion::hover(button, th.hover)
            }
        }))
        .child(el().w(1.).h(20.).fill(th.line))
        .child(
            parts::icon_button(th, &icon::SEARCH, language.tr("Find in thread, ⌘F"))
                .key("find-open")
                .on_press(State::open_find),
        )
        .child({
            let button = parts::icon_button(th, &icon::TERMINAL, th.tr("Terminal"))
                .key("terminal-toggle")
                .on_press_tx(State::terminal_toggle);
            if b.terminal {
                glass::lit(th, button)
            } else {
                button
            }
        })
        .child({
            let button = parts::icon_button(th, &icon::PANEL_RIGHT, language.tr("Toggle the panel, ⌘D"))
                .key("panel-toggle")
                .on_press(State::panel_toggle);
            if b.panel { glass::lit(th, button) } else { button }
        })
        .child(
            parts::icon_button(
                th,
                &icon::ELLIPSIS,
                localized!(th, "More actions", "Más acciones").as_str(),
            )
            .key("tool-visibility")
            .children(filtered.then(|| {
                el().absolute(size::ICON_BUTTON - 7., 5.)
                    .size(3., 3.)
                    .fill(th.ink)
            }))
            .on_press(State::open_tools_menu),
        )
}

fn hash(v: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// N2: what F6 focuses in the transcript. Not the scroller itself: a focusable scroller would
/// take presses meant for what lies over its edges (a swarm page's split grip).
pub const FOCUS_ANCHOR: &str = "transcript-focus";

/// A point at the transcript's corner that only F6 reaches: not a press, not Tab.
fn focus_anchor(th: &Theme) -> El {
    rune::el()
        .key(FOCUS_ANCHOR)
        .label(th.tr("Transcript"))
        .absolute(0.0, 0.0)
        .size(1.0, 1.0)
        .focusable(true)
        .keyboard_focus_only()
        .tab_index(-1)
        .no_focus_ring()
}

/// A run held for an answer still accepts Stop, but its agent is waiting.
pub(crate) fn working(view: &ftll_client::ThreadView) -> bool {
    view.thread.status == ftll_protocol::ThreadStatus::Running
}

const LIVE_HEIGHT: f32 = size::TOOL_LINE + space::X6;

/// The field and Jump together cover at most five lines. Check just the last
/// five visible rows. Scrolling through plain text needs no extra view pass.
fn check_media_at_foot(s: &mut State, rows: std::ops::Range<usize>) -> bool {
    let media = s.thread().is_some_and(|view| {
        rows.rev().take(5).any(|i| {
            let Some(Row::Tool { index, .. } | Row::Item { index, .. }) = s.transcript.timeline.rows.get(i)
            else {
                return false;
            };
            match view.items.get(*index).map(|item| &item.body) {
                Some(TurnItemBody::UserMessage { attachments, .. }) => attachments
                    .iter()
                    .any(|a| a.kind == ftll_protocol::AttachmentKind::Image),
                Some(TurnItemBody::Tool { images, name, .. }) => {
                    !images.is_empty() || name == ftll_protocol::visual::TOOL
                }
                _ => false,
            }
        })
    });
    let changed = s.transcript.media_at_foot != media;
    s.transcript.media_at_foot = media;
    changed && !s.transcript.at_bottom
}

/// Only a new user thread has a start page. Keep a pending run, a fork or a swarm
/// in its own transcript even if its first item has yet to arrive.
fn new_thread(s: &State) -> Option<(&ftll_protocol::Thread, &str)> {
    let view = s.thread()?;
    let t = &view.thread;
    if !view.items.is_empty()
        || !view.runs.is_empty()
        || t.status != ftll_protocol::ThreadStatus::Idle
        || t.forked_from.is_some()
        || s.chief_selected()
        || s.sidebar.hidden.contains(&t.id)
        || s.store.shell.by_agent(&t.id)
    {
        return None;
    }
    let project = s
        .store
        .shell
        .projects
        .iter()
        .find(|p| p.id == t.project && !p.sidebar.scratch)?;
    Some((t, &project.name))
}

fn start(s: &State, th: &Theme, height: f32, current: &ftll_protocol::Thread, project: &str) -> El {
    let branch = s.git_status().and_then(|g| g.branch.as_ref().or(g.head.as_ref()));
    let location = branch.map_or_else(|| project.to_owned(), |b| format!("{project} / {b}"));
    let ring = ftll_design::theme::FOCUS_RING;
    col()
        .key("transcript")
        .grow(1.)
        .shrink()
        .w_full()
        .items_center()
        .scroll(ScrollSpec { stick_bottom: false })
        .focus_ring_for(FOCUS_ANCHOR, ring.0, -space::X2, th.ink.alpha(ring.2))
        .focus_ring_radius(theme::radius::CARD)
        .child(focus_anchor(th))
        .px(space::X6)
        .pb(space::X5)
        .pt((height - 765.).clamp(space::X6, size::NEW_THREAD_TOP))
        .child(
            theme::motion::cut(col().key("transcript-empty"))
                .w_full()
                .max_w(size::NEW_THREAD_WIDTH)
                .gap(size::NEW_THREAD_GAP)
                .child(
                    col()
                        .w_full()
                        .gap(space::X1 + 2.)
                        .child(
                            text::para(
                                th,
                                localized!(th, "What do you want to work on?", "¿En qué quieres trabajar?"),
                                text::NEW_THREAD_HEAD,
                            )
                            .color(th.ink),
                        )
                        .child(
                            text::clipped(th, location, ftll_design::theme::brand::BODY.lh(23.))
                                .key("thread-location")
                                .color(th.ink3),
                        ),
                )
                // A menu that flips below the editor must cover the recent threads.
                .child(footer(s, th, true).paint_order(1))
                // Keep the editor fixed and remove the shortcuts from hit
                // testing on the first keystroke. Reveal them below it on clear.
                .children(
                    (!s.has_unsent_draft())
                        .then(|| theme::motion::screen(crate::home::recent(s, th, current, project))),
                ),
        )
}

/// Both a project’s first thread and an unavailable transcript have a single action.
pub(crate) fn thread_placeholder(th: &Theme, title: String, detail: String, action: El) -> El {
    use ftll_design::theme::brand;
    col()
        .grow(1.)
        .w_full()
        .max_w(size::MEASURE)
        .center()
        .pb(40.)
        .gap(16.)
        .child(rune::icon(&icon::GIT_BRANCH, icon::RAIL).color(th.ink2))
        .child(text::para(th, title, text::CONTACT).color(th.ink).wrap_anywhere())
        .child(
            text::para(th, detail, brand::geist(15., 400., 23.))
                .max_w(505.)
                .color(th.ink2)
                .wrap_anywhere()
                .selectable(true),
        )
        .child(row().pt(10.).child(action))
}

fn transcript(s: &State, th: &Theme, from: usize, tail: Option<El>) -> El {
    let ring = ftll_design::theme::FOCUS_RING;
    // The extra scroll extent and the overlap cancel at the tail. The
    // last reply clears the composer by the same amount at every draft height.
    // The generative canvas (G1): on the canvas the transcript is as tall as its words, up to the
    // chat's height, and the composer pill follows right under it.
    let canvas = s.chief_visible();
    let overlap = if !canvas && s.thread().is_some_and(|v| !v.items.is_empty()) {
        glass::OVERLAP
    } else {
        0.
    };
    let scroller = col()
        .key("transcript")
        .grow(1.0)
        .shrink()
        .w_full()
        // The generative canvas (G1): the speaker's gutter at Paper's 157 pt, the words at 213.
        .pl(if canvas {
            53.
        } else if s.chief_selected() {
            48.
        } else {
            space::X6
        })
        .pr(if canvas {
            space::X6
        } else if s.chief_selected() {
            48.
        } else {
            space::X6
        })
        .pt(if canvas {
            CANVAS_TOP
        } else if s.chief_selected() {
            58.
        } else if from == 0 {
            28.
        } else {
            space::X6
        })
        .pb(space::X5)
        .mb(-overlap)
        .scroll_margin(overlap)
        .items_center()
        .scroll(ScrollSpec { stick_bottom: true })
        .scroll_anchor()
        .on_at_bottom_if(|s: &mut State, at| {
            s.transcript.pending_bottom = (s.transcript.at_bottom != at).then_some(at);
            if s.transcript.pending_bottom.is_some()
                && let Some(wake) = &s.motion.waker
            {
                wake();
            }
            false
        })
        // Leave the strip in the layout while the reader is away. Only its
        // clock stops, so Jump to latest still targets the same bottom.
        .on_scroll_tail_gap_if(space::X5 + LIVE_HEIGHT, |s: &mut State, hidden| {
            let changed = s.transcript.tail_hidden != hidden;
            s.transcript.tail_hidden = hidden;
            changed && s.thread().is_some_and(working)
        })
        // N2: a settled selection gets the Quote toolbar.
        .on_selection_change(quote::on_selection)
        // N2: F6 lands on the anchor below, and the transcript draws the ring: inside its edges,
        // rounded, since drawn outside the frame would clip it to a stray corner.
        .focus_ring_for(FOCUS_ANCHOR, ring.0, -space::X2, th.ink.alpha(ring.2))
        .focus_ring_radius(theme::radius::CARD)
        .child(focus_anchor(th));
    let Some(view) = s.thread() else {
        let unavailable = s.selected.as_ref().and_then(|t| s.store.unavailable.get(t));
        let Some(error) = unavailable else {
            let description = match s.current_thread().map(|t| t.title.trim()) {
                Some(title) if !title.is_empty() => localized!(th, "Loading {title}…", "Cargando {title}…"),
                _ => localized!(th, "Loading thread…", "Cargando el hilo…"),
            };
            return scroller.child(theme::motion::screen(
                row()
                    .key("transcript-empty")
                    .role("status")
                    .w_full()
                    .max_w(770.)
                    .pt(16.)
                    .center_y()
                    .gap(8.)
                    .child(parts::lamp(th, parts::Lamp::Signal, 7.))
                    .child(
                        text::para(th, description, ftll_design::theme::brand::geist(13., 400., 20.))
                            .color(th.ink2)
                            .shrink()
                            .wrap_anywhere(),
                    )
                    .child(
                        parts::thinking(th, dither::id::HOST, s.appearance.pacer.tick(), th.ink2)
                            .role("presentation"),
                    ),
            ));
        };
        let (title, action) = if error.code == ftll_protocol::ErrorCode::NotFound {
            (
                localized!(th, "Thread missing", "No se encuentra el hilo"),
                theme::button(
                    th,
                    "back-to-threads",
                    &localized!(th, "Back to project", "Volver al proyecto"),
                    Tone::Primary,
                )
                .on_press_tx(|s: &mut State, tx| {
                    s.sidebar.reveal();
                    s.show_view(crate::sidebar::View::Threads, tx);
                    s.close_open_tab();
                }),
            )
        } else {
            (
                localized!(th, "Thread unavailable", "Hilo no disponible"),
                theme::button(
                    th,
                    "retry-load",
                    &localized!(th, "Retry", "Reintentar"),
                    Tone::Primary,
                )
                .on_press(State::retry_load),
            )
        };
        return scroller.child(theme::motion::screen(
            thread_placeholder(th, title, text::sentence(&error.message), action)
                .key("transcript-status")
                .role("status"),
        ));
    };
    let running = working(view);
    let timeline = &s.transcript.timeline;
    // A filter may hide every tool row before the first words arrive.
    if running && timeline.rows.len() == from {
        return scroller.child(col().w_full().max_w(size::MEASURE).child(live(s, th)));
    }
    if view.items.is_empty() {
        let project = s
            .store
            .shell
            .projects
            .iter()
            .find(|p| p.id == view.thread.project);
        let location = match (project, &view.thread.machine) {
            (Some(p), Some(id)) => format!("{} · {}", p.name, crate::machines::name_of(s, id)),
            (Some(p), None) => p.name.clone(),
            (None, Some(id)) => crate::machines::name_of(s, id),
            (None, None) => String::new(),
        };
        return scroller.child(
            col()
                .key("transcript-empty")
                .w_full()
                .max_w(size::MEASURE)
                .gap(space::X2)
                .children((!location.is_empty()).then(|| {
                    text::para(th, location, text::UI_STRONG)
                        .key("thread-location")
                        .color(th.ink2)
                        .wrap_anywhere()
                }))
                .child(
                    text::para(th, th.tr("What would you like the agent to do?"), text::TITLE).color(th.ink),
                ),
        );
    }
    let theme = *th;
    // The virtual rows are the scroll's last child, as a growth stack must be: the live strip
    // rides in the last row instead of after them.
    scroller
        // Thread extras (U4): a fork's link back to where it came from.
        .children(crate::details::fork_link(s, th))
        .child(
            col()
                .key("transcript-items")
                .w_full()
                .max_w(size::MEASURE)
                // Rune computes the scroll extent from the virtual stack. Its
                // padding keeps the last row clear of the overlaid field.
                .pb(overlap
                    + if running || crate::machines::transfer::live(s) {
                        0.0
                    } else {
                        space::X4
                    })
                .growth(GrowthSpec::default())
                // Clear the work before the answer crosses its old lines.
                .child_exit_motion(rune::Anim::INSTANT)
                .virtual_rows(
                    timeline.rows.len() - from,
                    ESTIMATED_ROW,
                    move |s: &State, i| s.transcript.timeline.keys[from + i].as_str().into(),
                    move |s: &State, i| {
                        let i = from + i;
                        let row = row_view(s, &theme, i);
                        let last = s.transcript.timeline.rows.len().checked_sub(1) == Some(i);
                        // Keep the same parent when the live strip moves on. Reparenting
                        // the previous reply paints it twice while the old copy fades.
                        col()
                            .w_full()
                            .fold_glide(theme::motion::SNAP)
                            .child(row)
                            .children(
                                (last
                                    && !running
                                    && !s.chief_selected()
                                    && s.git.open
                                    && s.git.tab == crate::git::Tab::Pr)
                                    .then(|| crate::git::actions_view::linked_card(s, &theme))
                                    .flatten(),
                            )
                            .children(last.then(|| crate::git::autopilot::activity(s, &theme)).flatten())
                            .children((running && last).then(|| live(s, &theme)))
                    },
                )
                .on_visible_rows(move |s: &mut State, rows| {
                    check_media_at_foot(s, rows.start + from..rows.end + from)
                })
                // Rune otherwise keeps at least 32 rows at the tail, even when just a few
                // tall replies fill the viewport. Each tool update lays those rows out again.
                // Keep three quarters of a screen in reserve and refill with a quarter left.
                .virtual_overscan(0.75, 0.25)
                .virtual_rows_version((timeline.version, from))
                .virtual_rows_append_only(),
        )
        // The generative canvas (G1): on the canvas the composer pill follows the words, inside
        // the scroll, so the conversation and its microphone stay together.
        .children(canvas.then(|| footer(s, th, false).children(tail)))
}

/// The mark and sweep stay in place as the action changes. Only the sweep
/// needs rebuilding at the activity clock's cadence.
fn live(s: &State, th: &Theme) -> El {
    let last = s.thread().and_then(|view| view.items.last());
    let writing =
        last.is_some_and(|i| matches!(i.body, TurnItemBody::AssistantMessage { streaming: true, .. }));
    let elapsed = s
        .thread()
        .and_then(|view| view.runs.last())
        .filter(|run| {
            run.started_at > 0 && run.ended_at.is_none() && run.status == ftll_protocol::RunStatus::Running
        })
        .map(|run| {
            let now = s.sidebar.now();
            let seconds = now.saturating_sub(run.started_at).max(0) / 1_000;
            if seconds < 60 {
                format!("{seconds}s")
            } else {
                crate::sidebar::threads::ago(th.language, now, run.started_at)
            }
        });
    let resuming = recovery::resuming(s);
    let starting = s
        .thread()
        .filter(|_| last.is_none_or(|i| matches!(i.body, TurnItemBody::UserMessage { .. })))
        .map(|v| {
            (
                backend_name(&v.thread.backend),
                v.thread
                    .machine
                    .as_ref()
                    .map(|id| crate::machines::name_of(s, id)),
            )
        });
    row()
        .key("live")
        .w_full()
        .pt(space::X3)
        .pb(space::X3)
        .h(LIVE_HEIGHT)
        .center_y()
        .gap(space::X2)
        .child(memo(
            "live-action",
            (theme::key(th), writing, &starting, resuming),
            || {
                if let Some((name, host)) = &starting {
                    let label = if resuming {
                        localized!(th, "Resuming the last turn…", "Reanudando el último turno…")
                    } else if let Some(host) = host {
                        localized!(th, "Starting {name} on {host}…", "Iniciando {name} en {host}…")
                    } else {
                        localized!(th, "Starting {name}…", "Iniciando {name}…")
                    };
                    return row()
                        .shrink()
                        .min_w(0.)
                        .gap(space::X2)
                        .center_y()
                        .child(code::activity(th).key("live-mark"))
                        .child(
                            text::clipped(th, label, text::TURN_DETAIL)
                                .key(if resuming { "live-resuming" } else { "live-verb" })
                                .color(th.ink3)
                                .shrink(),
                        );
                }
                let width = |word| rune::text::measure(word, &[], th.text(text::UI_STRONG), None).0;
                let label = if writing {
                    th.tr("Writing")
                } else {
                    th.tr("Working")
                };
                row()
                    .center_y()
                    .gap(space::X2)
                    .child(code::activity(th).key("live-mark"))
                    .child(
                        text::line(th, label, text::UI_STRONG)
                            .key("live-verb")
                            .w(width(th.tr("Writing")).max(width(th.tr("Working"))).ceil())
                            .color(brand::palette(th).sage)
                            .motion_intent(rune::MotionIntent::CUT),
                    )
            },
        ))
        .children(
            elapsed.map(|duration| text::line(th, duration, brand::mono(12., 400., 20.)).color(th.ink3)),
        )
        .child(
            parts::thinking(
                th,
                dither::id::HOST,
                s.appearance.pacer.tick(),
                brand::palette(th).sage,
            )
            .size(118., 6.),
        )
}

/// Attach the byline to the first visible part of the reply. Expanding work keeps it
/// above the disclosure, and filtering calls moves it with the first remaining row.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Byline<'a> {
    backend: &'a str,
    elapsed: Option<i64>,
    pause_minutes: Option<i64>,
    started: Option<ftll_protocol::Millis>,
}

fn byline<'a>(s: &'a State, view: &'a ftll_client::ThreadView, i: usize) -> Option<Byline<'a>> {
    let rows = &s.transcript.timeline.rows;
    if s.chief_selected() {
        return None;
    }
    let previous = match i.checked_sub(1).and_then(|at| rows.get(at)) {
        None => None,
        Some(&Row::TurnEnd(run)) => view.runs[run].ended_at,
        Some(&Row::Item { index, depth: 0 })
            if matches!(view.items[index].body, TurnItemBody::UserMessage { .. }) =>
        {
            None
        }
        _ => return None,
    };
    let (run, started) = match *rows.get(i)? {
        Row::TurnHead { run, .. } => (Some(&view.runs[run]), None),
        Row::Item { index, depth: 0 }
        | Row::Tool { index, depth: 0, .. }
        | Row::Fold {
            first: index,
            depth: 0,
            ..
        } => {
            let item = &view.items[index];
            if matches!(
                item.body,
                TurnItemBody::UserMessage { .. } | TurnItemBody::Compaction { .. }
            ) {
                return None;
            }
            let run = item
                .run
                .as_ref()
                .and_then(|id| s.transcript.timeline.run_at.get(id))
                .and_then(|&at| view.runs.get(at));
            (run, item.started_at)
        }
        _ => return None,
    };
    let started = run.map(|r| r.started_at).or(started);
    let elapsed = if matches!(rows[i], Row::TurnHead { .. }) {
        None
    } else {
        run.and_then(|r| r.ended_at.map(|end| end.saturating_sub(r.started_at).max(0)))
    };
    Some(Byline {
        backend: &view.thread.backend,
        elapsed,
        started,
        pause_minutes: started
            .zip(previous)
            .map(|(start, end)| start.saturating_sub(end) / 60_000)
            .filter(|minutes| *minutes >= 2),
    })
}

fn backend_name(backend: &str) -> &str {
    match backend {
        "opencode" => "OpenCode",
        "codex" => "Codex",
        other => other,
    }
}

impl Byline<'_> {
    fn view(self, th: &Theme, key: &str) -> El {
        let name = backend_name(self.backend);
        let byline =
            row()
                .key(format!("byline-{key}"))
                .w_full()
                .center_y()
                .gap(9.)
                .children(ftll_design::theme::provider::mark(th, self.backend, 18.))
                .child(
                    text::clipped(th, name, brand::geist(14., 550., 21.))
                        .color(th.ink)
                        .shrink(),
                )
                .children(self.started.map(|at| {
                    text::line(
                        th,
                        crate::sidebar::threads::clock(at),
                        brand::mono(12., 400., 19.),
                    )
                    .color(th.ink3)
                }))
                .children(self.elapsed.map(|ms| {
                    text::line(th, tools::format_ms(ms), brand::geist(12., 400., 19.)).color(th.ink3)
                }));
        let Some(minutes) = self.pause_minutes else {
            return byline;
        };
        let when = match minutes {
            2..60 => localized!(th, "{minutes} minutes later", "{minutes} minutos después"),
            _ => crate::sidebar::threads::clock(self.started.unwrap_or_default()),
        };
        let line = || el().grow(1.).h(1.).fill(th.line);
        col()
            .w_full()
            .gap(21.)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(14.)
                    .child(line())
                    .child(text::line(th, when, brand::geist(12., 400., 20.)).color(th.ink3))
                    .child(line()),
            )
            .child(byline)
    }
}

/// One row, rebuilt only when what it shows changed.
fn row_view(s: &State, th: &Theme, i: usize) -> El {
    let Some(view) = s.thread() else { return col() };
    let timeline = &s.transcript.timeline;
    let (Some(row_), Some(key)) = (timeline.rows.get(i), timeline.keys.get(i)) else {
        return col();
    };
    let shows = match *row_ {
        Row::Item { index, .. } | Row::Tool { index, .. } => images::of(&view.items[index].body),
        _ => &[],
    };
    // Approvals: a card also draws drafts, highlights and whether it is the one keys answer.
    let card = match *row_ {
        Row::Item { index, .. } if view.items[index].body.request().is_some() => Some((
            crate::approvals::row_revision(s, &view.items[index]),
            view.thread
                .machine
                .as_ref()
                .map(|id| crate::machines::name_of(s, id)),
        )),
        _ => None,
    };
    // The space between rows sits on top of the lower one, never under the upper one: a row's
    // box ends where its content does, so a row whose words are all above the view is above it,
    // and growing there moves nothing the reader sees (S2-BACKLOG, scroll anchoring).
    let lead = if i == 0 { 0.0 } else { gap_after(s, view, i - 1) };
    // Composer: what a sent message's footer shows (previews, delivery, Edit from here).
    let footer = match *row_ {
        Row::Item { index, .. } => crate::composer::footer_revision(&view.items[index], s, view),
        _ => 0,
    };
    // Agents' visuals (V1): a visual card draws its render's state at the card's width.
    let visual = match *row_ {
        Row::Item { index, .. } => crate::visual::memo_key(s, &view.items[index], th.dark),
        _ => None,
    };
    // Paths are written from the thread's workspace once its status says where that is
    // (`tools::in_workspace`): a row drawn before then draws again when it arrives.
    let workspace = s
        .store
        .git
        .get(&view.thread.id)
        .map_or(0, |status| status.workspace.len());
    let recovery = match *row_ {
        Row::Item { index, .. } if timeline.last_error.is_some_and(|(last, _)| last == index) => {
            recovery::current(s, view, index)
        }
        _ => None,
    };
    let paused = matches!(*row_, Row::TurnHead { run, .. } | Row::TurnEnd(run)
        if run + 1 == view.runs.len() && recovery::limit_card(s));
    let chief = match *row_ {
        Row::Item { index, depth: 0 }
            if s.chief_thread() == Some(&view.thread.id)
                && view.items[index].parent.is_none()
                && matches!(view.items[index].body, TurnItemBody::AssistantMessage { .. }) =>
        {
            Some(&view.items[index])
        }
        _ => None,
    };
    let author = byline(s, view, i);
    let version = (
        (
            recovery,
            paused,
            matches!(*row_,Row::TurnEnd(at) if timeline.changes.contains_key(&at)),
            chief.is_some(),
            author,
            s.chief_thread() == Some(&view.thread.id),
        ),
        timeline.row_revision(view, row_),
        lead.to_bits(),
        card,
        s.transcript.epoch,
        theme::key(th),
        s.transcript.images.ready(shows),
        footer,
        visual,
        workspace,
        // N2: display math the row drew while it was still rendering, once it has.
        rune_kit::math::version(key),
    );
    memo(key.clone(), version, || {
        rune_kit::math::collect(key, || {
            let (content, depth) = match *row_ {
                Row::Item { index, depth } => (items::view(s, th, view, index, recovery), depth),
                Row::Tool { index, depth, .. } => (tools::call(s, th, &view.items[index]), depth),
                Row::Fold { first, hidden, depth } => (tools::fold(th, &view.items[first].id, hidden), depth),
                Row::TurnEnd(run) => (items::turn_end(s, th, view, run, paused), 0),
                Row::TurnHead { run, open, calls } => {
                    (items::turn_head(th, &view.runs[run], open, paused, calls), 0)
                }
                Row::Changes(run) => (diff::changes(s, th, view, run), 0),
            };
            match depth {
                // The generative canvas (G1): Construct's conversation hangs off the speaker's
                // gutter, Iris's mark beside its replies and "You" beside yours.
                0 if s.chief_thread() == Some(&view.thread.id) => {
                    let you = match *row_ {
                        Row::Item { index, .. }
                            if matches!(view.items[index].body, TurnItemBody::UserMessage { .. }) =>
                        {
                            Some(crate::chief::view::you(th, &view.items[index]))
                        }
                        _ => None,
                    };
                    let gutter = el()
                        .w(crate::chief::view::GUTTER)
                        .min_w(crate::chief::view::GUTTER)
                        .children(chief.map(|item| crate::chief::view::byline(th, item)))
                        .children(you);
                    col().w_full().pt(lead).child(
                        row()
                            .w_full()
                            .items_start()
                            .child(gutter)
                            .child(col().grow(1.).shrink().w(0.).child(content)),
                    )
                }
                0 => col()
                    .w_full()
                    .pt(lead)
                    .children(chief.map(|item| crate::chief::view::byline(th, item)))
                    .gap(if author.is_some() { 12. } else { 0. })
                    .children(author.map(|a| a.view(th, key)))
                    .child(content),
                // A subagent's work hangs under its card on a hairline, one step in per level.
                depth => col().w_full().pl(space::X4).child(
                    col()
                        .w_full()
                        .pl(space::X4 + f32::from(depth - 1) * NEST_INDENT)
                        .pt(lead)
                        .border_sides(glass::LEFT, th.line)
                        .child(content),
                ),
            }
        })
    })
}

/// The generative canvas (G1): where the conversation starts on the canvas, clear of the traffic
/// lights (Paper's Construct study 01 starts it a fifth of the way down).
const CANVAS_TOP: f32 = 168.0;

/// The space above a turn: a conversation's paragraph break.
const TURN_GAP: f32 = 22.;

/// The space under row `i`: none inside a run of tool lines, a little under an open subagent
/// card (its work hangs right under it), the row gap otherwise.
fn gap_after(s: &State, view: &ftll_client::ThreadView, i: usize) -> f32 {
    let rows = &s.transcript.timeline.rows;
    // Answered requests are one line each, a run of them as close as tool lines.
    let settled = |at: usize| {
        matches!(rows.get(at), Some(&Row::Item { index, .. })
        if view.items[index].status != ftll_protocol::ItemStatus::Running
            && matches!(
                view.items[index].body,
                TurnItemBody::ApprovalRequest { .. } | TurnItemBody::UserInputRequest { .. }
            ))
    };
    if settled(i) && settled(i + 1) {
        return space::X1;
    }
    // The rhythm of a conversation: a turn starts well clear of the one before it (your message
    // after the last answer), the answer starts a step clear of your message, and within an
    // answer its parts sit at the row gap.
    let user = |at: usize| {
        matches!(rows.get(at), Some(&Row::Item { index, depth: 0 })
            if matches!(view.items[index].body, TurnItemBody::UserMessage { .. }))
    };
    // The generative canvas (G1): Construct's conversation on the canvas sits closer.
    let chief = s.chief_thread() == Some(&view.thread.id);
    if user(i + 1) && i + 1 > 0 {
        return if chief { space::X5 } else { TURN_GAP };
    }
    if chief && user(i) {
        return space::X4;
    }

    if user(i) && !s.chief_selected() {
        // The hover actions already reserve the gap under a prompt.
        return 0.;
    }
    if matches!(rows.get(i + 1), Some(Row::TurnEnd(_))) {
        return space::X2;
    }
    let activity = |at| match rows.get(at) {
        Some(Row::Tool { .. }) => true,
        Some(&Row::Item { index, .. }) => matches!(view.items[index].body, TurnItemBody::FileChange { .. }),
        _ => false,
    };
    if activity(i) && activity(i + 1) {
        return 0.;
    }
    match rows.get(i) {
        Some(Row::Tool { last: false, .. } | Row::Fold { .. }) => 0.0,
        Some(&Row::Item { index, depth: 0 })
            if matches!(
                view.items[index].body,
                ftll_protocol::TurnItemBody::Subagent { .. }
            ) && s
                .transcript
                .is_expanded(&timeline::card_key(&view.items[index].id)) =>
        {
            space::X2
        }
        _ if s.chief_selected() => space::X6,
        _ => 17.,
    }
}

/// Jump to latest, the last confirmation, and the composer.
fn footer(s: &State, th: &Theme, start: bool) -> El {
    let mut footer = col()
        .key("thread-footer")
        .w_full()
        .px(if start { 0. } else { space::X6 })
        .pb(if start { 0. } else { 10. })
        .gap(space::X2)
        .items_center();
    // The generative canvas (G1): the pill hangs under the words, past the speaker's gutter.
    if s.chief_visible() {
        footer = footer
            .px(0.)
            .pl(crate::chief::view::GUTTER)
            .pt(space::X5)
            .pb(space::X10)
            .items_start();
    }
    // Pin the row itself. A shrinking, centred wrapper would carry the
    // departing button half its width sideways as it wipes shut.
    let mut notes = row()
        .key("transcript-notes")
        .pin(Some(0.0), Some(-size::CONTROL - space::X2), Some(0.0), None)
        .gap(space::X2)
        .center();
    let away = !s.transcript.at_bottom && s.thread().is_some_and(|v| !v.items.is_empty());
    let frost = away
        && th.blur
        && !th.solid
        && !s.transcript.media_at_foot
        && !s.palette.open
        && s.appearance.blur.holder().is_none();
    if away {
        let jump = theme::button(th, "jump-latest", th.tr("Jump to latest ↓"), Tone::Secondary).on_press_tx(
            |s: &mut State, tx: &mut Tx| {
                s.transcript.pending_bottom = None;
                s.transcript.at_bottom = true;
                tx.scroll_to_bottom("transcript");
            },
        );
        let backing = el().key("jump-backing").radius(theme::radius::CONTROL);
        let backing = if frost {
            glass::reading_glass(th, backing, theme::radius::CONTROL)
        } else {
            backing.fill(th.raised)
        }
        .child(jump);
        notes = notes.child(crate::widgets::above_composer(
            th,
            theme::elevation_lift(th, backing),
        ));
    }
    if let Some(toast) = &s.transcript.toast {
        notes = notes.child(
            glass::card(
                th,
                row()
                    .key("toast")
                    .role("status")
                    .hit()
                    .h(size::CONTROL)
                    .px(space::X3)
                    .gap(space::X2)
                    .center_y(),
            )
            .child(parts::mark(th, theme::Status::Done))
            .child(text::line(th, toast.clone(), text::UI).color(th.ink))
            .on_press(|s: &mut State| s.transcript.toast = None),
        );
    }
    // Keep the host mounted so it never fades the button over the text.
    // Floating it above the composer leaves the viewport and scroll anchor alone.
    footer = footer.child(notes);
    // Thread transfer (H9): the thread is moving, moved, or couldn't.
    // Fleet UI: the thread's machine is offline.
    let transfer = crate::machines::transfer::line(s, th);
    let offline = crate::machines::thread::strip(s, th);
    let script = crate::scripts::running::view(s, th);
    let device = s
        .thread_lease()
        .map(|lease| crate::fleet::mirror::lease_row(s, th, lease));
    let scene = crate::three_d::view::scene_row(s, th);
    let over_text = frost
        && transfer.is_none()
        && offline.is_none()
        && script.is_none()
        && device.is_none()
        && scene.is_none();
    let measure = if start {
        size::NEW_THREAD_WIDTH
    } else {
        size::MEASURE
    };
    footer
        .children(transfer)
        .children(offline)
        .children(script)
        .children(device)
        .children(scene)
        .children(crate::speech::transport(s, th))
        .child(composer::view(s, th, over_text, measure))
        .children(
            (!s.chief_selected())
                .then(|| crate::git::workspace::checkout_footer(s, th, measure))
                .flatten(),
        )
}

#[cfg(test)]
mod tests;
