use ftll_design::theme::brand;
use rune::{El, ScrollSpec, col, row, text_input};

use super::{Asking, Connect, dialogs};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{Keys, Lamp, Look, Tone};
use crate::theme::{Theme, dither, icon, motion, parts, text};

impl Connect {
    fn selected_index(&self) -> Option<usize> {
        self.nearby
            .iter()
            .position(|n| Some(*n.id.as_bytes()) == self.selected)
    }
}

impl State {
    pub(super) fn connect_dialog(&self) -> bool {
        !self.onboarding.open && self.machines.connect.as_ref().is_some_and(|c| !c.hidden)
    }

    pub(super) fn submit_connect(&mut self) {
        let Some(c) = self.machines.connect.as_mut() else {
            return;
        };
        if c.mismatch.is_some() {
            return;
        }
        if let Some(ask) = &c.asking {
            if ask.failed.is_some() {
                self.ask_again();
            } else {
                c.hidden = true;
                c.nearby.clear();
                c.selected = None;
                if let Some(host) = &self.machines.connector {
                    host.browse(false);
                }
            }
        } else if !c.link.text.trim().is_empty() {
            self.connect();
        } else if let Some(index) = c.selected_index() {
            self.ask_nearby(index);
        }
    }
}

fn actions(th: &Theme, key: &str, title: &str, look: Look, asking: bool) -> El {
    let (cancel, close): (_, fn(&mut State)) = if asking {
        ("connect-stop", State::stop_asking)
    } else {
        ("connect-cancel", State::close_connect)
    };
    parts::sheet_actions(th)
        .pt(18.)
        .gap(9.)
        .child(
            parts::Button::new(th.tr("Cancel"))
                .large()
                .tone(Tone::Quiet)
                .build(th)
                .key(cancel)
                .on_press(close),
        )
        .child(
            parts::Button::new(title)
                .large()
                .look(look)
                .tone(Tone::Primary)
                .keys(Keys::Return)
                .build(th)
                .key(key)
                .on_press(State::submit_connect),
        )
}

fn waiting(s: &State, th: &Theme, ask: &Asking) -> El {
    let p = brand::palette(th);
    let name = &ask.nearby.name;
    if let Some(error) = &ask.failed {
        return dialogs::panel(
            th,
            "connect-dialog",
            localized!(th, "Couldn’t join {name}", "No se pudo conectar a {name}"),
        )
        .child(parts::failure(th, error.clone()).key("connect-error"))
        .child(actions(
            th,
            "connect-ask-again",
            &localized!(th, "Ask again", "Pedir de nuevo"),
            Look::Rest,
            true,
        ));
    }
    let title = localized!(th, "Waiting for {name}", "Esperando a {name}");
    let mut panel = dialogs::panel(th, "connect-dialog", title);
    let status = if let Some(words) = &ask.words {
        let lead = localized!(
            th,
            "Check these words on {name}, then approve this Mac there.",
            "Comprueba estas palabras en {name} y aprueba este Mac allí."
        );
        panel = panel
            .child(text::para(th, lead, brand::BODY.lh(23.)).color(p.foreground))
            .child(
                col()
                    .key("connect-phrase")
                    .w_full()
                    .px(16.)
                    .py(14.)
                    .role("group")
                    .label(words.clone())
                    .radius(brand::RADIUS_FIELD)
                    .fill(p.well)
                    .border(1., p.border)
                    .child(
                        text::para(
                            th,
                            words.split_whitespace().collect::<Vec<_>>().join("   "),
                            brand::mono(13., 400., 20.),
                        )
                        .color(p.foreground),
                    ),
            );
        localized!(th, "Waiting for approval…", "Esperando aprobación…")
    } else {
        localized!(th, "Contacting {name}…", "Contactando con {name}…")
    };
    panel
        .child(
            row()
                .key("connect-waiting")
                .center_y()
                .gap(8.)
                .w_full()
                .child(parts::lamp(th, Lamp::Signal, 7.))
                .child(
                    text::clipped(th, status, brand::geist(13., 400., 20.))
                        .grow(1.)
                        .shrink()
                        .color(p.muted_foreground),
                )
                .children((!th.reduced_motion).then(|| {
                    parts::thinking(th, dither::id::HOST, s.appearance.pacer.tick(), th.ink3)
                        .role("presentation")
                }))
                .child(dialogs::time_left(s, th, ask)),
        )
        .child(actions(
            th,
            "connect-hide",
            &localized!(th, "Hide", "Ocultar"),
            Look::Rest,
            true,
        ))
}

fn nearby(th: &Theme, c: &Connect) -> El {
    let p = brand::palette(th);
    let list = col()
        .key("connect-nearby")
        .role("radiogroup")
        .w_full()
        .gap(21.)
        .children(c.nearby.iter().map(|n| {
            let id = n.id;
            let name = &n.name;
            let short = id.fmt_short();
            let selected = c.selected == Some(*id.as_bytes()) && c.link.text.trim().is_empty();
            let mut help = format!("{} · {short}", dialogs::system_name(&n.system));
            let detail = if let Some(delay) = n.discovery_time {
                let ms = match delay.as_millis() {
                    0 => "<1".to_owned(),
                    n => n.to_string(),
                };
                let reply = localized!(
                    th,
                    "Discovery reply in {ms} ms",
                    "Respuesta de detección en {ms} ms"
                );
                help.push_str(&format!(" · {reply}"));
                format!("LAN · {ms} ms")
            } else {
                "LAN".to_owned()
            };
            let mut line = row()
                .key(format!("connect-node-{id}"))
                .role("radio")
                .checked(selected)
                .label(format!("{name}, {help}"))
                .focusable(true)
                .hit()
                .w_full()
                .center_y()
                .gap(12.)
                .px(12.)
                .py(10.)
                .radius(brand::RADIUS_CARD)
                .child(rune::icon(&icon::LINK, icon::QUERY).color(if selected {
                    p.foreground
                } else {
                    p.muted_foreground
                }))
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .gap(1.)
                        .child(
                            text::clipped(th, name, brand::geist(15., 480., 23.))
                                .w_full()
                                .color(p.foreground),
                        )
                        .child(
                            text::line(th, detail, brand::geist(13., 400., 20.))
                                .key(format!("connect-lan-{id}"))
                                .color(p.muted_foreground),
                        ),
                )
                .help(help);
            if c.nearby.iter().any(|other| other.id != id && other.name == *name) {
                line = line.child(text::line(th, short.to_string(), brand::CODE).color(p.muted_foreground));
            }
            if selected {
                line = line.fill(p.input);
            }
            motion::unfold(motion::hover(line, th.hover).disabled(c.busy.is_some()).on_press(
                move |s: &mut State| {
                    if let Some(c) = &mut s.machines.connect
                        && c.busy.is_none()
                        && c.nearby.iter().any(|n| n.id == id)
                    {
                        c.selected = Some(*id.as_bytes());
                        c.link = rune::TextEdit::default().secure();
                        c.error = None;
                    }
                },
            ))
        }));
    if c.nearby.len() > 3 {
        list.h(234.).scroll(ScrollSpec { stick_bottom: false })
    } else {
        list
    }
}

pub(super) fn sheet(s: &State, th: &Theme) -> Option<El> {
    if !s.connect_dialog() {
        return None;
    }
    let c = s.machines.connect.as_ref()?;
    if let Some((title, body)) = crate::app_update::pairing(s, th) {
        return Some(motion::screen(
            dialogs::panel(th, "connect-dialog", title).child(body),
        ));
    }
    if let Some(ask) = &c.asking {
        let form = if ask.failed.is_some() {
            "refused"
        } else if ask.words.is_some() {
            "words"
        } else {
            "asking"
        };
        return Some(motion::screen(
            col()
                .key(format!("connect-form.{form}"))
                .child(waiting(s, th, ask)),
        ));
    }
    let p = brand::palette(th);
    let found = !c.nearby.is_empty();
    let title = if found {
        localized!(th, "Nearby constructs", "Constructos cercanos")
    } else {
        th.tr("Connect to a construct").to_owned()
    };
    let label = if found {
        localized!(th, "Or use a pairing link", "O usa un enlace de emparejamiento")
    } else {
        th.tr("Pairing link").to_owned()
    };
    let placeholder = if found {
        "ftll://pair/…".to_owned()
    } else {
        localized!(
            th,
            "Paste a pairing link from your construct",
            "Pega un enlace de emparejamiento de tu constructo"
        )
    };
    let style = if found {
        brand::mono(14., 400., 22.)
    } else {
        brand::geist(14., 400., 22.)
    };
    let field = text_input(&c.link, th.text(style))
        .key("connect-link")
        .single_line()
        .secure()
        .label(label.clone())
        .placeholder(placeholder, p.muted_foreground)
        .w_full()
        .min_h(44.)
        .px(14.)
        .py(11.)
        .radius(brand::RADIUS_FIELD)
        .fill(p.well)
        .border(1., p.input)
        .color(p.foreground)
        .disabled(c.busy.is_some())
        .on_edit(|s: &mut State| &mut s.machines.connect.as_mut().expect("open connect sheet").link)
        .on_submit(|s: &mut State, _| s.submit_connect());
    let input = col()
        .w_full()
        .gap(8.)
        .child(text::line(th, label, brand::geist(14., 500., 21.)).color(p.foreground))
        .child(field);
    let ask = found && c.link.text.trim().is_empty();
    let selected = c.selected_index();
    let action_key = selected.filter(|_| ask).map_or_else(
        || "connect-go".to_owned(),
        |i| format!("connect-join-{}", c.nearby[i].id),
    );
    let look = if c.busy.is_some() {
        Look::Busy
    } else if c.link.text.trim().is_empty() && selected.is_none() {
        Look::Disabled
    } else {
        Look::Rest
    };
    let action = if ask {
        localized!(th, "Ask to join", "Pedir unirse")
    } else {
        th.tr("Connect").to_owned()
    };
    let instructions = (!found && c.error.is_none()).then(|| {
        let lead = localized!(
            th,
            "On the machine running your construct, open Machines and choose Pair a machine, then App.",
            "En el equipo donde se ejecuta tu constructo, abre Equipos y elige Emparejar un equipo y luego App."
        );
        text::para(th, lead, brand::geist(14., 400., 21.))
            .key("connect-nearby-none")
            .color(p.muted_foreground)
    });
    let form = dialogs::panel(th, "connect-dialog", title)
        .children(found.then(|| nearby(th, c)))
        .child(input)
        .children(instructions)
        .children(
            c.error
                .as_ref()
                .map(|error| parts::failure(th, error.clone()).key("connect-error")),
        )
        .children(dialogs::connected(s, th))
        .child(actions(th, &action_key, &action, look, false));
    Some(motion::screen(col().key("connect-form.pick").child(form)))
}
