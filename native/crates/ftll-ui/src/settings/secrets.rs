//! Settings › Secrets (K2, `docs/SECRETS.md`): where the commander keeps its own secrets (the Boat
//! key, for one), whether that store answers, and each secret by reference. Everything is asked of
//! the commander (`secret.*`); it never sends a value back.
//!
//! - The store card: the store, its status, and the choice of store (this machine's keychain, the
//!   operator's vault through a helper command, or Deadbolt, alpha).
//! - When this commander can't read some secrets (after a move, or once revoked), a card says how
//!   many, quotes the vault's own hint, and says how to authorise this commander there.
//! - Each secret: its name, label, version and whether it reads now, with Replace (a secure field,
//!   drawn as dots and wiped when sent or closed) and Remove (pressed twice).
//!
//! Only the newest request's answer is shown; a late answer to an older one is dropped.

use crate::i18n::Translate;
use std::collections::HashMap;

use ftll_client::Update;
use ftll_protocol::credential::Secret;
use ftll_protocol::secret::{self as wire, Info, Overview, Readable, Status, Store};
use ftll_protocol::{Command, Reply, RequestId};
use rune::{El, TextEdit, col, row, text_input};

use super::view::{action_row, card, failure};
use crate::app::State;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Status as Mark, Theme, glass, radius, space, text};

/// What the Secrets page holds.
pub struct Secrets {
    /// The commander's last answer.
    pub overview: Option<Overview>,
    asked: HashMap<RequestId, u64>,
    sent: u64,
    shown: u64,
    pub error: Option<String>,
    /// The secret whose value is being replaced.
    pub replacing: Option<String>,
    /// The new value: secure, wiped when sent and when closed.
    pub value: TextEdit,
    /// The secret Remove was pressed on once.
    pub removing: Option<String>,
    /// The helper command, as typed.
    pub helper: TextEdit,
}

impl Default for Secrets {
    fn default() -> Self {
        Self {
            overview: None,
            asked: HashMap::new(),
            sent: 0,
            shown: 0,
            error: None,
            replacing: None,
            value: TextEdit::default().secure(),
            removing: None,
            helper: TextEdit::default(),
        }
    }
}

impl Secrets {
    /// Motion (A1): whether `request` is one of the page's own, still unanswered.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        self.asked.contains_key(request)
    }
}

impl State {
    fn ask_secrets(&mut self, command: wire::Command) {
        let changes = command.changes();
        if let Some(id) = self.send(Command::Secret(command)) {
            let secrets = &mut self.settings.secrets;
            secrets.sent += 1;
            secrets.asked.insert(id, secrets.sent);
        } else if changes {
            self.settings.secrets.error = self.notice.take();
        }
    }

    /// Asks the commander for the page again ("Check again" too).
    pub fn read_secrets(&mut self) {
        if self.outbox.is_some() {
            self.ask_secrets(wire::Command::Overview);
        }
    }

    pub fn replace_secret(&mut self, name: Option<String>) {
        let secrets = &mut self.settings.secrets;
        secrets.value = TextEdit::default().secure();
        secrets.removing = None;
        secrets.replacing = name;
    }

    /// Sends the new value and wipes the field at once.
    pub fn save_secret(&mut self) {
        let secrets = &mut self.settings.secrets;
        let Some(name) = secrets.replacing.take() else {
            return;
        };
        let value = Secret::new(std::mem::take(&mut secrets.value.text));
        secrets.value = TextEdit::default().secure();
        if value.is_empty() {
            return;
        }
        secrets.error = None;
        self.ask_secrets(wire::Command::Set { name, value });
    }

    /// The first press asks; the second removes.
    pub fn remove_secret(&mut self, name: String) {
        let secrets = &mut self.settings.secrets;
        if secrets.removing.as_deref() == Some(name.as_str()) {
            secrets.removing = None;
            secrets.error = None;
            self.ask_secrets(wire::Command::Remove { name });
        } else {
            secrets.replacing = None;
            secrets.removing = Some(name);
        }
    }

    pub fn use_secret_store(&mut self, store: Store) {
        self.settings.secrets.error = None;
        self.ask_secrets(wire::Command::UseStore { store });
    }

    /// The helper command as typed, split on spaces.
    pub fn use_helper(&mut self) {
        let argv: Vec<String> = self
            .settings
            .secrets
            .helper
            .text
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        if !argv.is_empty() {
            self.use_secret_store(Store::Helper { argv });
        }
    }

    pub(crate) fn secrets_update(&mut self, update: &Update) {
        let language = self.keys.remembered.language;
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let secrets = &mut self.settings.secrets;
        let Some(order) = secrets.asked.remove(request) else {
            return;
        };
        match outcome {
            Ok(Reply::Secret(wire::Reply::Overview(overview))) => {
                if order >= secrets.shown {
                    secrets.shown = order;
                    secrets.overview = Some(overview.clone());
                }
            }
            Ok(_) => {}
            Err(error) => {
                secrets.error = Some(localized!(
                    language,
                    "The commander said: {}",
                    "El coordinador dijo: {}",
                    error.message
                ));
            }
        }
    }
}

fn status_mark(th: &Theme, status: &Status) -> El {
    let (mark, words) = match status {
        Status::Ok => (Mark::Online, th.tr("Ready")),
        Status::Locked { .. } => (Mark::Waiting, th.tr("Locked")),
        Status::NotAuthorized { .. } => (Mark::Waiting, th.tr("Not authorised")),
        Status::Unavailable { .. } => (Mark::Failed, th.tr("Unavailable")),
    };
    parts::state(th, mark, words)
}

fn status_line(th: &Theme, overview: &Overview) -> String {
    let portable = if overview.portable {
        th.tr("Survives a commander move.")
    } else {
        th.tr("Stays on this machine; a move leaves these secrets behind.")
    };
    match &overview.status {
        Status::Ok => portable.to_owned(),
        Status::Locked { hint } | Status::NotAuthorized { hint } => hint.clone(),
        Status::Unavailable { reason } => reason.clone(),
    }
}

/// Where a secret whose reference points into another kind of store is.
fn elsewhere<'a>(th: &'a Theme, scheme: &str) -> &'a str {
    match scheme {
        "keychain" | "file" => th.tr("In the keychain of the machine that made it, such as the old commander. Replace it to keep it here."),
        "helper" => th.tr("In your vault, which this commander isn't using now."),
        "deadbolt" => th.tr("In Deadbolt, which this commander isn't using now."),
        _ => th.tr("In a store this commander isn't using now."),
    }
}

/// `text` with its first letter capitalised: hints come from vaults in any case.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn readable_mark(th: &Theme, readable: &Readable) -> El {
    let (mark, words) = match readable {
        Readable::Ok => (Mark::Done, th.tr("Readable")),
        Readable::Missing => (Mark::Failed, th.tr("Missing from the vault")),
        Readable::Elsewhere => (Mark::Offline, th.tr("Kept elsewhere")),
        Readable::Blocked { .. } => (Mark::Waiting, th.tr("Can't read")),
    };
    parts::state(th, mark, words)
}

fn secret_row(s: &State, th: &Theme, info: &Info) -> El {
    let secrets = &s.settings.secrets;
    let name = info.name.clone();
    let about = if info.label.is_empty() {
        localized!(th, "Version {}", "Versión {}", info.version)
    } else {
        localized!(th, "{}. Version {}", "{}. Versión {}", info.label, info.version)
    };
    let removing = secrets.removing.as_deref() == Some(info.name.as_str());
    let remove_name = name.clone();
    let controls = row()
        .gap(space::X2)
        .center_y()
        .child(readable_mark(th, &info.readable))
        .child(
            theme::button(
                th,
                &format!("secret-replace-{name}"),
                th.tr("Replace"),
                Tone::Secondary,
            )
            .on_press(move |s: &mut State| s.replace_secret(Some(name.clone()))),
        )
        .child(
            theme::button(
                th,
                &format!("secret-remove-{remove_name}"),
                if removing {
                    th.tr("Remove for good")
                } else {
                    th.tr("Remove")
                },
                if removing { Tone::Primary } else { Tone::Quiet },
            )
            .on_press(move |s: &mut State| s.remove_secret(remove_name.clone())),
        );
    let mut out = col()
        .key(format!("secret-{}", info.name))
        .w_full()
        .child(action_row(th, &info.name, &about, controls));
    // Under the row: where a secret kept elsewhere is, or a secret's own reason when the store
    // as a whole answers (when it doesn't, the card at the top already says why).
    let store_ok = secrets.overview.as_ref().is_some_and(|o| o.status == Status::Ok);
    let caption = match &info.readable {
        Readable::Elsewhere => Some(elsewhere(th, &info.scheme).to_owned()),
        Readable::Blocked { message } if store_ok => Some(sentence(message)),
        _ => None,
    };
    if let Some(caption) = caption {
        out = out.child(
            text::para(th, caption, text::UI)
                .color(th.ink3)
                .px(space::X1)
                .pb(space::X2),
        );
    }
    // Motion (A1): Replace's field unfolds under its row; Save sends the value, wipes the field
    // and folds it shut, as Cancel does.
    if secrets.replacing.as_deref() == Some(info.name.as_str()) {
        out = out.child(theme::motion::unfold(
            row()
                .key(format!("secret-replacing-{}", info.name))
                .w_full()
                .gap(space::X2)
                .px(space::X1)
                .pb(space::X3)
                .center_y()
                .child(
                    field(
                        th,
                        &secrets.value,
                        "secret-value",
                        th.tr("New value"),
                        th.tr("Paste the new value"),
                    )
                    .secure()
                    .on_edit(|s: &mut State| &mut s.settings.secrets.value)
                    .on_submit(|s: &mut State, _| s.save_secret())
                    .grow(1.0),
                )
                .child(
                    theme::button(th, "secret-save", th.tr("Save"), Tone::Primary)
                        .on_press(|s: &mut State| s.save_secret()),
                )
                .child(
                    theme::button(th, "secret-cancel", th.tr("Cancel"), Tone::Secondary)
                        .on_press(|s: &mut State| s.replace_secret(None)),
                ),
        ));
    }
    out
}

fn field(th: &Theme, edit: &TextEdit, key: &str, label: &str, placeholder: &str) -> El {
    text_input(edit, th.text(text::CODE))
        .key(key.to_owned())
        .label(label.to_owned())
        .placeholder(placeholder, th.ink3)
        .color(th.ink)
        .single_line()
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line_strong)
}

/// How to authorise this commander on the store it uses.
fn authorise_steps(th: &Theme, store: &Store) -> Vec<String> {
    match store {
        Store::Deadbolt { vault, .. } => vec![
            th.tr("On this commander, run the first; on a device that has the vault, the second with the code it shows.")
                .into(),
            "deadbolt join".into(),
            format!("deadbolt approve CODE --vault {vault}"),
        ],
        Store::Helper { .. } => vec![
            th.tr("Give this commander access in your vault (a new service token on this machine, say), and revoke the old commander there.")
                .into(),
        ],
        Store::Keychain => vec![th.tr("Keychain secrets stay on the machine that made them: replace each one here.").into()],
        // The FTLL Vault (K3)
        Store::Vault => vec![
            th.tr("Vault secrets move sealed in an export: import it on the new commander, or set each one again here.")
                .into(),
        ],
    }
}

/// The page.
pub fn page(s: &State, th: &Theme) -> Vec<El> {
    let secrets = &s.settings.secrets;
    let mut out = Vec::new();
    if let Some(error) = &secrets.error {
        out.push(failure(th, "secrets-error", error));
    }
    let Some(overview) = &secrets.overview else {
        out.push(card(
            th,
            th.tr("Store"),
            vec![action_row(th, th.tr("Asking the commander"), "", row())],
        ));
        return out;
    };

    let unreadable = overview.unreadable();
    let refused = matches!(
        overview.status,
        Status::Locked { .. } | Status::NotAuthorized { .. }
    );
    if unreadable > 0 && !refused {
        out.push(card(
            th,
            th.tr("Replace here"),
            vec![action_row(
                th,
                &if unreadable == 1 {
                    th.tr("One secret can't be read here").to_owned()
                } else {
                    localized!(
                        th,
                        "{unreadable} secrets can't be read here",
                        "{unreadable} secretos no se pueden leer aquí"
                    )
                },
                if unreadable == 1 {
                    th.tr("It stayed in another machine's keychain, or is missing from the vault. Replace it below.")
                } else {
                    th.tr("They stayed in another machine's keychain, or are missing from the vault. Replace each one below.")
                },
                theme::button(th, "secrets-check", th.tr("Check again"), Tone::Secondary)
                    .on_press(|s: &mut State| s.read_secrets()),
            )
            .key("secrets-left")],
        ));
    }
    if unreadable > 0 && refused {
        let mut rows =
            vec![
                col()
                    .key("secrets-authorise")
                    .w_full()
                    .px(space::X1)
                    .py(space::X3)
                    .gap(space::X1)
                    .child(
                        row()
                            .gap(space::X2)
                            .center_y()
                            .child(parts::mark(th, Mark::Waiting))
                            .child(
                                text::line(
                                    th,
                                    localized!(
                                        th,
                                        "This commander can't read {unreadable} of its secrets",
                                        "Este coordinador no puede leer {unreadable} de sus secretos"
                                    ),
                                    text::UI_STRONG,
                                )
                                .color(th.ink),
                            ),
                    )
                    .children(authorise_steps(th, &overview.store).into_iter().enumerate().map(
                        |(at, step)| {
                            if at == 0 {
                                text::para(th, step, text::UI).color(th.ink2)
                            } else {
                                text::line(th, step, text::CODE).color(th.ink2)
                            }
                        },
                    )),
            ];
        rows.push(action_row(
            th,
            th.tr("Then check again"),
            th.tr("Secrets kept elsewhere need replacing here."),
            theme::button(th, "secrets-check", th.tr("Check again"), Tone::Secondary)
                .on_press(|s: &mut State| s.read_secrets()),
        ));
        // The one thing on this page waiting on the user: the approvals' bracketed card.
        let panel = col()
            .key("secrets-waiting")
            .w_full()
            .px(space::X4 + 2.0)
            .pt(space::X3 + 2.0)
            .pb(space::X4)
            .gap(space::X1)
            .child(text::line(th, th.tr("Authorise this commander"), text::READ_STRONG).color(th.ink))
            .children(rows);
        // Motion (A1): it unfolds from its top as its room grows, and folds shut when Check again
        // finds the commander authorised, so it never draws over the Store card under it.
        out.push(theme::motion::unfold(parts::ticks(
            glass::approval(th, panel),
            th.signal,
            "secrets-authorise-card",
        )));
    }

    out.push(card(
        th,
        th.tr("Store"),
        vec![
            action_row(
                th,
                &sentence(&overview.describe),
                &sentence(&status_line(th, overview)),
                status_mark(th, &overview.status),
            )
            .key("secrets-store"),
        ],
    ));

    let rows: Vec<El> = if overview.secrets.is_empty() {
        vec![action_row(
            th,
            th.tr("None yet"),
            th.tr("Secrets appear here when part of FTLL keeps one, such as a Boat API key."),
            row(),
        )]
    } else {
        overview
            .secrets
            .iter()
            .map(|info| secret_row(s, th, info))
            .collect()
    };
    out.push(card(th, th.tr("Secrets"), rows));

    let keychain = !matches!(overview.store, Store::Keychain);
    let deadbolt = !matches!(overview.store, Store::Deadbolt { .. });
    let mut choices = vec![
        col()
            .key("secrets-helper")
            .w_full()
            .px(space::X1)
            .py(space::X3)
            .gap(space::X2)
            .child(text::line(th, th.tr("Your vault"), text::UI_STRONG).color(th.ink))
            .child(
                text::para(
                    th,
                    th.tr("A program FTLL asks for one secret at a time (ftll-secret-helper/1): 1Password, pass, Bitwarden or your own. Secrets survive a commander move."),
                    text::UI,
                )
                .color(th.ink3),
            )
            .child(
                row()
                    .w_full()
                    .gap(space::X2)
                    .center_y()
                    .child(
                        field(th, &secrets.helper, "secrets-helper-command", th.tr("Helper command"), "ftll-op-helper --vault FTLL")
                            .on_edit(|s: &mut State| &mut s.settings.secrets.helper)
                            .on_submit(|s: &mut State, _| s.use_helper())
                            .grow(1.0),
                    )
                    .child(
                        theme::button(th, "secrets-use-helper", th.tr("Use"), Tone::Secondary)
                            .on_press(|s: &mut State| s.use_helper()),
                    ),
            ),
    ];
    if deadbolt {
        choices.push(
            action_row(
                th,
                th.tr("Deadbolt (alpha)"),
                th.tr("Items in a Deadbolt vault named ftll. Alpha: it doesn't unlock by itself after a restart, and while unlocked any program running as you can read it."),
                theme::button(th, "secrets-use-deadbolt", th.tr("Use Deadbolt"), Tone::Secondary).on_press(
                    |s: &mut State| {
                        s.use_secret_store(Store::Deadbolt {
                            program: "deadbolt".into(),
                            vault: "ftll".into(),
                        })
                    },
                ),
            )
            .key("secrets-deadbolt"),
        );
    }
    if keychain {
        choices.push(
            action_row(
                th,
                th.tr("This machine's keychain"),
                th.tr("Secrets stay on this machine."),
                theme::button(
                    th,
                    "secrets-use-keychain",
                    th.tr("Use the keychain"),
                    Tone::Secondary,
                )
                .on_press(|s: &mut State| s.use_secret_store(Store::Keychain)),
            )
            .key("secrets-keychain"),
        );
    }
    out.push(card(th, th.tr("Change the store"), choices));
    out
}
