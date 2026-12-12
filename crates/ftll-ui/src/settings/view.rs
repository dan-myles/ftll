//! The Settings screen: the section list (220 pt, with search at its top) beside the page, in
//! the main column (docs/DESIGN.md §6.7). A page is a title and its cards; a card is rows; a row
//! is a setting's name and what it does, its control on the right and, for a commander setting,
//! where its value comes from with the way back to the level below.

use ftll_protocol::config::Transport;
use ftll_protocol::provider::Provider;
use ftll_protocol::settings::{self, Control, Def, Level, Page, Scope};
use rune::{El, ScrollSpec, col, el, row, text_input};
use serde_json::Value;

use super::accounts::Path;
use super::providers::{self as prov, Step};
use super::tools;
use crate::app::State;
use crate::theme::parts::{Keys, Look, Tone};
use crate::theme::{self, Status, Theme, glass, icon, parts, size, space, text};
use crate::widgets;

/// The key of the sheets' glass, as the blur slot knows it.
pub const SETTINGS_GLASS: &str = "settings-glass";
/// The section list's width.
const NAV: f32 = 220.0;
/// The page's measure.
const MEASURE: f32 = 760.0;
/// The most providers "Add a provider" lists at once.
const ADD_LISTED: usize = 8;
/// The most model suggestions under a model field.
const SUGGESTIONS: usize = 5;

impl State {
    fn admit_settings(&mut self) {
        glass::BlurSlot::admit(self, SETTINGS_GLASS, |s: &mut State| {
            let a = &mut s.appearance;
            (&mut a.blur, &mut a.settings)
        });
    }

    fn close_settings_sheet(&mut self) {
        self.close_sign_in();
        self.close_account_sheet();
        self.settings.tools.form = None;
    }
}

/// The screen's title row in the L frame's top bar.
pub fn bar_title(s: &State, th: &Theme) -> El {
    let page = if !s.settings.query.text.trim().is_empty() {
        "Search".to_owned()
    } else {
        s.settings.page.title().to_owned()
    };
    row()
        .key("settings-title")
        .h_full()
        .px(space::X5)
        .gap(space::X3)
        .center_y()
        .child(text::line(th, "Settings", text::UI_STRONG).color(th.ink))
        .child(text::clipped(th, page, text::UI).color(th.ink3).shrink())
}

/// The screen, filling the main column.
pub fn view(s: &State, th: &Theme) -> El {
    // Motion (A1): each page is its own screen, keyed by it: a new page fades in, the old goes.
    let shown = if s.settings.query.text.trim().is_empty() {
        s.settings.page.slug()
    } else {
        "search"
    };
    let content = theme::motion::screen(col())
        .key(format!("settings-page-{shown}"))
        .grow(1.0)
        .shrink()
        .w(0.0)
        .max_w(MEASURE)
        .gap(space::X8)
        .children(page(s, th));
    col()
        .key("settings")
        .role("main")
        .label("Settings")
        .grow(1.0)
        .shrink()
        .w_full()
        .h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            row()
                .w_full()
                .px(space::X6)
                .pt(space::X8)
                .pb(space::X12)
                .gap(space::X8)
                .items_start()
                .child(nav(s, th))
                .child(content),
        )
}

fn nav(s: &State, th: &Theme) -> El {
    let searching = !s.settings.query.text.trim().is_empty();
    let search = glass::well(th, row(), theme::radius::CONTROL)
        .w_full()
        .min_h(size::CONTROL)
        .px(space::X2)
        .gap(space::X2)
        .center_y()
        .child(icon::small(&icon::SEARCH, th.ink3))
        .child(
            text_input(&s.settings.query, th.text(text::UI))
                .key("settings-search")
                .label("Search settings")
                .placeholder("Search settings", th.ink3)
                .color(th.ink)
                .grow(1.0)
                .shrink()
                .on_edit(|s: &mut State| &mut s.settings.query),
        );
    col()
        .key("settings-nav")
        .role("navigation")
        .label("Settings sections")
        .w(NAV)
        .gap(2.0)
        .pr(space::X4)
        .border_sides(glass::RIGHT, th.line)
        .child(search.mb(space::X3))
        .children(Page::ALL.into_iter().map(|page| {
            // Accounts sits before Providers: what you sign in with, then what it gives you.
            let on = !searching && s.settings.page == page;
            nav_row(th, page, on).on_press(move |s: &mut State| s.settings_page(page))
        }))
}

/// One entry of the section list.
fn nav_row(th: &Theme, page: Page, on: bool) -> El {
    let title = page.title();
    let key = format!("settings-nav-{}", page.slug());
    let glyph = match page {
        Page::General => &icon::SETTINGS,
        Page::Usage => &icon::GAUGE,
        Page::Chat => &icon::MESSAGES_SQUARE,
        Page::Threads => &icon::LIST_TREE,
        Page::Accounts => &icon::GLOBE,
        Page::Providers => &icon::BOT,
        Page::Tools => &icon::WRENCH,
        Page::SourceControl => &icon::GIT_PULL_REQUEST,
        Page::Diffs => &icon::FILE_DIFF,
        Page::Worktrees => &icon::GIT_BRANCH,
        Page::Machines => &icon::SERVER,
        Page::Swarms => &icon::COLUMNS_2,
        Page::Backups => &icon::ARCHIVE,
        Page::Notifications => &icon::INBOX,
        Page::Keybindings => &icon::TERMINAL,
        Page::Appearance => &icon::PANEL_LEFT,
        Page::Diagnostics => &icon::FILE_SEARCH,
    };
    let base = row()
        .key(key)
        .role("tab")
        .label(title)
        .checked(on)
        .focusable(true)
        .hit()
        .w_full()
        .h(size::ROW)
        .px(space::X2)
        .center_y()
        .radius(theme::radius::CONTROL);
    let base = if on {
        base.fill(th.select)
    } else {
        theme::motion::hover(base, th.hover)
    };
    let divider = matches!(
        page,
        Page::Accounts | Page::SourceControl | Page::Machines | Page::Notifications
    );
    base.gap(space::X2)
        .mt(if divider { space::X2 } else { 0.0 })
        .child(icon::small(glyph, if on { th.action } else { th.ink3 }))
        .child(
            text::line(th, title, if on { text::UI_STRONG } else { text::UI }).color(if on {
                th.action
            } else {
                th.ink2
            }),
        )
}

/// The page's title, its line, the last error, and its cards.
fn page(s: &State, th: &Theme) -> Vec<El> {
    let query = s.settings.query.text.trim();
    let (title, about) = if query.is_empty() {
        (s.settings.page.title(), s.settings.page.about().to_owned())
    } else {
        let found = settings::search(query).len();
        (
            "Search",
            match found {
                0 => format!("Nothing matches “{query}”."),
                1 => "1 setting".into(),
                n => format!("{n} settings"),
            },
        )
    };
    let mut out = vec![
        col()
            .w_full()
            .gap(space::X2)
            .child(text::display(th, title).color(th.ink))
            .child(text::para(th, about, text::READ).color(th.ink2)),
    ];
    if let Some(error) = &s.settings.error {
        out.push(failure(th, "settings-error", error));
    }
    if !query.is_empty() {
        out.extend(search_results(s, th, query));
        return out;
    }
    // Accounts are the commander's, for every machine: no place to show them for.
    if s.settings.page == Page::Accounts {
        out.extend(super::accounts_view::page(s, th));
        return out;
    }
    let page = s.settings.page;
    // Outbox and the decision queue: only where a setting can be overridden (Notifications are
    // everywhere-only).
    let commander = settings::on_page(page)
        .any(|def| def.scope == Scope::Commander && (def.levels.machine || def.levels.project))
        || matches!(page, Page::Providers | Page::Tools);
    if commander {
        out.push(context_picker(s, th));
    }
    match page {
        Page::General => out.extend(general(s, th)),
        Page::Providers => out.extend(providers_page(s, th)),
        Page::Tools => out.extend(tools_page(s, th)),
        Page::Machines => out.extend([card(
            th,
            "Machines",
            vec![
                // Dogfood follow-ups (F3): who can reach the commander, changed here.
                col()
                    .key("settings-reach")
                    .w_full()
                    .px(space::X5)
                    .py(space::X4)
                    .gap(space::X3)
                    .child(text::line(th, "Who can reach this commander", text::UI_STRONG).color(th.ink))
                    .child(crate::machines::reach::control(s, th)),
                action_row(
                th,
                "Open Machines",
                "Pair machines, see their load and backend, approve devices and connect to another commander.",
                theme::button(th, "settings-open-machines", "Open Machines", Tone::Secondary).on_press(
                    |s: &mut State| {
                        s.close_settings();
                        s.open_machines();
                    },
                ),
            ),
            ],
        )]
        .into_iter()
        // N3/S5: Tailscale vouching, and whatever else the page's schema holds.
        .chain(schema_cards(s, th, page))),
        // Hub finish (H11): each project's swarm, started, stopped and opened here.
        Page::Swarms => out.extend(crate::hub::settings::page(s, th)),
        // Export, import, backup (P3): the last backup, the schedule, the list.
        Page::Backups => out.extend(super::backups::page(s, th, schema_cards(s, th, page))),
        // Diagnostics (N3/S5): what doctor finds on each machine, and what FTLL sends.
        Page::Diagnostics => out.extend(super::diagnostics::page(s, th, schema_cards(s, th, page))),
        Page::Usage => out.extend(super::usage::page(s, th)),
        // Palette, keys and notifications: their page, as the keys module draws it.
        Page::Keybindings => out.push(crate::keys::settings::page(s, th)),
        // Outbox and the decision queue: keep Pause above the policy and integrations.
        Page::Notifications => {
            let (about, control) = crate::queue::view::dnd_row(s, th);
            out.push(card(
                th,
                "Do not disturb",
                vec![action_row(th, "Pause notifications", &about, control)],
            ));
            out.extend(schema_cards(s, th, page));
        }
        _ => out.extend(schema_cards(s, th, page)),
    }
    out
}

pub(super) fn failure(th: &Theme, key: &str, message: &str) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(parts::mark(th, Status::Failed))
        .child(text::para(th, message, text::UI).color(th.ink).grow(1.0).shrink())
}

/// A section with a rule under its title and between settings.
pub(crate) fn card(th: &Theme, heading: &str, rows: Vec<El>) -> El {
    col()
        .key(format!("card-{heading}"))
        .w_full()
        .child(
            row()
                .w_full()
                .center_y()
                .pb(space::X2)
                .border_sides(glass::BOTTOM, th.line_strong)
                .child(text::line(th, heading, text::READ_STRONG).color(th.ink)),
        )
        .children(rows.into_iter().map(|r| r.border_sides(glass::BOTTOM, th.line)))
}

/// A row: a name and a line on it, `control` at the right.
pub(crate) fn action_row(th: &Theme, name: &str, about: &str, control: El) -> El {
    action_row_with(th, name, about, None, control)
}

fn action_row_with(th: &Theme, name: &str, about: &str, below: Option<El>, control: El) -> El {
    row()
        .w_full()
        .min_h(size::THREAD_TWO + space::X3)
        .px(space::X1)
        .py(space::X3)
        .center_y()
        .flex_wrap()
        .gap(space::X3)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(180.0 * th.text_scale)
                .gap(2.0)
                .child(text::line(th, name, text::UI_STRONG).color(th.ink))
                .child(text::para(th, about, text::UI).color(th.ink3))
                .children(below),
        )
        .child(control)
}

/// A page's schema settings, a card per section.
fn schema_cards(s: &State, th: &Theme, page: Page) -> Vec<El> {
    let mut sections: Vec<&str> = Vec::new();
    for def in settings::on_page(page) {
        if !sections.contains(&def.section) {
            sections.push(def.section);
        }
    }
    sections
        .into_iter()
        .map(|section| {
            card(
                th,
                section,
                settings::on_page(page)
                    .filter(|def| def.section == section)
                    .map(|def| setting_row(s, th, def))
                    .collect(),
            )
        })
        .collect()
}

fn search_results(s: &State, th: &Theme, query: &str) -> Vec<El> {
    let found = settings::search(query);
    let mut cards: Vec<(String, Vec<El>)> = Vec::new();
    for def in found {
        let heading = format!("{} › {}", def.page.title(), def.section);
        match cards.iter_mut().find(|(h, _)| *h == heading) {
            Some((_, rows)) => rows.push(setting_row(s, th, def)),
            None => cards.push((heading, vec![setting_row(s, th, def)])),
        }
    }
    cards
        .into_iter()
        .map(|(heading, rows)| card(th, &heading, rows))
        .collect()
}

// Where values come from

fn place_name(s: &State, level: &Level) -> String {
    match level {
        Level::Global => "everywhere".into(),
        Level::Machine { machine } => crate::machines::name_of(s, machine),
        Level::Project { project } => s
            .store
            .shell
            .projects
            .iter()
            .find(|p| &p.id == project)
            .map_or_else(|| project.to_string(), |p| p.name.clone()),
    }
}

/// Which place commander pages show: everywhere, a machine or a project.
fn context_picker(s: &State, th: &Theme) -> El {
    let pill = |key: String, name: String, level: Level| {
        let on = s.settings.context == level;
        let pill = row()
            .key(key)
            .role("radio")
            .label(name.clone())
            .checked(on)
            .focusable(true)
            .hit()
            .h(size::PILL)
            .px(space::X3)
            .center()
            .radius(theme::radius::pill(size::PILL))
            .border(1.0, if on { th.line_strong } else { th.line });
        let pill = if on {
            pill.fill(th.select)
        } else {
            theme::motion::hover(pill, th.hover)
        };
        pill.child(
            text::line(th, name, if on { text::UI_STRONG } else { text::UI }).color(if on {
                th.ink
            } else {
                th.ink2
            }),
        )
        .on_press(move |s: &mut State| s.settings_context(level.clone()))
    };
    let machines: Vec<El> = crate::machines::fleet(s)
        .map(|fleet| {
            fleet
                .machines
                .iter()
                .map(|m| {
                    pill(
                        format!("context-machine-{}", m.machine.id),
                        m.machine.display_name().to_owned(),
                        Level::Machine {
                            machine: m.machine.id.clone(),
                        },
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let projects: Vec<El> = s
        .store
        .shell
        .projects
        .iter()
        .map(|p| {
            pill(
                format!("context-project-{}", p.id),
                p.name.clone(),
                Level::Project {
                    project: p.id.clone(),
                },
            )
        })
        .collect();
    // In the order values fall back: a project's, then its machine's, then everywhere's.
    let group = |name: &str, pills: Vec<El>| {
        col()
            .gap(space::X1)
            .child(text::label(th, name).color(th.ink3))
            .child(row().flex_wrap().gap(space::X1).children(pills))
    };
    let mut groups = row()
        .key("settings-context")
        .role("radiogroup")
        .label("Showing settings for")
        .w_full()
        .flex_wrap()
        .gap(space::X6)
        .child(group(
            "Showing",
            vec![pill(
                "context-everywhere".into(),
                "Everywhere".into(),
                Level::Global,
            )],
        ));
    if !machines.is_empty() {
        groups = groups.child(group("Or one machine", machines));
    }
    if !projects.is_empty() {
        groups = groups.child(group("Or one project", projects));
    }
    col()
        .w_full()
        .gap(space::X2)
        .child(groups)
        .child(
            text::para(
                th,
                "A project's value wins over its machine's, which wins over everywhere's. Each setting says where its value comes from.",
                text::UI,
            )
            .color(th.ink3),
        )
}

/// Where a commander setting's value comes from, the reset back to the level below, and
/// whether a change waits on the commander.
fn source(s: &State, th: &Theme, def: &'static Def) -> El {
    let level = super::level_for(s, def);
    let line = row().key(format!("source-{}", def.key)).gap(space::X2).center_y();
    if super::saving(s, def.key, &level) {
        return line.child(parts::state(th, Status::Running, "Saving"));
    }
    let Some(resolved) = super::resolved(s, def.key) else {
        return line.child(text::line(th, "Waiting for the commander", text::UI).color(th.ink3));
    };
    let words = match &resolved.from {
        None => "Default".to_owned(),
        Some(from) if *from == level && *from == Level::Global => "Set everywhere".to_owned(),
        Some(from) if *from == level => format!("Set for {}", place_name(s, from)),
        Some(Level::Global) => "From everywhere".to_owned(),
        Some(from) => format!("From {}", place_name(s, from)),
    };
    let set_here = resolved.from.as_ref() == Some(&level);
    let line = if def.key.starts_with("slack.") {
        line
    } else {
        line.child(
            text::line(th, words, text::UI)
                .key(format!("source-text-{}", def.key))
                .color(th.ink3),
        )
    };
    if set_here {
        let to = if level == Level::Global {
            "the default"
        } else {
            "the level below"
        };
        line.child(
            parts::Button::new("Reset")
                .tone(Tone::Quiet)
                .build(th)
                .key(format!("reset-{}", def.key))
                .label(format!("Reset to {to}"))
                .on_press(move |s: &mut State| s.reset_setting(def.key)),
        )
    } else {
        line
    }
}

// Rows from the schema

fn current(s: &State, def: &Def) -> Value {
    match def.scope {
        Scope::Device => super::device(s, def.key),
        Scope::Commander => super::resolved(s, def.key).map_or_else(|| def.default_value(), |r| r.value),
    }
}

fn setting_row(s: &State, th: &Theme, def: &'static Def) -> El {
    let below = match super::waits_on(s, def.key) {
        Some(why) => Some(
            text::line(th, why, text::UI)
                .key(format!("waits-{}", def.key))
                .color(th.ink3),
        ),
        None if def.key.starts_with("slack.")
            && !super::saving(s, def.key, &Level::Global)
            && super::resolved(s, def.key).is_some_and(|r| r.value == def.default_value()) =>
        {
            None
        }
        None => (def.scope == Scope::Commander).then(|| source(s, th, def)),
    };
    let control = control(s, th, def);
    let about = if def.key == "appearance.backdrop" {
        "Lookout changes from day to night with the theme. You can also choose a photo or hide the picture."
    } else {
        def.about
    };
    let r = action_row_with(th, def.title, about, below, control.0).key(format!("setting-{}", def.key));
    match control.1 {
        Some(extra) => col().w_full().child(r).child(extra.px(space::X5).pb(space::X3)),
        None => r,
    }
}

/// A setting's control, and anything it shows under its row (a list of choices).
fn control(s: &State, th: &Theme, def: &'static Def) -> (El, Option<El>) {
    let value = current(s, def);
    let key = def.key;
    match def.control {
        Control::Choice(choices) => {
            let on = choices
                .iter()
                .position(|c| Some(c.value) == value.as_str())
                .unwrap_or(0);
            let labels: Vec<&str> = choices.iter().map(|c| c.label).collect();
            (
                parts::segmented_with(
                    th,
                    &format!("choice-{key}"),
                    &labels,
                    on,
                    move |s: &mut State, i| {
                        s.set_setting(key, Some(Value::from(choices[i].value)));
                    },
                ),
                None,
            )
        }
        Control::Toggle if super::waits_on(s, key).is_some() => (
            parts::switch(th, &format!("toggle-{key}"), false)
                .label(def.title)
                .checked(false)
                .opacity(0.4)
                .disabled(true),
            None,
        ),
        Control::Toggle => {
            let on = value.as_bool().unwrap_or(false);
            (
                parts::switch(th, &format!("toggle-{key}"), on)
                    .label(def.title)
                    .checked(on)
                    .on_press(move |s: &mut State| s.set_setting(key, Some(Value::from(!on)))),
                None,
            )
        }
        Control::Number { min, max, unit } => {
            let n = value.as_i64().unwrap_or(min);
            let step = |delta: i64, label: &str, glyph: &str| {
                let to = (n + delta).clamp(min, max);
                parts::Button::new(glyph)
                    .tone(Tone::Secondary)
                    .look(if to == n { Look::Disabled } else { Look::Rest })
                    .build(th)
                    .key(format!("{label}-{key}"))
                    .label(format!("{label} {}", def.title))
                    .on_press(move |s: &mut State| {
                        if to != n {
                            s.set_setting(key, Some(Value::from(to)));
                        }
                    })
            };
            (
                row()
                    .gap(space::X2)
                    .center_y()
                    .child(step(-1, "less", "−"))
                    .child(
                        text::line(th, format!("{n} {unit}"), text::FIGURE)
                            .key(format!("value-{key}"))
                            .color(th.ink),
                    )
                    .child(step(1, "more", "+")),
                None,
            )
        }
        Control::Text { placeholder } => {
            super::slack::control(s, th, key, field(s, th, def, placeholder, &value))
        }
        Control::Secret => (field(s, th, def, "SECRET_NAME", &value), None),
        Control::Model => (
            field(s, th, def, "provider/model", &value),
            suggestions(s, th, def),
        ),
        Control::Providers => {
            let off = prov::disabled(s);
            let words = if off.is_empty() {
                "None".to_owned()
            } else {
                off.join(", ")
            };
            (text::line(th, words, text::UI).color(th.ink2), None)
        }
        // The models themselves are listed under the row.
        Control::Prices => (
            theme::button(th, "usage-show", "Open usage", Tone::Secondary)
                .on_press(|s: &mut State| s.settings_page(Page::Usage)),
            None,
        ),
        Control::Models => (el(), None),
        Control::Backdrop => (el(), Some(backdrops(s, th))),
    }
}

/// A line of text for a setting, saved on Return or Save.
fn field(s: &State, th: &Theme, def: &'static Def, placeholder: &str, value: &Value) -> El {
    let key = def.key;
    let shown = value.as_str().map(str::to_owned).unwrap_or_default();
    let edit = s
        .settings
        .fields
        .get(key)
        .cloned()
        .unwrap_or_else(|| rune::TextEdit::new(shown.clone()));
    let changed = edit.text.trim() != shown;
    let input = text_input(&edit, th.text(text::CODE))
        .key(format!("field-{key}"))
        .label(def.title)
        .placeholder(placeholder, th.ink3)
        .color(th.ink)
        .w(240.0)
        .px(space::X3)
        .py(space::X1)
        .radius(theme::radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line_strong)
        .on_edit(move |s: &mut State| s.settings_field(key))
        .on_submit(move |s: &mut State, _| s.save_field(key));
    row()
        .gap(space::X2)
        .center_y()
        .child(input)
        .children(changed.then(|| {
            theme::button_keys(th, &format!("save-{key}"), "Save", Tone::Primary, Keys::Return)
                .on_press(move |s: &mut State| s.save_field(key))
        }))
}

/// Models from the machine's catalog that match what is typed, to pick with one press.
fn suggestions(s: &State, th: &Theme, def: &'static Def) -> Option<El> {
    let catalog = s.settings.providers.catalog.as_ref()?;
    let typed = s
        .settings
        .fields
        .get(def.key)
        .map(|edit| edit.text.trim().to_lowercase())
        .filter(|t| !t.is_empty())?;
    let found: Vec<(String, String)> = catalog
        .providers
        .iter()
        .filter(|p| p.ready && !p.disabled)
        .flat_map(|p| p.models.iter().map(move |m| (p.model_ref(m), m.name.clone())))
        .filter(|(id, name)| id.to_lowercase().contains(&typed) || name.to_lowercase().contains(&typed))
        .take(SUGGESTIONS)
        .collect();
    if found.is_empty() {
        return None;
    }
    let key = def.key;
    Some(
        row()
            .key(format!("suggest-{key}"))
            .w_full()
            .flex_wrap()
            .gap(space::X1)
            .children(found.into_iter().map(|(id, name)| {
                let pick = id.clone();
                theme::motion::hover(
                    row()
                        .key(format!("suggest-{key}-{id}"))
                        .role("button")
                        .label(format!("Use {name}"))
                        .hit()
                        .h(size::PILL)
                        .px(space::X2)
                        .gap(space::X2)
                        .center_y()
                        .radius(theme::radius::CHIP)
                        .border(1.0, th.line),
                    th.hover,
                )
                .child(text::line(th, name, text::UI).color(th.ink))
                .child(text::line(th, id, text::CODE).color(th.ink3))
                .on_press(move |s: &mut State| {
                    s.settings.fields.remove(key);
                    s.set_setting(key, Some(Value::from(pick.clone())));
                })
            })),
    )
}

/// The backdrop choices as radio rows, the chosen one checked.
fn backdrops(s: &State, th: &Theme) -> El {
    use ftll_design::theme::backdrop::{Backdrop, Picture};
    let mut all = vec![
        ("Lookout", Some(Backdrop::Default)),
        ("Space", Some(Backdrop::Rise)),
    ];
    all.extend(Picture::ALL.map(|p| (p.title(), Some(Backdrop::Photo(p)))));
    all.push(("None", None));
    let current = s.appearance.look.backdrop;
    col()
        .key("settings-backdrops")
        .role("radiogroup")
        .label("Sidebar backdrop")
        .w_full()
        .children(all.into_iter().enumerate().map(|(i, (name, b))| {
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
                el().size(icon::SIZE, icon::SIZE)
                    .center()
                    .children(on.then(|| icon::small(&icon::CHECK, th.ink))),
            )
            .child(text::line(th, name, text::UI).color(if on { th.ink } else { th.ink2 }))
            .on_press(move |s: &mut State| {
                s.set_setting("appearance.backdrop", Some(Value::from(super::backdrop_name(b))));
            })
        }))
}

// General

fn general(s: &State, th: &Theme) -> Vec<El> {
    let remote = s.machines.connector.as_ref().and_then(|c| c.remote());
    let commander = crate::machines::fleet(s).map(|f| f.commander.clone());
    let talks_to = match (&commander, &remote) {
        (Some(name), None) => format!("This app talks to the commander {name}, on this Mac."),
        (Some(name), Some(_)) => format!("This app talks to the commander {name}, on another machine."),
        (None, _) => "This app is waiting for its commander to answer.".to_owned(),
    };
    let here = commander.unwrap_or_else(|| "the commander".into());
    vec![
        card(
            th,
            "This app",
            vec![action_row(
                th,
                "Commander",
                &talks_to,
                theme::button(th, "settings-connect", "Connect to a commander…", Tone::Secondary)
                    .on_press(State::open_connect),
            )],
        ),
        // Onboarding: run it again.
        card(
            th,
            "Setup",
            vec![action_row(
                th,
                "Set up again",
                "The commander, the agent check, your setup, tools, a project and other machines.",
                theme::button(th, "settings-setup-again", "Set up again", Tone::Secondary)
                    .on_press(|s: &mut State| s.onboarding_again()),
            )],
        ),
        card(
            th,
            "Where settings live",
            vec![
                action_row(
                    th,
                    "On this device",
                    "Appearance, how the sidebar groups threads, diff layout and where new threads start. Other devices keep their own.",
                    text::line(th, "Device", text::FIGURE).color(th.ink3),
                ),
                action_row(
                    th,
                    &format!("On {here}"),
                    "Models, providers turned off, tools, branch names and when threads settle. Set everywhere, or for one machine or project, which wins.",
                    text::line(th, "Commander", text::FIGURE).color(th.ink3),
                ),
            ],
        ),
        card(
            th,
            "About",
            vec![
                row()
                    .key("settings-about")
                    .role("group")
                    .label("About FTLL")
                    .w_full()
                    .px(space::X5)
                    .py(space::X4)
                    .gap(space::X3)
                    .center_y()
                    .child(
                        text::line(th, "FTLL", text::UI_STRONG)
                            .key("about-name")
                            .color(th.ink),
                    )
                    .child(
                        text::line(th, format!("Version {}", env!("CARGO_PKG_VERSION")), text::FIGURE)
                            .color(th.ink3)
                            .grow(1.0),
                    ),
            ],
        ),
    ]
}

// Providers

fn providers_page(s: &State, th: &Theme) -> Vec<El> {
    let p = &s.settings.providers;
    let mut out = Vec::new();
    let machine = p
        .catalog
        .as_ref()
        .map(|c| crate::machines::name_of(s, &c.machine))
        .or_else(|| prov::machine(s).map(|m| crate::machines::name_of(s, &m)))
        .unwrap_or_else(|| "this machine".into());
    let harness = match (&p.catalog, &p.loading) {
        (Some(catalog), _) => {
            let server = match &catalog.server {
                ftll_protocol::provider::Server::Managed => "run by FTLL".to_owned(),
                ftll_protocol::provider::Server::External { url } => format!("at {url}"),
            };
            format!("{} on {machine}, {server}.", catalog.harness)
        }
        (None, Some(_)) => format!("Asking OpenCode on {machine}…"),
        (None, None) => format!("OpenCode on {machine} hasn't answered."),
    };
    out.push(card(
        th,
        "OpenCode",
        vec![action_row(
            th,
            "Agent harness",
            &harness,
            parts::Button::new("Refresh")
                .tone(Tone::Secondary)
                .look(if p.loading.is_some() {
                    Look::Busy
                } else {
                    Look::Rest
                })
                .build(th)
                .key("providers-refresh")
                .on_press(State::list_providers),
        )],
    ));
    if let Some(error) = &p.error {
        out.push(failure(th, "providers-error", error));
    }
    let off = prov::disabled(s);
    if let Some(catalog) = &p.catalog {
        let ready: Vec<&Provider> = catalog
            .providers
            .iter()
            .filter(|p| p.ready || !p.accounts.is_empty() || off.contains(&p.id))
            .collect();
        out.push(card(
            th,
            "Your providers",
            if ready.is_empty() {
                vec![action_row(
                    th,
                    "No provider yet",
                    "Add an account for one below. OpenCode's own free models need no account.",
                    el(),
                )]
            } else {
                ready.into_iter().map(|p| provider_row(s, th, p, &off)).collect()
            },
        ));
        out.push(add_provider(s, th, catalog));
    }
    let models: Vec<&'static Def> = settings::on_page(Page::Providers)
        .filter(|def| def.section == "Models" && def.control != Control::Models)
        .collect();
    let mut model_rows: Vec<El> = models.into_iter().map(|def| setting_row(s, th, def)).collect();
    model_rows.extend(custom_models(s, th));
    out.push(card(th, "Models", model_rows));
    out.push(card(
        th,
        "OpenCode server",
        settings::on_page(Page::Providers)
            .filter(|def| def.section == "OpenCode")
            .map(|def| setting_row(s, th, def))
            .collect(),
    ));
    out
}

fn provider_row(s: &State, th: &Theme, p: &Provider, off: &[String]) -> El {
    let id = p.id.clone();
    let turned_off = off.contains(&p.id);
    let (status, words) = if turned_off {
        (Status::Offline, "Turned off".to_owned())
    } else if p.accounts.iter().any(|a| a.problem.is_some() && a.active) {
        (Status::Waiting, "Turned on, needs signing in again".to_owned())
    } else if p.ready {
        (
            Status::Online,
            match p.models.len() {
                1 => "Turned on, 1 model".to_owned(),
                n => format!("Turned on, {n} models"),
            },
        )
    } else {
        (Status::Idle, "Turned on, not signed in".to_owned())
    };
    let open = s.settings.providers.open.as_deref() == Some(p.id.as_str());
    let has_models = !p.models.is_empty();
    // The name is a disclosure for the models; the switch beside it only turns the provider on
    // or off.
    let mut name = row()
        .key(format!("provider-models-{}", p.id))
        .grow(1.0)
        .shrink()
        .w(0.0)
        .gap(space::X2)
        .center_y()
        .child(
            el().size(icon::SIZE, icon::SIZE)
                .center()
                .children(has_models.then(|| {
                    icon::small(
                        if open {
                            &icon::CHEVRON_DOWN
                        } else {
                            &icon::CHEVRON_RIGHT
                        },
                        th.ink3,
                    )
                })),
        )
        .child(parts::mark(th, status))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(text::line(th, &p.name, text::UI_STRONG).color(th.ink))
                .child(
                    text::line(th, words, text::UI)
                        .key(format!("provider-state-{}", p.id))
                        .color(th.ink3),
                ),
        );
    if has_models {
        let id = id.clone();
        name = theme::motion::hover(
            name.role("button")
                .label(format!("{} models", p.name))
                .expanded(open)
                .focusable(true)
                .hit()
                .radius(theme::radius::CONTROL),
            th.hover,
        )
        .on_press(move |s: &mut State| s.toggle_provider_models(&id));
    }
    let head = row()
        .key(format!("provider-{}", p.id))
        .w_full()
        .min_h(56.0)
        .pl(space::X3)
        .pr(space::X5)
        .py(space::X3)
        .gap(space::X3)
        .center_y()
        .child(name)
        .child(add_account_button(th, p, "Add account", Tone::Quiet))
        .child({
            let id = id.clone();
            parts::switch(th, &format!("provider-on-{}", p.id), !turned_off)
                .label(format!("Use {}", p.name))
                .checked(!turned_off)
                .on_press(move |s: &mut State| s.set_provider_on(&id, turned_off))
        });
    let models = open.then(|| {
        col()
            .key(format!("provider-model-list-{}", p.id))
            .w_full()
            .pl(space::X10)
            .pr(space::X5)
            .pb(space::X3)
            .gap(2.0)
            .children(p.models.iter().map(|m| {
                row()
                    .w_full()
                    .gap(space::X3)
                    .child(text::line(th, &m.name, text::UI).color(th.ink).grow(1.0).shrink())
                    .child(text::line(th, p.model_ref(m), text::CODE).color(th.ink3))
                    .children(
                        m.free
                            .then(|| text::line(th, "Free", text::FIGURE).color(th.ink3)),
                    )
            }))
    });
    col().w_full().child(head).children(models)
}

/// Opens Accounts with its add sheet on `p`: a sign-in where FTLL can start one, else a key.
fn add_account_button(th: &Theme, p: &Provider, label: &str, tone: Tone) -> El {
    let id = p.id.clone();
    let path = if super::accounts::sign_in_methods(p).next().is_some() {
        Path::SignIn
    } else {
        Path::Key
    };
    theme::button(th, &format!("add-account-{}", p.id), label, tone).on_press(move |s: &mut State| {
        s.open_accounts_page();
        s.add_account(path, Some(&id));
    })
}

fn add_provider(s: &State, th: &Theme, catalog: &ftll_protocol::provider::Catalog) -> El {
    // Turned off ones are already listed above, with their own sign-in.
    let off = prov::disabled(s);
    let filter = s.settings.providers.filter.text.trim().to_lowercase();
    let candidates: Vec<&Provider> = catalog
        .providers
        .iter()
        .filter(|p| !p.ready && p.accounts.is_empty() && !off.contains(&p.id))
        .filter(|p| filter.is_empty() || p.name.to_lowercase().contains(&filter) || p.id.contains(&filter))
        .collect();
    let total = candidates.len();
    let input = text_input(&s.settings.providers.filter, th.text(text::UI))
        .key("providers-filter")
        .label("Find a provider")
        .placeholder("Find a provider", th.ink3)
        .color(th.ink)
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .radius(theme::radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line_strong)
        .on_edit(|s: &mut State| &mut s.settings.providers.filter);
    let mut rows = vec![row().w_full().px(space::X5).py(space::X3).child(input)];
    rows.extend(candidates.into_iter().take(ADD_LISTED).map(|p| {
        let how = match super::accounts::sign_in_methods(p).next() {
            Some(m) => m.label.clone(),
            None => "With an API key".into(),
        };
        row()
            .key(format!("add-{}", p.id))
            .w_full()
            .min_h(size::ROW + space::X3)
            .px(space::X5)
            .gap(space::X3)
            .center_y()
            .child(text::line(th, &p.name, text::UI_STRONG).color(th.ink))
            .child(
                text::clipped(th, how, text::UI)
                    .color(th.ink3)
                    .grow(1.0)
                    .shrink()
                    .w(0.0),
            )
            .child(add_account_button(th, p, "Add account", Tone::Secondary))
    }));
    if total > ADD_LISTED {
        rows.push(
            row().w_full().px(space::X5).py(space::X3).child(
                text::line(
                    th,
                    format!("{} more; type to find one", total - ADD_LISTED),
                    text::UI,
                )
                .color(th.ink3),
            ),
        );
    }
    card(th, "Add a provider", rows)
}

fn custom_models(s: &State, th: &Theme) -> Vec<El> {
    let def = settings::def("models.custom").expect("in the schema");
    let mut rows = vec![setting_row(s, th, def)];
    for m in prov::custom(s) {
        let (provider, id) = (m.provider.clone(), m.id.clone());
        let name = if m.name.is_empty() {
            m.id.clone()
        } else {
            m.name.clone()
        };
        rows.push(
            row()
                .key(format!("custom-{}/{}", m.provider, m.id))
                .w_full()
                .px(space::X5)
                .py(space::X2)
                .gap(space::X3)
                .center_y()
                .child(text::line(th, name, text::UI).color(th.ink).grow(1.0).shrink())
                .child(text::line(th, format!("{}/{}", m.provider, m.id), text::CODE).color(th.ink3))
                .child(
                    theme::button(
                        th,
                        &format!("custom-remove-{}/{}", m.provider, m.id),
                        "Remove",
                        Tone::Quiet,
                    )
                    .on_press(move |s: &mut State| s.remove_custom_model(&provider, &id)),
                ),
        );
    }
    let p = &s.settings.providers;
    let input = |edit: &rune::TextEdit, key: &str, label: &str, placeholder: &str| {
        text_input(edit, th.text(text::CODE))
            .key(key.to_owned())
            .label(label.to_owned())
            .placeholder(placeholder, th.ink3)
            .color(th.ink)
            .grow(1.0)
            .shrink()
            .w(0.0)
            .px(space::X3)
            .py(space::X1)
            .radius(theme::radius::CONTROL)
            .fill(th.well)
            .border(1.0, th.line_strong)
    };
    rows.push(
        row()
            .key("custom-add")
            .w_full()
            .px(space::X5)
            .py(space::X3)
            .gap(space::X2)
            .center_y()
            .child(
                input(&p.custom, "custom-model", "Model", "provider/model")
                    .on_edit(|s: &mut State| &mut s.settings.providers.custom)
                    .on_submit(|s: &mut State, _| s.add_custom_model()),
            )
            .child(
                input(&p.custom_name, "custom-name", "Name", "Name (optional)")
                    .on_edit(|s: &mut State| &mut s.settings.providers.custom_name)
                    .on_submit(|s: &mut State, _| s.add_custom_model()),
            )
            .child(
                theme::button(th, "custom-add-go", "Add", Tone::Secondary).on_press(State::add_custom_model),
            ),
    );
    rows
}

// Tools

fn tools_page(s: &State, th: &Theme) -> Vec<El> {
    let t = &s.settings.tools;
    let here = place_name(s, &s.settings.context);
    let mut out = vec![card(
        th,
        "Executor",
        vec![action_row(
            th,
            "One server for every tool",
            "Executor keeps your MCP servers and their keys on the commander, and every machine gets one executor server that finds tools when an agent needs them. Add a server to Executor to sign in to its service there.",
            el(),
        )],
    )];
    if let Some(error) = &t.error {
        out.push(failure(th, "tools-error", error));
    }
    let rows: Vec<El> = match &t.servers {
        None => vec![action_row(
            th,
            "Asking the commander",
            "The catalog shows once it answers.",
            el(),
        )],
        Some(servers) if servers.is_empty() => vec![action_row(
            th,
            "No servers yet",
            "Add one with the command that runs it or its address.",
            el(),
        )],
        Some(servers) => servers
            .iter()
            .map(|entry| {
                let name = entry.server.name.clone();
                let busy = t.busy.contains(&name);
                let assigned = s.tool_assigned_here(&name);
                let levels = t.assignments.get(&name).cloned().unwrap_or_default();
                let kind = match &entry.server.transport {
                    Transport::Local { .. } => "Runs on each machine that uses it",
                    Transport::Remote { .. } => "Remote",
                    Transport::Executor => "Executor",
                };
                let mut facts = vec![
                    kind.to_owned(),
                    format!("Assigned: {}", tools::where_assigned(s, &levels)),
                ];
                facts.push(if t.exposed.contains_key(&name) {
                    "In Executor".into()
                } else {
                    "Not in Executor".into()
                });
                match t.tested.get(&name) {
                    Some(Ok(n)) => facts.push(format!("{n} tools")),
                    Some(Err(error)) => facts.push(format!("Test failed: {error}")),
                    None => {}
                }
                let (n1, n2, n3, n4, n5) = (
                    name.clone(),
                    name.clone(),
                    name.clone(),
                    name.clone(),
                    name.clone(),
                );
                let actions = row()
                    .gap(space::X1)
                    .center_y()
                    .flex_wrap()
                    .child(
                        theme::button(th, &format!("tool-test-{name}"), "Test", Tone::Quiet)
                            .on_press(move |s: &mut State| s.test_tool(&n1)),
                    )
                    .children((!t.exposed.contains_key(&name)).then(|| {
                        theme::button(
                            th,
                            &format!("tool-executor-{name}"),
                            "Add to Executor",
                            Tone::Quiet,
                        )
                        .on_press(move |s: &mut State| s.tool_to_executor(&n2))
                    }))
                    .child(
                        theme::button(th, &format!("tool-edit-{name}"), "Edit", Tone::Quiet)
                            .on_press(move |s: &mut State| s.edit_tool(&n3)),
                    )
                    .child(
                        theme::button(th, &format!("tool-remove-{name}"), "Remove", Tone::Quiet)
                            .on_press(move |s: &mut State| s.remove_tool(&n4)),
                    )
                    .child(
                        parts::Button::new(if assigned {
                            format!("Assigned for {here}")
                        } else {
                            format!("Assign for {here}")
                        })
                        .tone(if assigned { Tone::Secondary } else { Tone::Primary })
                        .look(if busy { Look::Busy } else { Look::Rest })
                        .build(th)
                        .key(format!("tool-assign-{name}"))
                        .on_press(move |s: &mut State| s.assign_tool(&n5, !assigned)),
                    );
                col()
                    .key(format!("tool-{name}"))
                    .w_full()
                    .px(space::X5)
                    .py(space::X3)
                    .gap(space::X2)
                    .child(
                        row()
                            .w_full()
                            .gap(space::X3)
                            .center_y()
                            .child(text::line(th, &name, text::UI_STRONG).color(th.ink))
                            .child(
                                text::clipped(th, tools::target(&entry.server), text::CODE)
                                    .color(th.ink3)
                                    .grow(1.0)
                                    .shrink()
                                    .w(0.0),
                            ),
                    )
                    .child(
                        text::para(th, facts.join(". "), text::UI)
                            .key(format!("tool-facts-{name}"))
                            .color(th.ink3),
                    )
                    .child(actions)
            })
            .collect(),
    };
    out.push(card(th, "Servers", rows));
    out.push(
        row().child(theme::button(th, "tool-add", "Add a server", Tone::Secondary).on_press(State::add_tool)),
    );
    out
}

// Sheets

/// The sign-in and the server form, over the window while one is open (and while its glass is
/// still leaving).
pub fn overlay(s: &State, th: &Theme) -> Option<El> {
    let leaving = s.appearance.blur.holder() == Some(SETTINGS_GLASS);
    let open = s.settings.providers.sign_in.is_some()
        || s.settings.tools.form.is_some()
        || s.settings.accounts.sheet.is_some();
    if !open && !leaving {
        return None;
    }
    let th = glass::admitted(th, s.appearance.settings);
    let th = &th;
    let content = match (&s.settings.providers.sign_in, &s.settings.tools.form) {
        (Some(flow), _) => Some(sign_in_body(s, th, flow, false)),
        (None, Some(form)) => Some(tool_form(th, form)),
        _ => super::accounts_view::sheet(s, th),
    };
    Some(widgets::sheet(
        th,
        "settings-layer",
        SETTINGS_GLASS,
        content,
        State::close_settings_sheet,
        State::admit_settings,
    ))
}

/// A sign-in under way: in its sheet, or `inline` in onboarding's step.
pub(crate) fn sign_in_body(s: &State, th: &Theme, flow: &prov::Flow, inline: bool) -> El {
    let machine = flow
        .machine
        .as_ref()
        .or_else(|| crate::machines::home(s))
        .map_or_else(
            || "the commander's machine".to_owned(),
            |m| crate::machines::name_of(s, m),
        );
    let body = col()
        .key("sign-in")
        .role(if inline { "group" } else { "dialog" })
        .label(format!("Sign in to {}", flow.name))
        .gap(space::X4);
    let mut body = if inline { body.w_full() } else { body.w(size::DIALOG) }
        .child(
            text::line(
                th,
                format!("Sign in to {}", flow.name),
                if inline { text::READ_STRONG } else { text::TITLE },
            )
            .color(th.ink),
        )
        .child(
            text::para(
                th,
                format!(
                    "OpenCode on {machine} runs the sign-in. The commander keeps the login and gives it to every machine."
                ),
                text::UI,
            )
            .color(th.ink3),
        );
    let close = |label: &str, tone: Tone| {
        theme::button(th, "sign-in-close", label, tone).on_press(State::close_sign_in)
    };
    match &flow.step {
        Step::Starting => {
            body = body
                .child(parts::state(th, Status::Running, "Starting"))
                .child(row().child(close("Cancel", Tone::Quiet)));
        }
        Step::Waiting(sign_in) => {
            if let Some(code) = &sign_in.code {
                body = body.child(
                    col()
                        .gap(space::X1)
                        .child(text::label(th, "Your code").color(th.ink3))
                        .child(
                            text::line(th, code, text::DISPLAY)
                                .key("sign-in-code")
                                .color(th.ink),
                        ),
                );
            }
            if !sign_in.instructions.is_empty() && sign_in.code.is_none() {
                body = body.child(text::para(th, &sign_in.instructions, text::READ).color(th.ink2));
            }
            if !sign_in.url.is_empty() {
                body = body.child(
                    text::clipped(th, &sign_in.url, text::CODE)
                        .key("sign-in-url")
                        .color(th.ink2)
                        .w_full(),
                );
            }
            let local = prov::is_local(s, flow);
            if !local && !sign_in.url.is_empty() {
                body = body.child(
                    text::para(
                        th,
                        format!(
                            "{machine} isn't this Mac: open the address on any device and sign in there."
                        ),
                        text::UI,
                    )
                    .color(th.ink3),
                );
            }
            if flow.open_failed {
                body = body.child(failure(
                    th,
                    "sign-in-open-failed",
                    "The browser didn't open. Copy the address instead.",
                ));
            }
            if sign_in.paste {
                body = body.child(
                    text_input(&flow.code, th.text(text::CODE))
                        .key("sign-in-paste")
                        .label("Code from the page")
                        .placeholder("Paste the code the page shows", th.ink3)
                        .color(th.ink)
                        .w_full()
                        .px(space::X3)
                        .py(space::X2)
                        .radius(theme::radius::CONTROL)
                        .fill(th.well)
                        .border(1.0, th.line_strong)
                        .on_edit(|s: &mut State| {
                            &mut s.settings.providers.sign_in.as_mut().expect("open").code
                        })
                        .on_submit(|s: &mut State, _| s.submit_sign_in_code()),
                );
            } else {
                body = body.child(parts::state(
                    th,
                    Status::Waiting,
                    "Waiting for you to finish in the browser",
                ));
            }
            let mut actions = row().gap(space::X2).center_y();
            if local && !sign_in.url.is_empty() {
                actions = actions.child(
                    theme::button_keys(th, "sign-in-open", "Open the page", Tone::Primary, Keys::Return)
                        .on_press_tx(|s: &mut State, tx| s.open_sign_in_page(tx)),
                );
            }
            if sign_in.paste {
                actions = actions.child(
                    theme::button(th, "sign-in-finish", "Finish", Tone::Secondary)
                        .on_press(State::submit_sign_in_code),
                );
            }
            body = body.child(actions.child(close("Cancel", Tone::Quiet)));
        }
        Step::Done => {
            body = body
                .child(
                    row()
                        .key("sign-in-done")
                        .gap(space::X2)
                        .center_y()
                        .child(parts::mark(th, Status::Done))
                        .child(
                            text::line(
                                th,
                                format!("Signed in to {}. Every machine gets it.", flow.name),
                                text::UI,
                            )
                            .color(th.ink),
                        ),
                )
                .child(row().child(close("Done", Tone::Primary)));
        }
        Step::Failed(message) => {
            body = body.child(failure(th, "sign-in-failed", message)).child(
                row()
                    .gap(space::X2)
                    .child(close("Close", Tone::Quiet))
                    .children(flow.start.is_some().then(|| {
                        theme::button(th, "sign-in-again", "Try again", Tone::Secondary)
                            .on_press(State::retry_sign_in)
                    })),
            );
        }
        Step::Expired => {
            body = body
                .child(
                    text::para(th, "The sign-in ran out of time or was cancelled.", text::UI).color(th.ink2),
                )
                .child(row().child(close("Close", Tone::Quiet)));
        }
    }
    body
}

fn tool_form(th: &Theme, form: &tools::Form) -> El {
    let title = match &form.editing {
        Some(name) => format!("Edit {name}"),
        None => "Add a server".to_owned(),
    };
    let input = |edit: &rune::TextEdit, key: &str, label: &str, placeholder: &str| {
        text_input(edit, th.text(text::CODE))
            .key(key.to_owned())
            .label(label.to_owned())
            .placeholder(placeholder, th.ink3)
            .color(th.ink)
            .w_full()
            .px(space::X3)
            .py(space::X2)
            .radius(theme::radius::CONTROL)
            .fill(th.well)
            .border(1.0, th.line_strong)
    };
    col()
        .key("tool-form")
        .role("dialog")
        .label(title.clone())
        .w(size::DIALOG)
        .gap(space::X3)
        .child(text::line(th, title, text::TITLE).color(th.ink))
        .child(text::label(th, "Name").color(th.ink3))
        .child(
            input(&form.name, "tool-form-name", "Name", "github")
                .on_edit(|s: &mut State| &mut s.settings.tools.form.as_mut().expect("open").name),
        )
        .child(text::label(th, "Command or address").color(th.ink3))
        .child(
            input(&form.target, "tool-form-target", "Command or address", "npx -y @modelcontextprotocol/server-github")
                .on_edit(|s: &mut State| &mut s.settings.tools.form.as_mut().expect("open").target)
                .on_submit(|s: &mut State, _| s.save_tool()),
        )
        .child(
            text::para(
                th,
                "A command runs on each machine that uses the server; an https:// address is reached over the network. Keys go in as commander secrets (ftll secret set), never here.",
                text::UI,
            )
            .color(th.ink3),
        )
        .children(form.error.as_ref().map(|error| failure(th, "tool-form-error", error)))
        .child(
            row()
                .gap(space::X2)
                .child(
                    parts::Button::new("Save")
                        .tone(Tone::Primary)
                        .keys(Keys::Return)
                        .look(if form.saving.is_some() { Look::Busy } else { Look::Rest })
                        .build(th)
                        .key("tool-form-save")
                        .on_press(State::save_tool),
                )
                .child(
                    theme::button(th, "tool-form-cancel", "Cancel", Tone::Quiet)
                        .on_press(|s: &mut State| s.settings.tools.form = None),
                ),
        )
}
