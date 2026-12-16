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
use crate::theme::{self, Theme, glass, radius, space, text};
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
    pub(crate) changing_store: bool,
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
            changing_store: false,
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
        self.changing_store || self.editing_secret()
    }

    fn editing_secret(&self) -> bool {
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
        self.changing_store = false;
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
                if !secrets.editing_secret() {
                    secrets.error = None;
                }
            }
            Ok(_) => {}
            Err(error) if !secrets.editing_secret() => secrets.error = Some(error.message.clone()),
            Err(_) => {}
        }
    }
}

fn indicator(th: &Theme, lamp: parts::Lamp, words: &str) -> El {
    row().gap(8.).center_y().child(parts::lamp(th, lamp, 7.)).child(
        text::para(th, words, brand::geist(13., 400., 20.))
            .color(th.ink2)
            .shrink(),
    )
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
        "file" => th.tr("In the keychain of the machine that made it, such as the machine that ran your previous construct. Replace it to keep it here."),
        "helper" => th.tr("In your vault, which this construct isn't using now."),
        _ => th.tr("Replace this secret to keep it in the current store."),
    }
}

fn readable_mark(th: &Theme, readable: &Readable, locked: bool) -> El {
    use parts::Lamp;
    let (lamp, words) = match readable {
        Readable::Ok => (Lamp::Live, th.tr("Ready").to_owned()),
        Readable::Missing => (Lamp::Fault, th.tr("Missing from the vault").to_owned()),
        Readable::Elsewhere => (Lamp::Signal, localized!(th, "Set again", "Volver a definir")),
        Readable::Blocked { .. } if locked => {
            (Lamp::Offline, localized!(th, "Vault locked", "Bóveda bloqueada"))
        }
        Readable::Blocked { .. } => (Lamp::Signal, th.tr("Can't read").to_owned()),
    };
    indicator(th, lamp, &words)
}

// Agent secrets stay in FTLL Vault when a provider helper is selected.
fn uses_store(overview: &Overview, info: &Info) -> bool {
    overview.store == Store::Vault || info.revision.is_none()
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
    let locked = secrets
        .overview
        .as_ref()
        .is_some_and(|o| matches!(o.status, Status::Locked { .. }) && uses_store(o, info));
    let look = if locked {
        parts::Look::Disabled
    } else {
        parts::Look::Rest
    };
    let removing = secrets.removing.as_deref() == Some(info.name.as_str());
    let remove_name = name.clone();
    let access_name = name.clone();
    let controls = row()
        .flex_wrap()
        .gap(space::X2)
        .center_y()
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
            parts::Button::new(localized!(th, "Replace…", "Reemplazar…"))
                .look(look)
                .build(th)
                .key(format!("secret-replace-{name}"))
                .on_press(move |s: &mut State| s.replace_secret(Some(name.clone()))),
        )
        .child(
            parts::Button::new(if removing {
                th.tr("Remove for good")
            } else {
                th.tr("Remove")
            })
            .tone(if removing { Tone::Primary } else { Tone::Quiet })
            .look(look)
            .build(th)
            .key(format!("secret-remove-{remove_name}"))
            .on_press(move |s: &mut State| s.remove_secret(remove_name.clone())),
        );
    let mut out = col()
        .key(format!("secret-{}", info.name))
        .w_full()
        .border_sides(glass::TOP, th.line)
        .child(
            row()
                .w_full()
                .min_h(81.)
                .py(12.)
                .gap(12.)
                .center_y()
                .flex_wrap()
                .child(
                    col()
                        .w(266.)
                        .shrink()
                        .min_w(156.)
                        .gap(4.)
                        .child(
                            text::para(th, &info.name, brand::geist(15., 510., 23.))
                                .color(th.ink)
                                .wrap_anywhere(),
                        )
                        .child(
                            text::para(th, about, brand::geist(13., 400., 20.))
                                .color(th.ink2)
                                .wrap_anywhere(),
                        ),
                )
                .child(
                    text::para(
                        th,
                        if info.owner.is_empty() {
                            th.tr("Unknown")
                        } else {
                            &info.owner
                        },
                        brand::CODE,
                    )
                    .key(format!("secret-owner-{}", info.name))
                    .color(th.ink)
                    .w(124.)
                    .wrap_anywhere(),
                )
                .child(readable_mark(th, &info.readable, locked).w(145.).shrink())
                .child(controls.grow(1.).justify_end()),
        );
    // Under the row: where a secret kept elsewhere is, or a secret's own reason when the store
    // as a whole answers (when it doesn't, the card at the top already says why).
    let store_ok = secrets.overview.as_ref().is_some_and(|o| o.status == Status::Ok);
    let caption = match &info.readable {
        Readable::Elsewhere if info.scheme != "keychain" => Some(elsewhere(th, &info.scheme).to_owned()),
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

fn check_vault(th: &Theme) -> El {
    theme::button(th, "secrets-check", th.tr("Check again"), Tone::Secondary)
        .on_press(|s: &mut State| s.read_secrets())
}

fn change_vault(th: &Theme) -> El {
    let change = |s: &mut State| {
        let secrets = &mut s.settings.secrets;
        let open = !secrets.changing_store;
        secrets.dismiss();
        secrets.changing_store = open;
    };

    theme::button(
        th,
        "secrets-change",
        &localized!(th, "Change vault…", "Cambiar bóveda…"),
        Tone::Secondary,
    )
    .on_press(change)
}

fn vault_status(th: &Theme, overview: &Overview, name: &str, blocked: usize) -> El {
    let vault = overview.store == Store::Vault;
    let locked = matches!(overview.status, Status::Locked { .. });
    let one_password = match &overview.store {
        Store::Helper { argv } => argv
            .first()
            .is_some_and(|program| program.rsplit('/').next() == Some("ftll-op-helper")),
        _ => false,
    };
    let store_name = if one_password {
        "1Password"
    } else if vault {
        th.tr("FTLL Vault")
    } else {
        &overview.describe
    };
    let why = if one_password && overview.status == Status::Ok {
        localized!(
            th,
            "If you move your construct, approve its new Mac in 1Password.",
            "Si trasladas el constructo, autoriza su nuevo Mac en 1Password."
        )
    } else {
        status_sentence(&status_line(th, overview))
    };
    if overview.status == Status::Ok {
        let lock = row()
            .size(25., 25.)
            .center()
            .child(rune::icon(&icon::LOCK, icon::RAIL).color(th.ink));
        row()
            .key("secrets-store")
            .w_full()
            .gap(20.)
            .py(25.)
            .center_y()
            .border_sides([1., 0., 1., 0.], th.line)
            .child(lock)
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(6.)
                    .child(
                        row()
                            .gap(9.)
                            .center_y()
                            .flex_wrap()
                            .child(
                                text::para(th, store_name, brand::geist(17., 540., 26.))
                                    .color(th.ink)
                                    .shrink(),
                            )
                            .child(parts::lamp(th, parts::Lamp::Live, 7.))
                            .child(
                                text::line(th, th.tr("Ready"), brand::mono(12., 400., 18.))
                                    .color(brand::palette(th).live),
                            ),
                    )
                    .child(
                        text::para(th, &why, brand::geist(14., 400., 21.))
                            .color(th.ink2)
                            .wrap_anywhere(),
                    ),
            )
            .child(change_vault(th))
    } else {
        let title = match overview.status {
            Status::Locked { .. } => localized!(
                th,
                "Unlock {store_name} on {name}",
                "Desbloquea {store_name} en {name}"
            ),
            Status::NotAuthorized { .. } => localized!(
                th,
                "Allow {name} to use {store_name}",
                "Permite que {name} use {store_name}"
            ),
            _ => localized!(
                th,
                "{store_name} is unavailable on {name}",
                "{store_name} no está disponible en {name}"
            ),
        };

        let detail = match blocked {
            0 => String::new(),
            1 => localized!(
                th,
                "Your construct can’t use one secret. ",
                "Tu constructo no puede usar un secreto. "
            ),
            n => localized!(
                th,
                "Your construct can’t use {n} secrets. ",
                "Tu constructo no puede usar {n} secretos. "
            ),
        };
        let instruction = if one_password && locked {
            localized!(
                th,
                "Sign in to 1Password on {name}, then check again.",
                "Inicia sesión en 1Password en {name} y vuelve a comprobarlo."
            )
        } else if why.is_empty() {
            authorise(th, &overview.store).to_owned()
        } else {
            why
        };
        let recovery = col()
            .key("secrets-authorise")
            .w_full()
            .py(24.)
            .gap(14.)
            .border_sides([1., 0., 1., 0.], th.line)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(12.)
                    .child(parts::lamp(th, parts::Lamp::Signal, 7.))
                    .child(
                        text::para(th, title, brand::geist(18., 520., 27.))
                            .color(th.ink)
                            .grow(1.)
                            .shrink(),
                    )
                    .child(check_vault(th)),
            )
            .child(
                text::para(th, format!("{detail}{instruction}"), brand::geist(14., 400., 22.))
                    .max_w(610.)
                    .color(th.ink2)
                    .wrap_anywhere(),
            );
        theme::motion::unfold(recovery)
    }
}

fn vault_options(secrets: &Secrets, th: &Theme, vault: bool) -> El {
    let helper = col()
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
            );
    let mut options = col().key("secrets-options").w_full().gap(10.);
    if !vault {
        let about = localized!(
            th,
            "Choose FTLL Vault to add agent secrets. Existing values stay in their original vault.",
            "Elige FTLL Vault para añadir secretos de agente. Los valores existentes se quedan en su bóveda original."
        );
        let choose = theme::button(th, "secrets-use-vault", th.tr("Use FTLL Vault"), Tone::Secondary)
            .on_press(|s: &mut State| s.use_secret_store(Store::Vault));
        options = options.child(action_row(th, th.tr("FTLL Vault"), &about, choose));
    }
    theme::motion::unfold(options.child(helper))
}

pub fn page(s: &State, th: &Theme) -> Vec<El> {
    let secrets = &s.settings.secrets;
    let host = secrets.overview.as_ref().and_then(previous);
    let about = if host.is_some() {
        localized!(
            th,
            "The vault still trusts the machine that ran your construct.",
            "La bóveda aún confía en el equipo que ejecutaba tu constructo."
        )
    } else if secrets.overview.is_some() && secrets.editor.is_none() {
        localized!(
            th,
            "Your construct keeps references to secrets. Values stay in the vault.",
            "Tu constructo guarda referencias a los secretos. Los valores se quedan en la bóveda."
        )
    } else {
        localized!(
            th,
            "Managed by your construct.",
            "Tu constructo gestiona los secretos."
        )
    };
    let add = secrets
        .overview
        .as_ref()
        .filter(|o| host.is_none() && secrets.editor.is_none() && o.status == Status::Ok)
        .map(|o| {
            let vault = o.store == Store::Vault;
            theme::button(
                th,
                if vault {
                    "secret-add"
                } else {
                    "secret-add-choose-vault"
                },
                th.tr("Add secret"),
                Tone::Primary,
            )
            .on_press(move |s: &mut State| {
                let secrets = &mut s.settings.secrets;
                secrets.dismiss();
                if vault {
                    secrets.editor = Some(Editor::new());
                } else {
                    secrets.changing_store = true;
                }
            })
        });
    let mut out = vec![
        row()
            .w_full()
            .center_y()
            .gap(12.)
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(6.)
                    .child(text::line(th, th.tr("Secrets"), brand::PAGE_TITLE).color(th.ink))
                    .child(text::para(th, about, brand::geist(15., 400., 23.)).color(th.ink2)),
            )
            .children(add),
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
    let vault = overview.store == Store::Vault;
    let name = crate::connection::commander(s);
    if host.is_none() {
        let blocked = names
            .values()
            .filter(|i| matches!(i.readable, Readable::Blocked { .. }) && uses_store(overview, i))
            .count();
        out.push(vault_status(th, overview, &name, blocked));
    }

    let history = row()
        .key("secrets-history")
        .w_full()
        .gap(space::X2)
        .center_y()
        .py(space::X3)
        .child(
            field(
                th,
                &secrets.history,
                "secret-history-name",
                th.tr("Secret name"),
                th.tr("Name of a removed secret"),
            )
            .on_edit(|s: &mut State| &mut s.settings.secrets.history)
            .on_submit(|s: &mut State, _| s.open_access(s.settings.secrets.history.text.clone()))
            .grow(1.0),
        )
        .child(
            theme::button(th, "secret-history", th.tr("View history"), Tone::Secondary)
                .on_press(|s: &mut State| s.open_access(s.settings.secrets.history.text.clone())),
        );
    if secrets.changing_store || host.is_some() {
        out.push(vault_options(secrets, th, vault));
    }
    if !names.is_empty() {
        let label = |title: &str, width: f32| {
            text::line(th, title, brand::geist(13., 450., 20.))
                .color(th.ink2)
                .w(width)
        };
        let titles = row()
            .w_full()
            .gap(12.)
            .h(42.)
            .center_y()
            .child(label(th.tr("Name"), 266.))
            .child(label(&localized!(th, "Owner", "Propietario"), 124.))
            .child(label(th.tr("Status"), 151.));
        out.push(
            col()
                .key("secrets-table")
                .w_full()
                .child(titles)
                .children(names.values().map(|info| secret_row(s, th, info))),
        );
    }
    let keychain = names
        .values()
        .filter(|i| i.scheme == "keychain" && i.readable == Readable::Elsewhere)
        .count();
    if keychain > 0 || (unreadable > 0 && overview.status == Status::Ok) {
        let warning = match keychain {
            1 => localized!(
                th,
                "One secret is still in macOS Keychain. Replace it here to use it on {name}.",
                "Un secreto está en el llavero de macOS. Reemplázalo aquí para usarlo en {name}."
            ),
            n if n > 1 => localized!(
                th,
                "{n} secrets are still in macOS Keychain. Replace them here to use them on {name}.",
                "Hay {n} secretos en el llavero de macOS. Reemplázalos aquí para usarlos en {name}."
            ),
            _ if unreadable == 1 => th.tr("One secret can't be read here").to_owned(),
            _ => localized!(
                th,
                "{unreadable} secrets can't be read here",
                "{unreadable} secretos no se pueden leer aquí"
            ),
        };
        out.push(
            row()
                .key("secrets-left")
                .w_full()
                .gap(12.)
                .center_y()
                .child(parts::lamp(th, parts::Lamp::Signal, 7.))
                .child(
                    text::para(th, warning, brand::geist(14., 400., 21.))
                        .color(th.ink2)
                        .grow(1.)
                        .shrink(),
                )
                .children((overview.status == Status::Ok).then(|| check_vault(th))),
        );
    }
    if host.is_none() && overview.status != Status::Ok {
        // A helper may no longer be installed. Keep a way to choose another store.
        out.push(row().child(change_vault(th)));
    }
    out.push(history);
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
