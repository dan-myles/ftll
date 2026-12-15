use rune::{El, TextEdit, col, el, row};

use super::{Button, Glyph, Keys, Tone, cursor, glyph, key_cap, label, mark, ticks};
use crate::theme::{
    Status, Theme, elevation, glass, motion, radius, size, space,
    text::{self, clipped, line, para},
};

/// Keep the final decision separate from the fields and their inline actions.
pub fn sheet_actions(th: &Theme) -> El {
    row()
        .w_full()
        .border_sides(glass::TOP, th.line)
        .pt(space::X3)
        .gap(space::X2)
        .center_y()
        .justify_end()
}

/// The least a bar's title keeps before the bar's chips must go.
pub const TITLE_MIN: f32 = 120.0;

/// A view's bar: flat `base`, 48 pt, a hairline below, a window drag region. The title truncates
/// first but keeps `TITLE_MIN`; leave the chips out when [`crate::parts::Room::main_width`] is
/// short.
pub fn top_bar(th: &Theme, title: &str, detail: Vec<El>) -> El {
    glass::bar(
        th,
        row()
            .key("top-bar")
            .window_drag()
            .w_full()
            .h(size::BAR)
            .px(space::X5)
            .center_y()
            .gap(space::X2)
            .child({
                let style = th.text(text::UI_STRONG);
                let natural = rune::text::measure(title, &[], style, None).0;
                clipped(th, title, text::UI_STRONG)
                    .color(th.ink)
                    .shrink()
                    .min_w(natural.min(TITLE_MIN * th.text_scale))
            })
            .child(el().w(space::X1))
            .children(detail),
    )
}

/// A section heading and its optional count.
pub fn heading(th: &Theme, name: &str, note: &str) -> El {
    row()
        .w_full()
        .center_y()
        .gap(space::X3)
        .pb(space::X3)
        .child(line(th, name, text::SECTION).color(th.ink))
        .child(line(th, note, text::FIGURE).color(th.ink3))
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

/// A user message on the right, at most 540 pt.
pub fn user_message(th: &Theme, body: &str, state: MessageState) -> El {
    let bubble = col()
        .key("user-message")
        .max_w(540.0)
        .px(space::X4)
        .py(space::X3)
        .gap(space::X2);
    let bubble = match state {
        MessageState::Editing => crate::theme::focus_ring(th, glass::well(th, bubble, radius::CARD))
            .child(para(th, body, text::READ).color(th.ink))
            .child(
                row()
                    .w_full()
                    .gap(space::X2)
                    .justify_end()
                    .child(
                        Button::new(th.word("Cancel"))
                            .tone(Tone::Quiet)
                            .keys(Keys::Text("esc"))
                            .build(th),
                    )
                    .child(
                        Button::new(th.word("Send edit"))
                            .tone(Tone::Primary)
                            .keys(Keys::Return)
                            .build(th),
                    ),
            ),
        MessageState::Queued => bubble
            .radius(radius::CARD)
            .border(1.0, th.line)
            .child(para(th, body, text::READ).color(th.ink2)),
        _ => super::message(th, bubble).child(para(th, body, text::READ).color(th.ink)),
    };
    let mut c = col().w_full().items_end().gap(space::X1).child(bubble);
    match state {
        MessageState::Hover => {
            c = c.child(
                row()
                    .gap(2.0)
                    .child(Button::new(th.word("Edit")).tone(Tone::Quiet).build(th))
                    .child(Button::new(th.word("Copy")).tone(Tone::Quiet).build(th))
                    .child(Button::new(th.word("Fork")).tone(Tone::Quiet).build(th)),
            )
        }
        MessageState::Queued => {
            c = c.child(
                line(th, th.word("Queued, goes in after this turn"), text::UI)
                    .color(th.ink3)
                    .pr(space::X1),
            )
        }
        _ => {}
    }
    c
}

/// The approval in the dock: a solid `raised` card at `FLOAT` radius (nothing passes beneath it),
/// an amber `WAITING ON YOU` label and its source, the question in `TITLE`, the command in a
/// `well`, then `actions` ([`approval_actions`] gives the standard three), wrapping when the
/// dock is narrow. Focused, amber corner ticks mark what `↵` answers. An expired card says so in
/// place of its actions, with no amber.
pub fn approval_card(
    th: &Theme,
    title: &str,
    source: &str,
    command: &str,
    actions: Vec<El>,
    focused: bool,
    expired: bool,
) -> El {
    let (state, ink) = if expired {
        (th.word("No longer waiting"), th.ink3)
    } else {
        (th.word("Waiting on you"), th.signal)
    };
    let foot = if expired {
        row().w_full().child(
            para(
                th,
                th.word("The agent stopped waiting. Ask it again from the composer."),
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
            .pt(space::X1)
            .children(actions)
    };
    let card = col()
        .key(format!("approval-{title}"))
        .w_full()
        .padding(space::X5)
        .gap(space::X3)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(space::X2)
                .child(label(th, state, ink))
                .child(el().grow(1.0))
                .child(clipped(th, source, text::UI).color(th.ink3).shrink()),
        )
        .child(para(th, title, text::TITLE).color(th.ink))
        .child(
            glass::well(th, col(), radius::CONTROL)
                .w_full()
                .px(space::X3)
                .py(space::X2 - 2.0)
                .child(para(th, command, text::CODE).color(th.ink)),
        )
        .child(foot);
    let card = glass::approval(th, card);
    let card = if focused && !expired {
        ticks(card, th.signal, "answer")
    } else {
        card
    };
    motion::rise(card)
}

/// "Allow once", "Always in this thread" and "Deny". On the focused card the first is the
/// primary button and all three carry their keys; attach handlers with `El::on_press`.
pub fn approval_actions(th: &Theme, focused: bool) -> Vec<El> {
    let allow =
        Button::new(th.word("Allow once")).tone(if focused { Tone::Primary } else { Tone::Secondary });
    let always = Button::new(th.word("Always in this thread"));
    let deny = Button::new(th.word("Deny")).tone(Tone::Quiet);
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

/// An approval once answered: it collapses to the tool line it became. A denial is your choice,
/// not a failure: it takes the still `ink3` ring.
pub fn answered_line(th: &Theme, allowed: bool, command: &str) -> El {
    row()
        .key("answered")
        .w_full()
        .h(size::TOOL_LINE)
        .center_y()
        .gap(space::X2)
        .child(mark(th, if allowed { Status::Done } else { Status::Offline }))
        .child(
            line(
                th,
                if allowed {
                    th.word("Allowed once")
                } else {
                    th.word("Denied")
                },
                text::UI,
            )
            .color(th.ink2)
            .w(96.0 * th.text_scale),
        )
        .child(clipped(th, command, text::CODE).color(th.ink2).grow(1.0))
        .child(line(th, "by you, just now", text::UI).color(th.ink3))
}

/// Where a question stands. A given answer carries its own text, so a list of options that
/// changed underneath it can't misreport what was chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer<'a> {
    /// Not answered; `chosen` lights an option while you decide, and `typed` says the own-words
    /// field holds an answer. Either offers `submit`.
    Pending { chosen: Option<usize>, typed: bool },
    /// Answered with one of the options, by its title.
    Chose(&'a str),
    /// Answered in your own words.
    Wrote(&'a str),
}

/// A question the agent asks: the approval's frame, options as rows with their number keys,
/// free text last. `option` dresses each option's row, given its index: the host adds its press.
/// `own_words` is the free-text field ([`question_field`]); without one the well shows its
/// placeholder. `submit` shows once an option is lit or an answer is typed. The lit option has
/// the amber ticks: it is what `↵` sends.
pub fn question_card(
    th: &Theme,
    question: &str,
    options: &[(&str, &str)],
    answer: Answer,
    own_words: Option<El>,
    submit: Option<El>,
    option: impl Fn(usize, El) -> El,
) -> El {
    let given = |prefix: &str, said: &str| {
        let card = col()
            .key("question")
            .w_full()
            .padding(space::X5)
            .gap(space::X2)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(space::X2)
                    .child(mark(th, Status::Done))
                    .child(clipped(th, question, text::READ_STRONG).color(th.ink).shrink()),
            )
            .child(
                para(th, format!("{prefix} {said}"), text::UI)
                    .color(th.ink2)
                    .pl(20.0),
            );
        glass::approval(th, card)
    };
    let (chosen, typed) = match answer {
        Answer::Chose(title) => return given(th.word("You chose"), title),
        Answer::Wrote(said) => return given(th.word("You answered:"), said),
        Answer::Pending { chosen, typed } => (chosen.filter(|&i| i < options.len()), typed),
    };
    let row_of = |i: usize, (title, detail): (&str, &str)| {
        let on = chosen == Some(i);
        let r = row()
            .key(format!("option-{title}"))
            .role("radio")
            .label(title.to_string())
            .hit()
            .w_full()
            .min_h(size::ITEM + 8.0)
            .px(space::X4)
            .py(space::X2)
            .gap(space::X3)
            .center_y()
            .radius(radius::CARD)
            .border(1.0, if on { th.line_strong } else { th.line });
        let r = if on {
            ticks(glass::lit(th, r), th.signal, "answer")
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
    let own_words = own_words
        .unwrap_or_else(|| line(th, th.word("Or answer in your own words"), text::UI).color(th.ink3));
    let mut card = col()
        .key("question")
        .w_full()
        .padding(space::X5)
        .gap(space::X3)
        .child(label(th, th.word("Waiting on you"), th.signal))
        .child(para(th, question, text::TITLE).color(th.ink))
        .children(options.iter().enumerate().map(|(i, o)| row_of(i, *o)))
        .child(
            glass::well(th, row(), radius::CONTROL)
                .w_full()
                .min_h(size::FIELD)
                .px(space::X3)
                .center_y()
                .child(own_words.grow(1.0).shrink().min_w(0.0)),
        );
    if let Some(submit) = submit.filter(|_| chosen.is_some() || typed) {
        card = card.child(row().w_full().justify_end().child(submit));
    }
    motion::rise(glass::approval(th, card))
}

/// The question's free-text field showing `edit`. Route edits back with
/// `.on_edit(|s| &mut s.answer)` and add `.on_submit(..)`.
pub fn question_field(th: &Theme, edit: &TextEdit) -> El {
    rune::text_input(edit, th.text(text::UI))
        .key("question-own-words")
        .label(th.word("Your answer"))
        .single_line()
        .color(th.ink)
        .placeholder(th.word("Or answer in your own words"), th.ink3)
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
/// field, [`composer_field`]), `pickers` (model, effort, mode, machine; [`super::picker`] draws
/// one), `above` (attachments, a queued message), and `send` ([`super::send_button`]). Without
/// an `editor` it shows `value` or `placeholder` as a still, for specimens.
pub struct Composer<'a> {
    pub placeholder: &'a str,
    pub value: &'a str,
    pub state: ComposerState,
    pub editor: Option<El>,
    pub above: Vec<El>,
    pub pickers: Vec<El>,
    pub send: El,
}

/// The composer: a card. `READ` text, at least 50 pt; the pickers wrap beside the send control
/// when the dock is narrow. Typing shows the block cursor.
pub fn composer(th: &Theme, c: Composer) -> El {
    if c.state == ComposerState::DragOver {
        let target = row()
            .w_full()
            .min_h(84.0)
            .center()
            .gap(space::X2)
            .radius(radius::CONTROL)
            .fill(th.select)
            .child(glyph(Glyph::Paperclip, th.ink2))
            .child(line(th, th.word("Drop to attach"), text::UI_STRONG).color(th.ink));
        return glass::dock(
            th,
            col().key("composer").w_full().padding(space::X2).child(target),
        );
    }
    let shown = match (c.editor, c.state) {
        (Some(editor), _) => row().w_full().child(editor.grow(1.0).shrink().min_w(0.0)),
        (None, ComposerState::Typing) => row()
            .w_full()
            .gap(1.0)
            .center_y()
            .child(para(th, c.value, text::READ).color(th.ink).shrink())
            .child(cursor(th, 18.0)),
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
    super::console(
        th,
        col()
            .key("composer")
            .w_full()
            .children(above)
            .child(
                row()
                    .w_full()
                    .min_h(space::X12 + space::X2)
                    .px(space::X4)
                    .py(space::X4)
                    .child(shown),
            )
            .child(super::console_controls(th, foot)),
    )
}

/// The composer's field showing `edit`, in `READ`, wrapping as it grows. Route edits back with
/// `.on_edit(|s| &mut s.draft)` and add `.on_submit(..)`.
pub fn composer_field(th: &Theme, edit: &TextEdit, placeholder: &str) -> El {
    rune::text_input(edit, th.text(text::READ))
        .key("composer-field")
        .label(th.word("Message"))
        .color(th.ink)
        .placeholder(placeholder, th.ink3)
        .caret(th.ink, th.select)
}

/// The narrowest a decision's text gets beside its actions, at text size 1.0; narrower, the
/// actions move below it.
pub const DECISION_BODY_MIN: f32 = 280.0;

fn decision_body(th: &Theme, who: &str, place: &str, ask: &str, code: Option<&str>) -> El {
    let line_h = th.text(text::UI).line_px();
    let head = row()
        .w_full()
        .gap(space::X2)
        .items_start()
        .child(el().h(line_h).center_y().child(mark(th, Status::Waiting)))
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .flex_wrap()
                .gap(space::X2)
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
        .gap(space::X2)
        .child(head)
        .child(para(th, ask, text::READ).color(th.ink).pl(20.0));
    if let Some(code) = code {
        body = body.child(
            row().w_full().pl(20.0).pt(2.0).child(
                glass::well(th, row(), radius::CONTROL)
                    .shrink()
                    .min_w(0.0)
                    .px(space::X3)
                    .min_h(32.0)
                    .center_y()
                    .child(clipped(th, code, text::CODE).color(th.ink).shrink()),
            ),
        );
    }
    body
}

/// A decision as a row of Fleet's decisions table ([`decisions`]): the pixel mark, who, where and
/// when, the ask in `READ`, a command in a `well`, actions on the right or below. The focused one
/// takes the amber wash and the amber ticks.
pub fn decision_row(
    th: &Theme,
    focused: bool,
    who: &str,
    place: &str,
    ask: &str,
    code: Option<&str>,
    actions: Vec<El>,
) -> El {
    let r = row()
        .key(format!("decision-{who}"))
        .w_full()
        .px(space::X5)
        .py(space::X4)
        .flex_wrap()
        .gap(space::X5)
        .child(decision_body(th, who, place, ask, code))
        .child(row().flex_wrap().gap(space::X2).items_start().children(actions));
    if focused {
        ticks(r.fill(th.signal_wash), th.signal, "answer")
    } else {
        r
    }
}

/// Decisions as one card with hairline rows, never a card per row.
pub fn decisions(th: &Theme, rows: Vec<El>) -> El {
    let n = rows.len();
    glass::card(
        th,
        col()
            .key("decisions")
            .w_full()
            .children(rows.into_iter().enumerate().map(|(i, r)| {
                // A row's wash follows the card's corners; the ticks stay unclipped outside it.
                let (top, bottom) = (
                    if i == 0 { radius::CARD } else { 0.0 },
                    if i + 1 == n { radius::CARD } else { 0.0 },
                );
                let r = r.corners([top, top, bottom, bottom]);
                if i + 1 < n {
                    r.border_sides(glass::BOTTOM, th.line)
                } else {
                    r
                }
            })),
    )
}

/// A decision on its own card, as Needs you lists them. The focused one has the amber edge and
/// the amber ticks.
pub fn decision_card(
    th: &Theme,
    focused: bool,
    who: &str,
    place: &str,
    ask: &str,
    code: Option<&str>,
    actions: Vec<El>,
) -> El {
    let card = glass::card(
        th,
        row()
            .key(format!("decision-{who}"))
            .w_full()
            .px(space::X5)
            .py(space::X4)
            .flex_wrap()
            .gap(space::X5)
            .child(decision_body(th, who, place, ask, code))
            .child(row().flex_wrap().gap(space::X2).items_start().children(actions)),
    );
    let card = if focused {
        ticks(glass::waiting_edge(th, card), th.signal, "answer")
    } else {
        card
    };
    motion::arrive(card)
}

/// A decision once answered: one `UI` line under "Answered today", a hairline below.
pub fn decision_record(th: &Theme, who: &str, answer: &str, when: &str) -> El {
    row()
        .key(format!("answered-{who}"))
        .w_full()
        .h(size::ROW + 2.0)
        .px(space::X4)
        .gap(space::X3)
        .center_y()
        .border_sides(glass::BOTTOM, th.line)
        .child(mark(th, Status::Done))
        .child(clipped(th, who, text::UI_STRONG).color(th.ink2).shrink())
        .child(clipped(th, answer, text::UI).color(th.ink3).shrink())
        .child(el().grow(1.0))
        .child(line(th, when, text::FIGURE).color(th.ink3))
}

/// What a board card shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BoardLook {
    #[default]
    Rest,
    Hover,
    Dragging,
}

/// A board card: a card at `BOARD` radius with title, owner and a reference. Waiting takes the
/// amber edge; done drops the title to `ink2`; hover is a fill; dragging lifts it as a float.
pub fn board_card(th: &Theme, s: Status, title: &str, who: &str, tag: &str, look: BoardLook) -> El {
    let mut foot = row().w_full().gap(space::X2).center_y();
    if s != Status::Idle {
        foot = foot.child(mark(th, s));
    }
    foot = foot
        .child(clipped(th, who, text::UI).color(th.ink2).shrink())
        .child(el().grow(1.0))
        .child(line(th, tag, text::FIGURE).color(th.ink3));
    let body = col()
        .key(format!("card-{title}"))
        .role("button")
        .label(title.to_string())
        .hit()
        .w_full()
        .padding(space::X3 + 2.0)
        .gap(space::X3)
        .child(para(th, title, text::UI_STRONG).color(if s == Status::Done { th.ink2 } else { th.ink }))
        .child(foot);
    let c = glass::small_card(th, body);
    let c = if s == Status::Waiting {
        glass::waiting_edge(th, c)
    } else {
        c
    };
    match look {
        BoardLook::Rest => motion::hover(c, th.hover),
        BoardLook::Hover => c.fill(crate::theme::over(th.hover, th.raised)),
        BoardLook::Dragging => elevation::lift(th, c, elevation::Lift::Three),
    }
}

/// A board lane: its name in the label voice, a mono count and an add control over a stack, no
/// fill. It takes the select fill only while a card is dragged over it.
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
                .child(label(th, name, th.ink2))
                .child(line(th, count.to_string(), text::FIGURE).color(th.ink3))
                .child(el().grow(1.0))
                .child(glyph(Glyph::Plus, th.ink3)),
        )
        .children(cards);
    if drop_target {
        l.padding(space::X1)
            .ml(-space::X1)
            .radius(radius::CARD)
            .fill(th.select)
    } else {
        l
    }
}

/// A palette group's name, in the label voice.
pub fn list_group(th: &Theme, name: &str) -> El {
    row()
        .w_full()
        .h(28.0)
        .px(space::X3)
        .pt(space::X1)
        .center_y()
        .gap(space::X2)
        .child(if th.capitals {
            label(th, name, th.ink3)
        } else {
            text::caption(th, name)
        })
        .child(el().grow(1.0).h(1.0).fill(th.line))
}

/// The palette's query as a still, for specimens: the placeholder with the block cursor, or
/// `query` and the cursor.
pub fn palette_query(th: &Theme, query: &str) -> El {
    let h = 18.0 * th.text_scale;
    if query.is_empty() {
        row()
            .center_y()
            .gap(space::X1)
            .child(cursor(th, h))
            .child(line(th, th.word("Search threads, swarms, commands"), text::READ).color(th.ink3))
    } else {
        row()
            .center_y()
            .gap(1.0)
            .child(line(th, query, text::READ).color(th.ink))
            .child(cursor(th, h))
    }
}

/// The palette's query as a live field showing `edit`. Route edits back with
/// `.on_edit(|s| &mut s.query)`; the palette focuses it when it opens.
pub fn palette_field(th: &Theme, edit: &TextEdit) -> El {
    rune::text_input(edit, th.text(text::READ))
        .key("palette-query")
        .label(th.word("Search"))
        .single_line()
        .color(th.ink)
        .placeholder(th.word("Search threads, swarms, commands"), th.ink3)
        .caret(th.ink, th.select)
}

/// The command palette: the one glass surface in normal use. `Float`, 640 pt, over a scrim that
/// never blurs. `input` is the query: [`palette_field`] in an app, [`palette_query`] in a
/// specimen; `items` the groups and rows below it, scrolling so the palette never covers more
/// than `MAX_FLOAT_SHARE` of a `window`; `count` the number of results. With none, the footer
/// offers what `↵` does with the text.
pub fn palette(th: &Theme, input: El, items: Vec<El>, count: usize, window: (f32, f32)) -> El {
    let hints: &[(Keys, &str)] = if count == 0 {
        &[(Keys::Return, th.word("New thread with this text"))]
    } else {
        &[
            (Keys::Return, th.word("Open")),
            (Keys::CmdReturn, th.word("Open beside")),
        ]
    };
    palette_with(th, input, items, count, window, hints)
}

/// [`palette`] with the footer's own key hints: what `↵` and the other keys do here.
pub fn palette_with(
    th: &Theme,
    input: El,
    items: Vec<El>,
    count: usize,
    window: (f32, f32),
    hints: &[(Keys, &str)],
) -> El {
    let (window_w, window_h) = window;
    let rule = || el().w_full().h(1.0).fill(th.line);
    let input = row()
        .w_full()
        .min_h(54.0)
        .px(space::X5)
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
    let foot = row()
        .w_full()
        .min_h(40.0)
        .px(space::X5)
        .center_y()
        .gap(space::X4)
        .children(hints.iter().map(|(k, what)| hint(*k, what)));
    let foot = if count == 0 {
        foot
    } else {
        let results = match (th.language, count) {
            (crate::theme::Language::English, 1) => "1 result".to_owned(),
            (crate::theme::Language::English, n) => format!("{n} results"),
            (crate::theme::Language::Spanish, 1) => "1 resultado".to_owned(),
            (crate::theme::Language::Spanish, n) => format!("{n} resultados"),
        };
        foot.child(el().grow(1.0)).child(text::figure(th, results))
    };
    let top = PALETTE_TOP.min(window_h * 0.15);
    let width = size::PALETTE.min(window_w - 2.0 * space::X4);
    let tallest = (window_h - top - space::X6).min(MAX_FLOAT_SHARE * window_w * window_h / width);
    glass::float(
        th,
        col()
            .key("palette")
            .role("dialog")
            .label(th.word("Command palette"))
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
pub const PALETTE_TOP: f32 = 112.0;
/// A floating surface covers at most this share of the window, so glass never fills it.
pub const MAX_FLOAT_SHARE: f32 = 0.45;

/// The palette's empty result: the fact. The footer says what `↵` does.
pub fn palette_empty(th: &Theme) -> El {
    row()
        .w_full()
        .min_h(size::ITEM)
        .px(space::X3)
        .center_y()
        .child(line(th, th.word("Nothing matches."), text::UI).color(th.ink2))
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
/// `READ`, large actions bottom right.
pub fn dialog(th: &Theme, title: &str, body: &str, actions: Vec<El>) -> El {
    let panel = glass::sheet(
        th,
        col()
            .key("dialog")
            .role("dialog")
            .label(title.to_string())
            .w(size::DIALOG)
            .padding(space::X6)
            .gap(space::X3)
            .child(para(th, title, text::TITLE).color(th.ink))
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

/// A toast: `Float` glass, 360 pt, bottom right of main. One line, an optional second, one quiet
/// action. A pixel mark tells its kind.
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
