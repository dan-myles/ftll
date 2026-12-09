use rune::{El, TextEdit, col, el, row};

use super::{Button, Glyph, Keys, Tone, glyph, key_cap, live_mark, mark};
use crate::theme::{
    self, Status, Theme, elevation, glass, motion, radius, size, space,
    text::{self, clipped, line, para},
};

/// The least a bar's title keeps before the bar's chips must go.
pub const TITLE_MIN: f32 = 120.0;

/// A view's top bar: `Bar` glass, 44 pt, floating over whatever scrolls beneath, a window drag
/// region. The title truncates first but keeps `TITLE_MIN`; leave the chips out when
/// [`crate::parts::Room::main_width`] is short.
pub fn top_bar(th: &Theme, title: &str, detail: Vec<El>) -> El {
    glass::bar(
        th,
        row()
            .key("top-bar")
            .window_drag()
            .w_full()
            .h(size::BAR - size::GUTTER)
            .pl(space::X4)
            .pr(space::X2 + 2.0)
            .center_y()
            .gap(space::X2)
            .child(
                clipped(th, title, text::UI_STRONG)
                    .color(th.ink)
                    .shrink()
                    .min_w(TITLE_MIN * th.text_scale),
            )
            .child(el().w(space::X1))
            .children(detail),
    )
}

/// A section heading on the field: `TITLE` and an `ink3` note.
pub fn heading(th: &Theme, title: &str, note: &str) -> El {
    row()
        .w_full()
        .center_y()
        .gap(space::X3)
        .pb(space::X3)
        .child(line(th, title, text::TITLE).color(th.ink))
        .child(line(th, note, text::UI).color(th.ink3))
}

/// What a user message is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MessageState {
    #[default]
    Rest,
    /// Under the pointer: Edit, Copy and Fork as quiet buttons beneath it.
    Hover,
    Editing,
    /// Sent while the agent works; it goes in after the current turn.
    Queued,
}

/// A user message: right-aligned, at most 560 pt, the select fill at `PANE` radius, no glass.
pub fn user_message(th: &Theme, body: &str, state: MessageState) -> El {
    let bubble = col()
        .key("user-message")
        .max_w(560.0)
        .px(space::X4)
        .py(space::X3)
        .gap(space::X2)
        .radius(radius::PANE)
        .continuous_corners();
    let bubble = match state {
        MessageState::Editing => theme::focus_ring(th, bubble.fill(th.well))
            .child(para(th, body, text::READ).color(th.ink))
            .child(
                row()
                    .w_full()
                    .gap(space::X2)
                    .justify_end()
                    .child(
                        Button::new("Cancel")
                            .tone(Tone::Quiet)
                            .keys(Keys::Text("esc"))
                            .build(th),
                    )
                    .child(
                        Button::new("Send edit")
                            .tone(Tone::Action)
                            .keys(Keys::Return)
                            .build(th),
                    ),
            ),
        MessageState::Queued => bubble
            .fill(th.hover)
            .child(para(th, body, text::READ).color(th.ink2)),
        _ => bubble
            .fill(th.select)
            .child(para(th, body, text::READ).color(th.ink)),
    };
    let mut c = col().w_full().items_end().gap(space::X1).child(bubble);
    match state {
        MessageState::Hover => {
            c = c.child(
                row()
                    .gap(2.0)
                    .child(Button::new("Edit").tone(Tone::Quiet).build(th))
                    .child(Button::new("Copy").tone(Tone::Quiet).build(th))
                    .child(Button::new("Fork").tone(Tone::Quiet).build(th)),
            )
        }
        MessageState::Queued => {
            c = c.child(
                line(th, "Queued, goes in after this turn", text::UI)
                    .color(th.ink3)
                    .pr(space::X1),
            )
        }
        _ => {}
    }
    c
}

/// The approval card in the dock: `Bar` glass at `PANE` radius with the amber rim, the command in
/// a `well`, then `actions` ([`approval_actions`] gives the standard three), wrapping when the
/// dock is narrow. An expired card says so in place of its actions.
pub fn approval_card(
    th: &Theme,
    title: &str,
    source: &str,
    command: &str,
    actions: Vec<El>,
    expired: bool,
) -> El {
    let foot = if expired {
        row().w_full().child(
            para(
                th,
                "The agent stopped waiting. Ask it again from the composer.",
                text::UI,
            )
            .color(th.ink2),
        )
    } else {
        row()
            .w_full()
            .flex_wrap()
            .center_y()
            .gap(space::X2)
            .children(actions)
    };
    let card = col()
        .key(format!("approval-{title}"))
        .w_full()
        .padding(space::X4)
        .gap(space::X3)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(space::X2 + 2.0)
                .child(mark(th, if expired { Status::Offline } else { Status::Waiting }))
                .child(clipped(th, title, text::READ_STRONG).color(th.ink).shrink())
                .child(el().grow(1.0))
                .child(line(th, source, text::UI).color(th.ink3)),
        )
        .child(
            glass::well(th, col(), radius::CONTROL)
                .w_full()
                .px(space::X3)
                .py(space::X2 + 2.0)
                .child(para(th, command, text::CODE).color(th.ink)),
        )
        .child(foot);
    let card = glass::dock(th, card);
    let card = if expired { card } else { glass::waiting(th, card) };
    motion::rise(card)
}

/// "Allow once", "Always in this thread" and "Deny". On the focused card the first is `Signal`
/// and all three carry their keys; attach handlers with `El::on_press`.
pub fn approval_actions(th: &Theme, focused: bool) -> Vec<El> {
    let allow = Button::new("Allow once").tone(if focused { Tone::Signal } else { Tone::Plain });
    let always = Button::new("Always in this thread");
    let deny = Button::new("Deny").tone(Tone::Quiet);
    let (allow, always, deny) = if focused {
        (
            allow.keys(Keys::Return),
            always.keys(Keys::ShiftReturn),
            deny.keys(Keys::Text("esc")),
        )
    } else {
        (allow, always, deny)
    };
    vec![allow.build(th), always.build(th), el().grow(1.0), deny.build(th)]
}

/// An approval once answered: it collapses to the tool line it became.
/// A denial is the commander's choice, not a failure: it takes the still `ink3` ring.
pub fn answered_line(th: &Theme, allowed: bool, command: &str) -> El {
    row()
        .key("answered")
        .w_full()
        .h(size::TOOL_LINE)
        .center_y()
        .gap(space::X2 + 2.0)
        .child(mark(th, if allowed { Status::Done } else { Status::Offline }))
        .child(line(th, if allowed { "Allowed once" } else { "Denied" }, text::UI).color(th.ink2))
        .child(clipped(th, command, text::CODE).color(th.ink2).grow(1.0))
        .child(line(th, "by you, just now", text::UI).color(th.ink3))
}

/// Where a question stands. A given answer carries its own text, so a list of options that
/// changed underneath it can't misreport what was chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer<'a> {
    /// Not answered; `chosen` lights an option while the commander decides.
    Pending { chosen: Option<usize> },
    /// Answered with one of the options, by its title.
    Chose(&'a str),
    /// Answered in the commander's own words.
    Wrote(&'a str),
}

/// A question the agent asks: the approval's frame, options as 38 pt rows, free text last.
/// `option` dresses each option's row, given its index: the host adds its press. `own_words` is
/// the free-text field ([`question_field`]); without one the well shows its placeholder.
/// `submit` shows once an option is lit.
pub fn question_card(
    th: &Theme,
    question: &str,
    options: &[(&str, &str)],
    answer: Answer,
    own_words: Option<El>,
    submit: Option<El>,
    option: impl Fn(usize, El) -> El,
) -> El {
    let head = |s: Status| {
        row()
            .w_full()
            .center_y()
            .gap(space::X2 + 2.0)
            .child(mark(th, s))
            .child(clipped(th, question, text::READ_STRONG).color(th.ink).shrink())
    };
    let given = |prefix: &str, text: &str| {
        let card = col()
            .key("question")
            .w_full()
            .padding(space::X4)
            .gap(space::X2)
            .child(head(Status::Done))
            .child(
                para(th, format!("{prefix} {text}"), text::UI)
                    .color(th.ink2)
                    .pl(22.0),
            );
        glass::dock(th, card)
    };
    let chosen = match answer {
        Answer::Chose(title) => return given("You chose", title),
        Answer::Wrote(text) => return given("You answered:", text),
        Answer::Pending { chosen } => chosen.filter(|&i| i < options.len()),
    };
    let row_of = |i: usize, (title, detail): (&str, &str)| {
        let on = chosen == Some(i);
        let r = row()
            .key(format!("option-{title}"))
            .role("radio")
            .label(title.to_string())
            .hit()
            .w_full()
            .min_h(size::ITEM)
            .px(space::X3)
            .py(space::X2)
            .gap(space::X3)
            .center_y()
            .radius(radius::CONTROL)
            .continuous_corners();
        let r = if on {
            glass::lit(th, r)
        } else {
            motion::hover(r, th.hover)
        };
        let number = ["1", "2", "3", "4", "5", "6", "7", "8", "9"].get(i).copied();
        option(
            i,
            r.children(number.map(|n| key_cap(th, Keys::Text(n)))).child(
                col()
                    .grow(1.0)
                    .shrink()
                    .child(line(th, title, text::READ_STRONG).color(th.ink))
                    .child(para(th, detail, text::UI).color(th.ink2)),
            ),
        )
    };
    let own_words =
        own_words.unwrap_or_else(|| line(th, "Or answer in your own words", text::UI).color(th.ink3));
    let mut card = col()
        .key("question")
        .w_full()
        .padding(space::X4)
        .gap(space::X2)
        .child(head(Status::Waiting))
        .children(options.iter().enumerate().map(|(i, o)| row_of(i, *o)))
        .child(
            glass::well(th, row(), radius::CONTROL)
                .w_full()
                .min_h(size::FIELD)
                .px(space::X3)
                .center_y()
                .child(own_words.grow(1.0).shrink().min_w(0.0)),
        );
    if let Some(submit) = submit.filter(|_| chosen.is_some()) {
        card = card.child(row().w_full().justify_end().child(submit));
    }
    glass::waiting(th, glass::dock(th, card))
}

/// The question's free-text field showing `edit`. Route edits back with
/// `.on_edit(|s| &mut s.answer)` and add `.on_submit(..)`.
pub fn question_field(th: &Theme, edit: &TextEdit) -> El {
    rune::text_input(edit, th.text(text::UI))
        .key("question-own-words")
        .label("Your answer")
        .single_line()
        .color(th.ink)
        .placeholder("Or answer in your own words", th.ink3)
        .caret(th.ink, th.select)
}

/// What the composer is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ComposerState {
    #[default]
    Idle,
    Typing,
    /// The agent is working: the send control stops it.
    Running,
    /// It can't send; the placeholder says why.
    Disabled,
    /// Files are dragged over it.
    DragOver,
}

/// What the composer holds. Its controls are slots, so the host wires them: `editor` (the
/// field, [`composer_field`]), `pickers` (model, effort, mode, machine; [`picker`] draws one),
/// `above` (attachments, a queued message), and `send` ([`send_button`]). Without an `editor`
/// it shows `value` or `placeholder` as a still, for specimens.
pub struct Composer<'a> {
    pub placeholder: &'a str,
    pub value: &'a str,
    pub state: ComposerState,
    pub editor: Option<El>,
    pub above: Vec<El>,
    pub pickers: Vec<El>,
    pub send: El,
}

/// The composer: `Bar` glass at `PANE` radius. `READ` text, at least 52 pt; the pickers wrap
/// beside the send control when the dock is narrow.
pub fn composer(th: &Theme, c: Composer) -> El {
    if c.state == ComposerState::DragOver {
        let target = row()
            .w_full()
            .min_h(84.0)
            .center()
            .gap(space::X2)
            .radius(radius::PANE - space::X2)
            .continuous_corners()
            .fill(th.select)
            .child(glyph(Glyph::Paperclip, th.ink2))
            .child(line(th, "Drop to attach", text::UI_STRONG).color(th.ink));
        return glass::dock(
            th,
            col().key("composer").w_full().padding(space::X2).child(target),
        );
    }
    let shown = match (c.editor, c.state) {
        (Some(editor), _) => row().w_full().child(editor.grow(1.0).shrink().min_w(0.0)),
        (None, ComposerState::Typing) => row()
            .w_full()
            .child(para(th, c.value, text::READ).color(th.ink).shrink())
            .child(el().w(1.5).h(22.0).fill(th.ink)),
        (None, _) => row()
            .w_full()
            .child(para(th, c.placeholder, text::READ).color(th.ink3)),
    };
    let above = c
        .above
        .into_iter()
        .map(|e| row().w_full().px(space::X3).pt(space::X3).child(e));
    let foot = row()
        .w_full()
        .pl(space::X2)
        .pr(space::X2 + 2.0)
        .pb(space::X2 + 2.0)
        .gap(space::X2)
        .items_end()
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .flex_wrap()
                .center_y()
                .gap(2.0)
                .children(c.pickers),
        )
        .child(c.send);
    glass::dock(
        th,
        col()
            .key("composer")
            .w_full()
            .children(above)
            .child(
                row()
                    .w_full()
                    .min_h(52.0)
                    .px(space::X4)
                    .pt(space::X3 + 2.0)
                    .child(shown),
            )
            .child(foot),
    )
}

/// The composer's field showing `edit`, in `READ`, wrapping as it grows. Route edits back with
/// `.on_edit(|s| &mut s.draft)` and add `.on_submit(..)`.
pub fn composer_field(th: &Theme, edit: &TextEdit, placeholder: &str) -> El {
    rune::text_input(edit, th.text(text::READ))
        .key("composer-field")
        .label("Message")
        .color(th.ink)
        .placeholder(placeholder, th.ink3)
        .caret(th.ink, th.select)
}

/// The narrowest a decision's text gets beside its actions, at text size 1.0; narrower, the
/// actions move below it.
pub const DECISION_BODY_MIN: f32 = 280.0;

/// A decision on Fleet: a `Card` with the mark, who, where and when, the ask in `READ`, a
/// command in a `well`, actions on the right, or below when the text would get narrower than
/// [`DECISION_BODY_MIN`]. Who and where go on two lines before either is cut. The focused one
/// has the amber rim.
pub fn decision_card(
    th: &Theme,
    focused: bool,
    who: &str,
    place: &str,
    ask: &str,
    code: Option<&str>,
    actions: Vec<El>,
) -> El {
    let line_h = th.text(text::UI).line_px();
    let head = row()
        .w_full()
        .gap(space::X2 + 2.0)
        .items_start()
        .child(el().h(line_h).center_y().child(mark(th, Status::Waiting)))
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .flex_wrap()
                .gap(space::X2 + 2.0)
                .child(
                    clipped(th, who, text::UI_STRONG)
                        .color(th.ink)
                        .shrink()
                        .min_w(0.0),
                )
                .child(clipped(th, place, text::UI).color(th.ink3).shrink().min_w(0.0)),
        );
    let mut body = col()
        .grow(1.0)
        .shrink()
        .min_w(DECISION_BODY_MIN * th.text_scale.max(1.0))
        .gap(space::X1 + 2.0)
        .child(head);
    body = body.child(para(th, ask, text::READ).color(th.ink).pl(22.0));
    if let Some(code) = code {
        body = body.child(
            row().w_full().pl(22.0).pt(2.0).child(
                glass::well(th, row(), radius::CONTROL)
                    .shrink()
                    .min_w(0.0)
                    .px(space::X2 + 2.0)
                    .min_h(size::TOOL_LINE)
                    .center_y()
                    .child(clipped(th, code, text::CODE).color(th.ink2).shrink()),
            ),
        );
    }
    let card = glass::card(
        th,
        row()
            .key(format!("decision-{who}"))
            .w_full()
            .px(space::X4)
            .py(space::X3 + 2.0)
            .flex_wrap()
            .gap(space::X4)
            .child(body)
            .child(row().flex_wrap().gap(space::X2).items_start().children(actions)),
    );
    let card = if focused { glass::waiting(th, card) } else { card };
    motion::arrive(card)
}

/// A decision once answered: one `UI` line under "Answered today".
pub fn decision_record(th: &Theme, who: &str, answer: &str, when: &str) -> El {
    row()
        .key(format!("answered-{who}"))
        .w_full()
        .h(size::ROW)
        .px(space::X4)
        .gap(space::X2 + 2.0)
        .center_y()
        .child(mark(th, Status::Done))
        .child(clipped(th, who, text::UI).color(th.ink2).shrink())
        .child(line(th, answer, text::UI).color(th.ink3))
        .child(el().grow(1.0))
        .child(line(th, when, text::UI).color(th.ink3))
}

/// A meter: a 4 pt `well` track with an `ink2` fill, `signal` above 85%.
pub fn meter(th: &Theme, label: &str, value: &str, frac: f32) -> El {
    let hot = frac > 0.85;
    col()
        .grow(1.0)
        .shrink()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .child(line(th, label, text::UI).color(th.ink3))
                .child(el().grow(1.0))
                .child(line(th, value, text::UI).color(th.ink2)),
        )
        .child(
            glass::well(th, row(), radius::round(4.0))
                .w_full()
                .h(4.0)
                .child(el().grow(frac).h_full().radius(radius::round(4.0)).fill(if hot {
                    th.signal
                } else {
                    th.ink2
                }))
                .child(el().grow(1.0 - frac)),
        )
}

/// What a machine is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MachineState {
    Online,
    Busy,
    Offline,
    /// Its ftlld speaks another protocol version.
    Mismatch,
    /// Joining: the code on both screens must match.
    Pairing,
}

/// A machine as a tile shows it. Online and busy tiles show the meters and a still mark per live
/// thread; the others show `note`, the pairing `code`, and an `action`.
pub struct Machine<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub state: MachineState,
    pub threads: &'a [Status],
    pub cpu: f32,
    pub memory: (f32, &'a str),
    pub note: &'a str,
    pub code: Option<&'a str>,
    pub action: Option<El>,
}

/// A machine tile: a `Card` with its mark, name and kind over its state. Hovering lifts it,
/// because it opens.
pub fn machine_tile(th: &Theme, m: Machine) -> El {
    let (status, ink) = match m.state {
        MachineState::Offline => (Status::Offline, th.ink2),
        MachineState::Mismatch => (Status::Failed, th.ink),
        MachineState::Pairing => (Status::Waiting, th.ink),
        _ => (Status::Online, th.ink),
    };
    let head = row()
        .w_full()
        .center_y()
        .gap(space::X2 + 2.0)
        .child(mark(th, status))
        .child(line(th, m.name, text::UI_STRONG).color(ink))
        .child(el().grow(1.0))
        .child(clipped(th, m.kind, text::UI).color(th.ink3).shrink());
    let mut c = col()
        .key(format!("machine-{}", m.name))
        .role("button")
        .label(m.name.to_string())
        .hit()
        .w_full()
        .padding(space::X4)
        .gap(space::X3 + 2.0)
        .child(head);
    if matches!(m.state, MachineState::Online | MachineState::Busy) {
        let percent = format!("{}%", (m.cpu * 100.0).round());
        c = c
            .child(
                row()
                    .w_full()
                    .gap(space::X5)
                    .child(meter(th, "CPU", &percent, m.cpu))
                    .child(meter(th, "Memory", m.memory.1, m.memory.0)),
            )
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(space::X2)
                    .child(line(th, format!("{} threads", m.threads.len()), text::UI).color(th.ink3))
                    .child(el().grow(1.0))
                    .children(m.threads.iter().map(|s| mark(th, *s))),
            );
    } else {
        let note_ink = if m.state == MachineState::Offline {
            th.ink3
        } else {
            th.ink2
        };
        c = c.child(para(th, m.note, text::UI).color(note_ink));
        if m.code.is_some() || m.action.is_some() {
            let mut foot = row().w_full().flex_wrap().gap(space::X3).center_y();
            if let Some(code) = m.code {
                foot = foot
                    .child(line(th, code, text::TITLE).color(th.ink))
                    .child(el().grow(1.0));
            }
            c = c.child(foot.children(m.action));
        }
    }
    let tile = glass::card(th, c);
    let tile = if m.state == MachineState::Pairing {
        glass::waiting(th, tile)
    } else {
        tile
    };
    motion::lift_on_hover(tile, motion::TILE_HOVER_SCALE)
}

/// A captain's plan as segments: one 18 by 4 pt bar per step.
pub fn plan_bar(th: &Theme, steps: &[Status]) -> El {
    row().gap(3.0).children(steps.iter().map(|s| {
        el().size(18.0, 4.0).radius(radius::round(4.0)).fill(match s {
            Status::Done => th.ink3,
            Status::Running => th.live,
            Status::Waiting => th.signal,
            Status::Failed => th.fail,
            _ => th.select,
        })
    }))
}

/// What a board card shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BoardLook {
    #[default]
    Rest,
    Hover,
    Dragging,
}

/// A board card: a `Card` at `CONTROL` radius with title, owner and a reference. Waiting takes
/// the amber rim; done drops the title to `ink2`; dragging lifts it to `lift.3`.
pub fn board_card(th: &Theme, s: Status, title: &str, who: &str, tag: &str, look: BoardLook) -> El {
    let mut foot = row().w_full().gap(space::X2).center_y();
    if s != Status::Idle {
        foot = foot.child(mark(th, s));
    }
    foot = foot
        .child(clipped(th, who, text::UI).color(th.ink2).shrink())
        .child(el().grow(1.0))
        .child(line(th, tag, text::UI).color(th.ink3));
    let c = glass::small_card(
        th,
        col()
            .key(format!("card-{title}"))
            .role("button")
            .label(title.to_string())
            .hit()
            .w_full()
            .padding(space::X3)
            .gap(space::X2 + 2.0)
            .child(para(th, title, text::UI_STRONG).color(if s == Status::Done { th.ink2 } else { th.ink }))
            .child(foot),
    );
    let c = if s == Status::Waiting {
        glass::waiting(th, c)
    } else {
        c
    };
    match look {
        BoardLook::Rest => motion::lift_on_hover(c, motion::BOARD_HOVER_SCALE),
        BoardLook::Hover => c.scale(motion::BOARD_HOVER_SCALE),
        BoardLook::Dragging => elevation::lift(th, c, elevation::Lift::Three).scale(1.02),
    }
}

/// A board lane: a heading, a count and an add control over a stack, with no fill. It takes the
/// select fill only while a card is dragged over it.
pub fn lane(th: &Theme, name: &str, count: usize, cards: Vec<El>, drop_target: bool) -> El {
    let l = col()
        .key(format!("lane-{name}"))
        .grow(1.0)
        .shrink()
        .w(0.0)
        .gap(space::X2)
        .child(
            row()
                .w_full()
                .h(size::ROW)
                .px(space::X1)
                .center_y()
                .gap(space::X2)
                .child(line(th, name, text::UI_STRONG).color(th.ink))
                .child(line(th, count.to_string(), text::UI).color(th.ink3))
                .child(el().grow(1.0))
                .child(glyph(Glyph::Plus, th.ink3)),
        )
        .children(cards);
    if drop_target {
        l.padding(space::X1)
            .ml(-space::X1)
            .radius(radius::CARD)
            .continuous_corners()
            .fill(th.select)
    } else {
        l
    }
}

/// A palette group's name.
pub fn list_group(th: &Theme, label: &str) -> El {
    row()
        .w_full()
        .h(26.0)
        .px(space::X3)
        .center_y()
        .child(line(th, label, text::UI).color(th.ink3))
}

/// The palette's query as a still, for specimens: the placeholder with a caret, or `query`.
pub fn palette_query(th: &Theme, query: &str) -> El {
    let caret = || el().w(1.5).h(19.0 * th.text_scale).fill(th.ink);
    if query.is_empty() {
        row()
            .center_y()
            .child(caret())
            .child(line(th, "Search threads, captains, commands", text::READ).color(th.ink3))
    } else {
        row()
            .center_y()
            .child(line(th, query, text::READ).color(th.ink))
            .child(caret())
    }
}

/// The palette's query as a live field showing `edit`. Route edits back with
/// `.on_edit(|s| &mut s.query)`; the palette focuses it when it opens.
pub fn palette_field(th: &Theme, edit: &TextEdit) -> El {
    rune::text_input(edit, th.text(text::READ))
        .key("palette-query")
        .label("Search")
        .single_line()
        .color(th.ink)
        .placeholder("Search threads, captains, commands", th.ink3)
        .caret(th.ink, th.select)
}

/// The command palette: `Float` glass, 660 pt, over a scrim that never blurs. `input` is the
/// query: [`palette_field`] in an app, [`palette_query`] in a specimen; `items` the groups and
/// rows below it, scrolling so the palette never covers more than `MAX_FLOAT_SHARE` of a
/// `window`; `count` the number of results. With none, the footer offers what `↵` does with
/// the text.
pub fn palette(th: &Theme, input: El, items: Vec<El>, count: usize, window: (f32, f32)) -> El {
    let (window_w, window_h) = window;
    let rule = || el().w_full().h(1.0).fill(th.edge_lo);
    let input = row()
        .w_full()
        .min_h(56.0)
        .px(space::X4 + 2.0)
        .center_y()
        .gap(space::X3)
        .child(glyph(Glyph::Search, th.ink2))
        .child(input.grow(1.0).shrink().min_w(0.0))
        .child(key_cap(th, Keys::Text("esc")));
    let hint = |k: Keys, what: &str| {
        row()
            .gap(space::X2)
            .center_y()
            .child(key_cap(th, k))
            .child(line(th, what, text::UI).color(th.ink3))
    };
    let foot = row().w_full().min_h(40.0).px(space::X4).center_y().gap(space::X4);
    let foot = if count == 0 {
        foot.child(hint(Keys::Return, "New thread with this text"))
    } else {
        let results = if count == 1 {
            "1 result".to_string()
        } else {
            format!("{count} results")
        };
        foot.child(hint(Keys::Return, "Open"))
            .child(hint(Keys::CmdReturn, "Open beside"))
            .child(el().grow(1.0))
            .child(line(th, results, text::UI).color(th.ink3))
    };
    let top = PALETTE_TOP.min(window_h * 0.15);
    let width = size::PALETTE.min(window_w - 2.0 * space::X4);
    let tallest = (window_h - top - space::X6).min(MAX_FLOAT_SHARE * window_w * window_h / width);
    glass::float(
        th,
        col()
            .key("palette")
            .role("dialog")
            .label("Command palette")
            .w_full()
            .max_w(size::PALETTE)
            .max_h(tallest)
            .child(input)
            .child(rule())
            .child(
                col()
                    .key("palette-results")
                    .w_full()
                    .shrink()
                    .min_h(0.0)
                    .padding(space::X2)
                    .scroll(rune::ScrollSpec { stick_bottom: false })
                    .children(items),
            )
            .child(rule())
            .child(foot),
    )
}

/// The palette's layer over the window, mounted whether or not `panel` ([`palette`]) is open, so
/// the panel can leave with its glass intact. While open it is modal: focus moves into it (to
/// its first text field, so give `palette` a real input) and stays there, the window behind
/// ignores input, and Escape or a press on the scrim calls `dismiss`; focus then goes back where
/// it was.
pub fn palette_layer<S: 'static>(
    th: &Theme,
    panel: Option<El>,
    window: (f32, f32),
    dismiss: impl Fn(&mut S, &mut rune::Tx) + 'static,
) -> El {
    let top = PALETTE_TOP.min(window.1 * 0.15);
    let panel = panel.map(|p| p.modal_tx(true, dismiss));
    glass::float_layer(th, "palette", panel, |place| {
        place
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .px(space::X4)
            .items_center()
            .pt(top)
    })
}

/// The palette's top edge in a window tall enough for it.
pub const PALETTE_TOP: f32 = 120.0;
/// A floating surface covers at most this share of the window, so glass never fills it.
pub const MAX_FLOAT_SHARE: f32 = 0.45;

/// The palette's empty result: the fact. The footer says what `↵` does.
pub fn palette_empty(th: &Theme) -> El {
    row()
        .w_full()
        .min_h(size::ITEM)
        .px(space::X3)
        .center_y()
        .child(line(th, "Nothing matches.", text::UI).color(th.ink2))
}

/// A menu: `Float` glass at `CARD` radius, at least 200 pt, 30 pt rows.
pub fn menu(th: &Theme, key: &str, rows: Vec<El>) -> El {
    glass::menu(
        th,
        col()
            .key(key.to_string())
            .role("menu")
            .min_w(size::MENU)
            .padding(space::X1 + 1.0)
            .children(rows),
    )
}

/// A menu opened from another menu's row. One transient surface blurs at a time, so it takes the
/// solid `Float` tint beside its parent's glass.
pub fn submenu(th: &Theme, key: &str, rows: Vec<El>) -> El {
    glass::submenu(
        th,
        col()
            .key(key.to_string())
            .role("menu")
            .min_w(size::MENU)
            .padding(space::X1 + 1.0)
            .children(rows),
    )
}

/// A dialog: `Float` glass, 480 pt, at `FLOAT` radius, on the scrim. Title in `TITLE`, body in
/// `READ`, actions bottom right.
pub fn dialog(th: &Theme, title: &str, body: &str, actions: Vec<El>) -> El {
    let panel = glass::float(
        th,
        col()
            .key("dialog")
            .role("dialog")
            .label(title.to_string())
            .w(size::DIALOG)
            .padding(space::X6)
            .gap(space::X3)
            .child(line(th, title, text::TITLE).color(th.ink))
            .child(para(th, body, text::READ).color(th.ink2))
            .child(
                row()
                    .w_full()
                    .pt(space::X3)
                    .gap(space::X2)
                    .justify_end()
                    .children(actions),
            ),
    );
    glass::float_layer(th, "dialog", Some(panel), |place| {
        place.absolute(0.0, 0.0).w_full().h_full().center()
    })
}

/// What a toast tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToastKind {
    Info,
    /// Stays until dismissed.
    Error,
    /// A decision arrived while the screen is elsewhere.
    Decision,
}

/// A toast: `Bar` glass, 360 pt, bottom right of main. One line, an optional second, one quiet
/// action. A mark tells its kind.
pub fn toast(th: &Theme, kind: ToastKind, title: &str, detail: &str, action: &str) -> El {
    let s = match kind {
        ToastKind::Info => Status::Done,
        ToastKind::Error => Status::Failed,
        ToastKind::Decision => Status::Waiting,
    };
    let mut text_col = col()
        .grow(1.0)
        .shrink()
        .child(clipped(th, title, text::UI_STRONG).color(th.ink));
    if !detail.is_empty() {
        text_col = text_col.child(clipped(th, detail, text::UI).color(th.ink2));
    }
    let t = glass::toast(
        th,
        row()
            .key("toast")
            .role("status")
            .w(size::TOAST)
            .pl(space::X4)
            .pr(space::X2)
            .py(space::X3)
            .gap(space::X3)
            .center_y()
            .child(mark(th, s))
            .child(text_col)
            .child(Button::new(action).tone(Tone::Quiet).build(th)),
    );
    motion::rise(t)
}

/// An empty state, left-aligned on the field: the fact in `TITLE`, one sentence, one button.
pub fn empty_state(th: &Theme, fact: &str, sentence: &str, action: El) -> El {
    col()
        .key("empty")
        .max_w(size::PROSE)
        .gap(space::X2)
        .child(line(th, fact, text::TITLE).color(th.ink))
        .child(para(th, sentence, text::READ).color(th.ink2))
        .child(row().pt(space::X3).child(action))
}

/// The breathing mark and a word: what a busy region shows.
pub fn running(th: &Theme, label: &str) -> El {
    row()
        .gap(space::X2)
        .center_y()
        .child(live_mark(th, Status::Running))
        .child(line(th, label, text::UI).color(th.ink2))
}
