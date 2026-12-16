//! Settings › Secrets. Values leave a secure field only on a live command. The commander
//! sends back references and usage records. Access replies belong to one open editor.

mod access;
pub(super) use access::Editor;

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
use ftll_design::theme::{brand, icon, text::sentence};

/// What the Secrets page holds.
pub struct Secrets {
    /// The commander's last answer.
    pub overview: Option<Overview>,
    asked: HashMap<RequestId, u64>,
    sent: u64,
    shown: u64,
    pub(super) editor: Option<Editor>,
    history: TextEdit,
    pub error: Option<String>,
    /// Verify also reveals the helper's instructions and other store choices.
    pub(super) recovery: bool,
    /// The secret whose value is being replaced.
    pub replacing: Option<String>,
    expect: Option<u64>,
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
            editor: None,
            history: TextEdit::default(),
            error: None,
            recovery: false,
            replacing: None,
            expect: None,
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
            || self.editor.as_ref().and_then(|e| e.pending.as_ref()) == Some(request)
    }

    pub(super) fn editing(&self) -> bool {
        self.editor.is_some() || self.replacing.is_some() || self.removing.is_some()
    }

    fn revision(&self, name: &str) -> Option<u64> {
        self.overview
            .as_ref()?
            .secrets
            .iter()
            .find(|info| info.name == name && info.revision.is_some())?
            .revision
    }

    pub(super) fn dismiss(&mut self) {
        self.expect = None;
        self.value = TextEdit::default().secure();
        self.editor = None;
        self.replacing = None;
        self.removing = None;
        self.error = None;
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
        secrets.dismiss();
        secrets.expect = name.as_deref().and_then(|n| secrets.revision(n));
        secrets.replacing = name;
    }

    /// Sends the new value and wipes the field at once.
    pub fn save_secret(&mut self) {
        let language = self.language();
        let secrets = &mut self.settings.secrets;
        let Some(name) = secrets.replacing.clone() else {
            return;
        };
        if secrets.value.text.is_empty() {
            secrets.error = Some(language.tr("Enter a value.").into());
            return;
        }
        let value = Secret::new(std::mem::take(&mut secrets.value.text));
        let expect = secrets.expect;
        secrets.dismiss();
        self.ask_secrets(wire::Command::Set { name, value, expect });
    }

    /// The first press asks; the second removes.
    pub fn remove_secret(&mut self, name: String) {
        let secrets = &mut self.settings.secrets;
        if secrets.removing.as_deref() == Some(name.as_str()) {
            let expect = secrets.expect;
            secrets.dismiss();
            self.ask_secrets(wire::Command::Remove { name, expect });
        } else {
            secrets.dismiss();
            secrets.expect = secrets.revision(&name);
            secrets.removing = Some(name);
        }
    }

    pub fn use_secret_store(&mut self, store: Store) {
        self.settings.secrets.dismiss();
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
        if let Some(editor) = &mut secrets.editor
            && editor.pending.as_ref() == Some(request)
        {
            editor.pending = None;
            match outcome {
                Ok(Reply::Secret(wire::Reply::Policy {
                    name,
                    revision,
                    scope,
                    recent,
                })) if *name == editor.name.text => {
                    if editor.scope.is_some() {
                        // The commander confirmed the save. Reload the reference's new version.
                        secrets.dismiss();
                        self.read_secrets();
                    } else {
                        editor.scope = scope.clone();
                        editor.revision = *revision;
                        editor.recent = Some(recent.clone());
                    }
                }
                Err(error) => secrets.error = Some(error.message.clone()),
                _ => secrets.error = Some(language.tr("Reopen this secret to check access.").into()),
            }
            return;
        }
        let Some(order) = secrets.asked.remove(request) else {
            return;
        };
        if order < secrets.shown {
            return;
        }
        secrets.shown = order;
        match outcome {
            Ok(Reply::Secret(wire::Reply::Overview(overview))) => {
                if secrets
                    .overview
                    .as_ref()
                    .is_some_and(|old| old.store != overview.store)
                {
                    secrets.dismiss();
                }
                if previous(overview).is_none() {
                    secrets.recovery = false;
                }
                secrets.overview = Some(overview.clone());
                if !secrets.editing() {
                    secrets.error = None;
                }
            }
            Ok(_) => {}
            Err(error) if !secrets.editing() => secrets.error = Some(error.message.clone()),
            Err(_) => {}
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
    let portable = if overview.store == Store::Vault {
        th.tr("The construct unlocks the Vault at startup. Exports protect it with a passphrase.")
    } else if overview.portable {
        th.tr("Survives a construct move.")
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
        "keychain" | "file" => th.tr("In the keychain of the machine that made it, such as the machine that ran your previous construct. Replace it to keep it here."),
        "helper" => th.tr("In your vault, which this construct isn't using now."),
        _ => th.tr("Replace this secret to keep it in the current store."),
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
    let about = if info.revision.is_some() {
        localized!(
            th,
            "Agent secret · Version {}",
            "Secreto de agente · Versión {}",
            info.version
        )
    } else if info.label.is_empty() {
        localized!(th, "Version {}", "Versión {}", info.version)
    } else {
        localized!(th, "{} · Version {}", "{} · Versión {}", info.label, info.version)
    };
    let removing = secrets.removing.as_deref() == Some(info.name.as_str());
    let remove_name = name.clone();
    let access_name = name.clone();
    let controls = row()
        .flex_wrap()
        .gap(space::X2)
        .center_y()
        .child(readable_mark(th, &info.readable))
        .children(info.revision.is_some().then(|| {
            theme::button(
                th,
                &format!("secret-access-{access_name}"),
                th.tr("Access"),
                Tone::Secondary,
            )
            .on_press(move |s: &mut State| s.open_access(access_name.clone()))
        }))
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
    out
}

pub(super) fn replace_sheet(s: &State, th: &Theme, name: &str) -> El {
    let secrets = &s.settings.secrets;
    let label = secrets
        .overview
        .iter()
        .flat_map(|o| &o.secrets)
        .find(|i| i.name == name && i.revision == secrets.expect && i.readable != Readable::Elsewhere)
        .map(|i| i.label.as_str())
        .filter(|l| !l.is_empty())
        .unwrap_or(name);
    let title = localized!(th, "Replace secret", "Reemplazar secreto");
    let caption = |label: &str| text::line(th, label, brand::geist(14., 500., 21.)).color(th.ink);
    let well = |e: El| {
        e.w_full()
            .min_h(44.)
            .px(14.)
            .py(11.)
            .radius(brand::RADIUS_FIELD)
            .fill(th.well)
            .border(1., th.line_strong)
    };
    let style = brand::geist(14., 400., 22.);
    let cancel = |s: &mut State| s.replace_secret(None);
    super::view::panel(th, "secret-replace", title.clone(), cancel)
        .child(
            col().w_full().gap(8.).child(caption(th.tr("Name"))).child(well(
                text::para(th, label, style)
                    .key("secret-replace-name")
                    .color(th.ink)
                    .wrap_anywhere(),
            )),
        )
        .child(
            col()
                .w_full()
                .gap(8.)
                .child(caption(th.tr("New value")))
                .child(well(
                    text_input(&secrets.value, th.text(style))
                        .key("secret-value")
                        .label(th.tr("New value"))
                        .color(th.ink)
                        .placeholder(th.tr("Paste the new value"), th.ink3)
                        .single_line()
                        .secure()
                        .autofocus()
                        .on_edit_opt(|s: &mut State| {
                            s.settings
                                .secrets
                                .replacing
                                .is_some()
                                .then_some(&mut s.settings.secrets.value)
                        })
                        .on_submit(|s: &mut State, _| s.save_secret()),
                )),
        )
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "Only the name and status will appear in Settings.",
                    "En Ajustes solo aparecerán el nombre y el estado."
                ),
                brand::geist(14., 400., 21.),
            )
            .color(th.ink2),
        )
        .children(
            secrets
                .error
                .as_ref()
                .map(|error| failure(th, "secret-value-error", error)),
        )
        .child(
            parts::sheet_actions(th)
                .pt(18.)
                .gap(9.)
                .flex_wrap()
                .child(
                    parts::Button::new(th.tr("Cancel"))
                        .tone(Tone::Quiet)
                        .large()
                        .build(th)
                        .key("secret-cancel")
                        .on_press(cancel),
                )
                .child(
                    parts::Button::new(title)
                        .tone(Tone::Primary)
                        .large()
                        .keys(parts::Keys::Return)
                        .build(th)
                        .key("secret-save")
                        .on_press(State::save_secret),
                ),
        )
}

// A locked helper may be on the same host. Only an authorisation refusal
// with a previous successful use identifies the moved state.
fn previous(overview: &Overview) -> Option<&wire::PreviousHost> {
    match (&overview.store, &overview.status) {
        (Store::Helper { .. }, Status::NotAuthorized { .. }) => overview.previous_host.as_ref(),
        _ => None,
    }
}

fn last_use(s: &State, th: &Theme, host: &wire::PreviousHost) -> String {
    let Ok(at) = jiff::Timestamp::from_millisecond(host.last_used_at) else {
        return host.name.clone();
    };
    static ZONE: std::sync::LazyLock<jiff::tz::TimeZone> =
        std::sync::LazyLock::new(ftll_client::device::local_zone);
    let at = at.to_zoned(ZONE.clone());
    let same_year = jiff::Timestamp::from_millisecond(s.sidebar.now())
        .is_ok_and(|now| now.to_zoned(ZONE.clone()).year() == at.year());
    let format = match (th.language, same_year) {
        (theme::Language::English, true) => "%b %-d",
        (theme::Language::English, false) => "%b %-d, %Y",
        (theme::Language::Spanish, true) => "%d/%m",
        (theme::Language::Spanish, false) => "%d/%m/%Y",
    };
    let date = at.strftime(format);
    localized!(
        th,
        "{} · Last used {date}",
        "{} · Último uso el {date}",
        host.name
    )
}

fn moved(s: &State, th: &Theme, host: &wire::PreviousHost) -> [El; 2] {
    let home = crate::connection::known_commander(s)
        .unwrap_or_else(|| localized!(th, "the new machine", "el equipo nuevo"));
    let verify = localized!(
        th,
        "Verify your construct on {home}",
        "Verifica tu constructo en {home}"
    );
    let detail = localized!(
        th,
        "The vault needs to trust {home} before it can open saved secrets.",
        "La bóveda debe confiar en {home} para abrir los secretos guardados."
    );
    let check = theme::button(
        th,
        "secrets-check",
        &localized!(th, "Verify", "Verificar"),
        Tone::Primary,
    )
    .help(th.tr("Give this construct access in your vault, then check again."))
    .on_press(|s: &mut State| {
        s.settings.secrets.recovery = true;
        s.read_secrets();
    });
    let ask = super::view::notice(th, parts::Lamp::Signal, &verify, &detail, check).key("secrets-authorise");
    let last = row()
        .key("secrets-previous-host")
        .w_full()
        .center_y()
        .gap(13.)
        .min_h(70.)
        .py(10.)
        .border_sides(glass::TOP, th.line)
        .child(icon::icon(&icon::LOCK, th.ink2))
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(
                    text::line(
                        th,
                        localized!(th, "Previous host", "Equipo anterior"),
                        brand::geist(15., 500., 23.),
                    )
                    .color(th.ink),
                )
                .child(
                    text::para(th, last_use(s, th, host), brand::geist(13., 400., 20.))
                        .key("secrets-last-use")
                        .wrap_anywhere()
                        .color(th.ink2),
                ),
        )
        .child(
            text::line(th, th.tr("Locked"), brand::mono(12., 400., 18.))
                .color(th.ink2)
                .px(8.)
                .py(3.)
                .radius(brand::RADIUS_CARD)
                .border(1., th.line),
        );
    [ask, last]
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

fn authorise(th: &Theme, store: &Store) -> &'static str {
    match store {
        Store::Helper { .. } => th.tr("Give this construct access in your vault, then check again."),
        _ => th.tr("Import your sealed export or replace the missing secrets here."),
    }
}

/// The page.
pub fn page(s: &State, th: &Theme) -> Vec<El> {
    let secrets = &s.settings.secrets;
    let host = secrets.overview.as_ref().and_then(previous);
    let about = if host.is_some() {
        localized!(
            th,
            "The vault still trusts the machine that ran your construct.",
            "La bóveda aún confía en el equipo que ejecutaba tu constructo."
        )
    } else {
        localized!(
            th,
            "Managed by your construct.",
            "Tu constructo gestiona los secretos."
        )
    };
    let mut out = vec![
        col()
            .w_full()
            .gap(6.)
            .child(text::line(th, th.tr("Secrets"), brand::PAGE_TITLE).color(th.ink))
            .child(text::para(th, about, brand::geist(15., 400., 23.)).color(th.ink2)),
    ];
    if let Some(error) = &secrets.error
        && secrets.replacing.is_none()
    {
        out.push(failure(th, "secrets-error", error));
    }
    if let Some(editor) = &secrets.editor {
        out.extend(access::page(s, th, editor));
        return out;
    }
    let Some(overview) = &secrets.overview else {
        out.push(card(
            th,
            th.tr("Store"),
            vec![action_row(th, th.tr("Asking the construct"), "", row())],
        ));
        return out;
    };

    if let Some(host) = host {
        out.extend(moved(s, th, host));
        if !secrets.recovery {
            return out;
        }
    }

    // After re-entry several stores may still have a reference to the same name.
    // Show its active copy once, including in the count of unreadable entries.
    let mut names = std::collections::BTreeMap::<&str, &Info>::new();
    for info in &overview.secrets {
        let priority = |r: &Info| (r.revision.is_some(), r.readable != Readable::Elsewhere);
        if names
            .get(info.name.as_str())
            .is_none_or(|previous| priority(info) > priority(previous))
        {
            names.insert(info.name.as_str(), info);
        }
    }
    let unreadable = names
        .values()
        .filter(|info| info.readable != Readable::Ok)
        .count();
    let refused = matches!(
        overview.status,
        Status::Locked { .. } | Status::NotAuthorized { .. }
    );
    if unreadable > 0 && !refused {
        out.push(card(
            th,
            th.tr("Replace here"),
            vec![
                action_row(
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
                    th.tr("Replace missing values here. Copies in other stores stay there."),
                    theme::button(th, "secrets-check", th.tr("Check again"), Tone::Secondary)
                        .on_press(|s: &mut State| s.read_secrets()),
                )
                .key("secrets-left"),
            ],
        ));
    }
    if host.is_none() && unreadable > 0 && refused {
        let mut rows = vec![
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
                                    "This construct can't read {unreadable} of its secrets",
                                    "Este constructo no puede leer {unreadable} de sus secretos"
                                ),
                                text::UI_STRONG,
                            )
                            .color(th.ink),
                        ),
                )
                .child(text::para(th, authorise(th, &overview.store), text::UI).color(th.ink2)),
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
            .child(text::line(th, th.tr("Authorise this construct"), text::READ_STRONG).color(th.ink))
            .children(rows);
        // Motion (A1): it unfolds from its top as its room grows, and folds shut when Check again
        // finds the commander authorised, so it never draws over the Store card under it.
        out.push(theme::motion::unfold(parts::ticks(
            glass::approval(th, panel),
            th.signal,
            "secrets-authorise-card",
        )));
    }

    let vault = overview.store == Store::Vault;
    let mut controls = row()
        .center_y()
        .gap(space::X3)
        .child(status_mark(th, &overview.status));
    if vault {
        controls = controls.child(
            theme::button(
                th,
                "secret-add",
                th.tr("Add secret"),
                if secrets.editing() {
                    Tone::Secondary
                } else {
                    Tone::Primary
                },
            )
            .on_press(|s: &mut State| {
                let secrets = &mut s.settings.secrets;
                secrets.dismiss();
                secrets.editor = Some(Editor::new());
            }),
        );
    } else {
        controls = controls.child(
            theme::button(th, "secrets-use-vault", th.tr("Use FTLL Vault"), Tone::Primary)
                .on_press(|s: &mut State| s.use_secret_store(Store::Vault)),
        );
    }
    let mut rows = vec![
        action_row(
            th,
            if vault {
                th.tr("FTLL Vault")
            } else {
                &overview.describe
            },
            &status_sentence(&status_line(th, overview)),
            controls,
        )
        .key("secrets-store"),
    ];
    rows.extend(names.values().map(|info| secret_row(s, th, info)));
    out.push(card(th, th.tr("Store"), rows));

    let choices = vec![
        row().w_full().gap(space::X2).center_y().py(space::X3)
            .child(field(th, &secrets.history, "secret-history-name", th.tr("Secret name"), th.tr("Name of a removed secret"))
                .on_edit(|s: &mut State| &mut s.settings.secrets.history)
                .on_submit(|s: &mut State, _| s.open_access(s.settings.secrets.history.text.clone())).grow(1.0))
            .child(theme::button(th, "secret-history", th.tr("View history"), Tone::Secondary)
                .on_press(|s: &mut State| s.open_access(s.settings.secrets.history.text.clone()))),
        col()
            .key("secrets-helper")
            .w_full()
            .px(space::X1)
            .py(space::X3)
            .gap(space::X2)
            .child(text::line(th, th.tr("External vault helper"), text::UI_STRONG).color(th.ink))
            .child(
                text::para(
                    th,
                    th.tr("Use a helper for provider keys in 1Password or another store. Agent secrets stay in FTLL Vault. Keep tokens out of this command."),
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
    out.push(card(th, th.tr("Advanced"), choices));
    out
}

/// The store's status line as a sentence; a vault that gave no hint leaves the line empty rather
/// than reading "Something went wrong."
fn status_sentence(line: &str) -> String {
    if line.trim().is_empty() {
        String::new()
    } else {
        sentence(line)
    }
}
