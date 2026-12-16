//! Review access to the open revision. The URL stays out of the rendered tree.

use ftll_design::theme::brand::{self, palette};
use ftll_protocol::hub::artifact::Share;
use rune::{El, Key, KeyEvent, Tx, col, row};

use super::{Opened, SharePanel};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Theme, glass, radius, text};

fn close(s: &mut State) {
    s.hub.artifacts.share = None;
}

fn create(s: &mut State) {
    let Some(panel) = &s.hub.artifacts.share else {
        return;
    };
    if panel.pending.is_some() || panel.error.is_some() || panel.link.is_some() {
        return;
    }
    let generation = panel.generation.clone();
    s.artifact_share(match panel.through {
        None => Share::Create { generation },
        Some(through) => Share::CreateWithComments { generation, through },
    });
}

fn live<'a>(s: &State, panel: &'a SharePanel) -> Option<(&'a str, i64)> {
    let until = panel.expires?;
    (until > s.sidebar.now()).then_some((panel.link.as_deref()?, until))
}

pub(crate) fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.artifacts_hide_chat() || s.sidebar.settings || s.palette.open {
        return false;
    }
    let Some(panel) = &s.hub.artifacts.share else {
        return false;
    };
    if event.key == Key::Escape {
        close(s);
        return true;
    }
    if event.key != Key::Enter || event.mods != Default::default() {
        return false;
    }
    // The focused secondary action may handle Return itself.
    if matches!(
        tx.focused(),
        Some("share-comments" | "share-revoke" | "share-cancel" | "share-check")
    ) {
        return false;
    }
    if panel.pending.is_none() && panel.error.is_none() {
        if let Some((url, _)) = live(s, panel) {
            tx.copy(url.to_owned());
        } else {
            create(s);
        }
    }
    true
}

pub(crate) fn sheet(s: &State, th: &Theme) -> El {
    crate::widgets::solid_sheet(
        th,
        "artifact-access",
        "artifact-access-panel",
        |th| {
            if !s.artifacts_hide_chat() || s.sidebar.settings {
                return None;
            }
            let panel = s.hub.artifacts.share.as_ref()?;
            let open = s.hub.artifacts.open.as_ref()?;
            Some(content(s, th, panel, open))
        },
        close,
    )
}

fn field(th: &Theme, title: String, value: String, mono: bool) -> El {
    let p = palette(th);
    let style = if mono {
        brand::mono(14., 400., 22.)
    } else {
        brand::geist(14., 400., 22.)
    };
    col()
        .w_full()
        .gap(8.)
        .child(text::line(th, title, brand::geist(14., 500., 21.)).color(p.foreground))
        .child(
            row()
                .w_full()
                .min_h(44.)
                .px(14.)
                .py(11.)
                .radius(radius::CHOICE)
                .fill(p.well)
                .border(1., p.input)
                .child(text::clipped(th, value, style).color(p.foreground).shrink()),
        )
}

fn content(s: &State, th: &Theme, panel: &SharePanel, open: &Opened) -> El {
    let p = palette(th);
    let name = &open.version.title;
    let shared = live(s, panel);
    let title = if shared.is_some() {
        localized!(th, "{name} shared", "Se ha compartido {name}")
    } else {
        localized!(th, "Share {name}", "Compartir {name}")
    };
    let mut area = col()
        .key("share-dialog")
        .w(504.)
        .gap(21.)
        .role("dialog")
        .label(title.clone())
        .child(text::clipped(th, title, brand::geist(24., 480., 36.)).color(p.foreground));
    let cancel = theme::button(th, "share-cancel", th.tr("Cancel"), Tone::Quiet).on_press(close);
    let mut actions = row()
        .w_full()
        .gap(9.)
        .pt(18.)
        .center_y()
        .border_sides(glass::TOP, p.border);
    let primary = if panel.pending.is_some() {
        area = area.child(text::line(th, th.tr("Checking link…"), brand::BODY).color(p.muted_foreground));
        None
    } else if let Some(error) = &panel.error {
        area = area.child(text::para(th, error, brand::BODY).color(p.foreground));
        Some(
            theme::button(th, "share-check", th.tr("Check again"), Tone::Primary)
                .on_press(|s: &mut State| s.artifact_share(Share::Check)),
        )
    } else if let Some((url, end)) = shared {
        let local = url.starts_with("http://127.")
            || url.starts_with("http://[::1]")
            || url.starts_with("http://localhost:");
        let who = if local {
            th.tr("This link works only on the construct.")
        } else {
            th.tr("Anyone on this network with the link can read this version.")
        };
        let until = crate::hub::automation::view::until(th, s.sidebar.now(), end);
        let status = localized!(
            th,
            "{who} Expires {until} or when the construct restarts.",
            "{who} Caduca {until} o al reiniciar el constructo."
        );
        let revision = open.version.version;
        let count = panel.comments;
        let details = localized!(
            th,
            "Revision {revision} · Read only · {count} comments",
            "Revisión {revision} · Solo lectura · {count} comentarios"
        );
        area = area
            .child(field(
                th,
                localized!(th, "View link", "Enlace de lectura"),
                format!(
                    "{}/shared/••••••••",
                    url.split("/shared/").next().unwrap_or_default()
                ),
                true,
            ))
            .child(text::line(th, details, brand::BODY).color(p.foreground))
            .child(text::para(th, status, text::NEW_THREAD_META).color(p.muted_foreground));
        let generation = panel.generation.clone();
        let stop = localized!(th, "Stop sharing", "Dejar de compartir");
        actions = actions.child(
            theme::button(th, "share-revoke", &stop, Tone::Secondary).on_press(move |s: &mut State| {
                s.artifact_share(Share::Revoke {
                    generation: generation.clone(),
                })
            }),
        );
        let url = url.to_owned();
        Some(
            theme::button_keys(th, "share-copy", th.tr("Copy link"), Tone::Primary, Keys::Return)
                .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(url.clone())),
        )
    } else if panel.link.is_some() {
        area = area.child(
            text::para(
                th,
                localized!(th, "This link expired.", "El enlace ha caducado."),
                brand::BODY,
            )
            .color(p.foreground),
        );
        Some(
            theme::button(th, "share-check", th.tr("Check again"), Tone::Primary)
                .on_press(|s: &mut State| s.artifact_share(Share::Check)),
        )
    } else {
        let note = th.tr("Anyone who can reach the construct with this link can read this version for up to 24 hours. Check for private details. FTLL scans for common secrets.");
        area = area
            .child(text::para(th, note, brand::BODY.lh(23.)).color(p.foreground))
            .child(field(
                th,
                localized!(th, "Access", "Acceso"),
                localized!(th, "Anyone with the link", "Cualquier persona con el enlace"),
                false,
            ));
        if let Some(last) = open
            .comments
            .iter()
            .rev()
            .find(|c| c.version == open.version.version)
        {
            let last = last.id;
            let label = localized!(th, "Include review comments", "Incluir comentarios de revisión");
            let selected = panel.through.is_some();
            area = area.child(
                row()
                    .key("share-comments")
                    .gap(10.)
                    .center_y()
                    .role("checkbox")
                    .label(label.clone())
                    .checked(selected)
                    .focusable(true)
                    .hit()
                    .child(crate::approvals::choice_mark(th, true, selected))
                    .child(text::line(th, label, brand::geist(14., 400., 22.)).color(p.foreground))
                    .on_press(move |s: &mut State| {
                        if let Some(panel) = s.hub.artifacts.share.as_mut() {
                            panel.through = (!selected).then_some(last);
                        }
                    }),
            );
        }
        let label = localized!(th, "Create link", "Crear enlace");
        Some(theme::button_keys(th, "share-create", &label, Tone::Primary, Keys::Return).on_press(create))
    };
    area.child(actions.child(row().grow(1.)).child(cancel).children(primary))
}
