//! Paper 06. Both sources share the destination, the submit action and one GitHub list.

use crate::theme::font;
use ftll_design::theme::brand::{self, geist, palette};
use ftll_protocol::repos::RepoKey;
use rune::{El, ScrollSpec, col, el, row, text_input};

use super::{
    Keys, Look, State, Theme, Tone, Translate, failed_line, glass, icon, motion, parts, radius, space, text,
    theme,
};
use crate::scripts::CloneDialog;

const GAP: f32 = 22.;
const ROW: f32 = 52.;

pub(super) fn sheet(s: &State, th: &Theme, dialog: &CloneDialog, window: (f32, f32)) -> El {
    let title = th.tr("Add a repo");
    let tabs = row()
        .role("tablist")
        .label(title)
        .w_full()
        .h(54.)
        .gap(space::X6)
        .border_sides(glass::BOTTOM, th.line)
        .child(tab(
            th,
            "clone-paste",
            localized!(th, "Paste a URL", "Pegar una URL"),
            !dialog.github,
            false,
        ))
        .child(tab(th, "clone-github", "GitHub".into(), dialog.github, true));
    let go = parts::Button::new(th.tr("Add repo"))
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(if dialog.starting.is_some() {
            Look::Busy
        } else if dialog.address().is_none() {
            Look::Disabled
        } else {
            Look::Rest
        })
        .build(th)
        .key("clone-go")
        .on_press(State::start_clone);
    // The shared sheet owns 24 pt on each side. Paper adds four more here.
    col()
        .key("clone-dialog")
        .role("dialog")
        .label(title)
        .w((window.0 - 80.).min(570. - 2. * space::X6))
        .padding(space::X1)
        .gap(GAP)
        .child(
            row()
                .w_full()
                .center_y()
                .child(text::line(th, title, text::SHEET_TITLE).color(th.ink).grow(1.))
                .child(
                    parts::icon_button(th, &icon::X, th.tr("Close"))
                        .key("clone-close")
                        .on_press(State::close_clone),
                ),
        )
        .child(tabs)
        .child(
            col()
                .key("clone-body")
                .w_full()
                .max_h((window.1 - 290.).max(88.))
                .scroll(ScrollSpec { stick_bottom: false })
                .child(
                    col()
                        .w_full()
                        .gap(GAP)
                        .child(if dialog.github {
                            github(s, th, dialog)
                        } else {
                            address(s, th, dialog)
                        })
                        .children(destination(s, th, dialog))
                        .children(dialog.error.clone().map(|e| failed_line(th, "clone-error", e))),
                ),
        )
        .child(
            parts::sheet_actions(th)
                .pt(18.)
                .gap(10.)
                .children(s.scripts.clones.iter().find(|job| !job.state.ended()).map(|job| {
                    let id = job.id.clone();
                    theme::button(th, "clone-show", th.tr("Show progress"), Tone::Quiet)
                        .on_press(move |s: &mut State| s.follow_clone(id.clone()))
                }))
                .child(
                    theme::button(th, "clone-into", th.tr("Clone into…"), Tone::Quiet)
                        .on_press(State::choose_clone_folder),
                )
                .child(el().grow(1.))
                .child(
                    theme::button(th, "clone-cancel", th.tr("Cancel"), Tone::Quiet)
                        .on_press(State::close_clone),
                )
                .child(go),
        )
}

fn tab(th: &Theme, key: &'static str, name: String, selected: bool, github: bool) -> El {
    let button =
        row()
            .key(key)
            .role("tab")
            .label(name.clone())
            .a11y_selected(selected)
            .focusable(true)
            .hit()
            .center_y()
            .h_full()
            .child(
                text::line(th, name, geist(14., if selected { 550. } else { 400. }, 21.))
                    .color(if selected { th.ink } else { th.ink3 }),
            )
            .on_press(move |s: &mut State| {
                if let Some(d) = &mut s.scripts.clone
                    && d.github != github
                    && d.starting.is_none()
                {
                    d.github = github;
                    d.error = None;
                }
            });
    if selected {
        button.child(el().pin(Some(0.), None, Some(0.), Some(0.)).h(2.).fill(th.ink))
    } else {
        motion::hover(button, th.hover)
    }
}

pub(super) fn field(th: &Theme) -> El {
    row()
        .w_full()
        .center_y()
        .px(14.)
        .gap(space::X3)
        .min_h(44.)
        .fill(th.well)
        .border(1., palette(th).input)
        .radius(brand::RADIUS_FIELD)
}

fn address(s: &State, th: &Theme, d: &CloneDialog) -> El {
    let label = localized!(th, "Repository URL", "URL del repositorio");
    let edit = text_input(&d.url, th.text(font::CODE))
        .key("clone-url")
        .autofocus()
        .label(label.clone())
        .placeholder(th.tr("https://github.com/owner/name or owner/name"), th.ink3)
        .color(th.ink)
        .grow(1.)
        .shrink()
        .w(0.)
        .py(11.)
        .single_line()
        .on_edit(|s: &mut State| match &mut s.scripts.clone {
            Some(d) => &mut d.url,
            None => &mut s.git.scratch,
        })
        .on_submit(|s: &mut State, _| s.start_clone());
    let host = crate::connection::commander(s);
    let preview = ftll_protocol::repo::github_url(&d.url.text)
        .and_then(|url| RepoKey::remote(&url))
        .map(|key| {
            // A parseable URL alone says nothing about visibility or the host's access.
            let found = d
                .repos
                .iter()
                .find(|r| RepoKey::remote(&r.url).as_ref() == Some(&key));
            let name = found.map_or(key.short(), |r| r.name.as_str()).replace('/', " / ");
            row()
                .key("clone-preview")
                .w_full()
                .center_y()
                .gap(space::X3)
                .children(found.map(|_| el().size(7., 7.).fill(th.live)))
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .w(0.)
                        .gap(space::X1)
                        .child(text::clipped(th, name, geist(16., 520., 24.)).color(th.ink))
                        .children(found.map(|repo| {
                            let mut detail = visibility(th, repo.private).to_owned();
                            if let Some(branch) = &repo.default_branch {
                                detail.push_str(&format!(" · {branch}"));
                            }
                            text::clipped(th, detail, geist(13., 400., 20.)).color(th.ink3)
                        })),
                )
                .children(found.map(|_| {
                    text::clipped(
                        th,
                        localized!(th, "Accessible on {host}", "Accesible en {host}"),
                        geist(13., 400., 20.),
                    )
                    .color(th.live)
                    .shrink()
                }))
        });
    col().w_full().gap(GAP)
        .child(col().w_full().gap(space::X2)
            .child(text::line(th,label,geist(14.,500.,21.)).color(th.ink))
            .child(field(th).child(edit)))
        .children(preview)
        .children(d.retry_at.and_then(|_| note(s,th,d)))
        .child(text::para(th,localized!(th,
            "{host} keeps a mirror of this repo. Other machines fetch it from {host} when a thread starts.",
            "{host} guarda una copia de este repositorio. Los demás equipos la obtienen de {host} al iniciar un hilo."
        ),geist(14.,400.,21.)).key("clone-where").color(th.ink3))
}

fn visibility(th: &Theme, private: bool) -> &'static str {
    if private {
        th.tr("Private")
    } else {
        th.tr("Public")
    }
}

fn updated(th: &Theme, today: &jiff::Zoned, at: i64) -> Option<String> {
    let now = today.timestamp().as_millisecond();
    let date = jiff::Timestamp::from_millisecond(at)
        .ok()?
        .to_zoned(today.time_zone().clone());
    if date.date() == today.date() {
        if now.saturating_sub(at) < 60_000 {
            return Some(localized!(th, "updated just now", "actualizado ahora"));
        }
        let ago = crate::sidebar::threads::ago(th.language, now, at);
        return Some(localized!(th, "updated {ago} ago", "actualizado hace {ago}"));
    }
    if date.date().tomorrow().ok() == Some(today.date()) {
        return Some(localized!(th, "updated yesterday", "actualizado ayer"));
    }
    let format = match (th.language, date.year() == today.year()) {
        (theme::Language::English, true) => "%b %-d",
        (theme::Language::English, false) => "%b %-d, %Y",
        (theme::Language::Spanish, true) => "%d/%m",
        (theme::Language::Spanish, false) => "%d/%m/%Y",
    };
    let stamp = date.strftime(format);
    Some(localized!(th, "updated {stamp}", "actualizado el {stamp}"))
}

fn github(s: &State, th: &Theme, d: &CloneDialog) -> El {
    // A list shared by several owners must keep owner/name to disambiguate forks.
    let owner = d
        .repos
        .first()
        .and_then(|repo| repo.name.split_once('/'))
        .map(|(o, _)| o)
        .filter(|owner| {
            d.repos
                .iter()
                .all(|r| r.name.split_once('/').is_some_and(|(o, _)| o == *owner))
        });
    let hint = match owner {
        Some(owner) => localized!(
            th,
            "Search {owner} repositories",
            "Buscar repositorios de {owner}"
        ),
        None => localized!(th, "Search GitHub repositories", "Buscar repositorios de GitHub"),
    };
    let today = jiff::Timestamp::from_millisecond(s.sidebar.now())
        .ok()
        .map(|now| now.to_zoned(jiff::tz::TimeZone::system()));
    let query = text_input(&d.query, th.text(geist(14., 400., 22.)))
        .key("clone-query")
        .autofocus()
        .label(hint.clone())
        .placeholder(hint, th.ink3)
        .color(th.ink)
        .grow(1.)
        .shrink()
        .w(0.)
        .py(11.)
        .single_line()
        .on_edit(|s: &mut State| match &mut s.scripts.clone {
            Some(d) => &mut d.query,
            None => &mut s.git.scratch,
        })
        .on_submit(|s: &mut State, _| s.start_clone());
    let rows = d.matches().map(|repo| {
        let url = repo.url.clone();
        let selected = d.picked.as_ref() == Some(&url);
        let name = if owner.is_some() {
            repo.name.rsplit('/').next().unwrap_or(&repo.name)
        } else {
            &repo.name
        };
        let mut detail = visibility(th, repo.private).to_owned();
        if let Some(when) = repo.updated_at.and_then(|at| updated(th, today.as_ref()?, at)) {
            detail.push_str(&format!(" · {when}"));
        }
        let mut radio = row()
            .size(14., 14.)
            .center()
            .radius(radius::pill(14.))
            .border(1., if selected { th.live } else { th.ink3 });
        if selected {
            radio = radio.child(el().size(7., 7.).radius(radius::pill(7.)).fill(th.live));
        }
        motion::hover(
            row()
                .key(format!("clone-repo-{}", repo.name))
                .role("radio")
                .checked(selected)
                .label(repo.name.clone())
                .help(repo.description.clone())
                .focusable(true)
                .hit()
                .w_full()
                .h(ROW)
                .center_y()
                .gap(space::X3)
                .border_sides(glass::TOP, th.line),
            th.hover,
        )
        .child(radio)
        .child(
            text::clipped(th, name, geist(15., 500., 23.))
                .color(th.ink)
                .grow(1.)
                .shrink()
                .w(0.),
        )
        .child(
            text::clipped(th, detail, geist(13., 400., 20.))
                .color(th.ink3)
                .shrink(),
        )
        .on_press(move |s: &mut State| s.pick_repo(url.clone()))
    });
    col()
        .w_full()
        .gap(GAP)
        .child(field(th).child(icon::icon(&icon::SEARCH, th.ink3)).child(query))
        .child(
            col()
                .key("clone-repos")
                .role("radiogroup")
                .label("GitHub")
                .w_full()
                .min_h(160.)
                .children(rows)
                .children(note(s, th, d)),
        )
}

fn note(s: &State, th: &Theme, dialog: &CloneDialog) -> Option<El> {
    let picker_note = match (dialog.retry_at, &dialog.repos_why, dialog.matches().next()) {
        (Some(at), _, _) if at > s.sidebar.now() => Some(localized!(
            th,
            "GitHub limited requests until {}. Paste an address or type owner/name to add a repo now.",
            "GitHub limitó las solicitudes hasta las {}. Pega una dirección o escribe propietario/nombre para añadir un repositorio ahora.",
            crate::sidebar::threads::clock(at)
        )),
        (Some(_), _, _) => Some(localized!(
            th,
            "Reopen this sheet to load the GitHub list, or type owner/name.",
            "Vuelve a abrir este panel para cargar la lista de GitHub o escribe propietario/nombre."
        )),
        (_, Some(why), _) => Some(why.clone()),
        (_, None, None) if dialog.asking_repos.is_some() => {
            Some(th.tr("Loading GitHub repositories…").to_owned())
        }
        (_, None, None) if dialog.repos.is_empty() => Some(
            th.tr("No GitHub repositories found. Paste a repository address.")
                .to_owned(),
        ),
        (_, None, None) => Some(th.tr("No matches").to_owned()),
        _ => None,
    };
    picker_note.map(|note| {
        text::para(th, note, text::UI)
            .key("clone-repos-note")
            .color(th.ink3)
    })
}

fn destination(s: &State, th: &Theme, dialog: &CloneDialog) -> Option<El> {
    // Machines, when there is more than one to choose from.
    let machines: Vec<(Option<ftll_protocol::MachineId>, String)> = s
        .store
        .fleet
        .as_ref()
        .map(|fleet| {
            fleet
                .machines
                .iter()
                .filter(|m| m.machine.status == ftll_protocol::machine::MachineStatus::Online)
                .map(|m| (Some(m.machine.id.clone()), m.machine.display_name().to_owned()))
                .collect()
        })
        .unwrap_or_default();
    let home = s.store.fleet.as_ref().and_then(|f| f.home.clone());
    (machines.len() > 1).then(|| {
        // No choice made: the home machine, where a new project goes by default.
        let on = machines
            .iter()
            .position(|(id, _)| dialog.machine == *id || (dialog.machine.is_none() && *id == home))
            .unwrap_or(0);
        let names: Vec<&str> = machines.iter().map(|(_, name)| name.as_str()).collect();
        let ids: Vec<Option<ftll_protocol::MachineId>> = machines.iter().map(|(id, _)| id.clone()).collect();
        row()
            .key("clone-machines")
            .w_full()
            .gap(space::X3)
            .center_y()
            .child(text::line(th, th.tr("On"), text::UI).color(th.ink2))
            .child(parts::segmented_with(
                th,
                "clone-machine",
                &names,
                on,
                move |s: &mut State, i| s.clone_on(ids[i].clone()),
            ))
    })
}
