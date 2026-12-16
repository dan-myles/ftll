use rune::{Color, El, col, el, row};

use super::{Glyph, Keys, Look, glyph_sized, key_cap, label, mark};
use crate::theme::{
    self, Status, Theme, elevation, glass, icon, motion, radius, size, space,
    text::{self, clipped, line},
    tint,
};

/// A selected list row shares the thread row’s fill and key radius.
pub fn selected_row(th: &Theme, row: El) -> El {
    glass::lit(th, row)
        .radius(radius::CONTROL)
        .border(1.0, th.line_strong)
}

/// A row in a pane: `[mark 10][10][label, truncates][meta]`, 30 pt, inset 8 from the pane.
#[derive(Clone, Debug, Default)]
pub struct PaneRow {
    pub label: String,
    pub meta: String,
    pub status: Option<Status>,
    /// Left inset: 10 for a top-level row, 22 for a thread under its project.
    pub indent: f32,
    pub selected: bool,
    pub look: Look,
    /// Being renamed: the label is a field.
    pub renaming: bool,
    /// Picked up and moving under the pointer.
    pub dragging: bool,
}

impl PaneRow {
    pub fn new(label: impl Into<String>) -> PaneRow {
        PaneRow {
            label: label.into(),
            indent: 10.0,
            ..PaneRow::default()
        }
    }

    pub fn meta(mut self, meta: impl Into<String>) -> PaneRow {
        self.meta = meta.into();
        self
    }

    pub fn status(mut self, s: Status) -> PaneRow {
        self.status = Some(s);
        self
    }

    pub fn thread(mut self) -> PaneRow {
        self.indent = 22.0;
        self
    }

    pub fn selected(mut self, on: bool) -> PaneRow {
        self.selected = on;
        self
    }

    pub fn look(mut self, look: Look) -> PaneRow {
        self.look = look;
        self
    }

    pub fn renaming(mut self) -> PaneRow {
        self.renaming = true;
        self
    }

    pub fn dragging(mut self) -> PaneRow {
        self.dragging = true;
        self
    }

    pub fn build(self, th: &Theme) -> El {
        let waiting = self.status == Some(Status::Waiting);
        let strong = self.selected || waiting;
        let mut r = row()
            .key(format!("row-{}", self.label))
            .role("button")
            .label(self.label.clone())
            .focusable(true)
            .hit()
            .w_full()
            .h(size::ROW)
            .pl(self.indent)
            .pr(space::X2)
            .center_y()
            .gap(space::X2)
            .radius(radius::PIXEL);
        r = if self.selected {
            selected_row(th, r)
        } else {
            match self.look {
                Look::Hover => r.fill(th.hover),
                Look::Pressed => r.fill(th.press),
                _ => motion::hover(r, th.hover),
            }
        };
        if self.look == Look::Focus {
            r = theme::focus_ring(th, r.fill(th.select));
        }
        if self.dragging {
            r = elevation::lift(th, r.fill(th.raised).border(1.0, th.line), elevation::Lift::Three);
        }
        if let Some(s) = self.status {
            r = r.child(mark(th, s));
        }
        let ink = if strong || self.status.is_none() {
            th.ink
        } else {
            th.ink2
        };
        r = if self.renaming {
            r.child(
                glass::well(th, row(), radius::CHIP)
                    .h(22.0)
                    .grow(1.0)
                    .px(space::X1 + 2.0)
                    .center_y()
                    .outline(1.5, 0.0, th.ink.alpha(tint::FOCUS))
                    .child(line(th, self.label, text::UI).color(th.ink))
                    .child(super::cursor(th, 14.0)),
            )
        } else {
            r.child(
                clipped(th, self.label, if strong { text::UI_STRONG } else { text::UI })
                    .color(ink)
                    .grow(1.0),
            )
        };
        if !self.meta.is_empty() && !self.renaming {
            r = r.child(text::figure(th, self.meta));
        }
        r
    }
}

/// A group in a pane: its name in the label voice, and a mono note (a count).
pub fn group(th: &Theme, name: &str, note: &str) -> El {
    row()
        .w_full()
        .h(28.0)
        .px(space::X2)
        .pt(space::X2)
        .gap(space::X2)
        .center_y()
        .child(label(th, name, th.ink3))
        .child(el().grow(1.0))
        .child(text::figure(th, note))
}

/// A navigation row: words, no icon, with an optional tail (a count, a shortcut).
pub fn nav_row(th: &Theme, label: &str, selected: bool, tail: Option<El>) -> El {
    let mut r = row()
        .key(format!("nav-{label}"))
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .hit()
        .w_full()
        .h(size::ROW)
        .px(space::X2)
        .center_y()
        .gap(space::X2)
        .radius(radius::PIXEL);
    r = if selected {
        selected_row(th, r)
    } else {
        motion::hover(r, th.hover)
    };
    r = r.child(
        line(th, label, if selected { text::UI_STRONG } else { text::UI })
            .color(th.ink)
            .grow(1.0),
    );
    match tail {
        Some(t) => r.child(t),
        None => r,
    }
}

/// What a tool line shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToolState {
    Running,
    Done,
    Failed,
    Waiting,
}

impl ToolState {
    fn status(self) -> Status {
        match self {
            ToolState::Running => Status::Running,
            ToolState::Done => Status::Done,
            ToolState::Failed => Status::Failed,
            ToolState::Waiting => Status::Waiting,
        }
    }
}

/// A 26 pt line in the transcript: the pixel mark, the verb in `UI` (present tense, `ink`, while
/// running) in a 96 pt column, the target in `CODE`, the meta as a mono figure.
pub fn tool_line(th: &Theme, state: ToolState, verb: &str, target: &str, meta: &str) -> El {
    let running = state == ToolState::Running;
    row()
        .key(format!("tool-{verb}-{target}"))
        .w_full()
        .h(size::TOOL_LINE)
        .center_y()
        .gap(space::X2)
        .child(mark(th, state.status()))
        .child(
            line(
                th,
                verb,
                if state == ToolState::Waiting {
                    text::UI_STRONG
                } else {
                    text::UI
                },
            )
            .color(if running || state == ToolState::Waiting {
                th.ink
            } else {
                th.ink2
            })
            .w(96.0 * th.text_scale),
        )
        .child(clipped(th, target, text::CODE).color(th.ink2).grow(1.0))
        .child(line(th, meta, text::FIGURE).color(if state == ToolState::Failed {
            th.fail
        } else {
            th.ink3
        }))
}

/// Three or more tool lines fold into one: a chevron, a count, and the lines when `open`.
pub fn tool_group(th: &Theme, key: &str, summary: &str, lines: Vec<El>, open: bool) -> El {
    let head = motion::hover(
        row()
            .key(format!("{key}-head"))
            .role("button")
            .label(summary.to_string())
            .expanded(open)
            .focusable(true)
            .hit()
            .w_full()
            .h(size::TOOL_LINE)
            .px(space::X1)
            .ml(-space::X1)
            .center_y()
            .gap(space::X2)
            .radius(radius::CHIP),
        th.hover,
    )
    .child(el().size(size::MARK, size::MARK).center().child(glyph_sized(
        if open { Glyph::Down } else { Glyph::Chevron },
        th.ink3,
        size::MARK,
    )))
    .child(line(th, summary, text::UI).color(th.ink2));
    let mut g = rune::col().key(key.to_string()).w_full().child(head);
    if open {
        g = g.child(
            rune::col()
                .key(format!("{key}-lines"))
                .w_full()
                .animate_layout()
                .motion(motion::SETTLE)
                .children(lines),
        );
    }
    g
}

/// A plan step: 40 pt in the plan's table, its title in `READ`, strong while it waits or runs,
/// a hairline below unless it is the `last`.
pub fn plan_step(th: &Theme, s: Status, title: &str, meta: &str, last: bool) -> El {
    let active = matches!(s, Status::Waiting | Status::Running);
    let r = row()
        .key(format!("step-{title}"))
        .w_full()
        .h(size::STEP)
        .px(space::X4)
        .center_y()
        .gap(space::X3)
        .child(mark(th, s))
        .child(
            clipped(th, title, if active { text::READ_STRONG } else { text::READ }).color(if active {
                th.ink
            } else {
                th.ink2
            }),
        )
        .child(el().grow(1.0))
        .child(line(th, meta, text::UI).color(th.ink3));
    if last {
        r
    } else {
        r.border_sides(glass::BOTTOM, th.line)
    }
}

/// A thread a plan step spawned, 32 pt, indented under it in the plan's table. A waiting one
/// takes the `signal_wash` across its width.
pub fn spawned_row(th: &Theme, s: Status, title: &str, machine: &str, doing: &str) -> El {
    let waiting = s == Status::Waiting;
    let r = row()
        .key(format!("spawn-{title}"))
        .role("button")
        .label(title.to_string())
        .hit()
        .w_full()
        .h(size::ROW + 2.0)
        .pl(space::X4 + 22.0)
        .pr(space::X4)
        .center_y()
        .gap(space::X3)
        .border_sides(glass::BOTTOM, th.line)
        .fill(if waiting {
            th.signal_wash
        } else {
            Color::TRANSPARENT
        });
    motion::hover(r, th.hover)
        .child(mark(th, s))
        .child(
            clipped(th, title, if waiting { text::UI_STRONG } else { text::UI })
                .color(th.ink)
                .w(250.0 * th.text_scale),
        )
        .child(
            line(th, machine, text::CODE)
                .color(th.ink3)
                .w(72.0 * th.text_scale),
        )
        .child(clipped(th, doing, text::UI).color(th.ink2).grow(1.0))
}

/// A 36 pt item in the palette: a pixel mark or nothing, the label, its kind, an optional key
/// cap. The selected item takes the select fill.
pub fn palette_item(
    th: &Theme,
    selected: bool,
    status: Option<Status>,
    label: &str,
    kind: &str,
    keys: Option<Keys>,
) -> El {
    palette_item_with(
        th,
        selected,
        status,
        label,
        kind,
        keys.map(|k| key_cap(th, k)),
        &[],
    )
}

/// [`palette_item`] with any cap at its end, such as [`key_cap_label`] for keys the user chose,
/// and the query's `matched` byte ranges of `label` drawn in `ink` at `UI_STRONG`'s weight
/// over the rest of it in `ink2`.
pub fn palette_item_with(
    th: &Theme,
    selected: bool,
    status: Option<Status>,
    label: &str,
    kind: &str,
    cap: Option<El>,
    matched: &[std::ops::Range<usize>],
) -> El {
    let mut r = row()
        .key(format!("palette-{label}"))
        .role("option")
        .label(label.to_string())
        .hit()
        .w_full()
        .h(size::ITEM)
        .px(space::X3)
        .center_y()
        .gap(space::X3)
        .radius(radius::PIXEL);
    r = if selected {
        selected_row(th, r)
    } else {
        motion::hover(r, th.hover)
    };
    r = r.child(
        el().size(size::MARK, size::MARK)
            .children(status.map(|s| mark(th, s))),
    );
    let marks: Vec<rune::Span> = matched
        .iter()
        .filter(|m| m.start < m.end && m.end <= label.len())
        .map(|m| {
            rune::Span::new(m.start, m.end)
                .color(th.ink)
                .weight(text::UI_STRONG.weight)
        })
        .collect();
    let ink = if marks.is_empty() { th.ink } else { th.ink2 };
    r = r
        .child(
            clipped(th, label, if selected { text::UI_STRONG } else { text::UI })
                .color(ink)
                .spans(marks)
                .shrink(),
        )
        .child(text::caption(th, kind).shrink())
        .child(el().grow(1.0));
    r.children(cap)
}

/// A 30 pt row in a menu or picker.
pub fn menu_row(th: &Theme, label: &str, selected: bool, danger: bool, keys: Option<Keys>) -> El {
    let mut r = row()
        .key(format!("menu-{label}"))
        .role("menuitem")
        .label(label.to_string())
        .hit()
        .w_full()
        .h(size::ROW)
        .px(space::X2)
        .center_y()
        .gap(space::X2)
        .radius(radius::PIXEL);
    r = if selected {
        selected_row(th, r)
    } else {
        motion::hover(r, th.hover)
    };
    r = r.child(
        line(th, label, text::UI)
            .color(if danger { th.fail } else { th.ink })
            .grow(1.0),
    );
    match keys {
        Some(k) => r.child(key_cap(th, k)),
        None => r,
    }
}

/// A row of a table on a `Card`: name, path in `CODE`, a fact, when. A hairline below unless it
/// is the last; hover is a fill.
pub fn list_row(th: &Theme, key: &str, cells: Vec<El>, last: bool) -> El {
    let r = row()
        .key(format!("list-{key}"))
        .role("button")
        .label(key.to_string())
        .hit()
        .w_full()
        .min_h(44.0)
        .px(space::X4)
        .center_y()
        .gap(space::X3);
    let r = if last {
        r
    } else {
        r.border_sides(glass::BOTTOM, th.line)
    };
    motion::hover(r, th.hover).children(cells)
}

/// A section's heading beside the sidebar, set as the sidebar heads Swarms and Threads: a quiet
/// glyph, the name in `text::SECTION`, the count quiet; space above, the sidebar's gap below.
pub fn pane_heading(
    th: &Theme,
    key: &str,
    glyph: &'static rune::Icon,
    name: &str,
    count: Option<usize>,
) -> El {
    row()
        .key(key.to_owned())
        .role("heading")
        .label(name.to_owned())
        .w_full()
        .h(space::X8)
        .mt(space::X4)
        .mb(size::SECTION_GAP)
        .border_sides(crate::theme::glass::BOTTOM, th.line)
        .px(space::X2)
        .gap(space::X2)
        .center_y()
        .child(
            el().size(icon::SMALL, icon::SMALL)
                .center()
                .child(icon::small(glyph, th.action)),
        )
        .child(line(th, name, text::SECTION).color(th.ink))
        .children(count.map(|n| text::figure(th, n.to_string())))
}

/// The mark a row shows for `s` in its trailing slot. Not started (`Idle`) shows none: in a row its
/// one pixel reads as a stray dot, and the row's words already say it, as a thread's row does.
fn row_mark(th: &Theme, s: Status) -> Option<El> {
    (s != Status::Idle).then(|| mark(th, s))
}

/// A two-line row on the sidebar's rhythm (48 pt): the title with its state mark in the trailing
/// slot, then a quiet line of meta with a figure (a time, a machine) at its right end. For lists
/// beside the sidebar that should read as its rows do: a swarm's agents and wakes.
pub fn two_line_row(
    th: &Theme,
    key: &str,
    title: &str,
    mark_of: Option<Status>,
    meta: El,
    tail: Option<String>,
) -> El {
    row()
        .key(key.to_owned())
        .trace_name(crate::audit::render::PANE_ROW_TRACE)
        .border_sides(glass::BOTTOM, th.line)
        .label(title.to_owned())
        .w_full()
        .h(size::THREAD_TWO)
        .radius(radius::PIXEL)
        .pl(space::X2)
        .pr(space::X2)
        .items_start()
        .pt((size::THREAD_TWO - 40.0) / 2.0)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    row()
                        .w_full()
                        .h(24.0)
                        .gap(space::X2)
                        .center_y()
                        .child(clipped(th, title, text::UI).color(th.ink).shrink())
                        .child(el().grow(1.0))
                        .children(
                            mark_of.map(|s| el().size(icon::SIZE, 24.0).center().children(row_mark(th, s))),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .h(16.0)
                        .gap(space::X2)
                        .center_y()
                        .child(meta.shrink().min_w(0.0))
                        .child(el().grow(1.0))
                        .children(tail.map(|t| text::figure(th, t))),
                ),
        )
}

/// What an orchestrator's sidebar row shows.
#[derive(Clone, Copy, Debug)]
pub struct OrchestratorRow<'a> {
    pub key: &'a str,
    /// Waiting when it or one of its agents waits on you, running while it works, idle otherwise.
    pub status: Status,
    pub name: &'a str,
    pub goal: &'a str,
    /// Agents it runs right now.
    pub agents: u32,
    /// Its agents waiting on you.
    pub waiting: u32,
    /// Its brake tripped: it waits for you to resume it.
    pub paused: bool,
    /// Its threads with replies you haven't read.
    pub unread: u32,
}

/// An orchestrator in the sidebar, on a thread's anatomy: its name with its pixel mark in the
/// trailing slot, then in plain words what it runs and where it stands: "3 agents · 1 waiting on
/// you", "3 agents · paused", "3 agents · working" or "3 agents · idle". Its goal is the row's
/// label.
pub fn orchestrator_row(th: &Theme, r: OrchestratorRow) -> El {
    let agents = th.word(if r.agents == 1 { "agent" } else { "agents" });
    let (standing, waits) = if r.paused {
        (th.word("paused").to_owned(), true)
    } else if r.waiting > 0 {
        let waiting = match (th.language, r.waiting) {
            (crate::theme::Language::Spanish, 1) => "1 pendiente de ti".to_owned(),
            _ => format!("{} {}", r.waiting, th.word("waiting on you")),
        };
        (waiting, true)
    } else if r.status == Status::Running {
        (th.word("working").to_owned(), false)
    } else {
        (th.word("idle").to_owned(), false)
    };
    let unread = (r.unread > 0).then(|| format!(" · {} {}", r.unread, th.word("new")));
    let label = format!(
        "{}: {}, {} {agents}, {standing}{}",
        r.name,
        r.goal,
        r.agents,
        unread
            .as_deref()
            .map(|u| u.replace(" · ", ", "))
            .unwrap_or_default()
    );
    row()
        .key(r.key.to_owned())
        .trace_name(crate::audit::render::ROW_TRACE)
        .label(label)
        .w_full()
        .h(size::THREAD_TWO)
        .radius(radius::CONTROL)
        .px(size::LIST_INSET)
        .items_start()
        .pt((size::THREAD_TWO - text::LIST_TITLE.line_height - 2. - text::LIST_META.line_height) / 2.0)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                // The name, its state mark in the trailing slot, as a thread's row has it.
                .child(
                    row()
                        .w_full()
                        .h(text::LIST_TITLE.line_height)
                        .gap(space::X2)
                        .center_y()
                        .child(
                            clipped(
                                th,
                                r.name,
                                if r.unread > 0 {
                                    text::LIST_STRONG
                                } else {
                                    text::LIST_TITLE
                                },
                            )
                            .color(th.ink)
                            .shrink(),
                        )
                        .child(el().grow(1.0))
                        .child(
                            el().size(icon::SIZE, text::LIST_TITLE.line_height)
                                .center()
                                .children(row_mark(th, r.status)),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .mt(2.)
                        .h(text::LIST_META.line_height)
                        .center_y()
                        .child(text::figure(th, format!("{} {agents} · ", r.agents)))
                        .child(text::caption(th, standing).shrink().color(if waits {
                            th.signal
                        } else {
                            th.ink3
                        }))
                        .children(unread.map(|u| text::figure(th, u).color(th.ink2))),
                ),
        )
}

/// A pull request's state, as a host reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrState {
    Open,
    Draft,
    Merged,
    Closed,
}

/// Its checks, as one state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Checks {
    /// None ran, or the host reports none.
    None,
    Pending,
    Passing,
    Failing,
}

/// A thread's pull request, for its row: the number, its state and its checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ThreadPr {
    pub number: u64,
    pub state: PrState,
    pub checks: Checks,
}

impl ThreadPr {
    /// What a screen reader says: "pull request 193, open, checks passing".
    pub fn label(&self) -> String {
        self.spoken(crate::theme::Language::English)
    }
    fn spoken(&self, language: crate::theme::Language) -> String {
        let state = match self.state {
            PrState::Open => "open",
            PrState::Draft => "draft",
            PrState::Merged => "merged",
            PrState::Closed => "closed",
        };
        let checks = match self.checks {
            Checks::None => "",
            Checks::Pending => ", checks running",
            Checks::Passing => ", checks passing",
            Checks::Failing => ", checks failing",
        };
        format!(
            "{} {}, {}{}",
            language.word("Pull request"),
            self.number,
            language.word(state),
            language.word(checks)
        )
    }
}

/// A pull request on a row's meta line: the pull-request icon and "#193" in the state's colour
/// (open green, merged violet, draft quiet, closed red), then the checks as a 6 pt mark: a quiet
/// ring while they run, a green dot when they pass, a red dot when one fails.
pub fn pr_badge(th: &Theme, pr: &ThreadPr) -> El {
    let colour = match pr.state {
        PrState::Open => th.ok,
        PrState::Merged => th.merged,
        PrState::Draft => th.ink3,
        PrState::Closed => th.fail,
    };
    const DOT: f32 = 6.0;
    let checks = match pr.checks {
        Checks::None => None,
        Checks::Pending => Some(el().size(DOT, DOT).radius(DOT / 2.0).border(1.0, th.ink3)),
        Checks::Passing => Some(el().size(DOT, DOT).radius(DOT / 2.0).fill(th.ok)),
        Checks::Failing => Some(el().size(DOT, DOT).radius(DOT / 2.0).fill(th.fail)),
    };
    row()
        .key("pr")
        .label(pr.spoken(th.language))
        .gap(space::X1)
        .center_y()
        .child(icon::small(&icon::GIT_PULL_REQUEST, colour))
        .child(text::figure(th, format!("#{}", pr.number)).color(colour))
        .children(checks)
}
