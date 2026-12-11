//! The palette over the window: `ftll-design`'s palette glass (the float surface, a hairline
//! under the query, the block caret), its rows under section labels, each with its pixel mark
//! and, for an action, the keys it has now.

use rune::{El, Tx};

use super::{Pick, Section};
use crate::app::State;
use crate::theme::Theme;
use crate::theme::glass::{self, BlurSlot};
use crate::theme::parts::{self, Keys};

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
    .on_press_tx(move |s: &mut State, tx: &mut Tx| s.palette_run(Some(at), tx))
}

/// The palette's layer: always mounted, so its glass leaves whole; the panel while open.
pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let p = &s.palette;
    let leaving = s.appearance.blur.holder() == Some(PALETTE_GLASS);
    let th_glass = glass::admitted(th, p.admission);
    let panel = p.open.then(|| {
        let th = &th_glass;
        let mut items = Vec::with_capacity(p.shown.len() + 6);
        let mut heading: Option<Section> = None;
        for (at, &(section, i)) in p.shown.iter().enumerate() {
            if heading != Some(section) {
                heading = Some(section);
                items.push(parts::list_group(th, section.title()));
            }
            items.push(row(s, th, at, i));
        }
        let count = p.shown.len();
        if count == 0 {
            items.push(parts::palette_empty(th));
        }
        let input = parts::palette_field(th, &p.query)
            .on_edit(|s: &mut State| &mut s.palette.query)
            .on_input_key(super::on_input_key);
        let hints: &[(Keys, &str)] = if count == 0 {
            &[(Keys::Text("esc"), "Close")]
        } else {
            &[(Keys::Return, "Open"), (Keys::Text("↑ ↓"), "Choose")]
        };
        parts::palette_with(th, input, items, count, window, hints)
            .on_mount(|s: &mut State, _: &mut Tx| s.admit_palette())
    });
    if panel.is_none() && !leaving {
        return rune::el().key("palette-closed");
    }
    parts::palette_layer(&th_glass, panel, window, |s: &mut State, _: &mut Tx| {
        s.close_palette()
    })
}
