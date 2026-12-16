//! A destination on the selected machine and the job that fills it.

use ftll_design::theme::brand::{self, geist, mono, palette};
use ftll_protocol::{MachineId, machine::MachineStatus, repo, repos::RepoKey};
use rune::{El, ScrollSpec, col, el, row, text_input};

use super::{
    CloneState, Keys, Look, State, Theme, Tone, Translate, failed_line, icon, parts, picker, space, text,
    theme,
};
use crate::scripts::CloneDialog;

const SEGMENTS: usize = 40;

fn sheet(th: &Theme, window: (f32, f32), title: String) -> El {
    col()
        .role("dialog")
        .label(title.clone())
        .w((window.0 - 80.).min(552. - 2. * space::X6))
        .padding(space::X1)
        .gap(21.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(space::X3)
                .child(
                    text::clipped(th, title, text::IMAGE_TITLE)
                        .color(th.ink)
                        .grow(1.)
                        .shrink(),
                )
                .child(
                    parts::icon_button(th, &icon::X, th.tr("Close"))
                        .key("clone-close")
                        .on_press(State::close_clone),
                ),
        )
}

fn labeled(th: &Theme, label: &'static str, field: El) -> El {
    col()
        .w_full()
        .gap(space::X2)
        .child(text::line(th, label, geist(14., 500., 21.)).color(th.ink))
        .child(field)
}

fn machine_name(s: &State, id: Option<&MachineId>) -> String {
    id.or_else(|| s.store.fleet.as_ref()?.home.as_ref())
        .map(|id| {
            crate::machines::machine(s, id)
                .map_or_else(|| id.to_string(), |m| m.machine.display_name().to_owned())
        })
        .unwrap_or_else(|| crate::connection::commander(s))
}

fn machines(s: &State, th: &Theme, d: &CloneDialog) -> El {
    let mut field = col().w_full().gap(space::X1).child(
        picker::field(th)
            .key("clone-machine-choice")
            .role("button")
            .label(th.tr("Machine"))
            .focusable(true)
            .hit()
            .child(
                text::clipped(th, machine_name(s, d.machine.as_ref()), geist(14., 400., 22.))
                    .grow(1.)
                    .shrink()
                    .color(th.ink),
            )
            .child(icon::small(&icon::CHEVRON_DOWN, th.ink3))
            .on_press(|s: &mut State| {
                if let Some(d) = &mut s.scripts.clone {
                    d.machines_open = !d.machines_open;
                }
            }),
    );
    if d.machines_open {
        for machine in s
            .store
            .fleet
            .iter()
            .flat_map(|f| &f.machines)
            .filter(|m| m.machine.status == MachineStatus::Online)
        {
            let id = machine.machine.id.clone();
            field = field.child(
                theme::button(
                    th,
                    &format!("checkout-on-{id}"),
                    machine.machine.display_name(),
                    Tone::Quiet,
                )
                .on_press(move |s: &mut State| s.clone_on(Some(id.clone()))),
            );
        }
    }
    labeled(th, th.tr("Machine"), field)
}

pub(super) fn destination(s: &State, th: &Theme, d: &CloneDialog, window: (f32, f32)) -> El {
    let repository = th.tr("Repository");
    let into = th.tr("Clone into");
    let name = repo::repo_name(&d.url.text).unwrap_or_default();
    let mut fields = col().w_full().gap(21.);
    for (key, label, edit, placeholder) in [
        (
            "checkout-url",
            repository,
            &d.url,
            th.tr("https://github.com/owner/name or owner/name").to_owned(),
        ),
        (
            "checkout-path",
            into,
            d.destination.as_ref().expect("destination sheet"),
            format!("~/Developer/{name}"),
        ),
    ] {
        let input = text_input(edit, th.text(mono(14., 400., 22.)))
            .key(key)
            .label(label)
            .placeholder(placeholder, th.ink3)
            .color(th.ink)
            .grow(1.)
            .shrink()
            .w(0.)
            .py(11.)
            .single_line()
            .on_edit(move |s: &mut State| {
                let Some(dialog) = &mut s.scripts.clone else {
                    return &mut s.git.scratch;
                };
                if key == "checkout-url" {
                    &mut dialog.url
                } else {
                    dialog.destination.get_or_insert_default()
                }
            })
            .on_submit(|s: &mut State, _| s.start_clone());
        fields = fields.child(labeled(th, label, picker::field(th).child(input)));
        if key == "checkout-url" {
            fields = fields.child(machines(s, th, d));
        }
    }
    let go = parts::Button::new(th.tr("Clone"))
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(if d.starting.is_some() {
            Look::Busy
        } else if d.address().is_none() {
            Look::Disabled
        } else {
            Look::Rest
        })
        .build(th)
        .key("checkout-go")
        .on_press(State::start_clone);
    sheet(th, window, th.tr("Clone a repository").into())
        .key("checkout-dialog")
        .child(
            col()
                .w_full()
                .max_h((window.1 - 240.).max(100.))
                .scroll(ScrollSpec { stick_bottom: false })
                .child(fields.children(d.error.clone().map(|why| failed_line(th, "clone-error", why)))),
        )
        .child(
            parts::sheet_actions(th)
                .pt(18.)
                .gap(9.)
                .child(
                    theme::button(th, "clone-cancel", th.tr("Cancel"), Tone::Quiet)
                        .on_press(State::close_clone),
                )
                .child(go),
        )
}

fn meter(s: &State, th: &Theme, percent: Option<u8>) -> El {
    let Some(percent) = percent else {
        return parts::progress(th, 9101, 0., true, s.appearance.pacer.tick());
    };
    let count = (usize::from(percent) * SEGMENTS + 50) / 100;
    // Only the leading segment moves. The shared pacer rests with reduced motion.
    let edge = if s.motion.reduced() {
        th.live
    } else {
        let phase = (s.appearance.pacer.tick() % 12) as f32 * std::f32::consts::TAU / 12.;
        th.live.alpha(0.8 + 0.2 * phase.cos())
    };
    row()
        .w_full()
        .role("progressbar")
        .label(format!("{percent}%"))
        .gap(3.)
        .children((0..SEGMENTS).map(|index| {
            el().grow(1.).w(0.).h(space::X3).fill(if index + 1 == count {
                edge
            } else if index < count {
                th.live
            } else {
                palette(th).input
            })
        }))
}

pub(super) fn progress(s: &State, th: &Theme, id: &str, window: (f32, f32)) -> El {
    let job = s.scripts.followed();
    let name = job
        .and_then(|j| repo::repo_name(&j.url))
        .unwrap_or_else(|| th.tr("the repository").into());
    let title = match job.map(|j| j.state) {
        Some(CloneState::Done) => localized!(th, "Cloned {name}", "Se clonó {name}"),
        Some(CloneState::Failed) => localized!(th, "Couldn't clone {name}", "No se pudo clonar {name}"),
        Some(CloneState::Cancelled) => {
            localized!(th, "Stopped cloning {name}", "Se detuvo la clonación de {name}")
        }
        _ => localized!(th, "Cloning {name}", "Clonando {name}"),
    };
    let mut body = sheet(th, window, title).key("clone-progress");
    let mut actions = parts::sheet_actions(th).pt(18.).gap(9.);
    if let Some(job) = job {
        let machine = machine_name(s, job.machine.as_ref());
        let repo = RepoKey::remote(&job.url).map_or(name, |k| k.short().to_owned());
        body = body.child(
            text::clipped(th, format!("{repo} → {machine}"), mono(12., 400., 18.))
                .w_full()
                .color(th.ink3),
        );
    }
    if let Some(job) = job.filter(|j| j.state == CloneState::Running) {
        let stage = th.tr(job.stage.label());
        body = body
            .child(meter(s, th, job.percent).key(format!("clone-meter-{id}")))
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(space::X3)
                    .child(text::line(th, stage, brand::SECTION).color(th.ink).grow(1.))
                    .children(
                        job.percent
                            .map(|n| text::line(th, format!("{n}%"), mono(12., 400., 18.)).color(th.ink3)),
                    ),
            )
            .child(
                text::para(
                    th,
                    th.tr("The repo will appear in your sidebar when the clone finishes."),
                    geist(14., 400., 21.),
                )
                .color(th.ink3),
            );
        actions = actions
            .child(
                parts::Button::new(th.tr("Cancel"))
                    .tone(Tone::Quiet)
                    .look(
                        if s.scripts.clone.as_ref().is_some_and(|d| d.stopping.is_some()) {
                            Look::Busy
                        } else {
                            Look::Rest
                        },
                    )
                    .build(th)
                    .key("clone-stop")
                    .on_press(State::cancel_clone),
            )
            .child(
                theme::button_keys(th, "clone-hide", th.tr("Hide"), Tone::Primary, Keys::Return)
                    .on_press(State::close_clone),
            );
    } else {
        if let Some(job) = job {
            body = body
                .child(
                    text::clipped(th, job.path.clone(), brand::CODE)
                        .w_full()
                        .color(th.ink3),
                )
                .children(job.error.clone().map(|e| failed_line(th, "clone-failed", e)));
        } else {
            body = body.child(
                text::para(
                    th,
                    localized!(th, "Waiting for the machine", "Esperando al equipo"),
                    text::UI,
                )
                .color(th.ink3),
            );
        }
        actions = actions.child(
            theme::button(th, "clone-dismiss", th.tr("Close"), Tone::Primary).on_press(State::close_clone),
        );
    }
    body.children(
        s.scripts
            .clone
            .as_ref()
            .and_then(|d| d.error.clone())
            .map(|e| failed_line(th, "clone-error", e)),
    )
    .child(actions)
}
