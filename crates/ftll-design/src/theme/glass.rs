//! The materials: three kinds of glass, one solid surface and one recess. These functions are the
//! only way to get one.
//!
//! - `Pane` and `Card` sit over the still field. Blurring a smooth field returns the same field,
//!   so they are tint, rim and shadow only, and `Card` is opaque because it scrolls with content.
//! - `Bar` and `Float` sit over content that moves, so they blur it.

use rune::{El, ElementInfo, SystemMaterial, Transition};

use super::elevation::{self, Lift};
use super::{Theme, blur, motion, radius};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Material {
    /// Sidebar, right panel, the onboarding card.
    Pane,
    /// Decisions, machine tiles, board cards, the plan. Solid, not glass.
    Card,
    /// Top bar, composer, approval dock, toasts.
    Bar,
    /// Palette, menus, pickers, dialogs.
    Float,
}

impl Material {
    pub fn sigma(self) -> f32 {
        match self {
            Material::Pane | Material::Card => 0.0,
            Material::Bar => blur::BAR,
            Material::Float => blur::FLOAT,
        }
    }

    pub fn lift(self) -> Lift {
        match self {
            Material::Card => Lift::One,
            Material::Pane | Material::Bar => Lift::Two,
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
    /// The bar, composer and approval dock: they stay.
    Bar,
    /// A toast: the bar's glass, coming and going.
    Toast,
    /// Palette, menus, pickers, dialogs: they come and go.
    Float,
    /// A float drawn solid, without blur: a submenu beside its parent's glass.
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

    fn material(self) -> Material {
        match self {
            Surface::Pane => Material::Pane,
            Surface::Card => Material::Card,
            Surface::Bar | Surface::Toast => Material::Bar,
            Surface::Float | Surface::SolidFloat => Material::Float,
        }
    }
}

/// Fill, rim light, shadow stack, continuous corners at `r` from [`radius`].
pub fn glass(th: &Theme, e: El, m: Material, r: f32) -> El {
    let s = match m {
        Material::Pane => Surface::Pane,
        Material::Card => Surface::Card,
        Material::Bar => Surface::Bar,
        Material::Float => Surface::Float,
    };
    surface(th, e, s, r)
}

fn surface(th: &Theme, e: El, s: Surface, r: f32) -> El {
    let th = if s == Surface::SolidFloat {
        th.solid(true)
    } else {
        *th
    };
    let m = s.material();
    let e = e
        .trace_name(s.name())
        .radius(r)
        .continuous_corners()
        .border_gradient(1.0, th.edge_hi, th.edge_lo);
    let e = match m {
        Material::Pane => e.fill(th.pane),
        Material::Card => e.fill(th.card),
        Material::Bar => e.fill(th.bar),
        Material::Float => e.fill(th.float),
    };
    let e = if th.blur && m.sigma() > 0.0 {
        e.backdrop_blur(m.sigma())
    } else {
        e
    };
    elevation::lift(&th, e, m.lift())
}

pub fn pane(th: &Theme, e: El) -> El {
    glass(th, e, Material::Pane, radius::PANE)
}

/// The sidebar's pane when the window is translucent: the desktop shows through a native
/// material, with the pane's tint, rim and shadow drawn over it by Rune.
pub fn vibrant_pane(th: &Theme, e: El) -> El {
    pane(th, e).system_material(SystemMaterial::Sidebar)
}

pub fn card(th: &Theme, e: El) -> El {
    glass(th, e, Material::Card, radius::CARD)
}

/// A board card: a `Card` at the board's 11 pt.
pub fn small_card(th: &Theme, e: El) -> El {
    glass(th, e, Material::Card, radius::BOARD_CARD)
}

pub fn bar(th: &Theme, e: El) -> El {
    glass(th, e, Material::Bar, radius::CARD)
}

/// The composer, the approval dock.
pub fn dock(th: &Theme, e: El) -> El {
    glass(th, e, Material::Bar, radius::PANE)
}

pub fn toast(th: &Theme, e: El) -> El {
    surface(th, e, Surface::Toast, radius::CARD)
}

/// The palette, dialogs.
pub fn float(th: &Theme, e: El) -> El {
    glass(th, e, Material::Float, radius::FLOAT)
}

/// Menus and pickers.
pub fn menu(th: &Theme, e: El) -> El {
    glass(th, e, Material::Float, radius::CARD)
}

/// A menu opened from a menu: the `Float` look, solid and unblurred, because one transient
/// surface blurs at a time.
pub fn submenu(th: &Theme, e: El) -> El {
    surface(th, e, Surface::SolidFloat, radius::CARD)
}

/// The theme for a transient surface by its [`Admission`]: solid unless it holds the blur, so
/// one transient surface blurs at a time (DESIGN.md section 7.2 rule 2).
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

/// A recess inside a surface: code, fields, tracks, tab troughs. Darker than its glass, no rim.
pub fn well(th: &Theme, e: El, r: f32) -> El {
    e.radius(r).continuous_corners().fill(th.well)
}

/// The rim recoloured on all four sides: this surface is waiting on the commander.
pub fn waiting(th: &Theme, e: El) -> El {
    e.border_gradient(1.0, th.signal.alpha(0.55), th.signal.alpha(0.12))
}

/// A selected row or thumb: the rim at half strength, fading out at the bottom.
pub fn lit(th: &Theme, e: El) -> El {
    e.fill(th.select)
        .border_gradient(1.0, th.edge_hi.alpha(th.edge_hi.a * 0.55), th.edge_lo.alpha(0.0))
}

/// A quiet raised control (a `Plain` button, a key cap): the select fill and a softer rim.
pub fn raised(th: &Theme, e: El) -> El {
    e.fill(th.select)
        .border_gradient(1.0, th.edge_hi.alpha(th.edge_hi.a * 0.6), th.edge_lo)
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
        g.motion(motion::FLOAT_IN)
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
    });
    rune::el()
        .key(format!("{key}-layer"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .children(scrim)
        .child(place(rune::col().key(format!("{key}-place")).children(glass)))
}
