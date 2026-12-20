//! The command palette. Only the visible results need text, icons and shortcuts.
use crate::theme::font;
use ftll_design::theme::brand;
use ftll_protocol::SearchField;
use rune::{El, GrowthSpec, Span, Tx, col, row, text_input};

use super::{Item, Pick, Section};
use crate::app::State;
use crate::i18n::Translate;
use crate::search::view as search;
use crate::theme::glass::{self, Admission, BlurSlot};
use crate::theme::{Theme, icon, motion, parts, space, text};

const WIDTH: f32 = 650.;
const GAP: f32 = 7.;
const INSET: f32 = 16.;

/// The glass's key, as the blur slot knows it.
pub const PALETTE_GLASS: &str = "palette";

impl State {
    fn admit_palette(&mut self) {
        BlurSlot::admit(self, PALETTE_GLASS, |s: &mut State| {
            (&mut s.appearance.blur, &mut s.palette.admission)
        });
    }
}

fn glyph(s: &State, pick: &Pick) -> &'static rune::Icon {
    match *pick {
        Pick::Thread(_) => &icon::GIT_BRANCH,
        Pick::Project(_) => &icon::FOLDER,
        Pick::Machine(_) => &icon::SERVER,
        Pick::Swarm(_) => &icon::NETWORK,
        Pick::Action(i) => match crate::keys::registry()[i].id {
            "view.search" => &icon::SEARCH,
            "settings.open" => &icon::SETTINGS,
            crate::keys::actions::KEYBINDINGS => &icon::KEYBOARD,
            "terminal.toggle" => &icon::TERMINAL,
            "thread.new" => &icon::SQUARE_PEN,
            "sidebar.toggle" => &icon::PANEL_LEFT,
            "diff.toggle" => &icon::PANEL_RIGHT,
            "thread.archive" => &icon::ARCHIVE,
            _ => &icon::COMMAND,
        },
        Pick::Message(i) => match s.search_ui.palette_hits.get(i).map(|hit| hit.field) {
            Some(SearchField::PullRequest) => &icon::GIT_PULL_REQUEST,
            Some(SearchField::Branch | SearchField::Title) => &icon::GIT_BRANCH,
            _ => &icon::MESSAGES_SQUARE,
        },
    }
}

fn two_lines(item: &Item) -> bool {
    !matches!(item.pick, Pick::Action(_)) && !item.kind.is_empty()
}

fn row_height(item: &Item, scale: f32) -> f32 {
    20. + 23. * scale + if two_lines(item) { 1. + 20. * scale } else { 0. }
}

/// Thread hits are already mapped to shell positions. Never look up every visible id
/// by walking the whole shell, especially while the user is stepping through results.
fn thread(s: &State, i: usize) -> Option<&ftll_protocol::Thread> {
    let p = &s.palette;
    let offset = i.checked_sub(p.own - p.result_rows.len())?;
    let at = p.threads.get(*p.result_rows.get(offset)?)?.at;
    let thread = s.store.shell.threads.get(at)?;
    matches!(&p.items[i].pick, Pick::Thread(id) if id == &thread.id).then_some(thread)
}

fn words(s: &State, th: &Theme, item: &Item, local: Option<&ftll_protocol::Thread>) -> El {
    let query = s.palette.query.text.trim_start();
    let query = query.strip_prefix('>').unwrap_or(query);
    let matched = match item.pick {
        // Thread extras (U4): the words the commander's index matched.
        Pick::Message(n) => crate::search::palette_marks(s, n),
        _ => super::index::highlights(&item.label, query),
    };
    let palette = brand::palette(th);
    let marks = matched
        .into_iter()
        .map(|r| Span::new(r.start, r.end).weight(text::UI_STRONG.weight))
        .collect::<Vec<_>>();
    let mut words = col().grow(1.).shrink().min_w(0.).gap(1.).child(
        text::clipped(th, &item.label, brand::geist(15., 480., 23.))
            .color(th.ink)
            .w_full()
            .spans(marks),
    );
    if two_lines(item) {
        let mut detail = item.kind.to_string();
        let mut spans = Vec::new();
        if let Some(thread) = local {
            if let Some(state) = s.sidebar.glance(thread).and_then(|g| g.words(th.language)) {
                detail = format!("{state} · {detail}");
            } else if let Some(machine) = thread
                .machine
                .as_ref()
                .and_then(|id| crate::machines::machine(s, id))
            {
                detail = format!("{detail} · {}", machine.machine.display_name());
            }
        } else if let Pick::Message(n) = item.pick
            && let Some(hit) = s.search_ui.palette_hits.get(n)
            && hit.field == SearchField::Message
            && hit.snippet.is_some()
        {
            spans = crate::search::ranges(&detail, &hit.marks)
                .into_iter()
                .map(|r| {
                    Span::new(r.start, r.end)
                        .weight(text::UI_STRONG.weight)
                        .color(th.ink)
                })
                .collect();
        }
        words = words.child(
            text::clipped(th, detail, font::UI)
                .w_full()
                .color(palette.muted_foreground)
                .spans(spans),
        );
    }
    words
}

fn option(s: &State, th: &Theme, at: usize, i: u32) -> El {
    let p = &s.palette;
    let version = p.rows_version;
    let item = &p.items[i as usize];
    let local = thread(s, i as usize);
    let hint = match item.pick {
        Pick::Action(index) => s.keys.keymap.chords(index).next().map(rune::Chord::label),
        Pick::Thread(_) if !p.query.text.is_empty() => {
            local.map(|thread| crate::sidebar::threads::ago(th.language, s.sidebar.now(), thread.updated_at))
        }
        Pick::Message(n) => s
            .search_ui
            .palette_times
            .get(n)
            .copied()
            .flatten()
            .map(|at| crate::sidebar::threads::ago(th.language, s.sidebar.now(), at)),
        _ => None,
    };
    let key = match &item.pick {
        Pick::Thread(id) => format!("palette-thread-{id}"),
        Pick::Project(id) => format!("palette-project-{id}"),
        Pick::Action(index) => format!("palette-action-{}", crate::keys::registry()[*index].id),
        Pick::Machine(id) => format!("palette-machine-{id}"),
        Pick::Swarm(id) => format!("palette-swarm-{id}"),
        // Thread extras (U4)
        Pick::Message(n) => format!("palette-message-{n}"),
    };
    let selected = at == p.cursor;
    let palette = brand::palette(th);
    let item_row = row()
        .role("option")
        .label(item.label.clone())
        .a11y_selected(selected)
        .hit()
        .w_full()
        .h(row_height(item, th.text_scale))
        .px(12.)
        .gap(12.)
        .center_y()
        .radius(brand::RADIUS_CARD)
        .child(rune::icon(glyph(s, &item.pick), icon::QUERY).color(if selected {
            th.ink
        } else {
            palette.muted_foreground
        }))
        .child(words(s, th, item, local))
        .children(item.status.map(|status| parts::mark(th, status)))
        .children(hint.map(|keys| text::line(th, keys, search::KEY).color(palette.muted_foreground)));
    let item_row = if selected {
        item_row.fill(palette.input)
    } else {
        motion::hover(item_row, th.hover)
    };
    item_row.key(key).on_press_tx(move |s: &mut State, tx: &mut Tx| {
        // A late press must not run a different result at the old position.
        if s.palette.rows_version == version {
            s.palette_run(Some(at), tx);
        }
    })
}

/// Keep each heading with its first result so row indices match the keyboard cursor.
fn heading(s: &State, at: usize) -> Option<Section> {
    if s.palette.query.text.trim_start().starts_with('>') {
        return None;
    }
    let (section, _) = *s.palette.shown.get(at)?;
    (at == 0 || s.palette.shown[at - 1].0 != section).then_some(section)
}

fn row_key(s: &State, at: usize) -> String {
    let Some(&(_, i)) = s.palette.shown.get(at) else {
        return String::new();
    };
    format!("palette-row-{}", s.palette.items[i as usize].pick.key())
}

/// An empty query includes every thread waiting on the user. Build only the visible options
/// and a margin, even when that list holds thousands.
fn results(s: &State, th: &Theme) -> El {
    let p = &s.palette;
    if p.shown.is_empty() {
        if p.query.text.trim_start().starts_with('>') {
            return col()
                .key("palette-no-command")
                .w_full()
                .gap(GAP)
                .px(14.)
                .py(32.)
                .child(text::line(th, th.tr("No matching command"), search::QUERY).color(th.ink))
                .child(
                    text::para(
                        th,
                        th.tr("Clear the search to see recent threads and commands."),
                        search::TITLE,
                    )
                    .color(th.ink3),
                );
        }
        let status = if s.search_ui.palette_pending.is_some() {
            Some(("palette-searching", th.tr("Searching…")))
        } else if s.search_ui.palette_result == crate::search::Lookup::Failed {
            Some(("palette-search-failed", th.tr("Couldn’t search messages.")))
        } else {
            None
        };
        if let Some((key, label)) = status {
            return crate::search::palette_note(th, label).key(key);
        }
        if let Some(query) = s.palette_draft() {
            let label = localized!(th, "New thread: {query}", "Nuevo hilo: {query}");
            let version = p.rows_version;
            return col().w_full().child(parts::palette_empty(th)).child(
                parts::palette_item(th, true, None, &label, th.tr("Draft"), Some(parts::Keys::Return))
                    .key("palette-new-draft")
                    .a11y_selected(true)
                    .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                        if s.palette.rows_version == version && s.palette_draft().is_some() {
                            s.palette_run(None, tx);
                        }
                    }),
            );
        }
        return parts::palette_empty(th);
    }
    let theme = *th;
    col()
        .key("palette-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            p.shown.len(),
            64. + GAP,
            |s: &State, at| row_key(s, at).into(),
            move |s: &State, at| {
                let Some(&(_, i)) = s.palette.shown.get(at) else {
                    return col();
                };
                col()
                    .w_full()
                    .gap(GAP)
                    .pb(GAP)
                    .children(
                        heading(s, at).map(|section| search::heading(&theme, theme.tr(section.title()))),
                    )
                    .child(option(s, &theme, at, i))
            },
        )
        .virtual_rows_version(p.rows_version)
        .virtual_row_heights(move |s: &State, at| {
            let Some(&(_, i)) = s.palette.shown.get(at) else {
                return 0.;
            };
            let height = row_height(&s.palette.items[i as usize], theme.text_scale) + GAP;
            height
                + if heading(s, at).is_some() {
                    18. + 18. * theme.text_scale + GAP
                } else {
                    0.
                }
        })
        .virtual_row_heights_version(p.rows_version ^ (u64::from(th.text_scale.to_bits()) << 32))
        .virtual_overscan(0.5, 0.25)
        .reveal_selected(true)
        .virtual_selected_row(Some(&row_key(s, p.cursor)))
}

/// The palette's layer: always mounted, so its glass leaves whole; the panel while open.
pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let p = &s.palette;
    let holder = s.appearance.blur.holder();
    let leaving = holder == Some(PALETTE_GLASS);
    // A mount that changes the glass makes Rune commit the whole window again.
    // Draw the expected material up front, then check it in mount order in case
    // another surface took the slot in this frame.
    let admission = match p.admission {
        Admission::Pending if leaving || holder.is_none() => Admission::Blur,
        Admission::Pending => Admission::Solid,
        decided => decided,
    };
    let mut th_glass = glass::admitted(th, admission);
    if th.dark {
        th_glass.scrim = th.scrim.alpha(crate::theme::tint::PALETTE_SCRIM);
    }
    let top = 151_f32.min(window.1 * (151. / 900.));
    let panel = p.open.then(|| {
        let th = &th_glass;
        let input = text_input(&p.query, th.text(search::QUERY))
            .key("palette-query")
            .label(th.tr("Search"))
            .single_line()
            .color(th.ink)
            .placeholder(th.tr("Search threads or run a command"), th.ink3)
            .caret(th.ink, th.select)
            .on_edit(|s: &mut State| &mut s.palette.query)
            .on_input_key(super::on_input_key);
        let clear = crate::search::clear_button(th, "palette-query", &p.query, |s| {
            s.palette.query = Default::default()
        });
        let input = search::field(th, input, clear, Some("Esc"));
        let action = p
            .shown
            .get(p.cursor)
            .is_some_and(|&(_, i)| matches!(p.items[i as usize].pick, Pick::Action(_)));
        let footer = row()
            .w_full()
            .px(10.)
            .pt(12.)
            .border_sides(glass::TOP, th.line)
            .child(text::line(th, th.tr("↑ ↓ Navigate"), search::KEY).color(th.ink3))
            .child(rune::el().grow(1.))
            .child(
                text::line(
                    th,
                    if action {
                        th.tr("↵ Run")
                    } else {
                        th.tr("↵ Open")
                    },
                    search::KEY,
                )
                .color(th.ink3),
            );
        let width = WIDTH.min(window.0 - 2. * space::X4).max(1.);
        let tallest = (window.1 - top - space::X6).min(parts::MAX_FLOAT_SHARE * window.0 * window.1 / width);
        glass::float(
            th,
            col()
                .key("palette")
                .role("dialog")
                .label(th.tr("Command palette"))
                .w_full()
                .max_w(WIDTH)
                .max_h(tallest)
                .padding(INSET)
                .gap(GAP)
                .child(input)
                .child(
                    col()
                        .key("palette-results")
                        .w_full()
                        .shrink()
                        .min_h(0.)
                        .scroll(rune::ScrollSpec { stick_bottom: false })
                        .child(results(s, th)),
                )
                .child(footer.mt(2.)),
        )
        .radius(brand::RADIUS_CARD)
        .on_mount(move |s: &mut State, tx: &mut Tx| {
            s.admit_palette();
            if s.palette.admission == admission {
                tx.live_only();
            }
        })
    });
    if panel.is_none() && !leaving {
        return rune::el().key("palette-closed");
    }
    let panel = panel.map(|p| p.modal_tx(true, |s: &mut State, _: &mut Tx| s.close_palette()));
    glass::float_layer(&th_glass, PALETTE_GLASS, panel, |place| {
        place
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .px(space::X4)
            .items_center()
            .pt(top)
    })
}
