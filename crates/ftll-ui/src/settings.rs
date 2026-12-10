//! Settings: a sheet the rail's gear opens, holding what can be set today. Texture (how much
//! dither the app draws), the sidebar's backdrop, how threads group, and About FTLL. The settings
//! work will grow it into the full screen the gallery specifies (`screen/settings`); until then
//! it is small on purpose.

use ftll_design::theme::backdrop;
use rune::{El, Tx, col, el, row};

use crate::app::State;
use crate::sidebar::layout::Grouping;
use crate::theme::{self, Texture, Theme, glass, parts, size, space, text};
use crate::widgets;

/// The key of the sheet's glass, as the blur slot knows it.
pub const SETTINGS_GLASS: &str = "settings-glass";

impl State {
    /// Opens the Settings sheet, or closes it.
    pub fn toggle_settings(&mut self) {
        self.sidebar.settings = !self.sidebar.settings;
        self.sidebar.menu = None;
        // Palette, keys and notifications
        self.keys.page = false;
        self.keys.recording = None;
    }

    pub fn close_settings(&mut self) {
        self.sidebar.settings = false;
    }

    fn admit_settings(&mut self) {
        glass::BlurSlot::admit(self, SETTINGS_GLASS, |s: &mut State| {
            let a = &mut s.appearance;
            (&mut a.blur, &mut a.settings)
        });
    }
}

/// One setting: its name and a line on what it does, its control at the right.
fn setting(th: &Theme, name: &str, about: &str, control: El) -> El {
    row()
        .w_full()
        .py(space::X3)
        .gap(space::X4)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(space::X1)
                .child(text::line(th, name, text::UI_STRONG).color(th.ink))
                .child(text::para(th, about, text::UI).color(th.ink3)),
        )
        .child(control)
}

/// The backdrops Settings offers, in order, by their names.
fn backdrops() -> Vec<(&'static str, Option<backdrop::Backdrop>)> {
    use backdrop::{Backdrop, Picture};
    let mut all = vec![
        ("Theme default", Some(Backdrop::Default)),
        ("Space", Some(Backdrop::Rise)),
    ];
    all.extend(Picture::ALL.map(|p| (p.title(), Some(Backdrop::Photo(p)))));
    all.push(("None", None));
    all
}

/// The backdrop choices as a list of radio rows, the chosen one checked.
fn backdrop_choices(s: &State, th: &Theme) -> El {
    let current = s.appearance.look.backdrop;
    col()
        .key("settings-backdrops")
        .role("radiogroup")
        .label("Sidebar backdrop")
        .w_full()
        .pb(space::X2)
        .children(backdrops().into_iter().enumerate().map(|(i, (name, b))| {
            let on = current == b;
            theme::motion::hover(
                row()
                    .key(format!("settings-backdrop-{i}"))
                    .role("radio")
                    .label(name)
                    .checked(on)
                    .focusable(true)
                    .hit()
                    .w_full()
                    .h(size::ROW)
                    .px(space::X2)
                    .gap(space::X2)
                    .center_y()
                    .radius(theme::radius::CONTROL),
                th.hover,
            )
            .child(
                el().size(theme::icon::SIZE, theme::icon::SIZE)
                    .center()
                    .children(on.then(|| theme::icon::small(&theme::icon::CHECK, th.ink))),
            )
            .child(text::line(th, name, text::UI).color(if on { th.ink } else { th.ink2 }))
            .on_press(move |s: &mut State| s.appearance.look.backdrop = b)
        }))
}

/// The sheet over the window while open (and while its glass is still leaving).
pub fn view(s: &State, th: &Theme) -> Option<El> {
    let leaving = s.appearance.blur.holder() == Some(SETTINGS_GLASS);
    if !s.sidebar.settings && !leaving {
        return None;
    }
    let th = glass::admitted(th, s.appearance.settings);
    let th = &th;
    let texture = match s.appearance.texture {
        Texture::Full => 0,
        Texture::Quiet => 1,
        Texture::Off => 2,
    };
    let grouping = match s.sidebar.grouping {
        Grouping::Project => 0,
        Grouping::Time => 1,
    };
    let body = col()
        .w_full()
        .child(setting(
            th,
            "Texture",
            "How much dither FTLL draws. Meters and progress stay, because they measure something.",
            parts::segmented_on(
                th,
                "settings-texture",
                &["Full", "Quiet", "Off"],
                texture,
                |s: &mut State, i| {
                    s.appearance.texture = [Texture::Full, Texture::Quiet, Texture::Off][i];
                },
            ),
        ))
        .child(setting(
            th,
            "Sidebar backdrop",
            "A picture behind the sidebar, printed in colour dots and fading out.",
            el(),
        ))
        .child(backdrop_choices(s, th))
        .child(setting(
            th,
            "Group threads",
            "Under their projects, or by when they last moved.",
            parts::segmented_on(
                th,
                "settings-grouping",
                &["By project", "By time"],
                grouping,
                |s: &mut State, i| {
                    s.sidebar.grouping = [Grouping::Project, Grouping::Time][i];
                },
            ),
        ))
        // Palette, keys and notifications: the keybindings page.
        .child(setting(
            th,
            "Keybindings",
            "Every action's keys. Rebind one, or see where two share keys.",
            parts::Button::new("Edit")
                .tone(parts::Tone::Quiet)
                .build(th)
                .key("settings-keybindings")
                .on_press(|s: &mut State| s.keys.page = true),
        ))
        // Onboarding
        .child(setting(
            th,
            "Setup",
            "The commander, the agent check, your setup, tools, a project and other machines.",
            crate::theme::button(th, "settings-setup-again", "Set up again", parts::Tone::Quiet)
                .on_press(|s: &mut State| s.onboarding_again()),
        ))
        .child(el().w_full().h(1.0).fill(th.line))
        .child(
            row()
                .key("settings-about")
                .role("group")
                .label("About FTLL")
                .w_full()
                .pt(space::X3)
                .gap(space::X3)
                .center_y()
                .child(parts::brand(th).key("about-mark"))
                .child(
                    text::line(th, format!("Version {}", env!("CARGO_PKG_VERSION")), text::FIGURE)
                        .color(th.ink3)
                        .grow(1.0),
                ),
        );
    // Palette, keys and notifications: the keybindings page in place of the list.
    let (title, body) = if s.keys.page {
        ("Keybindings", crate::keys::settings::page(s, th))
    } else {
        ("Settings", body)
    };
    let sheet = s.sidebar.settings.then(|| {
        col()
            .key("settings")
            .role("dialog")
            .label(title)
            .w(size::DIALOG)
            .gap(space::X2)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(text::line(th, title, text::TITLE).color(th.ink).grow(1.0))
                    .children(s.keys.page.then(|| {
                        parts::Button::new("Back")
                            .tone(parts::Tone::Quiet)
                            .build(th)
                            .key("settings-back")
                            .on_press(|s: &mut State| {
                                s.keys.page = false;
                                s.keys.recording = None;
                            })
                    })),
            )
            .child(body)
    });
    Some(widgets::sheet(
        th,
        "settings-layer",
        SETTINGS_GLASS,
        sheet,
        State::close_settings,
        State::admit_settings,
    ))
}

/// Escape closes the sheet.
pub fn on_key(s: &mut State, key: &rune::KeyEvent, _: &mut Tx) -> bool {
    if s.sidebar.settings && key.key == rune::Key::Escape {
        s.close_settings();
        return true;
    }
    false
}
