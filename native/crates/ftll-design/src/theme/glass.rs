//! The materials: flat regions, opaque cards, one recess, and one glass. These functions are the
//! only way to get one.
//!
//! - `Pane` and `Bar` are the window's own plane: `base`, separated by one hairline side. No
//!   radius, no shadow, no blur.
//! - `Card` is opaque `raised` with a hairline: decisions, tables, the composer, the approval.
//! - One transient `Float` at a time softens the page at σ 12.
//! - While reading older messages, two small controls can sample the scroll output at σ 5.

use rune::{El, ElementInfo, SystemMaterial, Transition};

use super::elevation::{self, Lift};
use super::{Theme, blur, motion, radius, tint};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Material {
    /// Sidebar, right panel, bars: the window's own plane.
    Pane,
    /// Decisions, tables, board cards, the composer, the approval. Opaque.
    Card,
    /// Palette, menus, pickers, dialogs, toasts.
    Float,
}

impl Material {
    pub fn sigma(self) -> f32 {
        match self {
            Material::Pane | Material::Card => 0.0,
            Material::Float => blur::FLOAT,
        }
    }

    pub fn lift(self) -> Lift {
        match self {
            Material::Card => Lift::One,
            Material::Pane => Lift::Two,
            Material::Float => Lift::Three,
        }
    }
}

/// What a surface is and how long it stays, as the audit reads it back from a rendered frame
/// (each surface carries its name as its `trace_name`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    Pane,
    Card,
    /// The bar: flat, persistent, never blurred.
    Bar,
    /// A toast: float glass, coming and going.
    Toast,
    /// Palette, menus, pickers, dialogs: they come and go.
    Float,
    /// A sheet or submenu drawn solid, without blur.
    SolidFloat,
}

impl Surface {
    const ALL: [Surface; 6] = [
        Surface::Pane,
        Surface::Card,
        Surface::Bar,
        Surface::Toast,
        Surface::Float,
        Surface::SolidFloat,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Surface::Pane => "glass.pane",
            Surface::Card => "glass.card",
            Surface::Bar => "glass.bar",
            Surface::Toast => "glass.toast",
            Surface::Float => "glass.float",
            Surface::SolidFloat => "glass.float.solid",
        }
    }

    pub fn of(e: &ElementInfo) -> Option<Surface> {
        let name = e.trace_name?;
        Surface::ALL.into_iter().find(|s| s.name() == name)
    }

    pub fn material(self) -> Material {
        match self {
            Surface::Pane | Surface::Bar => Material::Pane,
            Surface::Card => Material::Card,
            Surface::Toast | Surface::Float | Surface::SolidFloat => Material::Float,
        }
    }
}

/// Which sides of a region carry its hairline, in Rune's `border_sides` order: `[top, right,
/// bottom, left]`.
pub type Sides = [f32; 4];
pub const HORIZONTAL: Sides = [1.0, 0.0, 1.0, 0.0];
pub const TOP: Sides = [1.0, 0.0, 0.0, 0.0];
pub const RIGHT: Sides = [0.0, 1.0, 0.0, 0.0];
pub const BOTTOM: Sides = [0.0, 0.0, 1.0, 0.0];
pub const LEFT: Sides = [0.0, 0.0, 0.0, 1.0];

/// A region of the window's plane: `base`, and a hairline on `sides`. No radius, no shadow.
pub fn pane(th: &Theme, e: El, sides: Sides) -> El {
    e.trace_name(Surface::Pane.name())
        .fill(th.base)
        .border_sides(sides, th.line)
}

/// The sidebar's region when the window is translucent: the desktop shows through a native
/// material, with the hairline drawn over it by Rune.
pub fn vibrant_pane(th: &Theme, e: El) -> El {
    e.trace_name(Surface::Pane.name())
        .border_sides(RIGHT, th.line)
        .system_material(SystemMaterial::Sidebar)
}

/// A card at `r`: opaque `raised`, one hairline, no shadow.
pub fn card_at(th: &Theme, e: El, r: f32) -> El {
    e.trace_name(Surface::Card.name())
        .radius(r)
        .fill(th.raised)
        .border(1.0, th.line)
}

/// Decisions, tables, the plan, the composer.
pub fn card(th: &Theme, e: El) -> El {
    card_at(th, e, radius::CARD)
}

/// A board card.
pub fn small_card(th: &Theme, e: El) -> El {
    card_at(th, e, radius::BOARD)
}

/// A view's bar: `base` with a hairline below.
pub fn bar(th: &Theme, e: El) -> El {
    e.trace_name(Surface::Bar.name())
        .fill(th.base)
        .border_sides(BOTTOM, th.line)
}

/// Only the leading line of the composer overlaps the transcript. Growing
/// the draft or stacking attachments never grows the GPU sample.
pub const OVERLAP: f32 = super::space::X12 + super::space::X2;

pub const SCROLL_GLASS: &str = "glass.scroll";

/// Behind a side panel floating over the conversation: the ground, nearly opaque, so the words it
/// covers read as background rather than half hidden.
pub fn side_scrim(th: &Theme) -> rune::Color {
    th.base.alpha(0.82)
}

pub fn scroll_tint(th: &Theme) -> rune::Color {
    th.raised.alpha(if th.dark { 0.42 } else { 0.46 })
}

/// The two controls that glass can cover while reading older messages.
/// Each asks Rune for its own padded GPU region.
pub fn reading_glass(th: &Theme, e: El, radius: f32) -> El {
    e.trace_name(SCROLL_GLASS)
        .radius(radius)
        .backdrop_blur(blur::SCROLL)
        .fill(scroll_tint(th))
        .child(
            rune::el()
                .role("presentation")
                .pin(Some(radius), Some(0.5), Some(radius), None)
                .h(0.5)
                .fill(rune::Color::WHITE.alpha(if th.dark { 0.45 } else { 0.98 })),
        )
}

pub fn floating_composer(th: &Theme, e: El) -> El {
    let r = radius::COMPOSER;
    // Swap both layers in one frame. A fading layer would keep sampling an
    // image after the field had already switched to a solid backing.
    let top = reading_glass(th, rune::el().key("composer-frost"), r)
        .transition(Transition::none())
        .instant_entrances()
        .pin(Some(0.), Some(0.), Some(0.), None)
        .corners([r, r, radius::PIXEL, radius::PIXEL])
        .h(OVERLAP);
    let rest = rune::el()
        .transition(Transition::none())
        .instant_entrances()
        .pin(Some(0.), Some(OVERLAP), Some(0.), Some(0.))
        .corners([radius::PIXEL, radius::PIXEL, r, r])
        .fill(th.raised);
    elevation::lift(
        th,
        e.radius(r)
            .border(1., super::brand::palette(th).input)
            .child(top)
            .child(rest),
        Lift::Pane,
    )
}

/// The composer in the dock: a card.
pub fn dock(th: &Theme, e: El) -> El {
    card(th, e)
}

/// The approval in the dock: a card at `FLOAT` radius. Nothing passes beneath it, so it never
/// blurs.
pub fn approval(th: &Theme, e: El) -> El {
    card_at(th, e, radius::FLOAT)
}

fn floating(th: &Theme, e: El, s: Surface, r: f32) -> El {
    let th = if s == Surface::SolidFloat || !th.blur {
        th.solid(true)
    } else {
        *th
    };
    let e = e
        .trace_name(s.name())
        .radius(r)
        .fill(th.float)
        .border(1.0, th.line_strong);
    let e = if th.blur {
        e.backdrop_blur(blur::FLOAT).child(
            rune::el()
                .role("presentation")
                .pin(Some(r), Some(0.5), Some(r), None)
                .h(0.5)
                .fill(rune::Color::WHITE.alpha(if th.dark { 0.27 } else { 0.95 })),
        )
    } else {
        e
    };
    elevation::lift(&th, e, Lift::Three)
}

/// A toast: float glass at `CARD` radius. It comes and goes, so it takes the window's transient
/// blur like a menu.
pub fn toast(th: &Theme, e: El) -> El {
    floating(th, e, Surface::Toast, radius::CARD)
}

/// The command palette.
pub fn float(th: &Theme, e: El) -> El {
    floating(th, e, Surface::Float, radius::FLOAT)
}

/// A modal sheet. The panel softens the page below it, and fields keep their opaque wells.
pub fn sheet(th: &Theme, e: El) -> El {
    floating(th, e, Surface::Float, radius::FLOAT)
}

/// Paper's modal sheets have a wider corner than the small floating controls.
pub fn dialog(th: &Theme, e: El) -> El {
    floating(th, e, Surface::Float, super::brand::RADIUS_SHEET)
}

/// Menus and pickers.
pub fn menu(th: &Theme, e: El) -> El {
    floating(th, e, Surface::Float, radius::CARD)
}

/// A menu opened from a menu: the `Float` look, solid and unblurred, because one transient
/// surface blurs at a time.
pub fn submenu(th: &Theme, e: El) -> El {
    floating(th, e, Surface::SolidFloat, radius::CARD)
}

/// The theme for a transient surface by its [`Admission`]: solid unless it holds the blur, so
/// one transient surface blurs at a time.
pub fn admitted(th: &Theme, admission: Admission) -> Theme {
    th.solid(admission != Admission::Blur)
}

/// What a transient surface draws with for its life, decided as its glass mounts. `Pending`
/// draws solid, like `Solid`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Admission {
    #[default]
    Pending,
    Blur,
    Solid,
}

/// A window's one transient blur, held by what Rune actually draws. A surface takes it as its
/// glass mounts if no other surface holds it, and holds it until Rune removes that glass, its
/// exit included. A surface admitted while another holds it draws solid for its whole life.
/// Two admitted in one frame: the first wins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlurSlot {
    /// The holder's glass key.
    holder: Option<&'static str>,
}

impl BlurSlot {
    pub fn holder(&self) -> Option<&'static str> {
        self.holder
    }

    /// Admits the transient surface whose glass is keyed `key`: call it from that glass's
    /// `on_mount`, which runs before the glass is first drawn. `seat` finds this window's slot
    /// and the surface's admission in the state.
    pub fn admit<S>(s: &mut S, key: &'static str, seat: fn(&mut S) -> (&mut BlurSlot, &mut Admission)) {
        let (slot, admission) = seat(s);
        *admission = match slot.holder {
            None => {
                slot.holder = Some(key);
                Admission::Blur
            }
            Some(holder) if holder == key => Admission::Blur,
            Some(_) => Admission::Solid,
        };
    }

    /// Gives the slot to the surface keyed `key` over whatever holds it: for the one surface that
    /// outranks every other transient one (the palette), whose glass admits it as it mounts. The
    /// app draws the others solid while it is open, so nothing frosted sits above its rows.
    pub fn take(&mut self, key: &'static str) {
        self.holder = Some(key);
    }

    /// Frees the slot once Rune no longer draws its holder: call it from the app's `poll`, which
    /// runs at the start of every frame. It asks Rune (`Tx::read_presented`) whether the
    /// holder's glass was in the last frame drawn, leaving or not.
    pub fn poll<S: 'static>(s: &mut S, tx: &mut rune::Tx, slot: fn(&mut S) -> &mut BlurSlot) {
        let Some(holder) = slot(s).holder else { return };
        tx.read_presented(holder, move |s: &mut S, drawn, _| {
            let slot = slot(s);
            if drawn.is_none() && slot.holder == Some(holder) {
                slot.holder = None;
            }
        });
    }
}

/// A recess inside a surface: code, commands, fields. `well` with a hairline.
pub fn well(th: &Theme, e: El, r: f32) -> El {
    e.radius(r).fill(th.well).border(1.0, th.line)
}

/// A surface waiting on you: the amber wash and the amber edge at half strength. Add
/// `parts::ticks` where it is also the focus.
pub fn waiting(th: &Theme, e: El) -> El {
    e.fill(th.signal_wash)
        .border(1.0, th.signal.alpha(tint::WAITING_EDGE))
}

/// A waiting surface whose edge is its card's: the amber edge only, the card keeping its fill.
pub fn waiting_edge(th: &Theme, e: El) -> El {
    e.border(1.0, th.signal.alpha(tint::WAITING_EDGE))
}

/// A selected row or item: the select fill, nothing else.
pub fn lit(th: &Theme, e: El) -> El {
    e.fill(th.select)
}

/// A floating surface over the whole window: a scrim that fades and never blurs, and the glass
/// placed by `place`, entering with `FLOAT_IN` and leaving with `FLOAT_OUT`.
///
/// A blurring surface inside a fading ancestor loses its backdrop (Rune draws that ancestor as
/// one layer), so the transition goes on the glass itself, every wrapper carries
/// `Transition::identity()`, and the layer stays mounted: pass `None` to close it. Removing the
/// whole layer would fade it as a group and strip the blur on the way out.
pub fn float_layer(th: &Theme, key: &str, glass: Option<El>, place: impl FnOnce(El) -> El) -> El {
    let open = glass.is_some();
    let glass = glass.map(|g| {
        // Arriving seats on FLOAT_IN. Once open, the glass re-centring as its content grows or
        // shrinks is layout making room, on GLIDE: a step's words that land at full contrast
        // ride it up without a jump.
        g.motion(motion::GLIDE)
            .transition(motion::float_in(th))
            .transition_motion(motion::FLOAT_IN, motion::FLOAT_OUT)
    });
    let scrim = open.then(|| {
        rune::el()
            .key(format!("{key}-scrim"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(th.scrim)
            .transition(Transition::opacity())
            // Motion (A1): the scrim leaves a little ahead of the glass, so the page under the
            // glass never shows through still dimmed: each pixel moves straight from the glass to
            // the page.
            .transition_motion(motion::FLOAT_IN, motion::EXIT)
    });
    rune::el()
        .key(format!("{key}-layer"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .children(scrim)
        .child(place(rune::col().key(format!("{key}-place")).children(glass)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rune draws `border_sides` as `[top, right, bottom, left]`; each constant names its side.
    #[test]
    fn each_side_is_the_side_it_names() {
        let at = |s: Sides| s.iter().position(|&w| w > 0.0);
        assert_eq!(
            (at(TOP), at(RIGHT), at(BOTTOM), at(LEFT)),
            (Some(0), Some(1), Some(2), Some(3))
        );
    }
}
