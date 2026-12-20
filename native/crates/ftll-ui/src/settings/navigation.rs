//! All settings opens the four groups. Each page keeps its neighbours in reach.
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::font;
use crate::theme::{Theme, glass, icon, motion, parts, radius, text};
use ftll_design::theme::brand;
use ftll_protocol::settings::Page;
use rune::{El, TextEdit, col, el, row, text_input};

const GROUPS: [&[Page]; 4] = [
    &[
        Page::General,
        Page::Chat,
        Page::Threads,
        Page::Notifications,
        Page::Keybindings,
        Page::Appearance,
    ],
    &[
        Page::Accounts,
        Page::Secrets,
        Page::Usage,
        Page::Providers,
        Page::Tools,
    ],
    &[Page::SourceControl, Page::Diffs, Page::Worktrees, Page::Swarms],
    &[
        Page::ThisMac,
        Page::Machines,
        Page::WorkerTools,
        Page::Updates,
        Page::Backups,
        Page::Diagnostics,
    ],
];

fn all(th: &Theme) -> String {
    localized!(th, "All settings", "Todos los ajustes")
}

pub(super) fn bar(s: &State, th: &Theme) -> El {
    let current = s.settings.page;
    let pages = GROUPS
        .into_iter()
        .find(|group| group.contains(&current))
        .expect("settings page has a group");
    let menu = col()
        .gap(4.)
        .children((0..3).map(|_| el().size(14., 1.).fill(th.ink2)));
    let directory = row()
        .key("settings-all")
        .role("button")
        .label(all(th))
        .focusable(true)
        .hit()
        .center_y()
        .gap(9.)
        .pr(19.)
        .min_h(30.)
        .border_sides(glass::RIGHT, th.line)
        .child(menu)
        .child(text::line(th, all(th), brand::geist(14., 400., 21.)).color(th.ink))
        .on_press(|s: &mut State| {
            s.keys.recording = None;
            s.settings.directory = Some(TextEdit::default());
        });
    let tabs = row()
        .role("tablist")
        .label(th.tr("Settings sections"))
        .h_full()
        .gap(22.)
        .center_y()
        .children(pages.iter().copied().map(|page| {
            let on = current == page;
            let title = th.tr(page.title());
            let tab = row()
                .key(format!("settings-nav-{}", page.slug()))
                .role("tab")
                .label(title)
                .checked(on)
                .focusable(true)
                .hit()
                .h_full()
                .center_y()
                .child(
                    text::line(th, title, brand::geist(14., if on { 550. } else { 420. }, 21.))
                        .color(if on { th.ink } else { th.ink2 }),
                )
                .on_press(move |s: &mut State| s.settings_page(page));
            if on {
                tab.border_sides([0., 0., 2., 0.], th.ink)
            } else {
                motion::hover(tab, th.hover)
            }
        }));
    row()
        .key("settings-nav")
        .role("navigation")
        .label(th.tr("Settings sections"))
        .w_full()
        .h(54.)
        .gap(22.)
        .center_y()
        .border_sides(glass::BOTTOM, th.line)
        .child(motion::hover(directory, th.hover))
        .child(
            col()
                .key(format!("settings-tabs-{}", pages[0].slug()))
                .grow(1.)
                .shrink()
                .w(0.)
                .h_full()
                .scroll_x()
                .child(tabs),
        )
        .child(
            parts::icon_button(th, &icon::SEARCH, th.tr("Search settings"))
                .key("settings-find")
                .on_press_tx(|s: &mut State, tx: &mut rune::Tx| {
                    s.keys.recording = None;
                    s.settings.query.get_or_insert_default();
                    tx.focus("settings-search", false);
                }),
        )
}

fn field(th: &Theme, edit: &TextEdit, directory: bool) -> El {
    let key = if directory {
        "settings-filter"
    } else {
        "settings-search"
    };
    let input = text_input(edit, th.text(brand::geist(15., 400., 23.)))
        .key(key)
        .label(th.tr("Search settings"))
        .placeholder(localized!(th, "Find a setting", "Buscar un ajuste"), th.ink2)
        .color(th.ink)
        .grow(1.)
        .min_w(0.)
        .single_line()
        .autofocus();
    let input = if directory {
        input.on_edit_opt(|s: &mut State| s.settings.directory.as_mut())
    } else {
        input.on_edit_opt(|s: &mut State| s.settings.query.as_mut())
    };
    glass::well(th, row(), brand::RADIUS_FIELD)
        .w_full()
        .h(46.)
        .px(14.)
        .gap(12.)
        .center_y()
        .child(rune::icon(&icon::SEARCH, icon::QUERY).color(th.ink2))
        .child(input)
        .children(
            (!directory)
                .then(|| {
                    crate::search::clear_button(th, key, edit, |s| {
                        s.settings.query = Some(TextEdit::default())
                    })
                })
                .flatten(),
        )
        .child(text::line(th, "Esc", font::META).color(th.ink2))
}

pub(super) fn search(th: &Theme, edit: &TextEdit) -> El {
    field(th, edit, false)
}

pub(super) fn directory(s: &State, th: &Theme, edit: &TextEdit, available: (f32, f32)) -> El {
    let names = [
        localized!(th, "App", "Aplicación"),
        localized!(th, "Agents", "Agentes"),
        localized!(th, "Projects", "Proyectos"),
        localized!(th, "Fleet", "Flota"),
    ];
    let width = (available.0 - 64.).clamp(200., 867.);
    let columns = if width < 640. { 2. } else { 4. };
    let groups = GROUPS.into_iter().zip(names).map(|(pages, name)| {
        col()
            .w((width + 12.) / columns - 12.)
            .gap(3.)
            .child(
                text::line(th, name, brand::geist(12., 540., 18.))
                    .color(th.ink2)
                    .mt(12.)
                    .mb(6.)
                    .ml(10.),
            )
            .children(pages.iter().copied().map(|page| {
                let title = th.tr(page.title());
                let on = page == s.settings.page;
                let button = row()
                    .key(format!("settings-go-{}", page.slug()))
                    .role("button")
                    .label(title)
                    .w_full()
                    .min_h(36.)
                    .px(10.)
                    .py(7.)
                    .center_y()
                    .focusable(true)
                    .hit()
                    .radius(radius::EXCERPT)
                    .child(
                        text::para(th, title, brand::geist(14., 400., 22.))
                            .color(th.ink)
                            .shrink(),
                    )
                    .on_press(move |s: &mut State| s.settings_page(page));
                if on {
                    button.fill(th.select)
                } else {
                    motion::hover(button, th.hover)
                }
            }))
    });
    col()
        .key("settings-directory")
        .role("dialog")
        .label(all(th))
        .gap(16.)
        .w(width)
        .child(field(th, edit, true))
        .child(
            col()
                .max_h((available.1 - 110.).max(80.))
                .scroll(rune::ScrollSpec { stick_bottom: false })
                .child(row().w_full().gap(12.).wrap().items_start().children(groups)),
        )
}
