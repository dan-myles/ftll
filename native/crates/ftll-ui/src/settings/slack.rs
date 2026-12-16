//! Slack names are read on demand by the commander. Keep only the open page in memory.
//! Manual ID entry stays available with no vault entries or directory permissions.
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{self, Theme, parts, parts::Tone, size, space, text};
use ftll_client::Update;
use ftll_protocol::settings::{self, SlackChoice, SlackList};
use ftll_protocol::{Command, Reply, RequestId};
use rune::{El, ScrollSpec, col, row};

pub(super) struct Picker {
    pub list: SlackList,
    pub query: String,
    pub draft: String,
    pub pending: Option<RequestId>,
    pub choices: Vec<SlackChoice>,
    pub next: Option<String>,
    pub error: Option<String>,
}

fn draft(s: &State, list: SlackList) -> &str {
    s.settings.fields.get(list.key()).map_or("", |e| &e.text)
}

impl Picker {
    pub(super) fn current(&self, s: &State) -> bool {
        s.sidebar.settings && self.query == s.settings.query.text && self.draft == draft(s, self.list)
    }
}

impl State {
    fn list_slack(&mut self, list: SlackList, cursor: String) {
        let pending = self.send(Command::Settings(settings::Command::SlackList { list, cursor }));
        let error = pending
            .is_none()
            .then(|| self.tr("Connect to the construct to browse Slack.").to_owned());
        self.settings.slack = Some(Picker {
            list,
            query: self.settings.query.text.clone(),
            draft: draft(self, list).to_owned(),
            pending,
            choices: Vec::new(),
            next: None,
            error,
        });
    }

    pub(super) fn slack_update(&mut self, update: &Update) {
        let Some(picker) = &mut self.settings.slack else {
            return;
        };
        match update {
            Update::Connected { .. } | Update::Disconnected { .. } => self.settings.slack = None,
            Update::Replied {
                request,
                reply: Reply::Settings(settings::Reply::SlackList { choices, next }),
            } if picker.pending.as_ref() == Some(request) => {
                picker.pending = None;
                picker.choices.clone_from(choices);
                picker.next.clone_from(next);
            }
            Update::Failed { request, error, .. } if picker.pending.as_ref() == Some(request) => {
                picker.pending = None;
                picker.error = Some(error.message.clone());
            }
            _ => {}
        }
    }
}

pub(super) fn control(s: &State, th: &Theme, key: &'static str, field: El) -> (El, Option<El>) {
    let list = [SlackList::Workspace, SlackList::Channels, SlackList::Members]
        .into_iter()
        .find(|l| l.key() == key);
    let Some(list) = list else { return (field, None) };
    let picker = s.settings.slack.as_ref().filter(|p| p.list == list);
    let button = theme::button(
        th,
        &format!("choose-{key}"),
        if picker.is_some() {
            th.tr("Close")
        } else {
            th.tr("Choose")
        },
        Tone::Quiet,
    )
    .on_press(move |s: &mut State| {
        if s.settings.slack.as_ref().is_some_and(|p| p.list == list) {
            s.settings.slack = None;
        } else {
            s.list_slack(list, String::new());
        }
    });
    (field.child(button), picker.map(|p| menu(s, th, p)))
}

fn menu(s: &State, th: &Theme, picker: &Picker) -> El {
    let list = picker.list;
    let key = list.key();
    let selected = super::resolved(s, key).map(|r| r.value);
    let mut body = col().w_full().gap(space::X1).key("slack-choices");
    if picker.choices.is_empty() {
        let message = if picker.pending.is_some() {
            th.tr("Reading Slack…")
        } else {
            picker
                .error
                .as_deref()
                .unwrap_or(th.tr("No matches on this page."))
        };
        body = body.child(text::para(th, message.to_owned(), text::UI).color(th.ink2));
    } else {
        let rows = picker.choices.iter().map(|entry| {
            let id = entry.id.clone();
            let name = if list == SlackList::Channels {
                format!("#{}", entry.name)
            } else {
                entry.name.clone()
            };
            let on = selected.as_ref().is_some_and(|v| v == &id);
            parts::menu_row(th, &name, on, false, None)
                .key(format!("slack-choice-{id}"))
                .label(format!("{name} ({id})"))
                .child(text::line(th, id.clone(), text::UI).color(th.ink3))
                .on_press(move |s: &mut State| {
                    s.settings.slack = None;
                    s.settings.fields.remove(key);
                    s.set_setting(key, Some(id.clone().into()));
                })
        });
        body = body.child(
            col()
                .w_full()
                .max_h(size::ROW * 5.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .children(rows),
        );
    }
    if let Some(cursor) = picker.next.clone() {
        body = body.child(
            row().child(
                theme::button(th, "slack-next", th.tr("Next page"), Tone::Quiet)
                    .on_press(move |s: &mut State| s.list_slack(list, cursor.clone())),
            ),
        );
    }
    body
}
