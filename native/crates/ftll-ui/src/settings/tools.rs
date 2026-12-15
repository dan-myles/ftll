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
use ftll_protocol::{Command, Reply, RequestId};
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
    pub form: Option<Form>,
    pub error: Option<String>,
    asked: HashMap<RequestId, Asked>,
}

/// Adding or editing a server.
#[derive(Debug, Default)]
pub struct Form {
    /// The server being edited, by name; `None` adds one.
    pub editing: Option<String>,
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
    Save,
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
        self.settings.tools.form = Some(Form::default());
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
            editing: Some(name.to_owned()),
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
        let name = form.name.text.trim().to_owned();
        let typed = form.target.text.trim().to_owned();
        let existing = form.editing.as_ref().and_then(|editing| {
            self.settings
                .tools
                .servers
                .iter()
                .flatten()
                .find(|entry| &entry.server.name == editing)
                .cloned()
        });
        let transport = if typed.starts_with("http://") || typed.starts_with("https://") {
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
        let editing = existing.is_some();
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
        let expect = if editing { Expect::Any } else { Expect::New };
        let request = self.ask_tools(
            Command::Config(config::Command::McpPut { server, expect }),
            Asked::Save,
        );
        if let Some(form) = &mut self.settings.tools.form {
            form.saving = request;
            form.error = None;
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
        match (asked, outcome) {
            (Asked::List, Ok(Reply::Config(config::Reply::McpServers { servers }))) => {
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
            (Asked::Save, outcome) => {
                let Some(form) = t.form.as_mut().filter(|f| f.saving.as_ref() == Some(request)) else {
                    return;
                };
                form.saving = None;
                match outcome {
                    Ok(_) => {
                        t.form = None;
                        again = true;
                    }
                    Err(error) => form.error = Some(error.message.clone()),
                }
            }
            (Asked::Remove(_), Ok(_)) => again = true,
            (_, Err(error)) => t.error = Some(error.message.clone()),
            _ => {}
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
