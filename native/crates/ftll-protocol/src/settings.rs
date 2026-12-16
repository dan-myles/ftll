//! Settings: one schema, as data. Every setting FTLL has is a [`Def`] in [`DEFS`] with its type,
//! default, scope and where it may be overridden, so the app's pages render from it, search runs
//! over it, and every level of the override chain is displayed the same way.
//!
//! - **Device** settings (theme, motion, text size, how the sidebar groups) belong to the device
//!   the app runs on and are kept there.
//! - **Commander** settings are kept by the commander. Each is set everywhere ([`Level::Global`]),
//!   and where its [`Def::levels`] allow, overridden for one machine or one project. A value is
//!   resolved project, then machine, then everywhere, then the default ([`Values::resolve`]).
//!
//! Commander settings that a machine needs reach it in its config bundle as
//! [`MachineSettings`] (`crate::config::Bundle::settings`): the agent harness's config file
//! takes the [`Reach::Agent`] ones live, and the satellite reads the [`Reach::Machine`] ones.
//!
//! Wire names are dotted under `settings.`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::{MachineId, ProjectId};

/// A project-only ordered list of registered checkouts and relative folders.
pub const REPOSITORIES: &str = "worktrees.repositories";

/// The workspace and base branch saved together by Project setup.
pub const PROJECT_WORKSPACE: &str = "worktrees.project_default";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectWorkspace {
    pub worktree: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

impl ProjectWorkspace {
    pub fn choice(self) -> crate::WorkspaceChoice {
        if self.worktree {
            crate::WorkspaceChoice::NewWorktree { base: self.base }
        } else {
            crate::WorkspaceChoice::Local
        }
    }
}

/// The longest setting key.
pub const MAX_KEY: usize = 64;
/// The most bytes one value may take as JSON.
pub const MAX_VALUE: usize = 16 * 1024;
/// The most values a commander keeps, across every level.
pub const MAX_ENTRIES: usize = 4096;
/// The most entries a list value (disabled providers, custom models) holds.
pub const MAX_LIST: usize = 256;
/// The longest search query.
pub const MAX_QUERY: usize = 200;
/// The longest text value.
pub const MAX_TEXT: usize = 512;

/// A page of the Settings screen, in the order the section list shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    #[default]
    General,
    Chat,
    Threads,
    // BYOK (K1): the commander's accounts, for every machine.
    Accounts,
    // Portable secrets (K2): the commander's own secrets, by reference.
    Secrets,
    Usage,
    Providers,
    Tools,
    SourceControl,
    Diffs,
    Worktrees,
    Machines,
    // Worker tools (B1.6): every machine's roles and tools in one grid.
    WorkerTools,
    // Roles (O2): what FTLL keeps on this Mac, and removing it.
    ThisMac,
    // Hub finish (H11): each project's swarm.
    Swarms,
    // Export, import, backup (P3)
    Backups,
    // Auto-updates (U7)
    Updates,
    // Diagnostics (N3/S5)
    Diagnostics,
    // Outbox and the decision queue
    Notifications,
    Keybindings,
    Appearance,
}

impl Page {
    pub const ALL: [Page; 21] = [
        Page::General,
        Page::Chat,
        Page::Threads,
        // BYOK (K1)
        Page::Accounts,
        // Portable secrets (K2)
        Page::Secrets,
        Page::Usage,
        Page::Providers,
        Page::Tools,
        Page::SourceControl,
        Page::Diffs,
        Page::Worktrees,
        Page::Machines,
        // Worker tools (B1.6)
        Page::WorkerTools,
        // Roles (O2)
        Page::ThisMac,
        // Hub finish (H11)
        Page::Swarms,
        // Export, import, backup (P3)
        Page::Backups,
        // Auto-updates (U7)
        Page::Updates,
        // Diagnostics (N3/S5)
        Page::Diagnostics,
        // Outbox and the decision queue
        Page::Notifications,
        Page::Keybindings,
        Page::Appearance,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::Chat => "Chat",
            Page::Threads => "Threads",
            // BYOK (K1)
            Page::Accounts => "Accounts",
            // Portable secrets (K2)
            Page::Secrets => "Secrets",
            Page::Usage => "Usage",
            Page::Providers => "Providers and models",
            Page::Tools => "Tools",
            Page::SourceControl => "Source control",
            Page::Diffs => "Diffs",
            Page::Worktrees => "Worktrees",
            Page::Machines => "Machines",
            // Worker tools (B1.6)
            Page::WorkerTools => "Worker tools",
            Page::ThisMac => "This Mac",
            // Hub finish (H11)
            Page::Swarms => "Swarms",
            // Export, import, backup (P3)
            Page::Backups => "Backups",
            // Auto-updates (U7)
            Page::Updates => "Updates",
            // Diagnostics (N3/S5)
            Page::Diagnostics => "Diagnostics",
            // Outbox and the decision queue
            Page::Notifications => "Notifications",
            Page::Keybindings => "Keybindings",
            Page::Appearance => "Appearance",
        }
    }

    /// A stable name, for keys and scenes.
    pub fn slug(self) -> &'static str {
        match self {
            Page::General => "general",
            Page::Chat => "chat",
            Page::Threads => "threads",
            // BYOK (K1)
            Page::Accounts => "accounts",
            // Portable secrets (K2)
            Page::Secrets => "secrets",
            Page::Usage => "usage",
            Page::Providers => "providers",
            Page::Tools => "tools",
            Page::SourceControl => "source-control",
            Page::Diffs => "diffs",
            Page::Worktrees => "worktrees",
            Page::Machines => "machines",
            // Worker tools (B1.6)
            Page::WorkerTools => "worker-tools",
            Page::ThisMac => "this-mac",
            // Hub finish (H11)
            Page::Swarms => "swarms",
            // Export, import, backup (P3)
            Page::Backups => "backups",
            // Auto-updates (U7)
            Page::Updates => "updates",
            // Diagnostics (N3/S5)
            Page::Diagnostics => "diagnostics",
            // Outbox and the decision queue
            Page::Notifications => "notifications",
            Page::Keybindings => "keybindings",
            Page::Appearance => "appearance",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|page| page.slug() == slug)
    }

    /// The line under the page's title.
    pub fn about(self) -> &'static str {
        match self {
            Page::General => "This app, the construct it talks to, and where each setting is kept.",
            Page::Chat => "How new conversations start.",
            Page::Threads => "How threads sit in the sidebar and when they settle.",
            // BYOK (K1)
            Page::Usage => "Token counts and estimated API costs for finished runs across your machines.",
            Page::Accounts => {
                "Keys, subscription logins and endpoints. The construct keeps them and gives them to every machine."
            }
            // Portable secrets (K2)
            Page::Secrets => {
                "Manage provider keys and agent secrets. Choose who can use each agent secret and see when they used it."
            }
            Page::Providers => "The model providers each machine's OpenCode can use, and their models.",
            Page::Tools => {
                "MCP servers for agents: one catalog on the construct, synced to the machines that use them."
            }
            Page::SourceControl => "Branches FTLL makes for threads.",
            Page::Diffs => "How the diff panel lays changes out.",
            Page::Worktrees => "Where new threads work.",
            Page::Machines => "Every machine in the fleet has its own screen.",
            // Worker tools (B1.6)
            Page::WorkerTools => {
                "What agents get on each machine. A tool's switch at the top is the default for every machine; a cell sets one machine its own way."
            }
            Page::ThisMac => "What FTLL keeps on this Mac, and taking all of it back.",
            // Hub finish (H11)
            Page::Swarms => {
                "Each project's swarm: start, open or stop it, and whether other projects may message it."
            }
            // Export, import, backup (P3)
            Page::Backups => {
                "Copies of the construct's projects, threads, memory, Board and settings, kept on its machine."
            }
            // Auto-updates (U7)
            Page::Updates => "New FTLL releases from GitHub, for the construct and every machine with it.",
            // Diagnostics (N3/S5)
            Page::Diagnostics => "What ftll doctor finds on each machine, and what FTLL sends anywhere.",
            // Outbox and the decision queue
            Page::Notifications => {
                "When FTLL tells you about what waits on you. The Inbox always keeps everything."
            }
            Page::Keybindings => "Keyboard shortcuts.",
            Page::Appearance => "How FTLL looks on this device.",
        }
    }
}

/// Who keeps a setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// This device: the app keeps it beside its own data.
    Device,
    /// The commander, for the whole fleet, with overrides where [`Def::levels`] allow.
    Commander,
}

/// Where a commander setting may be overridden, beyond being set everywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Levels {
    pub machine: bool,
    pub project: bool,
}

impl Levels {
    const NONE: Levels = Levels {
        machine: false,
        project: false,
    };
    const MACHINE: Levels = Levels {
        machine: true,
        project: false,
    };
    const BOTH: Levels = Levels {
        machine: true,
        project: true,
    };

    pub fn allows(self, level: &Level) -> bool {
        match level {
            Level::Global => true,
            Level::Machine { .. } => self.machine,
            Level::Project { .. } => self.project,
        }
    }
}

/// What reads a setting, which says how a change reaches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reach {
    /// The app.
    App,
    /// The satellite on each machine, from its config bundle.
    Machine,
    /// The agent harness on each machine (OpenCode's config file, reloaded live), from the
    /// satellite's config bundle. Project overrides of these act where FTLL starts the work
    /// (new threads), since one harness serves every project on a machine.
    Agent,
}

/// One option of a [`Control::Choice`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub value: &'static str,
    pub label: &'static str,
}

const fn choice(value: &'static str, label: &'static str) -> Choice {
    Choice { value, label }
}

/// How a setting is edited, which is also its type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// One of a few strings, as segments.
    Choice(&'static [Choice]),
    Toggle,
    /// A line of text.
    Text {
        placeholder: &'static str,
    },
    /// A whole number in a range.
    Number {
        min: i64,
        max: i64,
        unit: &'static str,
    },
    /// A `provider/model`.
    Model,
    /// A set of provider ids, as a list of strings.
    Providers,
    /// Models added by hand: a list of [`CustomModel`].
    Models,
    Prices,
    Repositories,
    ProjectWorkspace,
    /// The name of a secret the commander keeps (`ftll secret set NAME`).
    Secret,
    /// The sidebar's backdrop, by name.
    Backdrop,
}

/// A default value, written so the schema can be a `static`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Default {
    Str(&'static str),
    Bool(bool),
    Int(i64),
    /// Nothing: the machine's own default applies (OpenCode's default model, say).
    Unset,
    EmptyList,
}

impl Default {
    pub fn value(self) -> Value {
        match self {
            Default::Str(s) => Value::String(s.to_owned()),
            Default::Bool(b) => Value::Bool(b),
            Default::Int(n) => Value::from(n),
            Default::Unset => Value::Null,
            Default::EmptyList => Value::Array(Vec::new()),
        }
    }
}

/// One setting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Def {
    /// `page.name`, stable on the wire and on disk.
    pub key: &'static str,
    pub page: Page,
    /// The card on its page it sits in.
    pub section: &'static str,
    pub title: &'static str,
    /// What it does, in a sentence.
    pub about: &'static str,
    pub control: Control,
    pub default: Default,
    pub scope: Scope,
    pub levels: Levels,
    pub reach: Reach,
    /// More words search should find it by.
    pub words: &'static str,
}

/// Every setting, in the order pages show them.
pub static DEFS: &[Def] = &[
    // Usage (N3)
    Def {
        key: crate::usage::PRICES,
        page: Page::Usage,
        section: "Model prices",
        title: "Custom prices",
        about: "Override the reported cost for a model in US dollars per million tokens.",
        control: Control::Prices,
        default: Default::EmptyList,
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "cost pricing token cache dashboard",
    },
    // Chat
    Def {
        key: "models.default",
        page: Page::Chat,
        section: "New threads",
        title: "Default model",
        about: "The model a new thread starts with. Unset, each machine's OpenCode picks its own.",
        control: Control::Model,
        default: Default::Unset,
        scope: Scope::Commander,
        levels: Levels::BOTH,
        reach: Reach::Agent,
        words: "llm provider start",
    },
    // Files panel
    Def {
        key: "editor.default",
        page: Page::General,
        section: "Open in",
        title: "Open files in",
        about: "The editor a file's Open in button uses, where its machine has it. Otherwise the last one you picked.",
        control: Control::Choice(&[
            choice("last", "Last used"),
            choice("cursor", "Cursor"),
            choice("vscode", "VS Code"),
            choice("zed", "Zed"),
            choice("idea", "IntelliJ"),
        ]),
        default: Default::Str("last"),
        scope: Scope::Device,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "editor ide cursor vscode zed jetbrains finder favourite",
    },
    // Threads
    Def {
        key: "threads.group",
        page: Page::Threads,
        section: "Sidebar",
        title: "Group threads",
        about: "Under their projects, or by when they last moved.",
        control: Control::Choice(&[choice("project", "By project"), choice("time", "By time")]),
        default: Default::Str("project"),
        scope: Scope::Device,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "sort order sidebar",
    },
    // Working section (N1)
    Def {
        key: "threads.working",
        page: Page::Threads,
        section: "Sidebar",
        title: "Working section",
        about: "Threads whose agent is working gather at the top, and go back to their project when they finish, fail or need you. Grouped by project only.",
        control: Control::Toggle,
        default: Default::Bool(false),
        scope: Scope::Device,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "running busy active sidebar section",
    },
    // Idle compaction (N3)
    Def {
        key: "threads.idle_compact_minutes",
        page: Page::Threads,
        section: "Tidying",
        title: "Compact idle conversations after",
        about: "After a turn uses the prompt cache, OpenCode can summarize the conversation while it’s idle. This uses tokens. Set to 0 to turn it off.",
        control: Control::Number {
            min: 0,
            max: 120,
            unit: "min",
        },
        default: Default::Int(5),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "summary cache context idle timer",
    },
    Def {
        key: "threads.settle_days",
        page: Page::Threads,
        section: "Tidying",
        title: "Settle idle threads after",
        about: "Open threads nobody touched for this many days move to Settled. 0 never settles them.",
        control: Control::Number {
            min: 0,
            max: 365,
            unit: "days",
        },
        default: Default::Int(7),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "archive auto tidy shelf",
    },
    // Thread extras (U4)
    Def {
        key: "threads.settle_on_merge",
        page: Page::Threads,
        section: "Tidying",
        title: "Settle when the pull request merges",
        about: "A thread whose pull request merges moves to Settled, unless its agent watches the pull request or it is pinned, snoozed or running.",
        control: Control::Toggle,
        default: Default::Bool(true),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "archive auto tidy shelf merged pr",
    },
    // Providers
    Def {
        key: "providers.disabled",
        page: Page::Providers,
        section: "Providers",
        title: "Turned off",
        about: "Providers agents may not use. Off for a machine, its OpenCode refuses them; off for a project, its new threads can't pick them.",
        control: Control::Providers,
        default: Default::EmptyList,
        scope: Scope::Commander,
        levels: Levels::BOTH,
        reach: Reach::Agent,
        words: "enable disable provider instance",
    },
    Def {
        key: "models.text",
        page: Page::Providers,
        section: "Models",
        title: "Text model",
        about: "Writes thread titles, conversation summaries, commit messages and pull requests. Unset, titles and summaries use OpenCode's choice, and commit and pull request text a small model of the thread's provider (one named haiku, mini, flash or small), else the thread's own model.",
        control: Control::Model,
        default: Default::Unset,
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Agent,
        words: "title summary small generation",
    },
    Def {
        key: "models.custom",
        page: Page::Providers,
        section: "Models",
        title: "Custom models",
        about: "Models a provider serves that OpenCode's catalog doesn't list, added by id.",
        control: Control::Models,
        default: Default::EmptyList,
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Agent,
        words: "add model catalog",
    },
    // Build hosts and device mirrors (F1): what a machine offers the fleet (docs/FLEET.md).
    Def {
        key: crate::fleet::THREADS,
        page: Page::Machines,
        section: "Fleet roles",
        title: "Runs threads",
        about: "New threads can run here. A build and simulator machine turns this off; its threads stay where they are.",
        control: Control::Toggle,
        default: Default::Bool(true),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "threads agents satellite placement",
    },
    Def {
        key: crate::fleet::CORDON,
        page: Page::Machines,
        section: "Fleet roles",
        title: "Draining",
        about: "No new threads, builds or devices go here. What is running finishes.",
        control: Control::Toggle,
        default: Default::Bool(false),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "drain cordon maintenance pause",
    },
    Def {
        key: crate::fleet::BUILD,
        page: Page::Machines,
        section: "Fleet roles",
        title: "Build host",
        about: "Agents on any machine can run builds here with ftll_build.",
        control: Control::Toggle,
        default: Default::Bool(false),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "build machine runner xcode gradle ci",
    },
    Def {
        key: crate::fleet::BUILD_SLOTS,
        page: Page::Machines,
        section: "Fleet roles",
        title: "Builds at once",
        about: "How many builds this machine runs at the same time.",
        control: Control::Number {
            min: 1,
            max: crate::fleet::MAX_BUILD_SLOTS as i64,
            unit: "builds",
        },
        default: Default::Int(1),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "build slots concurrency parallel",
    },
    Def {
        key: crate::fleet::DEVICES,
        page: Page::Machines,
        section: "Fleet roles",
        title: "Device host",
        about: "Agents can lease iOS simulators and Android emulators here through Simlock.",
        control: Control::Toggle,
        default: Default::Bool(false),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "simulator emulator simlock ios android phone mirror",
    },
    // Baku (B1)
    Def {
        key: crate::fleet::THREE_D,
        page: Page::Machines,
        section: "Fleet roles",
        title: "3D with Baku",
        about: "Agents on each Mac and Linux machine build and render 3D models with ftll_3d, through Baku, a headless Blender FTLL installs (about 780 MB).",
        control: Control::Toggle,
        default: Default::Bool(true),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "3d blender baku model render scene",
    },
    Def {
        key: crate::fleet::THREE_D_SLOTS,
        page: Page::Machines,
        section: "Fleet roles",
        title: "3D scenes at once",
        about: "How many 3D scenes this machine holds open at the same time, each about half a gigabyte.",
        control: Control::Number {
            min: 1,
            max: crate::fleet::MAX_THREE_D_SLOTS as i64,
            unit: "scenes",
        },
        default: Default::Int(2),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "3d slots scenes concurrency",
    },
    Def {
        key: crate::fleet::LABELS,
        page: Page::Machines,
        section: "Fleet roles",
        title: "Labels",
        about: "Extra labels builds and leases can ask for, such as gpu or fast, separated by spaces.",
        control: Control::Text {
            placeholder: "gpu fast",
        },
        default: Default::Str(""),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "label tag runs-on",
    },
    Def {
        key: "opencode.server",
        page: Page::Providers,
        section: "OpenCode",
        title: "OpenCode server",
        about: "FTLL runs its own opencode serve, or uses one you run. Takes effect when FTLL next starts on that machine.",
        control: Control::Choice(&[
            choice("managed", "Run by FTLL"),
            choice("external", "One you run"),
        ]),
        default: Default::Str("managed"),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "harness serve external url managed",
    },
    Def {
        key: "opencode.url",
        page: Page::Providers,
        section: "OpenCode",
        title: "Server address",
        about: "The address of the OpenCode server you run, such as http://127.0.0.1:4096.",
        control: Control::Text {
            placeholder: "http://127.0.0.1:4096",
        },
        default: Default::Str(""),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "harness external url",
    },
    Def {
        key: "opencode.password",
        page: Page::Providers,
        section: "OpenCode",
        title: "Server password",
        about: "The secret that holds its password in the construct’s vault (ftll secret set NAME). The value never shows here.",
        control: Control::Secret,
        default: Default::Str(""),
        scope: Scope::Commander,
        levels: Levels::MACHINE,
        reach: Reach::Machine,
        words: "harness external secret",
    },
    // Source control
    Def {
        key: "git.branch_prefix",
        page: Page::SourceControl,
        section: "Branches",
        title: "Branch prefix",
        about: "The start of every branch FTLL makes for a thread's worktree.",
        control: Control::Text { placeholder: "ftll/" },
        default: Default::Str("ftll/"),
        scope: Scope::Commander,
        levels: Levels::BOTH,
        reach: Reach::Machine,
        words: "worktree name git",
    },
    // Projects and scripts
    Def {
        key: "git.auto_pull",
        page: Page::SourceControl,
        section: "Branches",
        title: "Keep the default branch up to date",
        about: "When FTLL starts and before it makes a worktree, fast-forward a project's default branch from its upstream, only when it has no commits or changes of its own.",
        control: Control::Toggle,
        default: Default::Bool(false),
        scope: Scope::Commander,
        levels: Levels::BOTH,
        reach: Reach::Machine,
        words: "pull fetch fast forward sync main master upstream",
    },
    // Diffs
    Def {
        key: "diffs.layout",
        page: Page::Diffs,
        section: "Layout",
        title: "Diff layout",
        about: "One column, or old and new side by side.",
        control: Control::Choice(&[choice("unified", "Unified"), choice("split", "Split")]),
        default: Default::Str("unified"),
        scope: Scope::Device,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "side by side unified split",
    },
    // Worktrees
    Def {
        key: REPOSITORIES,
        page: Page::Worktrees,
        section: "Repositories",
        title: "Project layout",
        about: "New threads get a private worktree for each repository. Existing threads keep their folders.",
        control: Control::Repositories,
        default: Default::EmptyList,
        scope: Scope::Commander,
        levels: Levels {
            machine: false,
            project: true,
        },
        reach: Reach::App,
        words: "multiple repos checkout folders monorepo",
    },
    Def {
        key: "worktrees.new_threads",
        page: Page::Worktrees,
        section: "New threads",
        title: "Start new threads",
        about: "In the project's folder, or in a worktree of their own. A project where you chose otherwise keeps its choice.",
        control: Control::Choice(&[
            choice("local", "In the folder"),
            choice("worktree", "In a worktree"),
        ]),
        default: Default::Str("local"),
        scope: Scope::Device,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "workspace branch",
    },
    // Cleanup (N3): read by each machine's hourly cleanup.
    Def {
        key: "worktrees.cleanup_archived_days",
        page: Page::Worktrees,
        section: "Cleanup",
        title: "Remove worktrees of archived threads",
        about: "After this many days in the archive, a thread's worktree goes when nothing in it is uncommitted or unpushed. Its branch stays, and the worktree comes back when you unarchive the thread or give it work. 0 never removes one.",
        control: Control::Number {
            min: 0,
            max: 365,
            unit: "days",
        },
        default: Default::Int(0),
        scope: Scope::Commander,
        levels: Levels::BOTH,
        reach: Reach::Machine,
        words: "storage disk space clean prune delete archive",
    },
    // Slack (N3)
    Def {
        key: "slack.enabled",
        page: Page::Notifications,
        section: "Slack",
        title: "Connect to Slack",
        about: "Let one person wake a swarm from Slack and answer its notices. FTLL shares notice titles and options in your Slack Home tab. Requires SLACK_APP_TOKEN and SLACK_BOT_TOKEN in the construct’s vault.",
        control: Control::Toggle,
        default: Default::Bool(false),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "slack socket bridge notifications",
    },
    Def {
        key: "slack.project",
        page: Page::Notifications,
        section: "Slack",
        title: "Swarm project ID",
        about: "The project whose swarm receives mentions and replies.",
        control: Control::Text { placeholder: "p-…" },
        default: Default::Str(""),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "slack socket bridge notifications",
    },
    Def {
        key: "slack.team",
        page: Page::Notifications,
        section: "Slack",
        title: "Workspace ID",
        about: "Only events from this Slack workspace reach FTLL.",
        control: Control::Text { placeholder: "T…" },
        default: Default::Str(""),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "slack socket bridge notifications",
    },
    Def {
        key: "slack.channel",
        page: Page::Notifications,
        section: "Slack",
        title: "Channel ID",
        about: "Mention the app here to bind a conversation. Replies in that thread reach the swarm.",
        control: Control::Text { placeholder: "C…" },
        default: Default::Str(""),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "slack socket bridge notifications",
    },
    Def {
        key: "slack.user",
        page: Page::Notifications,
        section: "Slack",
        title: "Member ID",
        about: "Only this person may send messages or answer notices.",
        control: Control::Text { placeholder: "U…" },
        default: Default::Str(""),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "slack socket bridge notifications",
    },
    // Diagnostics (N3/S5): read by the commander, which exports while it is set.
    Def {
        key: "diagnostics.otlp_endpoint",
        page: Page::Diagnostics,
        section: "OpenTelemetry",
        title: "Local collector",
        about: "Send traces, warnings and resource metrics to a local OTLP/HTTP collector. \
                Clear the address to stop.",
        control: Control::Text {
            placeholder: "http://127.0.0.1:4318",
        },
        default: Default::Str(""),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "opentelemetry otlp otel traces spans logs telemetry collector jaeger export",
    },
    // Export, import, backup (P3): read by the commander's nightly backup.
    Def {
        key: "backups.nightly",
        page: Page::Backups,
        section: "Schedule",
        title: "Back up every night",
        about: "The construct copies its databases at about 3:00 each night, while it keeps running.",
        control: Control::Toggle,
        default: Default::Bool(true),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "backup nightly schedule restore copy",
    },
    Def {
        key: "backups.keep",
        page: Page::Backups,
        section: "Schedule",
        title: "Keep",
        about: "How many backups stay. After each new one, the oldest beyond this are removed.",
        control: Control::Number {
            min: 1,
            max: crate::backup::MAX_KEEP as i64,
            unit: "backups",
        },
        default: Default::Int(crate::backup::KEEP as i64),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "backup rotation retention keep",
    },
    // Auto-updates (U7): read by the commander's update loop.
    Def {
        key: "updates.channel",
        page: Page::Updates,
        section: "Releases",
        title: "Channel",
        about: "Stable: tested releases. Nightly: a build of main each night it changed, and stable releases once they pass it.",
        control: Control::Choice(&[choice("stable", "Stable"), choice("nightly", "Nightly")]),
        default: Default::Str("stable"),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "update upgrade release channel stable nightly version",
    },
    Def {
        key: "updates.auto",
        page: Page::Updates,
        section: "Releases",
        title: "Update automatically",
        about: "The construct looks every 6 hours, downloads and checks a new release, and puts it in place. Machines follow.",
        control: Control::Toggle,
        default: Default::Bool(true),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "update upgrade automatic auto install",
    },
    Def {
        key: "updates.window",
        page: Page::Updates,
        section: "Releases",
        title: "Apply",
        about: "Updates never interrupt a running turn. They wait for every turn to end, and with At night, for 3:00 too.",
        control: Control::Choice(&[choice("idle", "Once nothing runs"), choice("night", "At night")]),
        default: Default::Str("idle"),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "update window quiet hour night restart",
    },
    // Outbox and the decision queue: the attention policy (`hub::outbox::Policy`).
    Def {
        key: "attention.mode",
        page: Page::Notifications,
        section: "Attention",
        title: "Notify me",
        about: "Quiet: only urgent things. Balanced: anything that waits on you. Active: every update a swarm sends.",
        control: Control::Choice(&[
            choice("quiet", "Quiet"),
            choice("balanced", "Balanced"),
            choice("active", "Active"),
        ]),
        default: Default::Str("balanced"),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "notification alert attention swarm inbox",
    },
    Def {
        key: "attention.digest_minutes",
        page: Page::Notifications,
        section: "Attention",
        title: "Gather updates for",
        about: "Swarm updates that don't need you come as one notification this often.",
        control: Control::Number {
            min: 5,
            max: 1440,
            unit: "minutes",
        },
        default: Default::Int(60),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "digest summary batch",
    },
    Def {
        key: "attention.dedupe_minutes",
        page: Page::Notifications,
        section: "Attention",
        title: "Treat repeats as one for",
        about: "The same update sent again within this many minutes doesn't notify again. 0 keeps every one.",
        control: Control::Number {
            min: 0,
            max: 1440,
            unit: "minutes",
        },
        default: Default::Int(10),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "dedupe duplicate repeat",
    },
    Def {
        key: "attention.quiet_hours",
        page: Page::Notifications,
        section: "Quiet hours",
        title: "Quiet hours",
        about: "Hold back notifications at night. Urgent ones still come; the Inbox keeps the rest.",
        control: Control::Toggle,
        default: Default::Bool(false),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "night sleep schedule mute",
    },
    Def {
        key: "attention.quiet_from",
        page: Page::Notifications,
        section: "Quiet hours",
        title: "From",
        about: "When quiet hours start, as 22:00.",
        control: Control::Text { placeholder: "22:00" },
        default: Default::Str("22:00"),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "night start",
    },
    Def {
        key: "attention.quiet_to",
        page: Page::Notifications,
        section: "Quiet hours",
        title: "Until",
        about: "When they end, as 07:00.",
        control: Control::Text { placeholder: "07:00" },
        default: Default::Str("07:00"),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "morning end",
    },
    Def {
        key: "attention.timezone",
        page: Page::Notifications,
        section: "Quiet hours",
        title: "Timezone",
        about: "The timezone quiet hours keep, as Europe/Berlin. Empty, the construct's own.",
        control: Control::Text {
            placeholder: "Europe/Berlin",
        },
        default: Default::Str(""),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "time zone tz",
    },
    Def {
        key: "attention.away_minutes",
        page: Page::Notifications,
        section: "Catch-up",
        title: "Catch me up after",
        about: "Away this long, the Inbox opens with what happened meanwhile.",
        control: Control::Number {
            min: 15,
            max: 1440,
            unit: "minutes",
        },
        default: Default::Int(120),
        scope: Scope::Commander,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "brief summary away absence catch up",
    },
    // Appearance
    Def {
        key: "appearance.theme",
        page: Page::Appearance,
        section: "Theme and motion",
        title: "Theme",
        about: "Paper or dark ground. System follows macOS.",
        control: Control::Choice(&[
            choice("system", "System"),
            choice("dark", "Dark"),
            choice("light", "Light"),
        ]),
        default: Default::Str("system"),
        scope: Scope::Device,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "dark light mode colour color",
    },
    Def {
        key: "appearance.motion",
        page: Page::Appearance,
        section: "Theme and motion",
        title: "Motion",
        about: "Springs and the dither reveals. System follows the reduce motion setting.",
        control: Control::Choice(&[
            choice("system", "System"),
            choice("full", "Full"),
            choice("reduced", "Reduced"),
        ]),
        default: Default::Str("system"),
        scope: Scope::Device,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "animation reduce accessibility",
    },
    Def {
        key: "appearance.texture",
        page: Page::Appearance,
        section: "Texture",
        title: "Texture",
        about: "How much dither FTLL draws. Meters and progress stay, because they measure something.",
        control: Control::Choice(&[
            choice("full", "Full"),
            choice("quiet", "Quiet"),
            choice("off", "Off"),
        ]),
        default: Default::Str("full"),
        scope: Scope::Device,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "dither pattern",
    },
    Def {
        key: "appearance.backdrop",
        page: Page::Appearance,
        section: "Sidebar",
        title: "Sidebar backdrop",
        about: "A picture behind the sidebar, printed in colour dots and fading out.",
        control: Control::Backdrop,
        default: Default::Str("none"),
        scope: Scope::Device,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "background wallpaper picture photo pillars sounion",
    },
    Def {
        key: "appearance.text_size",
        page: Page::Appearance,
        section: "Text",
        title: "Text size",
        about: "Scale app text relative to the system text size.",
        control: Control::Choice(&[
            choice("small", "Small"),
            choice("default", "Default"),
            choice("large", "Large"),
        ]),
        default: Default::Str("default"),
        scope: Scope::Device,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "font size scale zoom typography",
    },
    // Spellcheck (U6)
    Def {
        key: "appearance.spellcheck",
        page: Page::Appearance,
        section: "Text",
        title: "Check spelling",
        about: "Marks misspelled words as you write a message or an answer, with suggestions in the field's menu.",
        control: Control::Toggle,
        default: Default::Bool(true),
        scope: Scope::Device,
        levels: Levels::NONE,
        reach: Reach::App,
        words: "spelling spellcheck dictionary typo",
    },
];

/// Edited together on the project setup screen.
static WORKSPACE: Def = Def {
    key: PROJECT_WORKSPACE,
    page: Page::Worktrees,
    section: "New threads",
    title: "Project workspace",
    about: "Choose a base branch and whether new threads start in a worktree.",
    control: Control::ProjectWorkspace,
    default: Default::Unset,
    scope: Scope::Commander,
    levels: Levels {
        machine: false,
        project: true,
    },
    reach: Reach::App,
    words: "project setup",
};

/// The setting `key`.
pub fn def(key: &str) -> Option<&'static Def> {
    if key == PROJECT_WORKSPACE {
        return Some(&WORKSPACE);
    }
    DEFS.iter().find(|def| def.key == key)
}

/// The settings on `page`, in order.
pub fn on_page(page: Page) -> impl Iterator<Item = &'static Def> {
    DEFS.iter().filter(move |def| def.page == page)
}

/// The settings every word of `query` finds, in its title, what it does, its card, its page or
/// its other words; the ones whose title holds the query first. An empty query finds nothing.
pub fn search(query: &str) -> Vec<&'static Def> {
    let query = query.trim().to_lowercase();
    let query: String = query.chars().take(MAX_QUERY).collect();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(bool, usize, &'static Def)> = DEFS
        .iter()
        .enumerate()
        .filter_map(|(at, def)| {
            let haystack = format!(
                "{} {} {} {} {} {}",
                def.title,
                def.about,
                def.section,
                def.page.title(),
                def.words,
                def.key
            )
            .to_lowercase();
            words
                .iter()
                .all(|word| haystack.contains(word))
                .then(|| (!def.title.to_lowercase().contains(&query), at, def))
        })
        .collect();
    found.sort_by_key(|(later, at, _)| (*later, *at));
    found.into_iter().map(|(_, _, def)| def).collect()
}

/// A model added by hand to a provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomModel {
    pub provider: String,
    /// The id the provider knows it by.
    pub id: String,
    /// What lists show; the id when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-:@".contains(&b))
}

/// Whether `model` is a `provider/model`.
pub fn is_model(model: &str) -> bool {
    model
        .split_once('/')
        .is_some_and(|(provider, rest)| is_name(provider) && !rest.is_empty())
        && model.len() <= 256
        && !model.contains(char::is_whitespace)
}

fn is_secret_name(name: &str) -> bool {
    crate::config::is_secret_name(name)
}

impl Def {
    pub fn default_value(&self) -> Value {
        self.default.value()
    }

    /// Whether `value` is one this setting can hold.
    pub fn check(&self, value: &Value) -> Result<(), String> {
        let size = serde_json::to_vec(value).map(|v| v.len()).unwrap_or(usize::MAX);
        if size > MAX_VALUE {
            return Err(format!("{} takes at most {MAX_VALUE} bytes", self.title));
        }
        let wrong = |what: &str| Err(format!("{} is {what}", self.title));
        match (self.control, value) {
            (Control::Choice(choices), Value::String(s)) if choices.iter().any(|c| c.value == s) => Ok(()),
            (Control::Choice(choices), _) => wrong(&format!(
                "one of {}",
                choices.iter().map(|c| c.value).collect::<Vec<_>>().join(", ")
            )),
            (Control::Toggle, Value::Bool(_)) => Ok(()),
            (Control::Toggle, _) => wrong("on or off"),
            (Control::Number { min, max, .. }, Value::Number(n))
                if n.as_i64().is_some_and(|n| (min..=max).contains(&n)) =>
            {
                Ok(())
            }
            (Control::Number { min, max, .. }, _) => wrong(&format!("a whole number from {min} to {max}")),
            (Control::Text { .. }, Value::String(s)) => self.check_text(s),
            (Control::Text { .. }, _) => wrong("text"),
            (Control::Model, Value::String(s)) if is_model(s) => Ok(()),
            (Control::Model, _) => wrong("a provider/model, such as opencode/big-pickle"),
            (Control::Providers, Value::Array(list))
                if list.len() <= MAX_LIST && list.iter().all(|v| v.as_str().is_some_and(is_name)) =>
            {
                Ok(())
            }
            (Control::Providers, _) => wrong("a list of provider ids"),
            (Control::ProjectWorkspace, _) => {
                let Ok(workspace) = serde_json::from_value::<ProjectWorkspace>(value.clone()) else {
                    return wrong("a worktree choice and an optional base branch");
                };
                if workspace
                    .base
                    .as_deref()
                    .is_some_and(|base| !crate::repos::branch_ok(base))
                {
                    return Err("Choose a valid base branch".into());
                }
                Ok(())
            }
            (Control::Repositories, _) => {
                let layout = repositories(value)?;
                if let Some(first) = layout.first() {
                    crate::git::check_layout(&first.project, &layout)?;
                }
                Ok(())
            }
            (Control::Prices, Value::Array(list)) if list.len() <= MAX_LIST => {
                let mut seen = std::collections::BTreeSet::new();
                for entry in list {
                    let Ok(price) = serde_json::from_value::<crate::usage::Price>(entry.clone()) else {
                        return wrong("a list of model prices");
                    };
                    if !price.valid() || !seen.insert(price.model) {
                        return wrong("one price per model, with each rate between $0 and $1,000,000");
                    }
                }
                Ok(())
            }
            (Control::Prices, _) => wrong("a list of model prices"),
            (Control::Models, Value::Array(list)) if list.len() <= MAX_LIST => {
                for entry in list {
                    let model: CustomModel = serde_json::from_value(entry.clone())
                        .map_err(|_| format!("{} lists provider, id and name", self.title))?;
                    if !is_name(&model.provider)
                        || model.id.is_empty()
                        || model.id.len() > 256
                        || model.id.contains(char::is_whitespace)
                        || model.name.len() > 256
                    {
                        return Err(format!(
                            "{}: {}/{} is not a provider id and a model id",
                            self.title, model.provider, model.id
                        ));
                    }
                }
                Ok(())
            }
            (Control::Models, _) => wrong("a list of models"),
            (Control::Secret, Value::String(s)) if s.is_empty() || is_secret_name(s) => Ok(()),
            (Control::Secret, _) => wrong("a secret's name: letters, digits and _"),
            (Control::Backdrop, Value::String(s)) if is_name(s) => Ok(()),
            (Control::Backdrop, _) => wrong("a backdrop's name"),
        }
    }

    fn check_text(&self, text: &str) -> Result<(), String> {
        if text.len() > MAX_TEXT || text.contains(['\n', '\r']) {
            return Err(format!("{} is one line of at most {MAX_TEXT} bytes", self.title));
        }
        match self.key {
            // Build hosts and device mirrors (F1)
            crate::fleet::LABELS => crate::fleet::parse_labels(text).map(|_| ()),
            "slack.user" | "slack.channel" | "slack.team" | "slack.project" => {
                let valid = match self.key {
                    "slack.project" => text
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_:.".contains(&b)),
                    _ => {
                        let prefixes: &[char] = match self.key {
                            "slack.user" => &['U', 'W'],
                            "slack.channel" => &['C', 'G'],
                            _ => &['T'],
                        };
                        text.starts_with(prefixes)
                            && text.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                    }
                };
                if text.is_empty() || ((2..=128).contains(&text.len()) && valid) {
                    Ok(())
                } else {
                    Err(format!("Enter the {} without spaces.", self.title.to_lowercase()))
                }
            }
            "git.branch_prefix" => {
                let fine = text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
                    && !text.starts_with(['/', '-', '.'])
                    && !text.contains("..")
                    && !text.contains("//");
                if fine {
                    Ok(())
                } else {
                    Err("A branch prefix uses letters, digits, '/', '.', '_' and '-', such as ftll/".into())
                }
            }
            // Outbox and the decision queue
            "attention.quiet_from" | "attention.quiet_to" => {
                if crate::hub::outbox::parse_clock(text).is_some() {
                    Ok(())
                } else {
                    Err(format!("{} is a time of day, as 22:00", self.title))
                }
            }
            "attention.timezone" => {
                if crate::hub::outbox::is_timezone(text) {
                    Ok(())
                } else {
                    Err("A timezone is a name such as Europe/Berlin or UTC".into())
                }
            }
            // Diagnostics (N3/S5)
            "diagnostics.otlp_endpoint" => otlp_endpoint(text).map(|_| ()),
            "opencode.url" => {
                if text.is_empty() || text.starts_with("http://") || text.starts_with("https://") {
                    Ok(())
                } else {
                    Err("The server address starts with http:// or https://".into())
                }
            }
            _ => Ok(()),
        }
    }
}

/// Where a commander value is set.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Level {
    /// Everywhere, unless a machine or project overrides it.
    #[default]
    Global,
    Machine {
        machine: MachineId,
    },
    Project {
        project: ProjectId,
    },
}

/// One value set at one level.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub key: String,
    pub level: Level,
    pub value: Value,
}

/// Every value set, at every level: the commander's, or a device's (all [`Level::Global`]).
/// `rev` grows with every change, so a change made against an old revision is refused.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Values {
    pub rev: u64,
    #[serde(default)]
    pub entries: Vec<Entry>,
}

/// A setting's value where it applies, and the level it came from; `None` is the default.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub value: Value,
    pub from: Option<Level>,
}

impl Values {
    /// The value set for `key` at exactly `level`.
    pub fn get(&self, key: &str, level: &Level) -> Option<&Value> {
        self.entries
            .iter()
            .find(|entry| entry.key == key && &entry.level == level)
            .map(|entry| &entry.value)
    }

    pub fn project_workspace(&self, project: &ProjectId) -> Option<ProjectWorkspace> {
        let level = Level::Project {
            project: project.clone(),
        };
        serde_json::from_value(self.get(PROJECT_WORKSPACE, &level)?.clone()).ok()
    }

    /// Sets `key` at `level`, or removes it there with `None`. Doesn't touch `rev`.
    pub fn put(&mut self, key: &str, level: Level, value: Option<Value>) {
        self.entries
            .retain(|entry| !(entry.key == key && entry.level == level));
        if let Some(value) = value {
            self.entries.push(Entry {
                key: key.to_owned(),
                level,
                value,
            });
        }
    }

    /// `key` for work in `project` on `machine`: the project's value, else the machine's, else
    /// the one set everywhere, else the default. Levels the setting doesn't allow are skipped.
    pub fn resolve(&self, key: &str, machine: Option<&MachineId>, project: Option<&ProjectId>) -> Resolved {
        let def = def(key);
        let levels = def.map_or(Levels::BOTH, |def| def.levels);
        let mut chain = Vec::with_capacity(3);
        if let Some(project) = project.filter(|_| levels.project) {
            chain.push(Level::Project {
                project: project.clone(),
            });
        }
        if let Some(machine) = machine.filter(|_| levels.machine) {
            chain.push(Level::Machine {
                machine: machine.clone(),
            });
        }
        chain.push(Level::Global);
        for level in chain {
            if let Some(value) = self.get(key, &level) {
                return Resolved {
                    value: value.clone(),
                    from: Some(level),
                };
            }
        }
        Resolved {
            value: def.map_or(Value::Null, Def::default_value),
            from: None,
        }
    }

    /// A device's settings from the JSON it kept: only values the schema knows as a device's
    /// own, and accepts. Anything unreadable is none.
    pub fn device(json: &str) -> Values {
        let Ok(mut values) = serde_json::from_str::<Values>(json) else {
            return Values::default();
        };
        values.entries.retain(|entry| {
            entry.level == Level::Global
                && def(&entry.key)
                    .is_some_and(|def| def.scope == Scope::Device && def.check(&entry.value).is_ok())
        });
        values.entries.truncate(MAX_ENTRIES);
        values
    }

    /// How many values are set, across every level.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// What `machine` needs to know: every [`Reach::Agent`] and [`Reach::Machine`] setting as
    /// it resolves there, and the project overrides of those that allow them, for `projects`.
    pub fn for_machine(&self, machine: &MachineId, projects: &[ProjectId]) -> MachineSettings {
        let mut out = MachineSettings::default();
        for def in DEFS
            .iter()
            .filter(|def| def.scope == Scope::Commander && def.reach != Reach::App)
        {
            let resolved = self.resolve(def.key, Some(machine), None);
            if resolved.from.is_some() {
                out.values.insert(def.key.to_owned(), resolved.value);
            }
            if def.levels.project {
                for project in projects {
                    let level = Level::Project {
                        project: project.clone(),
                    };
                    if let Some(value) = self.get(def.key, &level) {
                        out.projects
                            .entry(project.clone())
                            .or_default()
                            .insert(def.key.to_owned(), value.clone());
                    }
                }
            }
        }
        out
    }
}

/// The commander settings one machine runs with: its values (only those set somewhere; the rest
/// are their defaults) and per-project overrides. Part of its config bundle.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MachineSettings {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub projects: BTreeMap<ProjectId, BTreeMap<String, Value>>,
}

impl MachineSettings {
    pub fn is_empty(&self) -> bool {
        self.values.is_empty() && self.projects.is_empty()
    }

    /// `key` for `project` on this machine, else its default.
    pub fn get(&self, key: &str, project: Option<&ProjectId>) -> Value {
        project
            .and_then(|project| self.projects.get(project))
            .and_then(|values| values.get(key))
            .or_else(|| self.values.get(key))
            .cloned()
            .unwrap_or_else(|| def(key).map_or(Value::Null, Def::default_value))
    }

    /// `key` as a string, empty when unset or not one.
    pub fn text(&self, key: &str, project: Option<&ProjectId>) -> String {
        self.get(key, project).as_str().unwrap_or_default().to_owned()
    }
}

/// Where FTLL's settings assign an MCP server, by server: the levels whose own loadout names it.
pub type Assignments = BTreeMap<String, Vec<Level>>;

/// The loadout FTLL's settings keep for MCP servers assigned at `level`.
pub fn loadout_for(level: &Level) -> String {
    match level {
        Level::Global => "settings".into(),
        Level::Machine { machine } => format!("settings-machine-{}", slug(machine.as_str())),
        Level::Project { project } => format!("settings-project-{}", slug(project.as_str())),
    }
}

fn slug(id: &str) -> String {
    id.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(48)
        .collect()
}

/// The three Slack IDs that can also be selected by name.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackList {
    Workspace,
    Channels,
    Members,
}

impl SlackList {
    pub fn key(self) -> &'static str {
        match self {
            Self::Workspace => "slack.team",
            Self::Channels => "slack.channel",
            Self::Members => "slack.user",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlackChoice {
    pub id: String,
    pub name: String,
}

/// Reading settings needs `read`. Changing settings or browsing Slack needs `admin`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Every value the commander keeps. Replies [`Reply::Values`].
    #[serde(rename = "settings.get")]
    Get,
    // Usage (N3)
    #[serde(rename = "settings.usage")]
    Usage { days: u8 },
    // Slack (N3)
    #[serde(rename = "settings.slack_list")]
    SlackList {
        list: SlackList,
        #[serde(default)]
        cursor: String,
    },
    /// Set `key` at `level`, or remove it there with `None` so the next level shows through.
    /// With `expect`, refused with `Conflict` unless the values are still at that revision.
    /// Replies [`Reply::Values`] as they are after the change.
    #[serde(rename = "settings.set")]
    Set {
        key: String,
        level: Level,
        #[serde(default)]
        value: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expect: Option<u64>,
    },
    /// Where FTLL's settings assign each MCP server. Replies [`Reply::Assignments`].
    #[serde(rename = "settings.mcp_assignments")]
    McpAssignments,
    /// Assign the catalog's MCP server `server` at `level` (`on`), or take it away. Kept as a
    /// reference in the loadout [`loadout_for`] names, assigned at that level. Replies
    /// [`Reply::Assignments`].
    #[serde(rename = "settings.mcp_assign")]
    McpAssign { server: String, level: Level, on: bool },
}

impl Command {
    pub fn changes(&self) -> bool {
        matches!(self, Command::Set { .. } | Command::McpAssign { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    // Usage (N3)
    #[serde(rename = "settings.usage")]
    Usage {
        days: u8,
        models: Vec<crate::usage::Spending>,
    },
    // Slack (N3)
    #[serde(rename = "settings.slack_list")]
    SlackList {
        choices: Vec<SlackChoice>,
        next: Option<String>,
    },
    #[serde(rename = "settings.values")]
    Values { values: Values },
    #[serde(rename = "settings.assignments")]
    Assignments { assignments: Assignments },
}

pub fn repositories(value: &Value) -> Result<Vec<crate::git::Repository>, String> {
    serde_json::from_value(value.clone())
        .map_err(|_| "Each repository needs a project ID and a folder".to_owned())
}

/// Checks a `settings.set` before anything is stored.
pub fn check_set(key: &str, level: &Level, value: Option<&Value>) -> Result<&'static Def, String> {
    if key.len() > MAX_KEY {
        return Err("that setting's key is too long".into());
    }
    let def = def(key).ok_or_else(|| format!("FTLL has no setting {key:?}"))?;
    if def.scope != Scope::Commander {
        return Err(format!("{} belongs to each device, not the construct", def.title));
    }
    if key == PROJECT_WORKSPACE && !matches!(level, Level::Project { .. }) {
        return Err("Choose a project for these workspace defaults".into());
    }
    if key == REPOSITORIES {
        let Level::Project { project } = level else {
            return Err("Choose a project for this layout".into());
        };
        if let Some(value) = value {
            def.check(value)?;
            crate::git::check_layout(project, &repositories(value)?)?;
        }
        return Ok(def);
    }
    if !def.levels.allows(level) {
        return Err(match level {
            Level::Machine { .. } => format!("{} can't be set for one machine", def.title),
            Level::Project { .. } => format!("{} can't be set for one project", def.title),
            Level::Global => unreachable!("every setting can be set everywhere"),
        });
    }
    if let Some(value) = value {
        def.check(value)?;
    }
    Ok(def)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schema_is_whole_and_searchable() {
        let mut keys: Vec<&str> = DEFS.iter().map(|def| def.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), DEFS.len(), "keys are unique");
        for def in DEFS {
            assert!(def.key.len() <= MAX_KEY);
            if def.default != Default::Unset {
                def.check(&def.default_value())
                    .unwrap_or_else(|error| panic!("{}'s default: {error}", def.key));
            }
            assert!(
                def.scope == Scope::Commander || def.levels == Levels::NONE,
                "{}: only construct settings have overrides",
                def.key
            );
        }
        // Search reaches into a page's cards and other words, not only titles.
        let found: Vec<&str> = search("branch").iter().map(|def| def.key).collect();
        assert_eq!(found.first(), Some(&"git.branch_prefix"));
        assert_eq!(search("dark mode")[0].key, "appearance.theme");
        assert!(search("   ").is_empty());
    }

    #[test]
    fn values_resolve_project_then_machine_then_everywhere_then_default() {
        let (m, p): (MachineId, ProjectId) = ("studio".into(), "p1".into());
        let mut values = Values::default();
        let key = "git.branch_prefix";
        assert_eq!(values.resolve(key, Some(&m), Some(&p)).from, None);
        assert_eq!(values.resolve(key, Some(&m), Some(&p)).value, "ftll/");
        values.put(key, Level::Global, Some("team/".into()));
        values.put(key, Level::Machine { machine: m.clone() }, Some("studio/".into()));
        values.put(key, Level::Project { project: p.clone() }, Some("p1/".into()));
        assert_eq!(values.resolve(key, Some(&m), Some(&p)).value, "p1/");
        assert_eq!(values.resolve(key, Some(&m), None).value, "studio/");
        assert_eq!(values.resolve(key, None, None).value, "team/");
        values.put(key, Level::Project { project: p.clone() }, None);
        let back = values.resolve(key, Some(&m), Some(&p));
        assert_eq!(
            (back.value, back.from),
            ("studio/".into(), Some(Level::Machine { machine: m.clone() }))
        );
        // A level the setting doesn't allow is skipped, and refused when set.
        values.put(
            "models.text",
            Level::Project { project: p.clone() },
            Some("a/b".into()),
        );
        assert_eq!(values.resolve("models.text", Some(&m), Some(&p)).from, None);
        assert!(check_set("models.text", &Level::Project { project: p.clone() }, None).is_err());
        assert!(
            check_set("appearance.theme", &Level::Global, None).is_err(),
            "device settings aren't the construct's"
        );
        assert!(check_set("git.branch_prefix", &Level::Global, Some(&"../x".into())).is_err());
        let machine = values.for_machine(&m, std::slice::from_ref(&p));
        assert_eq!(machine.text("git.branch_prefix", None), "studio/");
        assert_eq!(
            machine.text("git.branch_prefix", Some(&p)),
            "studio/",
            "the project's override was removed"
        );
    }

    #[test]
    fn commands_sit_flat_under_their_names() {
        let set = crate::Command::Settings(Command::Set {
            key: "models.default".into(),
            level: Level::Project { project: "p1".into() },
            value: Some("opencode/big-pickle".into()),
            expect: Some(3),
        });
        let json = serde_json::to_string(&set).unwrap();
        assert_eq!(
            json,
            r#"{"command":"settings.set","key":"models.default","level":{"on":"project","project":"p1"},"value":"opencode/big-pickle","expect":3}"#
        );
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), set);
    }
}

// Diagnostics (N3/S5)
/// Where the commander sends OpenTelemetry: a receiver on its own machine, over plain HTTP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtlpEndpoint {
    /// `127.0.0.1`, `localhost` or `::1`.
    pub host: String,
    pub port: u16,
    /// Before `/v1/traces` and `/v1/logs`: empty, or a path such as `/otlp`.
    pub path: String,
}

impl OtlpEndpoint {
    /// The OTLP/HTTP standard port.
    pub const PORT: u16 = 4318;
}

/// Reads `diagnostics.otlp_endpoint`: `None` when empty, else a loopback `http://` address with
/// an optional port (4318) and path. Anything that could leave the machine is refused.
pub fn otlp_endpoint(text: &str) -> Result<Option<OtlpEndpoint>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let local = "Use a local HTTP address such as http://127.0.0.1:4318.";
    let rest = text.strip_prefix("http://").ok_or(local)?;
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, suffix) = ["127.0.0.1", "localhost", "[::1]"]
        .into_iter()
        .find_map(|host| authority.strip_prefix(host).map(|suffix| (host, suffix)))
        .ok_or(local)?;
    let port = if suffix.is_empty() {
        OtlpEndpoint::PORT
    } else {
        suffix
            .strip_prefix(':')
            .filter(|port| port.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|port| port.parse::<u16>().ok())
            .filter(|port| *port != 0)
            .ok_or(local)?
    };
    let host = host.trim_matches(['[', ']']);
    let path = path.trim_end_matches('/');
    if !path.bytes().all(|b| b.is_ascii_graphic() && !b"?#".contains(&b)) {
        return Err("Use a path without spaces, a query or a fragment.".into());
    }
    Ok(Some(OtlpEndpoint {
        host: host.to_owned(),
        port,
        path: path.to_owned(),
    }))
}

#[cfg(test)]
mod otlp_tests {
    use super::*;

    #[test]
    fn only_this_machine_takes_traces() {
        let at = |text| otlp_endpoint(text).unwrap().unwrap();
        assert_eq!(otlp_endpoint("  ").unwrap(), None);
        assert_eq!(
            at("http://127.0.0.1:4318/"),
            OtlpEndpoint {
                host: "127.0.0.1".into(),
                port: 4318,
                path: String::new()
            }
        );
        assert_eq!(at("http://localhost").port, 4318);
        assert_eq!(at("http://[::1]:9000/otlp").path, "/otlp");
        for refused in [
            "https://127.0.0.1:4318",
            "http://collector.example.com:4318",
            "http://10.0.0.5:4318",
            "http://127.0.0.1.example.com",
            "http://127.0.0.1:0",
            "http://127.0.0.1:4318/v1?x=1",
            "127.0.0.1:4318",
            "http://[::1]suffix",
            "http://localhost/a\nb",
            "http://::1:4318",
        ] {
            assert!(otlp_endpoint(refused).is_err(), "{refused}");
        }
        let def = def("diagnostics.otlp_endpoint").unwrap();
        assert!(def.check(&Value::from("http://127.0.0.1:4318")).is_ok());
        assert!(def.check(&Value::from("")).is_ok());
        assert!(def.check(&Value::from("http://example.com")).is_err());
    }
}
