//! Approval and question cards. Pending, a card offers its answers with their shortcuts; answered
//! or expired, it shrinks to what happened.

use crate::i18n::Translate;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{
    ApprovalDecision, ApprovalId, ApprovalKind, ItemStatus, Question, TurnItem, TurnItemBody,
};
use rune::{El, TextEdit, col, row, text_input};

use super::{Draft, inbox, keys};
use crate::app::State;
use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Status, Theme, glass, icon, motion, parts, radius, size, space, text};

/// A web request that may change something, as the satellite names it.
const WEB_SEND: &str = "webfetch_send";

/// Keep a common frame while a new question and its actions take over.
pub(super) fn frame(key: String, s: &State, th: &Theme, answers_keys: bool, body: El, actions: El) -> El {
    if answers_keys && crate::queue::view::showing(s) {
        return col()
            .key("inbox-frame")
            .w_full()
            .motion(motion::SNAP)
            .gap(size::NEW_THREAD_GAP)
            .child(
                col()
                    .key("inbox-content")
                    .w_full()
                    .motion(motion::SNAP)
                    // A different heading can move this whole frame during the swap.
                    .child(motion::screen(body.w_full().key(key.clone()))),
            )
            .child(
                row()
                    .key("inbox-answers")
                    .w_full()
                    .motion(motion::SNAP)
                    .child(motion::screen(actions.key(format!("actions-{key}")))),
            );
    }
    motion::rise(
        body.key(key)
            .w_full()
            .gap(18.)
            .child(actions.border_sides(glass::TOP, palette(th).border).pt(18.)),
    )
    .transition_motion(motion::SETTLE, rune::Anim::INSTANT)
    .motion_intent(rune::MotionIntent::CUT)
}

fn waiting_frame(th: &Theme, panel: El, answers_keys: bool) -> El {
    let card = glass::approval(
        th,
        panel
            .w_full()
            .px(space::X4 + 2.0)
            .pt(space::X3 + 2.0)
            .pb(space::X4),
    );
    if answers_keys {
        parts::ticks(card, th.signal, "approval")
    } else {
        card
    }
}

/// The card's head: the waiting mark and "Waiting on you" in amber, and who asked when a
/// subagent did.
fn head(th: &Theme, subagent: Option<&str>) -> El {
    row()
        .w_full()
        .h(size::TOOL_LINE - space::X1)
        .gap(space::X2)
        .center_y()
        .child(parts::mark(th, Status::Waiting))
        .child(text::line(th, th.tr("Waiting on you"), text::UI).color(th.signal))
        .child(row().grow(1.0))
        .children(subagent.map(|name| {
            row()
                .gap(space::X1 + 2.0)
                .center_y()
                .child(icon::small(&icon::BOT, th.ink3))
                .child(
                    text::line(th, localized!(th, "from {name}", "de {name}"), text::FIGURE).color(th.ink3),
                )
        }))
}

/// Tool requests in the Inbox share the waiting frame and heading with a question.
pub(crate) fn waiting_request(th: &Theme, key: String) -> El {
    let body = col().key(key).gap(space::X3).child(head(th, None));
    motion::rise(waiting_frame(th, body, true))
}

/// What it asks, in the transcript's own voice: `READ_STRONG`, never a title.
fn ask(th: &Theme, words: String) -> El {
    text::para(th, words, text::READ_STRONG).color(th.ink)
}

/// An answered or expired card: one transcript line, as a tool's. Its mark, what happened, and
/// on what in mono.
fn settled(
    th: &Theme,
    key: String,
    outcome_key: String,
    ok: bool,
    outcome: String,
    detail: (String, bool),
    at: Option<i64>,
) -> El {
    let (detail, mono) = detail;
    let p = palette(th);
    let lead = if ok {
        icon::small(&icon::CHECK, p.live)
    } else {
        parts::glyph(parts::Glyph::Close, p.muted_foreground)
    };
    motion::words(th, row().key(format!("{key}.settled")))
        .w_full()
        .min_h(47.)
        .gap(10.)
        .center_y()
        .border_sides(glass::TOP, p.border)
        .child(lead)
        .child(
            text::line(th, outcome, brand::geist(14., 400., 21.))
                .key(outcome_key)
                .color(p.foreground),
        )
        .child(
            text::clipped(th, detail, if mono { brand::CODE } else { text::NEW_THREAD_META })
                .color(p.muted_foreground)
                .shrink()
                .grow(1.)
                .w(0.),
        )
        .children(at.map(|time| {
            text::line(
                th,
                crate::chief::view::date(time, "%-I:%M %p"),
                text::NEW_THREAD_TIME,
            )
            .color(p.muted_foreground)
        }))
}

/// A pill button. With `keys` (it is what they answer), they show inside it, and a marker keyed
/// `<key>-hint` says so to tests.
fn button(
    th: &Theme,
    key: String,
    label: &str,
    keys: Option<Keys>,
    tone: Tone,
    on: impl Fn(&mut State) + 'static,
) -> El {
    let control = parts::Button::new(label).tone(tone);
    match keys {
        Some(keys) => row().key(format!("{key}-hint")).child(
            control
                .keys(keys)
                .build_paper(th)
                .min_h(33.)
                .key(key)
                .on_press(on),
        ),
        None => control.build_paper(th).min_h(33.).key(key).on_press(on),
    }
}

/// Keep the reason on the control itself for both hover and assistive technology.
pub(crate) fn offline_button(th: &Theme, key: String, label: &str, tone: Tone) -> El {
    let reason = localized!(
        th,
        "Approvals can't be answered while offline.",
        "No puedes responder a las solicitudes de aprobación sin conexión."
    );
    parts::Button::new(label)
        .tone(tone)
        .look(parts::Look::Disabled)
        .build(th)
        .key(key)
        .label(format!("{label}. {reason}"))
        .help(reason)
}

/// The lines of a unified diff worth reading: without OpenCode's `Index:` banners.
fn diff_lines(diff: &str) -> Vec<&str> {
    diff.lines()
        .filter(|line| !line.starts_with("Index: ") && !line.starts_with("====") && !line.starts_with('\\'))
        .collect()
}

/// Every file an edit touches: what the request names and every file its diff changes.
fn edited_files(resources: &[String], diff: Option<&str>) -> Vec<String> {
    let mut files: Vec<String> = resources.to_vec();
    for line in diff.map(diff_lines).unwrap_or_default() {
        if let Some(path) = line.strip_prefix("+++ ").or_else(|| line.strip_prefix("--- "))
            && path != "/dev/null"
            && !files.iter().any(|f| f == path)
        {
            files.push(path.to_owned());
        }
    }
    files
}

/// Each file retains its heading. The line number belongs to the old
/// file on a deletion and the new file on additions and context lines.
fn diff_view(th: &Theme, id: &ApprovalId, diff: &str, expanded: bool) -> El {
    let p = palette(th);
    let toggled = id.clone();
    let title = if expanded {
        th.tr("Show less")
    } else {
        th.tr("Show patch")
    };
    let mut view = col().w_full().gap(8.).child(
        row().child(
            theme::button(th, &format!("diff-more-{id}"), title, Tone::Secondary)
                .expanded(expanded)
                .on_press(move |s: &mut State| s.toggle_diff(&toggled)),
        ),
    );
    if !expanded {
        return view;
    }
    use crate::thread::diff::file_header;
    use rune_kit::diff::{FileStatus, LineKind, parse};

    let files = parse(diff);
    // A malformed hunk must never hide part of the proposed edit.
    let drawn = files
        .iter()
        .flat_map(|f| &f.hunks)
        .map(|h| h.lines.len())
        .sum::<usize>();
    let supplied = diff
        .lines()
        .filter(|line| {
            (line.starts_with(['+', '-', ' ']) || line.is_empty())
                && !line.starts_with("+++ ")
                && !line.starts_with("--- ")
        })
        .count();
    if files.is_empty() || drawn != supplied || files.iter().any(|file| file.hunks.is_empty()) {
        return view.child(
            text::para(th, diff, brand::CODE)
                .selectable(true)
                .color(p.foreground),
        );
    }
    let mut patch = col().key(format!("diff-{id}")).w_full().gap(space::X3);
    for (index, file) in files.iter().enumerate() {
        let status = match file.status {
            FileStatus::Added => Some(localized!(th, "New file", "Archivo nuevo")),
            FileStatus::Deleted => Some(localized!(th, "Deleted file", "Archivo eliminado")),
            FileStatus::Renamed => Some(localized!(th, "Renamed", "Renombrado")),
            FileStatus::Copied => Some(localized!(th, "Copied", "Copiado")),
            FileStatus::Modified => None,
        };
        let mut section = col()
            .key(format!("patch-file-{id}-{index}"))
            .w_full()
            .radius(radius::CHOICE)
            .clip_rounded(radius::CHOICE)
            .border(1., p.border)
            .fill(p.well)
            .child(
                file_header(
                    th,
                    file.path().to_owned(),
                    status.as_deref(),
                    file.additions() as u32,
                    file.deletions() as u32,
                )
                .pr(14.)
                .key(format!("patch-header-{id}-{index}")),
            );
        for (h, hunk) in file.hunks.iter().enumerate() {
            if h > 0 {
                section = section.child(row().w_full().h(space::X2).border_sides(glass::TOP, p.border));
            }
            for (n, line) in hunk.lines.iter().enumerate() {
                let mut row = row()
                    .key(format!("diff-{id}-{index}-{h}-{n}"))
                    .w_full()
                    .px(10.)
                    .py(1.)
                    .gap(16.);
                let (sign, color) = match line.kind {
                    LineKind::Added => {
                        row = row.fill(th.add_bg);
                        ("+", p.live)
                    }
                    LineKind::Removed => {
                        row = row.fill(th.del_bg);
                        ("−", p.destructive)
                    }
                    LineKind::Context => (" ", p.foreground),
                };
                let number = line.new.or(line.old).unwrap_or_default();
                section = section.child(
                    row.child(
                        text::line(th, number.to_string(), text::NEW_THREAD_TIME)
                            .w(30.)
                            .color(p.muted_foreground),
                    )
                    .child(
                        text::para(th, format!("{sign}{}", line.text), brand::CODE.lh(23.))
                            .grow(1.)
                            .shrink()
                            .w(0.)
                            .color(color)
                            .selectable(true),
                    ),
                );
            }
        }
        patch = patch.child(section);
    }
    view = view.child(patch);
    view
}

/// "Always allow" names what it allows and where it lasts: FTLL adds it to this thread's rules.
pub(super) fn always_label(
    language: crate::theme::Language,
    action: &str,
    kind: ApprovalKind,
    always: &[String],
) -> String {
    if always.iter().all(|pattern| pattern == "*") {
        let what = match kind {
            ApprovalKind::Command => language.tr("commands").to_owned(),
            ApprovalKind::FileEdit => language.tr("edits").to_owned(),
            ApprovalKind::Other => localized!(language, "{action} requests", "solicitudes de {action}"),
        };
        localized!(
            language,
            "Always allow {what} in this thread",
            "Permitir siempre {what} en este hilo"
        )
    } else {
        localized!(
            language,
            "Always allow {} in this thread",
            "Permitir siempre {} en este hilo",
            always.join(", ")
        )
    }
}

/// What became of a request, and whether it went ahead.
fn outcome(status: ItemStatus, decision: Option<ApprovalDecision>) -> (&'static str, bool) {
    match (status, decision) {
        (_, Some(ApprovalDecision::Once)) => ("Allowed once", true),
        (_, Some(ApprovalDecision::Always)) => ("Always allowed here", true),
        (_, Some(ApprovalDecision::Reject)) => ("Denied", false),
        (ItemStatus::Failed, None) => ("Expired, the agent stopped waiting", false),
        _ => ("Closed", false),
    }
}

pub fn approval(item: &TurnItem, s: &State, th: &Theme) -> El {
    let TurnItemBody::ApprovalRequest {
        approval,
        action,
        resources,
        decision,
        kind,
        always,
        diff,
        reason,
        subagent,
    } = &item.body
    else {
        unreachable!("only approval requests come here")
    };
    let pending = item.status == ItemStatus::Running;
    let files = match kind {
        ApprovalKind::FileEdit => edited_files(resources, diff.as_deref()),
        _ => Vec::new(),
    };
    let target = match kind {
        ApprovalKind::Command => resources.join("\n"),
        ApprovalKind::FileEdit => files.join("\n"),
        ApprovalKind::Other => resources.join("\n"),
    };
    if !pending {
        let (said, ok) = outcome(item.status, *decision);
        let said = th.tr(said);
        let detail = match (kind, files.as_slice()) {
            (ApprovalKind::FileEdit, [one]) => one.clone(),
            (ApprovalKind::FileEdit, [first, rest @ ..]) => {
                localized!(th, "{first} and {} more", "{first} y {} más", rest.len())
            }
            _ => resources.first().cloned().unwrap_or_else(|| action.clone()),
        };
        return settled(
            th,
            format!("approval-{approval}"),
            format!("outcome-{approval}"),
            ok,
            said.to_owned(),
            (detail, true),
            item.ended_at,
        );
    }
    if let Some(key) = s.queue_request(approval) {
        let diff = diff
            .as_deref()
            .map(|diff| diff_view(th, approval, diff, s.approvals.expanded.contains(approval)));
        return inbox::approval(s, th, item, key, diff);
    }
    let p = palette(th);
    let machine = s
        .store
        .threads
        .get(&item.thread)
        .map(|view| &view.thread)
        .or_else(|| s.store.shell.thread(&item.thread))
        .and_then(|t| t.machine.as_ref())
        .map(|id| crate::machines::name_of(s, id));
    let ask_words = match kind {
        ApprovalKind::Command if resources.len() > 1 => th.tr("Run these commands?").to_owned(),
        ApprovalKind::Command => localized!(th, "Allow this command?", "¿Permitir este comando?"),
        ApprovalKind::FileEdit => match files.as_slice() {
            [file] => localized!(th, "Change {file}?", "¿Cambiar {file}?"),
            _ => localized!(
                th,
                "Edit these {} files?",
                "¿Editar estos {} archivos?",
                files.len()
            ),
        },
        ApprovalKind::Other if action == WEB_SEND => th.tr("Send this web request?").to_owned(),
        ApprovalKind::Other => localized!(th, "Use {action}?", "¿Usar {action}?"),
    };
    let answers_keys = s.pending().next().is_some_and(|oldest| oldest.id == item.id);
    let mut card = col().w_full().gap(14.).child(
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(icon::icon(&icon::SHIELD, p.copper))
            .child(
                text::para(th, ask_words, brand::geist(15., 550., 24.))
                    .color(p.foreground)
                    .shrink(),
            )
            .child(row().grow(1.))
            .children(subagent.as_ref().map(|name| {
                text::clipped(th, name, brand::CODE)
                    .color(p.muted_foreground)
                    .shrink()
            }))
            .children(machine.map(|name| {
                text::clipped(th, name, brand::geist(12., 400., 22.))
                    .color(p.muted_foreground)
                    .shrink()
            })),
    );
    if !target.is_empty() {
        let words = text::para(th, target, brand::CODE)
            .key(format!("target-{approval}"))
            .color(p.foreground)
            .selectable(true);
        if *kind == ApprovalKind::FileEdit {
            let mut files = row()
                .w_full()
                .center_y()
                .gap(13.)
                .min_h(70.)
                .border_sides(glass::TOP, p.border)
                .child(words.shrink().grow(1.).w(0.));
            if let Some(patch) = diff {
                let lines = diff_lines(patch);
                let count = |sign: &str, header: &str| {
                    lines
                        .iter()
                        .filter(|l| l.starts_with(sign) && !l.starts_with(header))
                        .count() as u32
                };
                files = files.child(crate::thread::diff::counts(
                    th,
                    count("+", "+++ "),
                    count("-", "--- "),
                ));
            }
            card = card.child(files);
        } else {
            card = card.child(
                row()
                    .w_full()
                    .center_y()
                    .px(13.)
                    .py(10.)
                    .gap(12.)
                    .radius(radius::CHOICE)
                    .fill(th.base)
                    .children((*kind == ApprovalKind::Command).then(|| icon::icon(&icon::TERMINAL, th.ink3)))
                    .child(words.wrap_anywhere().shrink()),
            );
        }
    }
    card = card.children(
        reason
            .as_ref()
            .map(|why| text::para(th, why, brand::BODY).color(p.muted_foreground)),
    );
    card = card.children(
        diff.as_deref()
            .map(|patch| diff_view(th, approval, patch, s.approvals.expanded.contains(approval))),
    );
    let remembered = s.approvals.remember.as_deref() == Some(item);
    // Remembering is a selection. The primary button still confirms the
    // exact request, including its scope, before sending an Always decision.
    let mut rule = None;
    let mut scope_choice = None;
    if !always.is_empty() {
        let scope = always_label(th.language, action, *kind, always);
        let id = approval.clone();
        let key = format!("always-{id}");
        let label = th.tr("Always in this thread");
        rule = Some(
            text::para(th, &scope, brand::geist(12., 400., 20.))
                .color(th.ink2)
                .wrap_anywhere()
                .min_w(190.)
                .shrink(),
        );
        scope_choice = Some(if s.can_approve() {
            let choice = row()
                .key(key)
                .role("checkbox")
                .label(scope.clone())
                .checked(remembered)
                .hit()
                .focusable(true)
                .center_y()
                .gap(7.)
                .px(10.)
                .h(33.)
                .radius(brand::RADIUS_CARD)
                .border(1., if remembered { p.copper } else { p.input })
                .child(choice_mark(th, true, remembered))
                .child(text::line(th, label, brand::geist(13., 500., 21.)).color(p.foreground))
                .children(answers_keys.then(|| parts::key_cap(th, keys::ALWAYS)))
                .help(localized!(
                    th,
                    "{}. * and ? match any text, quotes included.",
                    "{}. * y ? coinciden con cualquier texto, incluidas las comillas.",
                    scope
                ))
                .on_press(move |s: &mut State| s.toggle_scope(&id));
            motion::hover(choice, th.hover)
        } else {
            offline_button(th, key, label, Tone::Quiet)
        });
    }
    let choose = |name: &str, label: &str, shortcut, tone, decision| {
        let key = format!("{name}-{approval}");
        if !s.can_approve() {
            return offline_button(th, key, label, tone);
        }
        let id = approval.clone();
        let thread = item.thread.clone();
        let item_id = item.id.clone();
        let mut appearance = *th;
        appearance.action = p.copper;
        appearance.on_action = th.base;
        button(
            &appearance,
            key,
            label,
            answers_keys.then_some(shortcut),
            tone,
            move |s| {
                if s.selected.as_ref() != Some(&thread) || crate::queue::view::showing(s) {
                    return;
                }
                let valid = s.pending().any(|it| {
                    it.id == item_id
                        && it.body.request() == Some(&id)
                        && (decision != ApprovalDecision::Always
                            || s.approvals.remember.as_deref() == Some(it))
                });
                if valid {
                    s.respond_approval(id.clone(), decision)
                }
            },
        )
    };
    let (label, decision) = if remembered {
        (th.tr("Always in this thread"), ApprovalDecision::Always)
    } else {
        (th.tr("Allow once"), ApprovalDecision::Once)
    };
    let deny = choose(
        "decline",
        th.tr("Deny"),
        keys::DENY,
        Tone::Quiet,
        ApprovalDecision::Reject,
    );
    let allow = choose("approve", label, keys::ONCE, Tone::Primary, decision);
    let actions = row()
        .w_full()
        .gap(8.)
        .flex_wrap()
        .justify_end()
        .center_y()
        .children(rule.map(|line| line.grow(1.)))
        .child(deny)
        .children(scope_choice)
        .child(allow);
    let body =
        ftll_design::theme::code::approval(th, card.key(format!("approval-{approval}")).child(actions));
    motion::rise(body)
        .transition_motion(motion::SETTLE, rune::Anim::INSTANT)
        .motion_intent(rune::MotionIntent::CUT)
}

/// A radio or a checkbox, drawn: a 16 pt ring with a dot, or a rounded square with a check.
pub(crate) fn choice_mark(th: &Theme, multiple: bool, picked: bool) -> El {
    let side = icon::SIZE;
    let edge = if picked { th.ink } else { th.ink3 };
    if multiple {
        let mark = rune::el()
            .size(side, side)
            .radius(radius::CHECKBOX)
            .center()
            .border(1.0, if picked { edge } else { palette(th).input });
        if picked {
            mark.fill(th.ink)
                .child(rune::icon(&icon::CHECK, icon::KEY).color(th.base))
        } else {
            mark
        }
    } else {
        const DOT: f32 = 8.0;
        rune::el()
            .size(side, side)
            .radius(radius::pill(side))
            .center()
            .border(1.0, edge)
            .children(picked.then(|| rune::el().size(DOT, DOT).radius(radius::pill(DOT)).fill(th.ink)))
    }
}

/// The Inbox already prints the title and waiting mark above a synthetic choice.
fn summarized_in_inbox(s: &State, id: &ApprovalId) -> bool {
    s.queue_request(id)
        .as_deref()
        .and_then(|key| crate::queue::entry(s, key))
        .is_some_and(|e| e.item.is_none())
}

fn pending_question(
    th: &Theme,
    s: &State,
    id: &ApprovalId,
    index: usize,
    question: &Question,
    draft: Option<&Draft>,
    highlight: Option<usize>,
) -> El {
    let asks = question.question != question.header;
    let summarized = summarized_in_inbox(s, id);
    let mut block = col()
        .key(format!("question-{id}-{index}"))
        .w_full()
        .gap(5.)
        .mt(if index > 0 { space::X2 } else { 0.0 })
        // The header names the question quietly; the question itself is what reads.
        .children((!summarized).then(|| {
            row()
                .gap(space::X2)
                .center_y()
                .child(if asks {
                    text::caption(th, question.header.clone())
                } else {
                    text::line(th, question.header.clone(), text::READ_STRONG).color(th.ink)
                })
                .children(question.multiple.then(|| text::caption(th, th.tr("pick any"))))
        }))
        .children(asks.then(|| ask(th, question.question.clone()).pb(space::X1)));
    for (at, option) in question.options.iter().enumerate() {
        let picked = draft.is_some_and(|d| d.is_picked(question, &option.value));
        let (request, owned) = (id.clone(), question.clone());
        let value = option.value.clone();
        block = block.child(
            inbox::choice(
                th,
                format!("option-{id}-{index}-{at}"),
                picked,
                question.multiple,
                &option.label,
                option.description.as_deref(),
                highlight == Some(at),
            )
            .on_press(move |s: &mut State| s.pick(&request, &owned, &value)),
        );
    }
    if question.custom {
        let empty = TextEdit::default();
        let typed = draft.and_then(|d| d.typed.get(&question.key)).unwrap_or(&empty);
        let (request, prompt, submit_request) = (id.clone(), question.clone(), id.clone());
        block = block.child(
            text_input(typed, th.text(brand::geist(14., 400., 22.)))
                // Spellcheck (U6)
                .spellcheck(crate::settings::spellcheck(s))
                .key(format!("typed-{id}-{index}"))
                .label(localized!(
                    th,
                    "Your answer to {}",
                    "Tu respuesta a {}",
                    question.header
                ))
                .placeholder(
                    if question.options.is_empty() {
                        th.tr("Type your answer")
                    } else {
                        th.tr("Or type your own")
                    },
                    th.ink3,
                )
                .color(th.ink)
                .w_full()
                .mt(space::X1)
                .min_h(if question.options.is_empty() || !typed.text.is_empty() {
                    100.
                } else {
                    size::FIELD
                })
                .px(14.)
                .py(11.)
                .radius(radius::CHOICE)
                .fill(palette(th).well)
                .border(1., palette(th).input)
                .on_edit(move |s: &mut State| s.typed_answer(&request, &prompt))
                .on_submit(move |s: &mut State, _| s.submit_answers(submit_request.clone())),
        );
        // Queue-only notices take text. Only a thread request can receive files.
        if summarized {
            return block;
        }
        let (request, prompt) = (id.clone(), question.clone());
        block = block
            .child(super::files::strip(th, s, id, index, question))
            .on_drop_files(move |s: &mut State, paths, _| s.attach_to_answer(&request, &prompt, paths));
    }
    block
}

pub fn question(item: &TurnItem, s: &State, th: &Theme) -> El {
    let TurnItemBody::UserInputRequest {
        request,
        title,
        questions,
        answers,
        subagent,
    } = &item.body
    else {
        unreachable!("only questions come here")
    };
    if item.status != ItemStatus::Running {
        let (said, ok, detail) = match (item.status, answers) {
            (_, Some(answers)) => {
                let given: Vec<String> = questions
                    .iter()
                    .map(|q| {
                        let v = answers.get(&q.key).map(|v| v.join(", ")).unwrap_or_default();
                        format!(
                            "{}: {}",
                            q.header,
                            if v.is_empty() {
                                th.tr("no answer").to_owned()
                            } else {
                                v
                            }
                        )
                    })
                    .collect();
                (th.tr("Answered"), true, given.join(" · "))
            }
            (ItemStatus::Failed, None) => (th.tr("Expired, the agent stopped waiting"), false, title.clone()),
            _ => (th.tr("Dismissed"), false, title.clone()),
        };
        return settled(
            th,
            format!("questions-{request}"),
            format!("outcome-{request}"),
            ok,
            said.to_owned(),
            (detail, false),
            item.ended_at,
        );
    }
    // Shortcuts answer the oldest waiting request, so only its card shows them.
    let target = s.pending().next().is_some_and(|oldest| oldest.id == item.id);
    let summarized = summarized_in_inbox(s, request);
    let mut card = col()
        .gap(space::X3)
        .children((!summarized).then(|| head(th, subagent.as_deref())));
    let draft = s.approvals.drafts.get(request);
    if questions.is_empty() {
        card = card.child(
            text::para(
                th,
                th.tr(
                    "The agent asked for something FTLL can't show yet. Dismiss it to let the agent go on.",
                ),
                text::UI,
            )
            .color(th.ink2),
        );
    }
    let highlight = s.highlighted(request).filter(|_| target);
    for (index, question) in questions.iter().enumerate() {
        card = card.child(pending_question(
            th,
            s,
            request,
            index,
            question,
            draft.filter(|d| d.matches(question)),
            highlight.filter(|(q, _)| *q == index).map(|(_, o)| o),
        ));
    }
    let (submit, dismiss) = (request.clone(), request.clone());
    let queued = s.queue_request(request).is_some();
    let mut actions = if queued {
        inbox::actions(th, &localized!(th, "Later", "Más tarde"))
    } else {
        row()
            .w_full()
            .min_h(32.)
            .gap(space::X2)
            .center_y()
            .child(row().grow(1.))
    };
    actions = actions.child(button(
        th,
        format!("dismiss-{request}"),
        th.tr("Dismiss"),
        None,
        Tone::Quiet,
        move |s: &mut State| s.dismiss_questions(dismiss.clone()),
    ));
    if !questions.is_empty() {
        let key = format!("submit-{request}");
        // ↵ submits when no option is highlighted.
        let keys = (target && highlight.is_none()).then_some(keys::ONCE);
        let on = move |s: &mut State| s.submit_answers(submit.clone());
        let label = localized!(th, "Send answer", "Enviar respuesta");
        let button = if !s.can_submit(request) {
            parts::Button::new(label)
                .tone(Tone::Primary)
                .look(parts::Look::Disabled)
                .build(th)
                .key(key.clone())
        } else {
            match keys {
                Some(keys) => theme::button_keys(th, &key, &label, Tone::Primary, keys),
                None => theme::button(th, &key, &label, Tone::Primary),
            }
            .on_press(on)
        };
        actions = actions.child(match keys {
            Some(_) => row().key(format!("{key}-hint")).child(button),
            None => button,
        });
    }
    frame(format!("questions-{request}"), s, th, target, card, actions)
}
