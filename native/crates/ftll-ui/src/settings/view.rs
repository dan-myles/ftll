//! Settings pages and sheets. Group navigation stays put as the page scrolls.

use crate::i18n::Translate;
use ftll_design::theme::brand;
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
/// Paper's reading measure, independent of the window width.
const MEASURE: f32 = 842.0;
/// The most providers "Add a provider" lists at once.
const ADD_LISTED: usize = 8;
/// The most model suggestions under a model field.
const SUGGESTIONS: usize = 5;

impl State {
    pub(crate) fn settings_sheet_visible(&self) -> bool {
        (self.sidebar.settings && self.settings.directory.is_some())
            || self.settings.providers.sign_in.is_some()
            || self.settings.secrets.replacing.is_some()
            || self.settings.usage.edit.is_some()
            || self.settings.tools.form.is_some()
            || match &self.settings.accounts.sheet {
                Some(super::accounts::Sheet::Manage { id, .. }) => {
                    self.settings.accounts.account(id).is_some()
                }
                Some(_) => true,
                None => false,
            }
    }

    fn admit_settings(&mut self) {
        glass::BlurSlot::admit(self, SETTINGS_GLASS, |s: &mut State| {
            let a = &mut s.appearance;
            (&mut a.blur, &mut a.settings)
        });
    }

    fn close_settings_sheet(&mut self) {
        if self.settings.directory.take().is_some() {
            return;
        }
        if self.settings.secrets.replacing.is_some() {
            self.settings.secrets.dismiss();
            return;
        }
        self.close_sign_in();
        self.close_account_sheet();
        self.close_price();
        self.settings.tools.form = None;
    }
}

/// The screen's title row in the L frame's top bar.
pub fn bar_title(_s: &State, th: &Theme) -> El {
    row()
        .key("settings-title")
        .h_full()
        .px(space::X5)
        .center_y()
        .child(text::line(th, th.tr("Settings"), brand::geist(14., 530., 21.)).color(th.ink))
}

/// Keep a scroll offset per page. Changing sections starts at the top.
pub fn view(s: &State, th: &Theme) -> El {
    let shown = if s.settings.searching() {
        "search"
    } else {
        s.settings.page.slug()
    };
    let device = !s.settings.searching()
        && matches!(s.settings.page, Page::ThisMac | Page::WorkerTools | Page::Updates);
    let content = theme::motion::screen(col())
        .key(format!("settings-page-{shown}"))
        .w_full()
        .max_w(MEASURE)
        .pt(if device { 46. } else { 42. })
        .pb(space::X12)
        .gap(if device { 30. } else { 23. })
        .children(page(s, th));
    col()
        .key("settings")
        .role("main")
        .label(th.tr("Settings"))
        .grow(1.)
        .shrink()
        .w_full()
        .h(0.)
        .px(34.)
        .child(super::navigation::bar(s, th))
        .child(
            col()
                .key(format!("settings-scroll-{shown}"))
                .grow(1.)
                .shrink()
                .w_full()
                .h(0.)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(row().w_full().justify_center().child(content)),
        )
}

/// The page's title, its line, the last error, and its cards.
fn page(s: &State, th: &Theme) -> Vec<El> {
    let query = s.settings.query.as_ref().map_or("", |edit| edit.text.trim());
    let mut out = Vec::new();
    let found = if query.is_empty() {
        Vec::new()
    } else {
        search(th, query)
    };
    let language = matches_language(query);
    if s.settings.searching() || !matches!(s.settings.page, Page::Accounts | Page::Backups | Page::Secrets) {
        let (title, about) = if s.settings.searching() {
            let count = found.len() + usize::from(language);
            (
                th.tr("Search settings"),
                match count {
                    _ if query.is_empty() => localized!(
                        th,
                        "Find a setting on any page.",
                        "Busca un ajuste en cualquier página."
                    ),
                    0 => localized!(th, "Look in all categories.", "Busca en todas las categorías."),
                    1 => th.tr("1 setting").into(),
                    n => localized!(
                        th,
                        "{n} matches across all settings.",
                        "{n} coincidencias en todos los ajustes."
                    ),
                },
            )
        } else {
            (
                th.tr(s.settings.page.title()),
                th.tr(s.settings.page.about()).to_owned(),
            )
        };
        out.push(
            col()
                .w_full()
                .gap(6.)
                .child(text::line(th, title, brand::PAGE_TITLE).color(th.ink))
                .child(
                    text::para(th, about, brand::geist(15., 400., 23.))
                        .color(th.ink2)
                        .wrap_anywhere(),
                ),
        );
    }
    if let Some(sheet) = &s.git.actions.sheet {
        let thread = sheet.thread.clone();
        out.push(row().child(
            theme::button(th, "back-to-draft", th.tr("Back to draft"), Tone::Secondary).on_press(
                move |s: &mut State| {
                    s.close_settings();
                    s.select(thread.clone());
                },
            ),
        ));
    }
    if let Some(error) = &s.settings.error {
        out.push(failure(th, "settings-error", error));
    }
    if let Some(edit) = &s.settings.query {
        out.push(super::navigation::search(th, edit));
        if !query.is_empty() {
            out.push(search_results(th, &found, language));
        }
        return out;
    }
    // Accounts are the commander's, for every machine: no place to show them for.
    if s.settings.page == Page::Accounts {
        out.extend(
            super::accounts_view::page(s, th)
                .into_iter()
                .map(theme::motion::screen),
        );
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
        Page::SourceControl => {
            if let Some(budget) = &s.settings.github_budget {
                out.push(rows(th, vec![github_budget(s, th, budget)]));
            }
            out.extend(schema_cards(s, th, page));
        }
        Page::Providers => out.extend(providers_page(s, th)),
        Page::Tools => out.extend(tools_page(s, th)),
        // The page's title already names Machines: its first rows sit under a rule, no heading.
        Page::Machines => {
            out.extend(fleet_rows(s, th, true));
            out.push(rows(
                th,
                vec![
                    // Dogfood follow-ups (F3): who can reach the commander, changed here.
                    col()
                        .key("settings-reach")
                        .w_full()
                        // On the same inset as the rows below it.
                        .px(space::X1)
                        .py(space::X3)
                        .gap(space::X3)
                        .child(text::line(th, th.tr("Who can reach this construct"), text::UI_STRONG).color(th.ink))
                        .child(crate::machines::reach::control(s, th)),
                    action_row(
                        th,
                        th.tr("Open Machines"),
                        th.tr("Pair machines, see their load and backend, approve devices and connect to another construct."),
                        theme::button(th, "settings-open-machines", th.tr("Open"), Tone::Secondary).on_press(
                            |s: &mut State| {
                                s.close_settings();
                                s.open_machines();
                            },
                        ),
                    ),
                ],
            ));
            out.extend(crate::boat::view::settings_card(s, th));
            out.extend(schema_cards(s, th, page));
        }
        // Hub finish (H11): each project's swarm, started, stopped and opened here.
        Page::Swarms => out.extend(crate::hub::settings::page(s, th)),
        // Export, import, backup (P3): the last backup, the schedule, the list.
        Page::Backups => out.extend(super::backups::page(s, th)),
        // Auto-updates (U7): the commander's version and update, the channel, the machines.
        Page::Updates => out.extend(super::updates::page(s, th, schema_cards(s, th, page))),
        // Diagnostics (N3/S5): what doctor finds on each machine, and what FTLL sends.
        Page::Diagnostics => out.extend(super::diagnostics::page(s, th, schema_cards(s, th, page))),
        Page::Usage => out.extend(super::usage::page(s, th)),
        // Roles (O2): what FTLL keeps on this Mac, and removing it.
        Page::ThisMac => out.extend(super::this_mac::page(s, th)),
        // Worker tools (B1.6): the machines × tools grid.
        Page::WorkerTools => out.extend(super::worker_tools::page(s, th)),
        // Portable secrets (K2)
        Page::Secrets => out.extend(super::secrets::page(s, th)),
        // Palette, keys and notifications: their page, as the keys module draws it.
        Page::Keybindings => out.push(crate::keys::settings::page(s, th)),
        // Outbox and the decision queue: keep Pause above the policy and integrations.
        Page::Notifications => {
            let (about, control) = crate::queue::view::dnd_row(s, th);
            out.push(card(
                th,
                th.tr("Do not disturb"),
                vec![action_row(th, th.tr("Pause notifications"), &about, control)],
            ));
            out.extend(schema_cards(s, th, page));
        }
        _ => out.extend(schema_cards(s, th, page)),
    }
    out
}

/// The shared API budget as GitHub last reported it. An expired window says nothing about
/// how many calls remain now.
fn github_budget(s: &State, th: &Theme, budget: &ftll_protocol::repos::GitHubBudget) -> El {
    use crate::sidebar::threads::clock;
    let now = s.sidebar.now();
    let reset = budget.reset.filter(|at| *at > now);
    let wait = budget.waiting_until.filter(|at| *at > now);
    let remaining = match (budget.remaining, budget.limit) {
        _ if budget.reset.is_some() && reset.is_none() => None,
        (Some(n), Some(limit)) => Some(localized!(th, "{n} of {limit} left", "Quedan {n} de {limit}")),
        (Some(n), None) => Some(localized!(th, "{n} left", "Quedan {n}")),
        _ => None,
    };
    let mut details = Vec::new();
    if let Some(at) = wait {
        details.push(if budget.remaining == Some(0) && reset == wait {
            localized!(
                th,
                "No requests left until {}",
                "No quedan solicitudes hasta las {}",
                clock(at)
            )
        } else {
            localized!(
                th,
                "GitHub asked FTLL to slow down. Waiting until {}",
                "GitHub pidió a FTLL que reduzca el ritmo. En pausa hasta las {}",
                clock(at)
            )
        });
    }
    if !budget.authenticated && budget.remaining.is_some() {
        details.push(localized!(th, "Unauthenticated", "Sin autenticar"));
    }
    if details.is_empty() {
        details.push(if remaining.is_some() {
            localized!(th, "Last reported by GitHub", "Último informe de GitHub")
        } else {
            localized!(
                th,
                "The next GitHub request will update the limit.",
                "La próxima solicitud a GitHub actualizará el límite."
            )
        });
    }
    action_row_with(
        th,
        &localized!(th, "GitHub API requests", "Solicitudes a la API de GitHub"),
        &localized!(
            th,
            "All machines share the construct's limit.",
            "Todas las máquinas comparten el límite del constructo."
        ),
        Some(text::para(th, details.join(" · "), text::UI).color(th.ink3)),
        col()
            .items_end()
            .gap(space::X1)
            .children(remaining.map(|words| {
                text::line(th, words, text::UI_STRONG)
                    .key("github-remaining")
                    .color(th.ink)
            }))
            .children(reset.filter(|at| Some(*at) != wait).map(|at| {
                let words = localized!(th, "Resets at {}", "Se restablece a las {}", clock(at));
                text::line(th, words, text::UI).color(th.ink3)
            })),
    )
    .key("github-budget")
}

pub(crate) fn failure(th: &Theme, key: &str, message: &str) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(parts::mark(th, Status::Failed))
        .child(text::para(th, message, text::UI).color(th.ink).grow(1.0).shrink())
}

/// A unit for `n` of it: one build, two builds.
fn unit_for(unit: &'static str, n: i64) -> &'static str {
    match (unit, n) {
        ("builds", 1) => "build",
        ("days", 1) => "day",
        ("backups", 1) => "backup",
        ("minutes", 1) => "minute",
        _ => unit,
    }
}

/// The live fleet in Settings. Role changes and removal show the same machines
/// for context, without links that would leave the confirmation.
pub(super) fn fleet_rows(s: &State, th: &Theme, interactive: bool) -> Option<El> {
    use crate::fleet::map::Node;
    use crate::machines::view::{machine_icon, route_words};
    use ftll_design::theme::brand;
    use ftll_protocol::machine::MachineStatus;

    let fleet = crate::machines::fleet(s)?;
    if fleet.machines.is_empty() {
        return None;
    }
    let members = fleet
        .machines
        .iter()
        .map(|m| {
            let machine = &m.machine;
            let id = &machine.id;
            let name = machine.display_name();
            let home = fleet.home.as_ref() == Some(id);
            let icon = machine_icon(s, m);
            let (art, role) = if home {
                (brand::construct(th, 72. * 0.72), th.tr("Construct"))
            } else {
                let role = if icon == brand::MachineIcon::Vm {
                    th.tr("Boat VM")
                } else if m.host.as_ref().is_some_and(|h| h.roles.build) {
                    th.tr("Build machine")
                } else {
                    th.tr("Satellite")
                };
                (icon.node(72.), role)
            };
            let route = if machine.status == MachineStatus::Online {
                machine.route.map_or(th.tr("Linked"), |r| th.tr(route_words(r)))
            } else {
                th.tr("Offline")
            };
            let line = row()
                .key(format!("settings-machine-{id}"))
                .w_full()
                .center_y()
                .gap(space::X3)
                .child(
                    el().size(72., 72.)
                        .center()
                        .child(art.key(format!("settings-machine-art-{id}"))),
                )
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .w(0.)
                        .child(text::clipped(th, name, text::UI_STRONG).color(th.ink))
                        .child(text::caption(th, role).color(th.ink3)),
                )
                .child(text::caption(th, route).color(th.ink2));
            if !interactive {
                return line;
            }
            let node = if home {
                Node::Commander
            } else {
                Node::Machine(id.clone())
            };
            theme::motion::hover(
                line.role("button")
                    .label(format!("{name}, {role}, {route}"))
                    .hit()
                    .focusable(true)
                    .press_on_return()
                    .child(parts::glyph_sized(parts::Glyph::Chevron, th.ink3, size::MARK)),
                th.hover,
            )
            .on_press(move |s: &mut State| {
                s.close_settings();
                s.open_machines();
                s.fleet_tab(crate::fleet::Tab::Map);
                s.map_select(Some(node.clone()));
            })
        })
        .collect();
    Some(if interactive {
        rows(th, members).key("settings-fleet")
    } else {
        card(th, th.tr("Machines"), members)
    })
}

/// Rows under a rule with no heading, where the page title already names them.
fn rows(th: &Theme, rows: Vec<El>) -> El {
    col()
        .key("card-untitled")
        .w_full()
        .border_sides(glass::TOP, th.line_strong)
        .children(rows.into_iter().map(|r| r.border_sides(glass::BOTTOM, th.line)))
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

/// [`action_row`] whose name and line change as words (a version, where an update is): the old
/// clear and the new land readable. `key` names the row; its words are keyed under it.
pub(crate) fn action_row_words(th: &Theme, key: &str, name: &str, about: &str, control: El) -> El {
    row()
        .key(key.to_owned())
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
                .child(
                    row().key(format!("{key}-name")).child(theme::motion::words(
                        th,
                        text::line(th, name, text::UI_STRONG)
                            .key(format!("{key}-name.{name}"))
                            .color(th.ink),
                    )),
                )
                .child(
                    col()
                        .key(format!("{key}-line"))
                        .w_full()
                        .child(theme::motion::words(
                            th,
                            text::para(th, about, text::UI)
                                .key(format!("{key}-line.{about}"))
                                .color(th.ink3),
                        )),
                ),
        )
        .child(control)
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
    let grouped = page == Page::Worktrees
        && (s.settings.repositories.is_some()
            || super::resolved(s, settings::REPOSITORIES)
                .is_some_and(|r| r.value.as_array().is_some_and(|m| !m.is_empty())));
    for def in settings::on_page(page) {
        if grouped && def.key == "worktrees.new_threads" {
            continue;
        }
        if !sections.contains(&def.section) {
            sections.push(def.section);
        }
    }
    sections
        .into_iter()
        .map(|section| {
            card(
                th,
                th.tr(section),
                settings::on_page(page)
                    .filter(|def| def.section == section)
                    .map(|def| setting_row(s, th, def))
                    .collect(),
            )
        })
        .collect()
}

fn search(th: &Theme, query: &str) -> Vec<&'static Def> {
    let mut found = settings::search(query);
    if th.language == theme::Language::Spanish {
        let q: String = query
            .trim()
            .to_lowercase()
            .chars()
            .take(settings::MAX_QUERY)
            .collect();
        for def in settings::DEFS {
            let text = [def.title, def.about, def.section, def.page.title()]
                .map(|t| th.tr(t))
                .join(" ")
                .to_lowercase();
            if !q.is_empty()
                && q.split_whitespace().all(|word| text.contains(word))
                && !found.iter().any(|item| item.key == def.key)
            {
                found.push(def);
            }
        }
    }
    found
}

fn search_results(th: &Theme, found: &[&Def], language: bool) -> El {
    if found.is_empty() && !language {
        return row()
            .key("settings-no-results")
            .w_full()
            .center_y()
            .gap(14.)
            .py(18.)
            .border_sides(glass::HORIZONTAL, th.line)
            .child(parts::lamp(th, parts::Lamp::Offline, 7.))
            .child(
                col()
                    .grow(1.)
                    .shrink()
                    .gap(3.)
                    .child(
                        text::line(
                            th,
                            localized!(th, "No matching settings", "Ningún ajuste coincide"),
                            brand::geist(15., 510., 23.),
                        )
                        .color(th.ink),
                    )
                    .child(
                        text::para(
                            th,
                            localized!(th, "Try “theme” or “editor”.", "Prueba con «tema» o «editor»."),
                            brand::geist(14., 400., 21.),
                        )
                        .color(th.ink2),
                    ),
            )
            .child(
                theme::button(
                    th,
                    "settings-clear-results",
                    th.tr("Clear search"),
                    Tone::Secondary,
                )
                .on_press_tx(|s: &mut State, tx: &mut rune::Tx| {
                    s.settings.query = Some(rune::TextEdit::default());
                    tx.focus("settings-search", false);
                }),
            );
    }
    let hit = |key: &'static str, title: &'static str, page: Page| {
        let title = th.tr(title);
        row()
            .key(format!("result-{key}"))
            .w_full()
            .center_y()
            .min_h(68.)
            .gap(13.)
            .border_sides(glass::TOP, th.line)
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(3.)
                    .child(text::para(th, title, brand::geist(15., 500., 23.)).color(th.ink))
                    .child(text::line(th, th.tr(page.title()), brand::geist(13., 400., 20.)).color(th.ink2)),
            )
            .child(
                theme::button(th, &format!("open-setting-{key}"), th.tr("Open"), Tone::Secondary)
                    .label(format!("{} {title}", th.tr("Open")))
                    .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| {
                        s.settings_page(page);
                        if key == ftll_protocol::usage::PRICES {
                            tx.scroll_into_view("usage-prices");
                        } else {
                            tx.scroll_into_view(format!("setting-{key}"));
                        }
                    }),
            )
    };
    col()
        .w_full()
        .children(language.then(|| hit("interface-language", "Language", Page::General)))
        .children(found.iter().map(|def| hit(def.key, def.title, def.page)))
}

// Where values come from

fn place_name(s: &State, level: &Level) -> String {
    match level {
        Level::Global => s.tr("everywhere").into(),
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
        // A place is a hairline key; the one shown stays down.
        let pill = parts::hairline_key(th, row())
            .key(key)
            .role("radio")
            .label(name.clone())
            .checked(on)
            .focusable(true)
            .hit()
            .h(size::PILL)
            .px(space::X3)
            .center();
        let pill = if on {
            parts::key_open(th, pill, true)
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
        .label(th.tr("Showing settings for"))
        .w_full()
        .flex_wrap()
        .gap(space::X6)
        .child(group(
            th.tr("Showing"),
            vec![pill(
                "context-everywhere".into(),
                th.tr("Everywhere").into(),
                Level::Global,
            )],
        ));
    if !machines.is_empty() {
        groups = groups.child(group(th.tr("Or one machine"), machines));
    }
    if !projects.is_empty() {
        groups = groups.child(group(th.tr("Or one project"), projects));
    }
    col()
        .w_full()
        .gap(space::X2)
        .child(groups)
        .child(
            text::para(
                th,
                th.tr("A project's value wins over its machine's, which wins over everywhere's. Each setting says where its value comes from."),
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
        return line.child(parts::state(th, Status::Running, th.tr("Saving")));
    }
    let Some(resolved) = super::resolved(s, def.key) else {
        return line.child(text::line(th, th.tr("Waiting for the construct"), text::UI).color(th.ink3));
    };
    let words = match &resolved.from {
        None => th.tr("Default").to_owned(),
        Some(from) if *from == level && *from == Level::Global => th.tr("Set everywhere").to_owned(),
        Some(from) if *from == level => localized!(th, "Set for {}", "Definido para {}", place_name(s, from)),
        Some(Level::Global) => th.tr("From everywhere").to_owned(),
        Some(from) => localized!(th, "From {}", "De {}", place_name(s, from)),
    };
    let set_here = resolved.from.as_ref() == Some(&level);
    let line = if def.key.starts_with("slack.") || (def.page == Page::Worktrees && set_here) {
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
            th.tr("the default")
        } else {
            th.tr("the level below")
        };
        line.child(
            parts::Button::new(th.tr("Reset"))
                .tone(Tone::Quiet)
                .build(th)
                .key(format!("reset-{}", def.key))
                .label(localized!(th, "Reset to {to}", "Restablecer a {to}"))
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
    if def.control == Control::Repositories {
        return super::repositories::view(s, th, def).key(format!("setting-{}", def.key));
    }
    let below = match () {
        () if def.page == Page::Worktrees && def.scope == Scope::Device => {
            (current(s, def) != def.default_value()).then(|| {
                parts::Button::new(th.tr("Reset"))
                    .tone(Tone::Quiet)
                    .build(th)
                    .key(format!("reset-{}", def.key))
                    .on_press(move |s: &mut State| s.reset_setting(def.key))
            })
        }
        () if def.page == Page::Worktrees => {
            let level = super::level_for(s, def);
            let unchanged = s.settings.commander.as_ref().is_some_and(|values| {
                let inherited = if level == Level::Global {
                    def.default_value()
                } else {
                    values.resolve(def.key, None, None).value
                };
                values.get(def.key, &level).is_none_or(|v| *v == inherited)
            });
            (!unchanged || super::saving(s, def.key, &level)).then(|| source(s, th, def))
        }
        () if def.key.starts_with("slack.")
            && !super::saving(s, def.key, &Level::Global)
            && super::resolved(s, def.key).is_some_and(|r| r.value == def.default_value()) =>
        {
            None
        }
        () => (def.scope == Scope::Commander).then(|| source(s, th, def)),
    };
    let control = control(s, th, def);
    let r = action_row_with(th, th.tr(def.title), th.tr(def.about), below, control.0)
        .key(format!("setting-{}", def.key));
    match control.1 {
        Some(extra) => col().w_full().child(r).child(extra.px(space::X5).pb(space::X3)),
        None => r,
    }
}

/// A setting's control, and anything it shows under its row (a list of choices).
pub(super) fn control(s: &State, th: &Theme, def: &'static Def) -> (El, Option<El>) {
    let value = current(s, def);
    let key = def.key;
    match def.control {
        Control::Choice(choices) => {
            let on = choices
                .iter()
                .position(|c| Some(c.value) == value.as_str())
                .unwrap_or(0);
            let labels: Vec<&str> = choices.iter().map(|c| th.tr(c.label)).collect();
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
        Control::Toggle => {
            let on = value.as_bool().unwrap_or(false);
            (
                parts::switch(th, &format!("toggle-{key}"), on)
                    .label(th.tr(def.title))
                    .checked(on)
                    .on_press(move |s: &mut State| s.set_setting(key, Some(Value::from(!on)))),
                None,
            )
        }
        Control::Number { min, max, unit } => {
            let n = value.as_i64().unwrap_or(min);
            let step = |delta: i64, label: &'static str, glyph: &str| {
                let to = (n + delta).clamp(min, max);
                parts::Button::new(glyph)
                    .tone(Tone::Secondary)
                    .look(if to == n { Look::Disabled } else { Look::Rest })
                    .build(th)
                    .key(format!("{label}-{key}"))
                    .label(format!("{} {}", th.tr(label), th.tr(def.title)))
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
                        text::figure(th, format!("{n} {}", th.tr(unit_for(unit, n))))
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
                th.tr("None").to_owned()
            } else {
                off.join(", ")
            };
            (text::line(th, words, text::UI).color(th.ink2), None)
        }
        // The models themselves are listed under the row.
        Control::Prices => (
            theme::button(th, "usage-show", th.tr("Open usage"), Tone::Secondary)
                .on_press(|s: &mut State| s.settings_page(Page::Usage)),
            None,
        ),
        Control::Models | Control::Repositories => (el(), None),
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
        .label(th.tr(def.title))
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
            theme::button_keys(
                th,
                &format!("save-{key}"),
                th.tr("Save"),
                Tone::Primary,
                Keys::Return,
            )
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
                        .label(localized!(th, "Use {name}", "Usar {name}"))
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
        (th.tr("Match theme"), Some(Backdrop::Default)),
        (th.tr("Space"), Some(Backdrop::Rise)),
    ];
    all.extend(Picture::ALL.map(|p| (th.tr(p.title()), Some(Backdrop::Photo(p)))));
    all.push(("Lookout", Some(Backdrop::Lookout)));
    all.push((th.tr("None"), None));
    let current = s.appearance.look.backdrop;
    col()
        .key("settings-backdrops")
        .role("radiogroup")
        .label(th.tr("Sidebar backdrop"))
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

fn language_row(th: &Theme) -> El {
    action_row(
        th,
        th.tr("Language"),
        th.tr("Applies to this device."),
        parts::segmented_on(
            th,
            "interface-language",
            &["English", "Español"],
            usize::from(th.language == theme::Language::Spanish),
            |s: &mut State, at| {
                s.set_language(if at == 1 {
                    theme::Language::Spanish
                } else {
                    theme::Language::English
                });
            },
        ),
    )
    .key("setting-interface-language")
}

fn matches_language(query: &str) -> bool {
    let query = query.trim().to_lowercase();
    !query.is_empty()
        && query
            .split_whitespace()
            .all(|word| "language idioma español english".contains(word))
}

fn general(s: &State, th: &Theme) -> Vec<El> {
    let remote = s.machines.connector.as_ref().and_then(|c| c.remote());
    let commander = crate::machines::fleet(s).map(|f| f.commander.clone());
    let talks_to = match (&commander, &remote) {
        (Some(name), None) => localized!(
            th,
            "This app connects to your construct on this Mac ({name}).",
            "Esta aplicación se conecta a tu constructo en este Mac ({name})."
        ),
        (Some(name), Some(_)) => localized!(
            th,
            "This app connects to your construct on {name}.",
            "Esta aplicación se conecta a tu constructo en {name}."
        ),
        (None, _) => th
            .tr("This app is waiting for its construct to answer.")
            .to_owned(),
    };
    let here = commander.unwrap_or_else(|| th.tr("the construct").into());
    vec![
        card(
            th,
            th.tr("This app"),
            vec![
                language_row(th),
                setting_row(s, th, settings::def("editor.default").expect("editor setting")),
                action_row(
                    th,
                    th.tr("Construct"),
                    &talks_to,
                    theme::button(th, "settings-connect", th.tr("Connect to a construct…"), Tone::Secondary)
                        .on_press(State::open_connect),
                ),
            ],
        ),
        // Onboarding: run it again.
        card(
            th,
            th.tr("Setup"),
            vec![action_row(
                th,
                th.tr("Set up again"),
                th.tr("The construct, the agent check, your setup, tools, a project and other machines."),
                theme::button(th, "settings-setup-again", th.tr("Set up again"), Tone::Secondary)
                    .on_press(|s: &mut State| s.onboarding_again()),
            )],
        ),
        card(
            th,
            th.tr("Where settings live"),
            vec![
                action_row(
                    th,
                    th.tr("On this device"),
                    th.tr("Appearance, how the sidebar groups threads, diff layout and where new threads start. Other devices keep their own."),
                    text::line(th, th.tr("Device"), text::FIGURE).color(th.ink3),
                ),
                action_row(
                    th,
                    &localized!(th, "On {here}", "En {here}"),
                    th.tr("Models, providers turned off, tools, branch names and when threads settle. Set everywhere, or for one machine or project, which wins."),
                    text::line(th, th.tr("Construct"), text::FIGURE).color(th.ink3),
                ),
            ],
        ),
        card(
            th,
            th.tr("About"),
            vec![
                row()
                    .key("settings-about")
                    .role("group")
                    .label(th.tr("About FTLL"))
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
                        text::line(th, localized!(th, "Version {}", "Versión {}", env!("CARGO_PKG_VERSION")), text::FIGURE)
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
        .unwrap_or_else(|| th.tr("this machine").into());
    let harness = match (&p.catalog, &p.loading) {
        (Some(catalog), _) => {
            let server = match &catalog.server {
                ftll_protocol::provider::Server::Managed => th.tr("run by FTLL").to_owned(),
                ftll_protocol::provider::Server::External { url } => localized!(th, "at {url}", "en {url}"),
            };
            localized!(
                th,
                "{} on {machine}, {server}.",
                "{} en {machine}, {server}.",
                catalog.harness
            )
        }
        (None, Some(_)) => localized!(
            th,
            "Asking OpenCode on {machine}…",
            "Consultando a OpenCode en {machine}…"
        ),
        (None, None) => localized!(
            th,
            "OpenCode on {machine} hasn't answered.",
            "OpenCode no ha respondido en {machine}."
        ),
    };
    out.push(card(
        th,
        "OpenCode",
        vec![action_row(
            th,
            th.tr("Agent harness"),
            &harness,
            parts::Button::new(th.tr("Refresh"))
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
        out.push(
            card(
                th,
                th.tr("Your providers"),
                if ready.is_empty() {
                    vec![action_row(
                        th,
                        th.tr("No provider yet"),
                        th.tr("Add an account for one below. OpenCode's own free models need no account."),
                        el(),
                    )]
                } else {
                    ready.into_iter().map(|p| provider_row(s, th, p, &off)).collect()
                },
            )
            .key("setting-providers.disabled"),
        );
        out.push(add_provider(s, th, catalog));
    }
    let models: Vec<&'static Def> = settings::on_page(Page::Providers)
        .filter(|def| def.section == "Models" && def.control != Control::Models)
        .collect();
    let mut model_rows: Vec<El> = models.into_iter().map(|def| setting_row(s, th, def)).collect();
    model_rows.extend(custom_models(s, th));
    out.push(card(th, th.tr("Models"), model_rows));
    out.push(card(
        th,
        th.tr("OpenCode server"),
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
        (Status::Offline, th.tr("Turned off").to_owned())
    } else if p.accounts.iter().any(|a| a.problem.is_some() && a.active) {
        (
            Status::Waiting,
            th.tr("Turned on, needs signing in again").to_owned(),
        )
    } else if p.ready {
        (
            Status::Online,
            match p.models.len() {
                1 => th.tr("Turned on, 1 model").to_owned(),
                n => localized!(th, "Turned on, {n} models", "Activado, {n} modelos"),
            },
        )
    } else {
        (Status::Idle, th.tr("Turned on, not signed in").to_owned())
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
                .label(localized!(th, "{} models", "{} modelos", p.name))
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
        .child(add_account_button(th, p, th.tr("Add account"), Tone::Quiet))
        .child({
            let id = id.clone();
            parts::switch(th, &format!("provider-on-{}", p.id), !turned_off)
                .label(localized!(th, "Use {}", "Usar {}", p.name))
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
                            .then(|| text::line(th, th.tr("Free"), text::FIGURE).color(th.ink3)),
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
        .label(th.tr("Find a provider"))
        .placeholder(th.tr("Find a provider"), th.ink3)
        .color(th.ink)
        .single_line()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(space::X3)
        .py(space::X2)
        .on_edit(|s: &mut State| &mut s.settings.providers.filter);
    let input = glass::well(th, row().w_full().center_y(), theme::radius::CONTROL)
        .child(input)
        .children(crate::search::clear_button(
            th,
            "providers-filter",
            &s.settings.providers.filter,
            |s| s.settings.providers.filter = Default::default(),
        ));
    let mut rows = vec![row().w_full().px(space::X5).py(space::X3).child(input)];
    rows.extend(candidates.into_iter().take(ADD_LISTED).map(|p| {
        let how = match super::accounts::sign_in_methods(p).next() {
            Some(m) => m.label.clone(),
            None => th.tr("With an API key").into(),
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
            .child(add_account_button(th, p, th.tr("Add account"), Tone::Secondary))
    }));
    if total == 0 && !filter.is_empty() {
        rows.push(
            text::line(th, th.tr("No matches"), text::UI)
                .key("providers-empty")
                .color(th.ink2)
                .px(space::X5)
                .py(space::X2),
        );
    }
    if total > ADD_LISTED {
        rows.push(
            row().w_full().px(space::X5).py(space::X3).child(
                text::line(
                    th,
                    localized!(
                        th,
                        "{} more; type to find one",
                        "{} más. Escribe para buscar",
                        total - ADD_LISTED
                    ),
                    text::UI,
                )
                .color(th.ink3),
            ),
        );
    }
    card(th, th.tr("Add a provider"), rows)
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
                        th.tr("Remove"),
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
                input(&p.custom, "custom-model", th.tr("Model"), "provider/model")
                    .on_edit(|s: &mut State| &mut s.settings.providers.custom)
                    .on_submit(|s: &mut State, _| s.add_custom_model()),
            )
            .child(
                input(
                    &p.custom_name,
                    "custom-name",
                    th.tr("Name"),
                    th.tr("Name (optional)"),
                )
                .on_edit(|s: &mut State| &mut s.settings.providers.custom_name)
                .on_submit(|s: &mut State, _| s.add_custom_model()),
            )
            .child(
                theme::button(th, "custom-add-go", th.tr("Add"), Tone::Secondary)
                    .on_press(State::add_custom_model),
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
            th.tr("One server for every tool"),
            th.tr("Executor keeps your MCP servers and their keys on the construct, and every machine gets one executor server that finds tools when an agent needs them. Add a server to Executor to sign in to its service there."),
            el(),
        )],
    )];
    if let Some(error) = &t.error {
        out.push(failure(th, "tools-error", error));
    }
    let rows: Vec<El> = match &t.servers {
        None => vec![action_row(
            th,
            th.tr("Asking the construct"),
            th.tr("The catalog shows once it answers."),
            el(),
        )],
        Some(servers) if servers.is_empty() => vec![action_row(
            th,
            th.tr("No servers yet"),
            th.tr("Add one with the command that runs it or its address."),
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
                    Transport::Local { .. } => th.tr("Runs on each machine that uses it"),
                    Transport::Remote { .. } => th.tr("Remote"),
                    Transport::Executor => "Executor",
                };
                let mut facts = vec![
                    kind.to_owned(),
                    localized!(
                        th,
                        "Assigned: {}",
                        "Asignado: {}",
                        tools::where_assigned(s, &levels)
                    ),
                ];
                facts.push(if t.exposed.contains_key(&name) {
                    th.tr("In Executor").into()
                } else {
                    th.tr("Not in Executor").into()
                });
                match t.tested.get(&name) {
                    Some(Ok(n)) => facts.push(localized!(th, "{n} tools", "{n} herramientas")),
                    Some(Err(error)) => {
                        facts.push(localized!(th, "Test failed: {error}", "Falló la prueba: {error}"))
                    }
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
                        theme::button(th, &format!("tool-test-{name}"), th.tr("Test"), Tone::Quiet)
                            .on_press(move |s: &mut State| s.test_tool(&n1)),
                    )
                    .children((!t.exposed.contains_key(&name)).then(|| {
                        theme::button(
                            th,
                            &format!("tool-executor-{name}"),
                            th.tr("Add to Executor"),
                            Tone::Quiet,
                        )
                        .on_press(move |s: &mut State| s.tool_to_executor(&n2))
                    }))
                    .child(
                        theme::button(th, &format!("tool-edit-{name}"), th.tr("Edit"), Tone::Quiet)
                            .on_press(move |s: &mut State| s.edit_tool(&n3)),
                    )
                    .child(
                        theme::button(th, &format!("tool-remove-{name}"), th.tr("Remove"), Tone::Quiet)
                            .on_press(move |s: &mut State| s.remove_tool(&n4)),
                    )
                    .child(
                        parts::Button::new(if assigned {
                            localized!(th, "Assigned for {here}", "Asignado a {here}")
                        } else {
                            localized!(th, "Assign for {here}", "Asignar a {here}")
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
    out.push(card(th, th.tr("Servers"), rows));
    out.push(row().child(
        theme::button(th, "tool-add", th.tr("Add a server"), Tone::Secondary).on_press(State::add_tool),
    ));
    out
}

// Sheets

pub(super) fn notice(th: &Theme, lamp: parts::Lamp, title: &str, detail: &str, action: El) -> El {
    row()
        .role("status")
        .w_full()
        .gap(14.)
        .py(18.)
        .center_y()
        .border_sides([1., 0., 1., 0.], th.line)
        .child(parts::lamp(th, lamp, 7.))
        .child(
            col()
                .min_w(0.)
                .grow(1.)
                .gap(3.)
                .child(
                    text::para(th, title, brand::geist(15., 510., 23.))
                        .color(th.ink)
                        .wrap_anywhere(),
                )
                .child(
                    text::para(th, detail, brand::geist(14., 400., 21.))
                        .color(th.ink2)
                        .wrap_anywhere(),
                ),
        )
        .child(action)
}

pub(super) fn panel(th: &Theme, key: &'static str, title: String, close: fn(&mut State)) -> El {
    col()
        .key(key)
        .role("dialog")
        .label(title.clone())
        // The shared sheet already supplies 24 pt of the 28 pt inset.
        .w(500.)
        .padding(4.)
        .gap(21.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    text::para(th, title, text::IMAGE_TITLE)
                        .color(th.ink)
                        .grow(1.)
                        .min_w(0.),
                )
                .child(
                    parts::icon_button(th, &icon::X, th.tr("Close"))
                        .key(format!("{key}-dismiss"))
                        .on_press(close),
                ),
        )
}

/// Keep the layer until the outgoing sheet releases the glass.
pub fn overlay(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    if s.sidebar.settings
        && let Some(edit) = &s.settings.directory
    {
        let th = &glass::admitted(th, s.appearance.settings);
        let top = (window.1 * 0.168).min(151.);
        let content = super::navigation::directory(s, th, edit, (window.0, window.1 - top));
        let panel = glass::dialog(
            th,
            el().key(SETTINGS_GLASS)
                .on_mount(|s: &mut State, _: &mut rune::Tx| s.admit_settings()),
        )
        .child(
            col()
                .key("settings-directory-body")
                .padding(16.)
                .modal(true, State::close_settings_sheet)
                .child(content),
        );
        return Some(
            glass::float_layer(th, "settings-layer", Some(panel), |place| {
                place.absolute(0., 0.).w_full().h_full().items_center().pt(top)
            })
            .raise(),
        );
    }
    let leaving = s.appearance.blur.holder() == Some(SETTINGS_GLASS);
    if !leaving && !s.settings_sheet_visible() {
        return None;
    }
    let th = glass::admitted(th, s.appearance.settings);
    let th = &th;
    let content = match (&s.settings.providers.sign_in, &s.settings.tools.form) {
        (Some(flow), _) => Some(super::accounts_view::sign_in(s, th, flow)),
        (None, Some(form)) => Some(tool_form(s, th, form)),
        (None, None) if s.settings.usage.edit.is_some() => s
            .settings
            .usage
            .edit
            .as_ref()
            .map(|edit| super::usage::editor(s, th, edit, window)),
        _ if let Some(name) = s.settings.secrets.replacing.as_deref() => {
            Some(super::secrets::replace_sheet(s, th, name))
        }
        _ => super::accounts_view::sheet(s, th),
    };
    Some(widgets::sheet_with(
        th,
        "settings-layer",
        SETTINGS_GLASS,
        content.map(|el| {
            el.max_w((window.0 - 88.).max(200.))
                .max_h((window.1 - 88.).max(120.))
                .scroll(ScrollSpec { stick_bottom: false })
        }),
        State::close_settings_sheet,
        State::admit_settings,
        if s.settings.secrets.replacing.is_some() {
            glass::dialog
        } else {
            glass::sheet
        },
    ))
}

/// Onboarding keeps the sign-in controls inside its account step.
pub(crate) fn sign_in_body(s: &State, th: &Theme, flow: &prov::Flow) -> El {
    let machine = flow
        .machine
        .as_ref()
        .or_else(|| crate::machines::home(s))
        .map_or_else(
            || th.tr("the machine running the construct").to_owned(),
            |m| crate::machines::name_of(s, m),
        );
    let body = col()
        .key("sign-in")
        .role("group")
        .label(localized!(th, "Sign in to {}", "Iniciar sesión en {}", flow.name))
        .gap(space::X4);
    let mut body = body.w_full()
        .child(
            text::line(
                th,
                localized!(th, "Sign in to {}", "Iniciar sesión en {}", flow.name),
                text::READ_STRONG,
            )
            .color(th.ink),
        )
        .child(
            text::para(
                th,
                localized!(th, "OpenCode on {machine} runs the sign-in. The construct keeps the login and gives it to every machine.", "OpenCode inicia la sesión en {machine}. El constructo la guarda y la comparte con todos los equipos."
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
                .child(parts::state(th, Status::Running, th.tr("Starting")))
                .child(row().child(close(th.tr("Cancel"), Tone::Quiet)));
        }
        Step::Waiting(sign_in) => {
            if let Some(code) = &sign_in.code {
                body = body.child(
                    col()
                        .gap(space::X1)
                        .child(text::label(th, th.tr("Your code")).color(th.ink3))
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
                        localized!(th, "{machine} isn't this Mac: open the address on any device and sign in there.", "{machine} no es este Mac. Abre la dirección en cualquier dispositivo e inicia sesión allí."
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
                    th.tr("The browser didn't open. Copy the address instead."),
                ));
            }
            if sign_in.paste {
                body = body.child(
                    text_input(&flow.code, th.text(text::CODE))
                        .key("sign-in-paste")
                        .secure()
                        .label(th.tr("Code from the page"))
                        .placeholder(th.tr("Paste the code the page shows"), th.ink3)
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
                    th.tr("Waiting for you to finish in the browser"),
                ));
            }
            let mut actions = row().gap(space::X2).center_y();
            if local && !sign_in.url.is_empty() {
                actions = actions.child(
                    theme::button_keys(
                        th,
                        "sign-in-open",
                        th.tr("Open the page"),
                        Tone::Primary,
                        Keys::Return,
                    )
                    .on_press_tx(|s: &mut State, tx| s.open_sign_in_page(tx)),
                );
            }
            if sign_in.paste {
                actions = actions.child(
                    theme::button(th, "sign-in-finish", th.tr("Finish"), Tone::Secondary)
                        .on_press(State::submit_sign_in_code),
                );
            }
            body = body.child(actions.child(close(th.tr("Cancel"), Tone::Quiet)));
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
                                localized!(
                                    th,
                                    "Signed in to {}. Every machine gets it.",
                                    "Sesión iniciada en {}. Se compartirá con todos los equipos.",
                                    flow.name
                                ),
                                text::UI,
                            )
                            .color(th.ink),
                        ),
                )
                .child(row().child(close(th.tr("Done"), Tone::Primary)));
        }
        Step::Failed(message) => {
            body = body.child(failure(th, "sign-in-failed", message)).child(
                row()
                    .gap(space::X2)
                    .child(close(th.tr("Close"), Tone::Quiet))
                    .children(flow.start.is_some().then(|| {
                        theme::button(th, "sign-in-again", th.tr("Try again"), Tone::Secondary)
                            .on_press(State::retry_sign_in)
                    })),
            );
        }
        Step::Expired => {
            body = body
                .child(
                    text::para(
                        th,
                        th.tr("The sign-in ran out of time or was cancelled."),
                        text::UI,
                    )
                    .color(th.ink2),
                )
                .child(row().child(close(th.tr("Close"), Tone::Quiet)));
        }
    }
    body
}

fn tool_form(s: &State, th: &Theme, form: &tools::Form) -> El {
    use super::accounts;
    use ftll_design::theme::brand;
    let adding = form.editing.is_none();
    let saving = form.saving.is_some();
    let title = match &form.editing {
        Some(entry) => localized!(th, "Edit {}", "Editar {}", entry.server.name),
        None => localized!(th, "Add an MCP server", "Añadir un servidor MCP"),
    };
    let input = |edit: &rune::TextEdit, key: &str, label: &str, placeholder: &str| {
        text_input(
            edit,
            th.text(if key == "tool-form-name" {
                brand::geist(14., 400., 22.)
            } else {
                brand::mono(14., 400., 22.)
            }),
        )
        .key(key.to_owned())
        .single_line()
        .label(label.to_owned())
        .placeholder(placeholder, th.ink3)
        .color(th.ink)
        .w_full()
        .min_h(44.)
        .px(14.)
        .py(11.)
        .radius(brand::RADIUS_FIELD)
        .fill(th.well)
        .border(1., th.line_strong)
    };
    let field = |label: &str, control: El| {
        col()
            .w_full()
            .gap(8.)
            .child(text::line(th, label, brand::geist(14., 500., 21.)).color(th.ink))
            .child(control)
            .disabled(saving)
    };
    let (target, example) = if form.remote {
        (th.tr("Server URL"), "https://tools.example.com/mcp")
    } else {
        (th.tr("Command"), "npx -y @modelcontextprotocol/server-github")
    };
    let machines = accounts::fleet_machines(s);
    col()
        .key("tool-form")
        .role("dialog")
        .label(title.clone())
        .w(500.)
        .padding(4.)
        .gap(21.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    text::para(th, title, brand::geist(24., 480., 36.))
                        .color(th.ink)
                        .grow(1.)
                        .shrink()
                        .wrap_anywhere(),
                )
                .child(
                    parts::icon_button(th, &icon::X, th.tr("Close"))
                        .key("tool-form-close")
                        .on_press(State::close_settings_sheet),
                ),
        )
        .children(adding.then(|| {
            field(
                th.tr("Name"),
                input(&form.name, "tool-form-name", th.tr("Name"), "github")
                    .on_edit_opt(|s: &mut State| Some(&mut s.settings.tools.form.as_mut()?.name)),
            )
        }))
        .child(field(
            th.tr("Transport"),
            parts::segmented_on(
                th,
                "tool-transport",
                &["HTTP", "Local"],
                usize::from(!form.remote),
                |s: &mut State, index| {
                    if let Some(form) = &mut s.settings.tools.form {
                        form.remote = index == 0;
                        form.error = None;
                    }
                },
            ),
        ))
        .child(field(
            target,
            input(&form.target, "tool-form-target", target, example)
                .on_edit_opt(|s: &mut State| Some(&mut s.settings.tools.form.as_mut()?.target))
                .on_submit(|s: &mut State, _| s.save_tool()),
        ))
        .children((adding && !machines.is_empty()).then(|| {
            col()
                .w_full()
                .gap(13.)
                .disabled(saving)
                .children(machines.into_iter().map(|(id, name)| {
                    let on = form.machines.contains(&id);
                    row()
                        .key(format!("tool-machine-{id}"))
                        .role("checkbox")
                        .checked(on)
                        .label(name.clone())
                        .focusable(true)
                        .hit()
                        .center_y()
                        .gap(10.)
                        .w_full()
                        .child(
                            row()
                                .size(16., 16.)
                                .center()
                                .radius(theme::radius::CHIP)
                                .border(1., if on { th.ink } else { th.line_strong })
                                .children(on.then(|| {
                                    row()
                                        .size(16., 16.)
                                        .center()
                                        .radius(theme::radius::CHIP)
                                        .fill(th.ink)
                                        .child(icon::small(&icon::CHECK, th.base))
                                })),
                        )
                        .child(
                            text::clipped(th, name, brand::geist(14., 400., 22.))
                                .color(th.ink)
                                .grow(1.)
                                .shrink()
                                .w(0.),
                        )
                        .on_press(move |s: &mut State| {
                            if let Some(form) = &mut s.settings.tools.form {
                                if let Some(i) = form.machines.iter().position(|m| m == &id) {
                                    form.machines.remove(i);
                                } else {
                                    form.machines.push(id.clone());
                                }
                            }
                        })
                }))
        }))
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "Keep keys in your construct’s secrets. Leave them out of the URL or command.",
                    "Guarda las claves en los secretos del constructo. Omítelas en la URL o el comando."
                ),
                text::UI,
            )
            .color(th.ink3),
        )
        .children(
            form.error
                .as_ref()
                .map(|error| failure(th, "tool-form-error", error)),
        )
        .child(
            parts::sheet_actions(th)
                .child(
                    theme::button_keys(
                        th,
                        "tool-form-cancel",
                        th.tr("Cancel"),
                        Tone::Quiet,
                        Keys::Text("esc"),
                    )
                    .on_press(State::close_settings_sheet),
                )
                .child(
                    parts::Button::new(if adding {
                        th.tr("Add server")
                    } else {
                        th.tr("Save")
                    })
                    .tone(Tone::Primary)
                    .keys(Keys::Return)
                    .look(if saving { Look::Busy } else { Look::Rest })
                    .build(th)
                    .key("tool-form-save")
                    .on_press(State::save_tool),
                ),
        )
}
