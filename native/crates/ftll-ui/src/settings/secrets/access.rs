//! The same scope controls apply before creation and to existing agent secrets.
use ftll_protocol::{
    Command, RequestId, config,
    credential::Secret,
    secret::{self, Scope, Use},
};
use rune::{El, TextEdit, col, row};

use super::{action_row, card, field};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{
    self, Theme, icon,
    parts::{self, Tone},
    size, space, text,
};

pub(in crate::settings) struct Editor {
    pub name: TextEdit,
    pub adding: bool,
    pub revision: Option<u64>,
    pub scope: Option<Scope>,
    pub recent: Option<Vec<Use>>,
    pub pending: Option<RequestId>,
}

impl Editor {
    pub(in crate::settings) fn new() -> Self {
        Self {
            name: TextEdit::default(),
            adding: true,
            revision: None,
            scope: Some(Scope::default()),
            recent: None,
            pending: None,
        }
    }
}

impl State {
    pub(super) fn open_access(&mut self, name: String) {
        self.settings.secrets.dismiss();
        let name = name.trim().to_owned();
        if !config::is_secret_name(&name) {
            self.settings.secrets.error = Some(self.tr("Enter a valid secret name.").into());
            return;
        }
        let Some(id) = self.send(Command::Secret(secret::Command::Policy { name: name.clone() })) else {
            self.settings.secrets.error = self.notice.take();
            return;
        };
        self.settings.secrets.editor = Some(Editor {
            name: TextEdit::new(name),
            adding: false,
            revision: None,
            scope: None,
            recent: None,
            pending: Some(id),
        });
    }

    pub(super) fn submit_access(&mut self) {
        let language = self.language();
        let secrets = &mut self.settings.secrets;
        let Some(editor) = &secrets.editor else { return };
        let Some(scope) = editor.scope.clone() else { return };
        if editor.pending.is_some() {
            return;
        }
        let name = editor.name.text.trim().to_owned();
        secrets.error = None;
        if editor.adding {
            let problem = if !config::is_secret_name(&name) {
                Some("Use up to 64 letters, digits or underscores. Start with a letter or underscore.")
            } else if secrets
                .overview
                .as_ref()
                .is_some_and(|o| o.secrets.iter().any(|r| r.name == name))
            {
                Some("This name is taken. Use Replace to change its value.")
            } else if secrets.value.text.is_empty() {
                Some("Enter a value.")
            } else {
                None
            };
            if let Some(problem) = problem {
                secrets.error = Some(language.tr(problem).into());
                return;
            }
            let value = Secret::new(std::mem::take(&mut secrets.value.text));
            secrets.dismiss();
            self.ask_secrets(secret::Command::Create { name, value, scope });
        } else {
            let Some(expect) = editor.revision else { return };
            let request = self.send(Command::Secret(secret::Command::SetScope { name, scope, expect }));
            if request.is_none() {
                self.settings.secrets.error = self.notice.take();
            }
            if let Some(editor) = &mut self.settings.secrets.editor {
                editor.pending = request;
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Group {
    Projects,
    Machines,
    Agents,
}

impl Group {
    fn ids(self, scope: &mut Scope) -> &mut Vec<String> {
        match self {
            Self::Projects => &mut scope.projects,
            Self::Machines => &mut scope.machines,
            Self::Agents => &mut scope.kinds,
        }
    }

    fn toggle(self, s: &mut State, id: &str) {
        let language = s.language();
        let secrets = &mut s.settings.secrets;
        let Some(editor) = &mut secrets.editor else { return };
        if editor.pending.is_some() {
            return;
        }
        let Some(scope) = &mut editor.scope else { return };
        let ids = self.ids(scope);
        secrets.error = None;
        if id.is_empty() {
            ids.clear();
        } else if let Some(index) = ids.iter().position(|i| i == id) {
            // Only the explicit All key can widen a restricted group to the whole fleet.
            if ids.len() > 1 {
                ids.remove(index);
            }
        } else if ids.len() < 32 {
            ids.push(id.to_owned());
        } else {
            secrets.error = Some(language.tr("Choose up to 32 entries in each group.").into());
        }
    }

    fn row(self, s: &State, th: &Theme, scope: &Scope) -> El {
        let (key, label, ids, mut options): (_, _, _, Vec<(String, String)>) = match self {
            Self::Projects => (
                "project",
                th.tr("Projects"),
                &scope.projects,
                s.store
                    .shell
                    .projects
                    .iter()
                    .map(|p| (p.id.to_string(), p.name.clone()))
                    .collect(),
            ),
            Self::Machines => (
                "machine",
                th.tr("Machines"),
                &scope.machines,
                crate::machines::fleet(s)
                    .into_iter()
                    .flat_map(|f| &f.machines)
                    .map(|m| (m.machine.id.to_string(), m.machine.display_name().to_owned()))
                    .collect(),
            ),
            Self::Agents => (
                "kind",
                th.tr("Agents"),
                &scope.kinds,
                ["commander", "pm", "captain", "worker"]
                    .into_iter()
                    .map(|id| (id.into(), role(th, id).into()))
                    .collect(),
            ),
        };
        // Preserve restrictions on unpaired machines and archived projects. A partial
        // snapshot must never turn a restricted secret into a fleet-wide one.
        for id in ids {
            if !options.iter().any(|(known, _)| known == id) {
                options.push((id.clone(), id.clone()));
            }
        }
        let mut counts = std::collections::HashMap::new();
        for (_, name) in &options {
            *counts.entry(name.clone()).or_insert(0) += 1;
        }
        let any = (String::new(), th.tr("All").to_owned());
        let buttons = std::iter::once(any).chain(options).map(|(id, mut name)| {
            let selected = if id.is_empty() {
                ids.is_empty()
            } else {
                ids.contains(&id)
            };
            if !id.is_empty() && counts[&name] > 1 {
                name = format!("{name} ({id})");
            }
            let key = format!("secret-{key}-{}", if id.is_empty() { "*" } else { &id });
            let button = parts::hairline_key(th, row())
                .key(key)
                .role("checkbox")
                .label(name.clone())
                .checked(selected)
                .focusable(true)
                .hit()
                .min_h(size::PILL)
                .center_y()
                .gap(space::X1)
                .px(space::X2)
                .children(selected.then(|| icon::small(&icon::CHECK, th.ink)))
                .child(text::para(th, name, text::UI).wrap_anywhere().color(if selected {
                    th.ink
                } else {
                    th.ink2
                }));
            theme::motion::hover(parts::key_open(th, button, selected), th.hover)
                .on_press(move |s: &mut State| self.toggle(s, &id))
        });
        row()
            .w_full()
            .flex_wrap()
            .center_y()
            .py(space::X2)
            .gap(space::X2)
            .child(text::line(th, label, text::UI_STRONG).color(th.ink).grow(1.0))
            .child(row().flex_wrap().gap(space::X1).children(buttons))
    }
}

fn role<'a>(th: &Theme, kind: &'a str) -> &'a str {
    match kind {
        "commander" => th.tr("Construct"),
        "pm" => th.tr("Project manager"),
        "captain" => th.tr("Swarm"),
        "worker" => th.tr("Worker"),
        "service" => th.tr("Shared service"),
        _ => kind,
    }
}

fn audit(s: &State, th: &Theme, recent: &[Use]) -> El {
    let mut rows = Vec::new();
    if recent.is_empty() {
        rows.push(
            text::para(th, th.tr("No recorded uses."), text::UI)
                .color(th.ink2)
                .py(space::X3),
        );
    }
    for (index, entry) in recent.iter().enumerate() {
        let machine = crate::machines::name_of(s, &entry.machine.as_str().into());
        let mut who = vec![role(th, &entry.kind).to_owned()];
        if let Some(project) = &entry.project {
            who.push(
                s.store
                    .shell
                    .projects
                    .iter()
                    .find(|p| p.id == *project)
                    .map_or_else(|| project.to_string(), |p| p.name.clone()),
            );
        }
        if let Some(thread) = &entry.thread {
            who.push(localized!(th, "Thread {thread}", "Hilo {thread}"));
        }
        let time = jiff::Timestamp::from_millisecond(entry.at)
            .map(|at| at.strftime("%Y-%m-%d %H:%M:%S UTC").to_string())
            .unwrap_or_else(|_| entry.at.to_string());
        rows.push(
            action_row(
                th,
                &format!("{machine} · {}", entry.action),
                &who.join(" · "),
                text::line(th, time, text::CODE).color(th.ink2),
            )
            .key(format!("secret-use-{index}")),
        );
    }
    card(th, th.tr("Recent use"), rows)
}

pub(super) fn page(s: &State, th: &Theme, editor: &Editor) -> Vec<El> {
    let mut out = Vec::new();
    let close = theme::button(
        th,
        "secret-cancel",
        if editor.scope.is_some() {
            th.tr("Cancel")
        } else {
            th.tr("Back")
        },
        Tone::Secondary,
    )
    .on_press(|s: &mut State| s.settings.secrets.dismiss());
    let mut controls = row().gap(space::X2).center_y().child(close);
    if editor.pending.is_some() {
        controls = controls.child(text::line(th, th.tr("Waiting for construct"), text::UI).color(th.ink2));
    } else if editor.scope.is_some() {
        controls = controls.child(
            theme::button(
                th,
                "secret-save",
                if editor.adding {
                    th.tr("Save secret")
                } else {
                    th.tr("Save access")
                },
                Tone::Primary,
            )
            .on_press(|s: &mut State| s.submit_access()),
        );
    }
    let heading = if editor.adding {
        th.tr("Add secret")
    } else {
        &editor.name.text
    };
    let mut form = vec![
        row()
            .w_full()
            .center_y()
            .flex_wrap()
            .gap(space::X2)
            .pb(space::X3)
            .child(
                text::para(th, heading, text::READ_STRONG)
                    .wrap_anywhere()
                    .grow(1.0)
                    .color(th.ink),
            )
            .child(controls),
    ];
    if editor.adding {
        form.push(
            row()
                .w_full()
                .py(space::X3)
                .gap(space::X3)
                .child(
                    field(
                        th,
                        &editor.name,
                        "secret-name",
                        th.tr("Secret name"),
                        th.tr("Name, e.g. DEPLOY_TOKEN"),
                    )
                    .on_edit(|s: &mut State| &mut s.settings.secrets.editor.as_mut().unwrap().name)
                    .grow(1.0),
                )
                .child(
                    field(
                        th,
                        &s.settings.secrets.value,
                        "secret-value",
                        th.tr("New value"),
                        th.tr("Paste the value"),
                    )
                    .secure()
                    .on_edit(|s: &mut State| &mut s.settings.secrets.value)
                    .on_submit(|s: &mut State, _| s.submit_access())
                    .grow(1.0),
                ),
        );
    }
    if let Some(scope) = &editor.scope {
        let help = if scope == &Scope::default() {
            th.tr("Any agent on a paired machine can use this secret. Choose a project, machine or agent to limit access.")
        } else if scope.projects.is_empty() && scope.kinds.is_empty() {
            th.tr("Only the selected machines can use this secret, including their shared services.")
        } else {
            th.tr("Each use must match all three rows. Shared services cannot use this secret.")
        };
        form.push(text::para(th, help, text::UI).color(th.ink2).py(space::X2));
        form.extend([Group::Projects, Group::Machines, Group::Agents].map(|group| group.row(s, th, scope)));
    } else if editor.recent.is_some() {
        form.push(text::para(th, th.tr("This name has no active agent secret."), text::UI).color(th.ink2));
    }
    out.push(
        col().w_full().gap(space::X1).children(
            form.into_iter()
                .map(|r| r.border_sides(theme::glass::BOTTOM, th.line)),
        ),
    );
    if let Some(recent) = &editor.recent {
        out.push(audit(s, th, recent));
    }
    out
}
