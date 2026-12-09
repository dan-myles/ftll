use rune::{Color, El, el, row};

use super::{Glyph, Keys, Look, glyph_sized, key_cap, live_mark, mark};
use crate::theme::{
    self, Status, Theme, elevation, glass, motion, radius, size, space,
    text::{self, clipped, line},
    tint,
};

/// A row in a pane: `[mark 12][10][label, truncates][meta]`, 30 pt, inset 8 from the pane.
#[derive(Clone, Debug, Default)]
pub struct PaneRow {
    pub label: String,
    pub meta: String,
    pub status: Option<Status>,
    /// Left inset: 10 for a top-level row, 22 for a thread under its project.
    pub indent: f32,
    pub selected: bool,
    /// Its mark is this thread's primary position, so a running mark breathes here.
    pub primary: bool,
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
        self.primary = true;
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
        let quiet = matches!(self.status, Some(Status::Done | Status::Offline));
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
            .pr(space::X2 + 2.0)
            .center_y()
            .gap(space::X2 + 2.0)
            .radius(radius::CONTROL)
            .continuous_corners();
        r = if self.selected {
            glass::lit(th, r)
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
            r = elevation::lift(th, glass::lit(th, r).fill(th.card), elevation::Lift::Three).scale(1.02);
        }
        if let Some(s) = self.status {
            r = r.child(if self.primary {
                live_mark(th, s)
            } else {
                mark(th, s)
            });
        }
        let ink = if quiet { th.ink2 } else { th.ink };
        r = if self.renaming {
            r.child(
                glass::well(th, row(), radius::CHIP)
                    .h(22.0)
                    .grow(1.0)
                    .px(space::X1 + 2.0)
                    .center_y()
                    .outline(1.5, 0.0, th.ink.alpha(tint::FOCUS))
                    .child(line(th, self.label, text::UI).color(th.ink))
                    .child(el().w(1.5).h(16.0).fill(th.ink)),
            )
        } else {
            r.child(
                clipped(th, self.label, if strong { text::UI_STRONG } else { text::UI })
                    .color(ink)
                    .grow(1.0),
            )
        };
        if !self.meta.is_empty() && !self.renaming {
            r = r.child(line(th, self.meta, text::UI).color(th.ink3));
        }
        r
    }
}

/// A group name in a pane: a plain word at `ink3`.
pub fn group(th: &Theme, label: &str) -> El {
    row()
        .w_full()
        .h(26.0)
        .px(space::X2 + 2.0)
        .center_y()
        .child(line(th, label, text::UI).color(th.ink3))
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
        .px(space::X2 + 2.0)
        .center_y()
        .gap(space::X2 + 2.0)
        .radius(radius::CONTROL)
        .continuous_corners();
    r = if selected {
        glass::lit(th, r)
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

/// A 28 pt line in the transcript: mark, verb in `UI` (present tense, `ink`, while running),
/// target in `CODE`, meta. Its mark is the thread's primary position while it runs.
pub fn tool_line(th: &Theme, state: ToolState, verb: &str, target: &str, meta: &str) -> El {
    let running = state == ToolState::Running;
    row()
        .key(format!("tool-{verb}-{target}"))
        .w_full()
        .h(size::TOOL_LINE)
        .center_y()
        .gap(space::X2 + 2.0)
        .child(live_mark(th, state.status()))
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
            .color(if running { th.ink } else { th.ink2 }),
        )
        .child(clipped(th, target, text::CODE).color(th.ink2).grow(1.0))
        .child(line(th, meta, text::UI).color(if state == ToolState::Failed {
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
            .gap(space::X2 + 2.0)
            .radius(radius::CHIP)
            .continuous_corners(),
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

/// A plan step: 38 pt, its title in `READ`, strong while it waits or runs.
pub fn plan_step(th: &Theme, s: Status, title: &str, meta: &str) -> El {
    let active = matches!(s, Status::Waiting | Status::Running);
    row()
        .key(format!("step-{title}"))
        .w_full()
        .h(size::ITEM)
        .px(space::X3)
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
        .child(line(th, meta, text::UI).color(th.ink3))
}

/// A thread a plan step spawned, nested under it. A waiting one takes a `signal` wash across its
/// width; a running one's mark breathes here, its primary position on a captain's page.
pub fn spawned_row(th: &Theme, s: Status, title: &str, machine: &str, doing: &str) -> El {
    let waiting = s == Status::Waiting;
    let r = row()
        .key(format!("spawn-{title}"))
        .role("button")
        .label(title.to_string())
        .hit()
        .w_full()
        .h(size::ROW + 2.0)
        .pl(space::X3 + 24.0)
        .pr(space::X3)
        .center_y()
        .gap(space::X2 + 2.0)
        .radius(radius::CONTROL)
        .continuous_corners()
        .fill(if waiting {
            th.signal.alpha(tint::WAITING_ROW)
        } else {
            Color::TRANSPARENT
        });
    motion::hover(r, th.hover)
        .child(live_mark(th, s))
        .child(
            clipped(th, title, if waiting { text::UI_STRONG } else { text::UI })
                .color(th.ink)
                .w(250.0),
        )
        .child(line(th, machine, text::UI).color(th.ink3).w(64.0))
        .child(clipped(th, doing, text::UI).color(th.ink2).grow(1.0))
}

/// A 38 pt item in the palette: a mark or nothing, the label, its kind, an optional key cap. The
/// selected item is a lit capsule.
pub fn palette_item(
    th: &Theme,
    selected: bool,
    status: Option<Status>,
    label: &str,
    kind: &str,
    keys: Option<Keys>,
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
        .radius(radius::CONTROL + 1.0)
        .continuous_corners();
    r = if selected {
        glass::lit(th, r)
    } else {
        motion::hover(r, th.hover)
    };
    r = r.child(
        el().size(size::GLYPH, size::GLYPH)
            .center()
            .children(status.map(|s| mark(th, s))),
    );
    r = r
        .child(
            clipped(th, label, if selected { text::UI_STRONG } else { text::UI })
                .color(th.ink)
                .shrink(),
        )
        .child(line(th, kind, text::UI).color(th.ink3))
        .child(el().grow(1.0));
    match keys {
        Some(k) => r.child(key_cap(th, k)),
        None => r,
    }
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
        .px(space::X2 + 2.0)
        .center_y()
        .gap(space::X2)
        .radius(radius::CONTROL)
        .continuous_corners();
    r = if selected {
        glass::lit(th, r)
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

/// A row of a list on a `Card`: name, path in `CODE`, a fact, when.
pub fn list_row(th: &Theme, key: &str, cells: Vec<El>) -> El {
    motion::hover(
        row()
            .key(format!("list-{key}"))
            .role("button")
            .label(key.to_string())
            .hit()
            .w_full()
            .h(36.0)
            .px(space::X3)
            .center_y()
            .gap(space::X3)
            .radius(radius::CONTROL)
            .continuous_corners(),
        th.hover,
    )
    .children(cells)
}
