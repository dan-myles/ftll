//! The Machines screen's dialogs, one at a time on one sheet: pairing a device (its link as a
//! QR code and as text), comparing a pending device's phrase before letting it in, revoking a
//! device, and connecting this app to another commander by pasting a link.

use ftll_protocol::link::Role;
use rune::{El, Key, KeyEvent, Tx, col, el, row, text_input};

use super::fleet;
use crate::app::State;
use crate::theme::parts::{Keys, Look, Tone};
use crate::theme::{self, Status, Theme, glass, parts, size, space, text};
use crate::widgets;

/// The key of the sheet's glass, as the blur slot knows it.
pub const MACHINES_GLASS: &str = "machines-glass";

impl State {
    /// Whether one of the screen's dialogs is open.
    pub fn machines_dialog(&self) -> bool {
        let m = &self.machines;
        m.pair.is_some()
            || m.approve.is_some()
            || m.revoke.is_some()
            || m.remirror.is_some()
            || m.connect.is_some()
            || m.picker.is_some()
            // SSH bootstrap (P2)
            || m.ssh.is_some()
            // Thread transfer (H9)
            || m.mover.is_some()
    }

    /// Closes whichever dialog is open, as Escape or a press outside does.
    pub fn close_machines_dialog(&mut self) {
        let m = &mut self.machines;
        m.pair = None;
        m.approve = None;
        m.revoke = None;
        m.remirror = None;
        m.connect = None;
        m.picker = None;
        // SSH bootstrap (P2)
        m.ssh = None;
        // Thread transfer (H9)
        m.mover = None;
    }

    fn admit_machines(&mut self) {
        glass::BlurSlot::admit(self, MACHINES_GLASS, |s: &mut State| {
            let a = &mut s.appearance;
            (&mut a.blur, &mut a.machines)
        });
    }
}

fn title(th: &Theme, words: impl Into<String>) -> El {
    text::para(th, words, text::TITLE).color(th.ink)
}

fn pair(s: &State, th: &Theme) -> Option<El> {
    let pair = s.machines.pair.as_ref()?;
    let app = pair.role == Role::Client;
    let picker = parts::segmented_on(
        th,
        "pair-role",
        &["Machine", "App"],
        usize::from(app),
        |s: &mut State, i| s.pair(if i == 0 { Role::Satellite } else { Role::Client }),
    );
    let how = if app {
        "In the app on the other device, choose Connect to a commander and paste this link, or scan it."
    } else {
        "Run the copied command on the other machine, then start its satellite there. It joins under the name it runs as."
    };
    let body = match (&pair.pairing, &pair.error) {
        (Some(pairing), _) => {
            let link = pairing.link.clone();
            let minutes = (pairing.expires - s.sidebar.now()).max(0) / 60_000;
            let expires = match minutes {
                0 => "Works once, for less than a minute more.".to_owned(),
                1 => "Works once, for the next minute.".to_owned(),
                n => format!("Works once, for the next {n} minutes."),
            };
            let copied = if app {
                link.clone()
            } else {
                format!("ftll join '{link}'")
            };
            col()
                .w_full()
                .gap(space::X4)
                .child(
                    row()
                        .w_full()
                        .gap(space::X5)
                        .child(parts::qr(th, &link, parts::QR_MODULE).unwrap_or_else(el))
                        .child(
                            col()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .gap(space::X3)
                                .child(text::para(th, how, text::READ).color(th.ink2))
                                .child(parts::link_text(th, &link))
                                .child(
                                    text::para(th, expires, text::UI)
                                        .key("pair-expires")
                                        .color(th.ink3),
                                )
                                .children(pairing.warning.as_ref().map(|warning| {
                                    row()
                                        .w_full()
                                        .gap(space::X2)
                                        .child(parts::mark(th, Status::Failed))
                                        .child(
                                            text::para(th, warning.clone(), text::UI)
                                                .color(th.ink)
                                                .grow(1.0)
                                                .shrink(),
                                        )
                                })),
                        ),
                )
                .child(parts::sheet_actions(th).children(vec![
                    theme::button(
                        th,
                        "pair-copy",
                        if app { "Copy link" } else { "Copy command" },
                        Tone::Secondary,
                    )
                    .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(copied.clone())),
                    theme::button_keys(th, "pair-done", "Done", Tone::Primary, Keys::Text("esc"))
                        .on_press(State::close_pair),
                ]))
        }
        (None, Some(error)) => col()
            .w_full()
            .gap(space::X3)
            .child(
                row()
                    .key("pair-error")
                    .w_full()
                    .gap(space::X2)
                    .center_y()
                    .child(parts::mark(th, Status::Failed))
                    .child(
                        text::para(th, error.clone(), text::READ)
                            .color(th.ink)
                            .grow(1.0)
                            .shrink(),
                    ),
            )
            .child(parts::sheet_actions(th).children(vec![
                theme::button(th, "pair-done", "Close", Tone::Secondary).on_press(State::close_pair),
            ])),
        (None, None) => col().w_full().child(
            text::para(th, "Asking the commander for a link…", text::READ)
                .key("pair-asking")
                .color(th.ink3),
        ),
    };
    Some(
        col()
            .key("pair-dialog")
            .role("dialog")
            .label(if app { "Pair an app" } else { "Pair a machine" })
            .w(size::DIALOG + space::X12 * 2.0)
            .gap(space::X4)
            .child(
                row()
                    .w_full()
                    .gap(space::X3)
                    .center_y()
                    .child(title(th, if app { "Pair an app" } else { "Pair a machine" }).grow(1.0))
                    .child(picker),
            )
            .child(body),
    )
}

fn approve(s: &State, th: &Theme) -> Option<El> {
    let id = s.machines.approve.as_ref()?;
    let device = fleet(s)?.devices.iter().find(|d| &d.id == id)?;
    let phrase = device.phrase.clone().unwrap_or_default();
    Some(
        col()
            .key("approve-dialog")
            .role("dialog")
            .label(format!("Let {} join?", device.name))
            .w(size::DIALOG)
            .gap(space::X4)
            .child(title(th, format!("Let {} join?", device.name)))
            .child(
                text::para(
                    th,
                    format!(
                        "{} shows six words while it waits. Let it in only if they are these, in this order. If any differ, something else is asking: deny it.",
                        device.name
                    ),
                    text::READ,
                )
                .color(th.ink2),
            )
            .child(parts::phrase(th, &phrase))
            .child(parts::sheet_actions(th).children(vec![
                theme::button_keys(th, "approve-cancel", "Cancel", Tone::Quiet, Keys::Text("esc"))
                    .on_press(State::cancel_review),
                theme::button_keys(th, "approve-yes", "They match, let it in", Tone::Primary, Keys::Return)
                    .on_press(State::approve),
            ])),
    )
}

fn revoke(s: &State, th: &Theme) -> Option<El> {
    let id = s.machines.revoke.as_ref()?;
    let device = fleet(s)?.devices.iter().find(|d| &d.id == id)?;
    let pending = device.status == ftll_protocol::machine::DeviceStatus::Pending;
    let (head, body, yes) = if pending {
        (
            format!("Deny {}?", device.name),
            "It is told no. It can ask again only if someone joins from that machine again.".to_owned(),
            "Deny",
        )
    } else if device.role == Role::Satellite {
        (
            format!("Revoke {}?", device.name),
            "Its link closes now and it can't link again until it pairs anew. Its threads stay readable here.".to_owned(),
            "Revoke",
        )
    } else {
        (
            format!("Revoke {}?", device.name),
            "The app is signed out now and can't connect again until it pairs anew.".to_owned(),
            "Revoke",
        )
    };
    Some(
        col()
            .key("revoke-dialog")
            .role("dialog")
            .label(head.clone())
            .w(size::DIALOG)
            .gap(space::X3)
            .child(title(th, head))
            .child(text::para(th, body, text::READ).color(th.ink2))
            .child(parts::sheet_actions(th).children(vec![
                theme::button_keys(th, "revoke-cancel", "Cancel", Tone::Quiet, Keys::Text("esc"))
                    .on_press(State::cancel_revoke),
                theme::button(th, "revoke-yes", yes, Tone::Secondary).on_press(State::revoke),
            ])),
    )
}

/// S5: mirroring again a machine whose history went backwards.
fn remirror(s: &State, th: &Theme) -> Option<El> {
    let id = s.machines.remirror.as_ref()?;
    let name = super::name_of(s, id);
    let head = format!("Mirror {name} again?");
    let said = fleet(s)
        .and_then(|f| f.machines.iter().find(|m| &m.machine.id == id))
        .and_then(|m| m.machine.diverged.as_ref())
        .map(|d| format!("It says {}. ", d.reason))
        .unwrap_or_default();
    let body = format!(
        "Its history went backwards, as after restoring an older backup. {said}The commander sets its copy aside \
         (kept on disk, with the history only it holds) and copies this machine's threads again from the start. \
         Until then they leave the list."
    );
    Some(
        col()
            .key("remirror-dialog")
            .role("dialog")
            .label(head.clone())
            .w(size::DIALOG)
            .gap(space::X3)
            .child(title(th, head))
            .child(text::para(th, body, text::READ).color(th.ink2))
            .child(parts::sheet_actions(th).children(vec![
                theme::button_keys(th, "remirror-cancel", "Cancel", Tone::Quiet, Keys::Text("esc"))
                    .on_press(State::cancel_remirror),
                theme::button(th, "remirror-yes", "Mirror again", Tone::Secondary).on_press(State::remirror),
            ])),
    )
}

fn connect(s: &State, th: &Theme) -> Option<El> {
    let connect = s.machines.connect.as_ref()?;
    let busy = connect.busy.is_some();
    let field = text_input(&connect.link, th.text(text::CODE))
        .key("connect-link")
        .label("Pairing link")
        .placeholder("ftll://…", th.ink3)
        .color(th.ink)
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .radius(theme::radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line_strong)
        .on_edit(|s: &mut State| &mut s.machines.connect.as_mut().expect("connect is open").link)
        .on_submit(|s: &mut State, _| s.connect());
    let remote = s.machines.connector.as_ref().and_then(|c| c.remote());
    let connect_button = parts::Button::new("Connect")
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(if busy {
            Look::Busy
        } else if connect.link.text.trim().is_empty() {
            Look::Disabled
        } else {
            Look::Rest
        })
        .build(th)
        .key("connect-go")
        .on_press(State::connect);
    Some(
        col()
            .key("connect-dialog")
            .role("dialog")
            .label("Connect to a commander")
            .w(size::DIALOG)
            .gap(space::X4)
            .child(title(th, "Connect to a commander"))
            .child(
                text::para(
                    th,
                    "Paste a link from the other commander's Machines screen (Pair a machine, then App). This app then shows that commander's machines and threads. The link names the commander's key, so nothing else can stand in for it.",
                    text::READ,
                )
                .color(th.ink2),
            )
            .child(field)
            .children(connect.error.as_ref().map(|error| {
                row()
                    .key("connect-error")
                    .w_full()
                    .gap(space::X2)
                    .center_y()
                    .child(parts::mark(th, Status::Failed))
                    .child(text::para(th, error.clone(), text::UI).color(th.ink).grow(1.0).shrink())
            }))
            .children(remote.map(|name| {
                row()
                    .key("connect-remote")
                    .w_full()
                    .gap(space::X2)
                    .center_y()
                    .child(text::para(th, format!("Connected to {name} now."), text::UI).color(th.ink3).grow(1.0).shrink())
                    .child(
                        theme::button(th, "connect-local", "Use this machine's commander", Tone::Quiet)
                            .on_press(State::go_local),
                    )
            }))
            .child(parts::sheet_actions(th).children(vec![
                theme::button_keys(th, "connect-cancel", "Cancel", Tone::Quiet, Keys::Text("esc"))
                    .on_press(State::close_connect),
                connect_button,
            ])),
    )
}

/// Leave the positioning layer mounted between dialogs. A new parent would
/// fade in with the scrim and show the thread list through the picker.
pub fn view(s: &State, th: &Theme) -> El {
    let leaving = s.appearance.blur.holder() == Some(MACHINES_GLASS);
    if s.machines.picker.is_some() || (!s.machines_dialog() && !leaving) {
        return widgets::solid_sheet(
            th,
            "machines-dialog",
            "picker-panel",
            |th| super::picker::view(s, th),
            State::close_picker,
        );
    }
    let th = glass::admitted(th, s.appearance.machines);
    let th = &th;
    let content = super::transfer::view(s, th)
        .or_else(|| pair(s, th))
        .or_else(|| approve(s, th))
        .or_else(|| revoke(s, th))
        .or_else(|| remirror(s, th))
        .or_else(|| connect(s, th))
        // SSH bootstrap (P2)
        .or_else(|| super::ssh::view(s, th));
    widgets::sheet(
        th,
        "machines-dialog",
        MACHINES_GLASS,
        content,
        State::close_machines_dialog,
        State::admit_machines,
    )
}

/// Escape closes a dialog; Return approves a phrase under review.
pub fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.machines_dialog() {
        return false;
    }
    if super::picker::on_key(s, key, tx) {
        return true;
    }
    // Thread transfer (H9)
    if super::transfer::on_key(s, key, tx) {
        return true;
    }
    match key.key {
        Key::Escape => {
            s.close_machines_dialog();
            true
        }
        Key::Enter if s.machines.approve.is_some() => {
            s.approve();
            true
        }
        // SSH bootstrap (P2): the field submits on its own; this is Return everywhere else.
        Key::Enter if s.machines.ssh.is_some() => {
            s.ssh_return();
            true
        }
        _ => false,
    }
}
