//! Tools: MCP servers for agents. One catalog on the commander (`config.mcp_*`); a server is
//! assigned everywhere, to one machine or to one project through the settings' own loadouts
//! (`settings.mcp_assign`), and reaches agents on the machines that use it. Signing in to a
//! server's service happens in Executor, which holds its credentials on the commander: "Add to
//! Executor" registers it there (`catalog.to_executor`), and "Test" starts it on the commander
//! and lists its tools (`catalog.test`).
//!
//! Nothing shows as changed until the commander answers; answers are bound to their requests.

use crate::i18n::Translate;
use std::collections::{BTreeMap, HashMap, HashSet};

use ftll_client::Update;
use ftll_protocol::catalog::{self, Exposed};
use ftll_protocol::config::{self, Catalogued, Expect, McpServer, Transport};
use ftll_protocol::settings::{self, Assignments, Level};
use ftll_protocol::{Command, MachineId, Reply, RequestId};
use rune::TextEdit;

use crate::app::State;

/// What the Tools page holds.
#[derive(Default)]
pub struct Tools {
    /// The catalog, as the commander last listed it.
    pub servers: Option<Vec<Catalogued>>,
    pub assignments: Assignments,
    pub exposed: BTreeMap<String, Exposed>,
    /// What a test found: the number of tools, or why it failed.
    pub tested: HashMap<String, Result<usize, String>>,
    /// Servers with an action out now.
    pub busy: HashSet<String>,
    pub managing: Option<String>,
    pub form: Option<Form>,
    pub error: Option<String>,
    asked: HashMap<RequestId, Asked>,
}

/// Adding or editing a server.
#[derive(Debug, Default)]
pub struct Form {
    /// Pin the revision and retained fields to the entry the user actually opened.
    pub editing: Option<Catalogued>,
    /// Only a new server has initial assignments. Editing keeps existing loadouts.
    pub machines: Vec<MachineId>,
    pub remote: bool,
    pub name: TextEdit,
    /// A command to run, or an `https://` address.
    pub target: TextEdit,
    pub error: Option<String>,
    /// The save out now, if one is.
    pub saving: Option<RequestId>,
}

#[derive(Debug, Clone, PartialEq)]
enum Asked {
    List,
    Assignments,
    Exposed,
    Save { name: String, machines: Vec<MachineId> },
    Initial { name: String, machines: Vec<MachineId> },
    Remove(String),
    Assign(String),
    Test(String),
    ToExecutor(String),
}

/// How a server runs, in a few words: its command or its address.
pub fn target(server: &McpServer) -> String {
    match &server.transport {
        Transport::Local { command, .. } => command.join(" "),
        Transport::Remote { url, .. } => url.clone(),
        Transport::Executor => "Executor, through each machine's tunnel".into(),
    }
}

impl State {
    fn ask_tools(&mut self, command: Command, asked: Asked) -> Option<RequestId> {
        let id = self.send(command)?;
        self.settings.tools.asked.insert(id.clone(), asked);
        Some(id)
    }

    /// Asks the commander for the catalog, where each server is assigned, and what Executor has.
    pub fn list_tools(&mut self) {
        if self.outbox.is_none() {
            return;
        }
        self.ask_tools(Command::Config(config::Command::McpList), Asked::List);
        self.ask_tools(
            Command::Settings(settings::Command::McpAssignments),
            Asked::Assignments,
        );
        self.ask_tools(Command::Catalog(catalog::Command::Exposed), Asked::Exposed);
    }

    pub fn add_tool(&mut self) {
        self.settings.tools.form = Some(Form {
            remote: true,
            ..Form::default()
        });
    }

    pub fn edit_tool(&mut self, name: &str) {
        let Some(server) = self
            .settings
            .tools
            .servers
            .iter()
            .flatten()
            .find(|entry| entry.server.name == name)
        else {
            return;
        };
        self.settings.tools.form = Some(Form {
            editing: Some(server.clone()),
            remote: matches!(server.server.transport, Transport::Remote { .. }),
            name: TextEdit::new(name.to_owned()),
            target: TextEdit::new(target(&server.server)),
            ..Form::default()
        });
    }

    /// Saves the form: a new server, or the one being edited with its new command or address
    /// (its environment and headers kept).
    pub fn save_tool(&mut self) {
        let language = self.keys.remembered.language;
        let Some(form) = &self.settings.tools.form else {
            return;
        };
        if form.saving.is_some() {
            return;
        }
        let machines = form.machines.clone();
        let name = form.name.text.trim().to_owned();
        let typed = form.target.text.trim().to_owned();
        let existing = form.editing.clone();
        let expect = existing.as_ref().map_or(Expect::New, |entry| Expect::At {
            revision: entry.revision,
        });
        let http = typed.starts_with("http://") || typed.starts_with("https://");
        if form.remote != http {
            let message = if form.remote {
                localized!(
                    language,
                    "Enter an HTTP server URL.",
                    "Introduce la URL del servidor HTTP."
                )
            } else {
                localized!(
                    language,
                    "Choose HTTP to use a server URL.",
                    "Elige HTTP para usar una URL de servidor."
                )
            };
            if let Some(form) = &mut self.settings.tools.form {
                form.error = Some(message);
            }
            return;
        }
        let transport = if http {
            let headers = match existing.as_ref().map(|e| &e.server.transport) {
                Some(Transport::Remote { headers, .. }) => headers.clone(),
                _ => BTreeMap::new(),
            };
            Transport::Remote { url: typed, headers }
        } else {
            let command: Vec<String> = typed.split_whitespace().map(str::to_owned).collect();
            let (env, cwd) = match existing.as_ref().map(|e| &e.server.transport) {
                Some(Transport::Local { env, cwd, .. }) => (env.clone(), cwd.clone()),
                _ => (BTreeMap::new(), None),
            };
            Transport::Local { command, env, cwd }
        };
        let empty = matches!(&transport, Transport::Local { command, .. } if command.is_empty());
        if name.is_empty() || empty {
            if let Some(form) = &mut self.settings.tools.form {
                form.error = Some(
                    language
                        .tr("Name the server, and give the command that runs it or its address.")
                        .into(),
                );
            }
            return;
        }
        let server = McpServer {
            name,
            transport,
            disabled: existing.as_ref().is_some_and(|e| e.server.disabled),
            broker: existing.map(|e| e.server.broker).unwrap_or_default(),
        };
        if let Err(error) = config::Item::Mcp(server.clone()).validate() {
            if let Some(form) = &mut self.settings.tools.form {
                form.error = Some(error);
            }
            return;
        }
        let name = server.name.clone();
        let request = self.ask_tools(
            Command::Config(config::Command::McpPut { server, expect }),
            Asked::Save { name, machines },
        );
        if let Some(form) = &mut self.settings.tools.form {
            form.saving = request;
            form.error = form.saving.is_none().then(|| {
                self.notice
                    .take()
                    .unwrap_or_else(|| language.tr("Not connected yet.").into())
            });
        }
    }

    /// Each reply is a full snapshot. Keep requests in order so an earlier
    /// assignment cannot overwrite a later one in the UI.
    fn assign_initial(&mut self, name: String, mut machines: Vec<MachineId>) {
        let Some(machine) = machines.pop() else {
            self.settings.tools.busy.remove(&name);
            return;
        };
        self.settings.tools.busy.insert(name.clone());
        let command = Command::Settings(settings::Command::McpAssign {
            server: name.clone(),
            level: Level::Machine { machine },
            on: true,
        });
        if self
            .ask_tools(
                command,
                Asked::Initial {
                    name: name.clone(),
                    machines,
                },
            )
            .is_none()
        {
            self.settings.tools.busy.remove(&name);
            self.settings.tools.error = Some(localized!(
                self,
                "{name} was saved. Reconnect to finish assigning machines.",
                "Se guardó {name}. Vuelve a conectarte para terminar de asignar equipos."
            ));
        }
    }

    pub fn remove_tool(&mut self, name: &str) {
        self.settings.tools.busy.insert(name.to_owned());
        self.ask_tools(
            Command::Config(config::Command::McpDelete {
                name: name.to_owned(),
            }),
            Asked::Remove(name.to_owned()),
        );
    }

    /// Assigns `name` where the screen shows settings, or takes it away there.
    pub fn assign_tool(&mut self, name: &str, on: bool) {
        let level = self.settings.context.clone();
        self.settings.tools.busy.insert(name.to_owned());
        self.ask_tools(
            Command::Settings(settings::Command::McpAssign {
                server: name.to_owned(),
                level,
                on,
            }),
            Asked::Assign(name.to_owned()),
        );
    }

    pub fn test_tool(&mut self, name: &str) {
        self.settings.tools.busy.insert(name.to_owned());
        self.ask_tools(
            Command::Catalog(catalog::Command::Test {
                name: name.to_owned(),
            }),
            Asked::Test(name.to_owned()),
        );
    }

    /// Registers `name` with Executor, where signing in to its service happens.
    pub fn tool_to_executor(&mut self, name: &str) {
        self.settings.tools.busy.insert(name.to_owned());
        self.ask_tools(
            Command::Catalog(catalog::Command::ToExecutor {
                name: name.to_owned(),
            }),
            Asked::ToExecutor(name.to_owned()),
        );
    }

    /// Whether `name` is assigned where the screen shows settings.
    pub fn tool_assigned_here(&self, name: &str) -> bool {
        self.settings
            .tools
            .assignments
            .get(name)
            .is_some_and(|levels| levels.contains(&self.settings.context))
    }

    pub(crate) fn tools_update(&mut self, update: &Update) {
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let Some(asked) = self.settings.tools.asked.remove(request) else {
            return;
        };
        let t = &mut self.settings.tools;
        if let Asked::Remove(name) | Asked::Assign(name) | Asked::Test(name) | Asked::ToExecutor(name) =
            &asked
        {
            t.busy.remove(name);
        }
        let mut again = false;
        let mut next = None;
        match (asked, outcome) {
            (Asked::List, Ok(Reply::Config(config::Reply::McpServers { servers }))) => {
                if t.managing
                    .as_ref()
                    .is_some_and(|name| !servers.iter().any(|entry| entry.server.name == *name))
                {
                    t.managing = None;
                }
                t.servers = Some(servers.clone());
            }
            (
                Asked::Assignments | Asked::Assign(_),
                Ok(Reply::Settings(settings::Reply::Assignments { assignments })),
            ) => {
                t.assignments = assignments.clone();
                t.error = None;
                again = true;
            }
            (Asked::Exposed, Ok(Reply::Catalog(catalog::Reply::Exposures { exposed }))) => {
                t.exposed = exposed.clone();
            }
            (Asked::Test(name), Ok(Reply::Catalog(catalog::Reply::Tested { tools }))) => {
                t.tested.insert(name, Ok(tools.len()));
            }
            (Asked::Test(name), Err(error)) => {
                t.tested.insert(name, Err(error.message.clone()));
            }
            (Asked::ToExecutor(name), Ok(Reply::Catalog(catalog::Reply::Exposed { exposed, .. }))) => {
                t.exposed.insert(name, exposed.clone());
            }
            (Asked::Save { name, machines }, outcome) => {
                let current = t.form.as_mut().filter(|f| f.saving.as_ref() == Some(request));
                match outcome {
                    Ok(Reply::Config(config::Reply::Changed { .. })) => {
                        if current.is_some() {
                            t.form = None;
                        }
                        t.error = None;
                        again = true;
                        if !machines.is_empty() {
                            next = Some((name, machines));
                        }
                    }
                    Err(error) => {
                        if let Some(form) = current {
                            form.error = Some(error.message.clone());
                            form.saving = None;
                        } else {
                            t.error = Some(error.message.clone());
                        }
                    }
                    Ok(_) => {
                        if let Some(form) = current {
                            form.saving = None;
                            form.error = Some(localized!(
                                self.keys.remembered.language,
                                "The construct did not confirm the save.",
                                "El constructo no confirmó el guardado."
                            ));
                        }
                    }
                }
            }
            (
                Asked::Initial { name, machines },
                Ok(Reply::Settings(settings::Reply::Assignments { assignments })),
            ) => {
                t.assignments = assignments.clone();
                again = machines.is_empty();
                next = Some((name, machines));
            }
            (Asked::Initial { name, .. }, Err(error)) => {
                t.busy.remove(&name);
                t.error = Some(localized!(
                    self.keys.remembered.language,
                    "{name} was saved. Some machines couldn’t be assigned. {}",
                    "Se guardó {name}. No se pudo asignar a todos los equipos. {}",
                    error.message
                ));
                again = true;
            }
            (Asked::Initial { name, .. }, Ok(_)) => {
                t.busy.remove(&name);
                t.error = Some(localized!(
                    self.keys.remembered.language,
                    "{name} was saved. The construct didn’t confirm the machine assignments.",
                    "Se guardó {name}. El constructo no confirmó las asignaciones de equipos."
                ));
                again = true;
            }
            (Asked::Remove(_), Ok(_)) => again = true,
            (_, Err(error)) => t.error = Some(error.message.clone()),
            _ => {}
        }
        if let Some((name, machines)) = next {
            self.assign_initial(name, machines);
        }
        if again {
            // The catalog's own view (which loadouts use each server) moved too.
            self.ask_tools(Command::Config(config::Command::McpList), Asked::List);
        }
    }
}

/// Where a server is assigned, in words.
pub fn where_assigned(s: &State, levels: &[Level]) -> String {
    if levels.is_empty() {
        return s.tr("Not assigned").into();
    }
    levels
        .iter()
        .map(|level| match level {
            Level::Global => s.tr("Everywhere").to_owned(),
            Level::Machine { machine } => crate::machines::name_of(s, machine),
            Level::Project { project } => s
                .store
                .shell
                .projects
                .iter()
                .find(|p| &p.id == project)
                .map_or_else(|| project.to_string(), |p| p.name.clone()),
        })
        .collect::<Vec<_>>()
        .join(", ")
}
