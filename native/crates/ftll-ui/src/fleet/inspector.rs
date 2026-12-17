//! Machines and the thread panel share one selection and log reader.

use ftll_design::theme::brand;
use ftll_protocol::build::LOG_PAGE;
use ftll_protocol::fleet::{Build, BuildState};
use rune::{Align, El, ScrollSpec, Side, col, el, row};

use super::{LogPage, builds, hosts, view};
use crate::app::State;
use crate::i18n::Translate;
use crate::machines::name_of;
use crate::theme::parts::{Keys, Lamp, Tone};
use crate::theme::{self, Theme, glass, icon, motion, parts, size, space, text};

fn shown(s: &State, thread: bool) -> impl Iterator<Item = &Build> {
    builds(s).iter().filter(move |b| {
        if thread {
            Some(&b.thread) == s.selected.as_ref()
        } else {
            s.fleet
                .build_host
                .as_ref()
                .is_none_or(|host| b.host.as_ref() == Some(host))
        }
    })
}

impl State {
    pub(crate) fn select_build(&mut self, thread: bool) {
        if shown(self, thread).any(|b| self.fleet.open_log.as_ref() == Some(&b.id)) {
            return;
        }
        let first = shown(self, thread)
            .min_by_key(|b| (b.state.is_done(), b.state == BuildState::Queued))
            .map(|b| b.id.clone());
        if let Some(id) = first.or_else(|| self.fleet.open_log.clone()) {
            self.toggle_build_log(id);
        }
    }
}

pub(super) fn shows_time(s: &State) -> bool {
    let thread = !s.machines.open && s.git.open && s.git.tab == crate::git::Tab::Builds;
    let fleet = s.machines.open && s.fleet.tab == super::Tab::Builds;
    (thread || fleet) && shown(s, thread).any(|b| b.state == BuildState::Running)
}

fn all(th: &Theme) -> String {
    localized!(th, "All machines", "Todos los equipos")
}

pub fn menu(s: &State, th: &Theme) -> Option<El> {
    if !s.machines.open || !s.fleet.host_menu || s.fleet.tab != super::Tab::Builds {
        return None;
    }
    let mut ids: Vec<_> = hosts(s)
        .into_iter()
        .filter_map(|(id, h)| h.roles.build.then_some(id))
        .collect();
    ids.extend(builds(s).iter().filter_map(|b| b.host.as_ref()));
    ids.sort();
    ids.dedup();
    let choices = std::iter::once(None)
        .chain(ids.into_iter().cloned().map(Some))
        .map(|id| {
            let (key, label) = match &id {
                Some(id) => (format!("build-host-{id}"), name_of(s, id)),
                None => ("build-host-all".into(), all(th)),
            };
            parts::menu_row(th, &label, id == s.fleet.build_host, false, None)
                .key(key)
                .on_press(move |s: &mut State| {
                    s.fleet.host_menu = false;
                    s.fleet.build_host.clone_from(&id);
                    s.select_build(false);
                })
        });
    let list = col()
        .w_full()
        .max_h(size::ROW * 6.)
        .scroll(ScrollSpec { stick_bottom: false })
        .children(choices);
    Some(
        crate::widgets::below_picker(
            th,
            parts::menu(&th.solid(true), "build-host-menu", vec![list]).w(size::MENU),
        )
        .anchored_fit("build-host", Side::Bottom, Align::End, space::X1)
        .raise()
        .modal(true, |s: &mut State| s.fleet.host_menu = false),
    )
}

fn header(s: &State, th: &Theme) -> El {
    let p = brand::palette(th);
    let count = hosts(s)
        .iter()
        .filter(|(id, h)| h.roles.build && s.fleet.build_host.as_ref().is_none_or(|pick| pick == *id))
        .count();
    let running = shown(s, false)
        .filter(|b| matches!(b.state, BuildState::Running | BuildState::Syncing))
        .count();
    let hosts = if count == 1 {
        localized!(th, "1 host", "1 equipo")
    } else {
        localized!(th, "{count} hosts", "{count} equipos")
    };
    let label = s
        .fleet
        .build_host
        .as_ref()
        .map_or_else(|| all(th), |id| name_of(s, id));
    row()
        .w_full()
        .gap(12.)
        .center_y()
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(6.)
                .child(text::line(th, th.tr("Builds"), brand::PAGE_TITLE).color(p.foreground))
                .child(
                    text::line(
                        th,
                        localized!(th, "{hosts} · {running} running", "{hosts} · {running} en curso"),
                        brand::geist(15., 400., 23.),
                    )
                    .key("build-summary")
                    .color(p.muted_foreground),
                ),
        )
        .child(
            parts::picker(th, &label)
                .key("build-host")
                .focusable(true)
                .press_on_return()
                .on_press(|s: &mut State| s.fleet.host_menu = true),
        )
}

fn title(b: &Build) -> &str {
    b.target.as_deref().unwrap_or(&b.command)
}

fn elapsed(s: &State, b: &Build) -> String {
    let end = b.ended_at.unwrap_or_else(|| s.sidebar.now());
    let seconds = end.saturating_sub(b.started_at.unwrap_or(b.queued_at)).max(0) / 1000;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn source(s: &State, th: &Theme, b: &Build) -> String {
    let project = crate::sidebar::project_label(s, &b.project).unwrap_or_else(|| b.project.to_string());
    let branch = s
        .store
        .git
        .get(&b.thread)
        .filter(|git| git.head.as_ref().is_some_and(|head| b.commit.starts_with(head)))
        .and_then(|git| git.branch.as_deref());
    let source = match branch {
        Some(branch) => format!("{project}/{branch}"),
        _ if !b.commit.is_empty() => format!("{project}/{}", b.commit.get(..7).unwrap_or(&b.commit)),
        _ => project,
    };
    let source = if b.dirty {
        localized!(th, "{source} with changes", "{source} con cambios")
    } else {
        source
    };
    if let Some(host) = &b.host {
        let on = super::ran_on(s, &b.thread, host, ftll_protocol::fleet::Work::Build);
        localized!(th, "{source} on {on}", "{source} en {on}")
    } else {
        source
    }
}

fn build_row(s: &State, th: &Theme, b: &Build) -> El {
    let p = brand::palette(th);
    let id = &b.id;
    let open = s.fleet.open_log.as_ref() == Some(id);
    let (lamp, state, ink) = match b.state {
        _ if b.cancelling && !b.state.is_done() => {
            (Lamp::Signal, localized!(th, "Stopping", "Deteniendo"), p.signal)
        }
        BuildState::Queued => (Lamp::Off, th.tr("Queued").into(), p.muted_foreground),
        BuildState::Syncing => (Lamp::Live, th.tr("Sending the code").into(), p.muted_foreground),
        BuildState::Running => (Lamp::Live, elapsed(s, b), p.muted_foreground),
        BuildState::Succeeded => (Lamp::Live, localized!(th, "Passed", "Correcta"), p.live),
        BuildState::Failed => (Lamp::Signal, th.tr("Failed").into(), p.destructive),
        BuildState::Cancelled => (Lamp::Offline, th.tr("Cancelled").into(), p.muted_foreground),
        BuildState::Lost => (Lamp::Fault, th.tr("Lost with its host").into(), p.destructive),
    };
    let meta = source(s, th, b);
    let hint = format!("{} · {}\n{}", view::thread_title(s, &b.thread), meta, b.command);
    let time = text::line(th, state, brand::mono(12., 400., 18.)).color(ink);
    let badge = if b.state.is_done() {
        row()
            .px(8.)
            .py(3.)
            .radius(theme::radius::EXCERPT)
            .border(1., p.border)
            .child(time)
    } else {
        row().child(time)
    };
    let pick = b.id.clone();
    let toggle = row()
        .key(format!("build-log-toggle-{id}"))
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h_full()
        .center_y()
        .gap(13.)
        .hit()
        .role("button")
        .label(title(b))
        .checked(open)
        .focusable(true)
        .press_on_return()
        .help(hint)
        .on_press(move |s: &mut State| s.toggle_build_log(pick.clone()))
        .child(row().size(11., 11.).child(motion::swap(
            &format!("build-lamp-{id}"),
            format!("{lamp:?}"),
            parts::lamp(th, lamp, 7.),
        )))
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(
                    text::clipped(th, title(b), brand::geist(15., 500., 23.))
                        .key(format!("build-title-{id}"))
                        .color(p.foreground),
                )
                .child(motion::words(
                    th,
                    text::clipped(th, meta, brand::geist(13., 400., 20.))
                        .key(format!("build-meta-{id}.{:?}", b.state))
                        .color(p.muted_foreground),
                )),
        )
        .child(motion::replace(
            badge.key(format!("build-state-{id}.{:?}", b.state)),
        ));
    row()
        .key(format!("build-{id}"))
        .w_full()
        .h(67.)
        .center_y()
        .gap(9.)
        .border_sides(glass::TOP, p.border)
        .child(motion::hover(toggle, th.hover))
        .children((!open && !b.state.is_done() && !b.cancelling).then(|| {
            let stop = b.id.clone();
            parts::icon_button(th, &icon::X, &localized!(th, "Stop build", "Detener compilación"))
                .key(format!("build-cancel-{id}"))
                .on_press(move |s: &mut State| s.cancel_build(stop.clone()))
        }))
}

fn page_view(th: &Theme, b: &Build, page: &LogPage) -> El {
    let p = brand::palette(th);
    let after = page.next;
    let previous = page.from.saturating_sub(LOG_PAGE).max(page.base);
    let range = format!("{}–{} / {}", page.from, after, page.len.max(b.log_len));
    col()
        .w_full()
        .gap(12.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.)
                .flex_wrap()
                .child(
                    theme::button(
                        th,
                        "build-log-back",
                        &localized!(th, "Back to build", "Volver a la compilación"),
                        Tone::Quiet,
                    )
                    .on_press(|s: &mut State| {
                        s.fleet.page = None;
                        s.fleet.page_request = None;
                    }),
                )
                .child(text::line(th, range, brand::mono(12., 400., 18.)).color(p.muted_foreground))
                .child(el().grow(1.))
                .children((page.from > page.base).then(|| {
                    theme::button(th, "build-log-previous", th.tr("Previous"), Tone::Secondary)
                        .on_press(move |s: &mut State| s.log_page(previous))
                }))
                .children((after < page.len.max(b.log_len)).then(|| {
                    theme::button(th, "build-log-next", th.tr("Next"), Tone::Secondary)
                        .on_press(move |s: &mut State| s.log_page(after))
                })),
        )
        .children((page.base != 0).then(|| {
            text::caption(
                th,
                localized!(
                    th,
                    "Earlier output is no longer available.",
                    "La salida anterior ya no está disponible."
                ),
            )
            .color(p.muted_foreground)
        }))
        .child(
            col()
                .w_full()
                .h(410.)
                .key(format!("build-page-scroll-{}", page.from))
                .scroll(ScrollSpec { stick_bottom: false })
                .fill(p.well)
                .border(1., p.border)
                .radius(brand::RADIUS_FIELD)
                .child(
                    text::para(th, page.text.clone(), brand::CODE)
                        .key(format!("build-page-{}", page.from))
                        .padding(14.)
                        .color(p.foreground),
                ),
        )
}

fn detail(s: &State, th: &Theme, b: &Build, thread: bool) -> El {
    let p = brand::palette(th);
    let id = &b.id;
    let mut host = b
        .host
        .as_ref()
        .map_or_else(|| th.tr("Queued").to_owned(), |id| name_of(s, id));
    if !thread && b.started_at.is_some() {
        host.push_str(&format!(" · {}", elapsed(s, b)));
    }
    let head = row()
        .w_full()
        .center_y()
        .gap(12.)
        .child(
            text::clipped(th, title(b), brand::SECTION)
                .color(p.foreground)
                .grow(1.)
                .shrink(),
        )
        .child(
            text::clipped(th, host, brand::mono(12., 400., 18.))
                .shrink()
                .color(p.muted_foreground),
        );
    let mut body = col()
        .key(format!("build-log-{id}"))
        .w_full()
        .gap(if thread { 18. } else { 13. })
        .child(head);
    if let Some(page) = &s.fleet.page {
        return body.child(page_view(th, b, page));
    }
    let lines = s.fleet.logs.get(id).map_or(&[][..], Vec::as_slice);
    let lines = lines.strip_suffix(&[String::new()]).unwrap_or(lines);
    let mut log = col()
        .w_full()
        .gap(5.)
        .padding(16.)
        .fill(p.well)
        .border(1., p.border)
        .radius(brand::RADIUS_FIELD)
        .child(
            text::clipped(th, format!("$ {}", b.command), brand::CODE)
                .key(format!("build-command-{id}"))
                .help(b.command.clone())
                .color(p.muted_foreground),
        )
        .children(
            lines
                .iter()
                .enumerate()
                .skip(lines.len().saturating_sub(3))
                .map(|(n, line)| {
                    motion::replace(
                        text::clipped(th, line.clone(), brand::CODE)
                            .key(format!("build-log-line-{id}-{n}"))
                            .color(p.foreground),
                    )
                }),
        );
    if let Some(counts) = b.progress.filter(|c| c.total > 0 && c.completed <= c.total) {
        let completed = counts.completed;
        let total = counts.total;
        let percent = (100 * u64::from(completed) / u64::from(total)) as u8;
        body = body.child(parts::target_progress(th, percent));
        log = log.child(motion::replace(
            text::line(
                th,
                localized!(
                    th,
                    "{completed} of {total} targets complete",
                    "{completed} de {total} objetivos completados"
                ),
                brand::CODE,
            )
            .key(format!("build-progress-{id}.{completed}-{total}"))
            .color(p.live),
        ));
    } else if lines.is_empty() {
        log = log.child(
            text::caption(th, th.tr("Nothing printed yet"))
                .key(format!("build-log-empty-{id}"))
                .color(p.muted_foreground),
        );
    }
    if let Some(error) = b.error.clone().or_else(|| {
        b.exit_code
            .filter(|code| *code != 0)
            .map(|code| localized!(th, "Failed with exit code {code}", "Falló con el código {code}"))
    }) {
        log = log.child(text::para(th, error, brand::CODE).color(p.destructive));
    }
    let artifacts = b.artifacts.iter().enumerate().map(|(n, a)| {
        text::clipped(
            th,
            format!("{}  {}", a.path, view::size_words(a.size)),
            brand::CODE,
        )
        .key(format!("build-artifact-{id}-{n}"))
        .help(a.path.clone())
        .color(p.foreground)
    });
    let stop = (!b.state.is_done() && !b.cancelling).then(|| {
        let id = id.clone();
        theme::button(
            th,
            &format!("build-cancel-{id}"),
            &localized!(th, "Stop build", "Detener compilación"),
            Tone::Quiet,
        )
        .on_press(move |s: &mut State| s.cancel_build(id.clone()))
    });
    let full = theme::button_keys(
        th,
        "build-full-log",
        &localized!(th, "Open full log", "Abrir registro completo"),
        Tone::Primary,
        Keys::Return,
    )
    .press_on_return()
    .on_press(|s: &mut State| s.log_page(0));
    body.child(log).children(artifacts).child(
        row()
            .w_full()
            .pt(16.)
            .gap(9.)
            .center_y()
            .flex_wrap()
            .border_sides(glass::TOP, p.border)
            .child(el().grow(1.))
            .children(stop)
            .child(full),
    )
}

pub fn view(s: &State, th: &Theme, thread: bool) -> El {
    let mut body = if thread {
        col()
            .key("thread-builds")
            .w_full()
            .padding(24.)
            .gap(18.)
            .scroll(ScrollSpec { stick_bottom: false })
    } else {
        col().key("builds").w_full().gap(21.).child(header(s, th))
    };
    if let Some(error) = &s.fleet.error {
        body = body.child(text::para(th, error.clone(), brand::BODY).color(brand::palette(th).destructive));
    }
    let mut list: Vec<_> = shown(s, thread).collect();
    if list.is_empty() {
        let hint = if thread {
            th.tr("Builds this thread's agent runs with ftll_build show here, with their logs.")
        } else if s.fleet.build_host.is_some() {
            match th.language() {
                theme::Language::English => "Choose another machine to see its builds.",
                theme::Language::Spanish => "Elige otro equipo para ver sus compilaciones.",
            }
        } else {
            th.tr(
                "Agents run builds on build hosts with ftll_build. Turn on Builds for a machine on its tile.",
            )
        };
        return body.child(view::empty(
            th,
            if thread {
                "thread-builds-empty"
            } else {
                "builds-empty"
            },
            th.tr("No builds yet"),
            hint,
        ));
    }
    list.sort_by_key(|b| (b.state.is_done(), b.state == BuildState::Queued));
    let picked = list
        .iter()
        .copied()
        .find(|b| s.fleet.open_log.as_ref() == Some(&b.id));
    if s.fleet.page.is_none() || picked.is_none() {
        body = body.child(
            col()
                .w_full()
                .max_h(335.)
                .scroll(ScrollSpec { stick_bottom: false })
                .children(list.into_iter().map(|b| build_row(s, th, b))),
        );
    }
    body.children(picked.map(|b| detail(s, th, b, thread)))
}
