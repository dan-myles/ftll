//! The palette over the window: `ftll-design`'s palette glass (the float surface, a hairline
//! under the query, the block caret), its rows under section labels, each with its pixel mark
//! and, for an action, the keys it has now.

use crate::i18n::Translate;
use rune::{El, GrowthSpec, Tx, col};

use super::{Pick, Section};
use crate::app::State;
use crate::theme::glass::{self, Admission, BlurSlot};
use crate::theme::parts::{self, Keys};
use crate::theme::{Theme, size};

/// The glass's key, as the blur slot knows it.
pub const PALETTE_GLASS: &str = "palette";

impl State {
    fn admit_palette(&mut self) {
        BlurSlot::admit(self, PALETTE_GLASS, |s: &mut State| {
            (&mut s.appearance.blur, &mut s.palette.admission)
        });
    }
}

fn row(s: &State, th: &Theme, at: usize, i: u32) -> El {
    let version = s.palette.rows_version;
    let item = &s.palette.items[i as usize];
    let keys = match item.pick {
        Pick::Action(index) => s
            .keys
            .keymap
            .chords(index)
            .next()
            .map(|c| parts::key_cap_label(th, &c.label())),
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
    let query = s.palette.query.text.trim_start();
    let query = query.strip_prefix('>').unwrap_or(query);
    let matched = match item.pick {
        // Thread extras (U4): the words the commander's index matched.
        Pick::Message(n) => crate::search::palette_marks(s, n),
        _ => super::index::highlights(&item.label, query),
    };
    parts::palette_item_with(
        th,
        at == s.palette.cursor,
        item.status,
        &item.label,
        &item.kind,
        keys,
        &matched,
    )
    .key(key)
    .on_press_tx(move |s: &mut State, tx: &mut Tx| {
        // A late press must not run a different result at the old position.
        if s.palette.rows_version == version {
            s.palette_run(Some(at), tx);
        }
    })
}

/// Keep each heading with its first result so row indices match the keyboard cursor.
fn heading(s: &State, at: usize) -> Option<Section> {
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
                parts::palette_item(th, true, None, &label, th.tr("Draft"), Some(Keys::Return))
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
            size::ITEM,
            |s: &State, at| row_key(s, at).into(),
            move |s: &State, at| {
                let Some(&(_, i)) = s.palette.shown.get(at) else {
                    return col();
                };
                col()
                    .w_full()
                    .children(
                        heading(s, at).map(|section| parts::list_group(&theme, theme.tr(section.title()))),
                    )
                    .child(row(s, &theme, at, i))
            },
        )
        .virtual_rows_version(p.rows_version)
        .virtual_row_heights(|s: &State, at| {
            size::ITEM + if heading(s, at).is_some() { size::ROW } else { 0.0 }
        })
        .virtual_row_heights_version(p.rows_version)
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
    let th_glass = glass::admitted(th, admission);
    let panel = p.open.then(|| {
        let th = &th_glass;
        let count = p.shown.len();
        let input = parts::palette_field(th, &p.query)
            .on_edit(|s: &mut State| &mut s.palette.query)
            .on_input_key(super::on_input_key);
        let input =
            crate::search::palette_input(th, input, &p.query, |s| s.palette.query = Default::default());
        let hints: &[(Keys, &str)] = if count == 0 {
            &[(Keys::Text("esc"), th.tr("Close"))]
        } else {
            &[
                (Keys::Return, th.tr("Open")),
                (Keys::Text("↑ ↓"), th.tr("Choose")),
            ]
        };
        parts::palette_with(th, input, vec![results(s, th)], count, window, hints).on_mount(
            move |s: &mut State, tx: &mut Tx| {
                s.admit_palette();
                if s.palette.admission == admission {
                    tx.live_only();
                }
            },
        )
    });
    if panel.is_none() && !leaving {
        return rune::el().key("palette-closed");
    }
    parts::palette_layer(&th_glass, panel, window, |s: &mut State, _: &mut Tx| {
        s.close_palette()
    })
}
