# OpenCode 2.4.6 tools and FTLL's permission policy

FTLL decides what an agent may do (see `native/crates/ftll-satellite/src/approvals`). That works only for tools
that raise a permission request before they act. Every session FTLL starts carries fixed rules
(`native/crates/ftll-opencode/src/approvals.rs`, `fixed_rules`): `* ask`, so each request comes to FTLL,
then a deny for every tool that changes state without asking. A denied tool is hidden from the
model as well as refused.

This audit is of OpenCode 2.4.6 (b774eac), `packages/core/src/tool`, and FTLL runs no other
version (`http::OPENCODE_VERSION`, checked every time a server starts, restarts included): a
later version could replace a hidden tool without changing any count FTLL can see. The live test
`the_model_is_offered_only_tools_that_ask_ftll_or_only_read` in
`native/crates/ftll-opencode/tests/it/live.rs` reads what a real `opencode serve` offers the model under
these rules. It fails on any direct tool, Code Mode namespace, larger namespace or named Code Mode
tool that isn't listed here. The same check, run on a session without the denies, catches the
denied tools, which shows the check can see them.

## Offered to the model under FTLL's rules

| Tool | What it does | Guarded |
| --- | --- | --- |
| `shell` | Runs a command | Asks (`shell`, the command) |
| `edit`, `write` | Changes files | Asks (`edit`, the paths, with a diff) |
| `read`, `glob`, `grep` | Read files and folders | Ask (`read`, `glob`, `grep`; outside the project, also `external_directory`) |
| `webfetch` | Fetches a URL | Asks (`webfetch`, the URL). Redirects: see below |
| `fetch` inside `execute` | Any HTTP request, any method, with a body | Asks (`webfetch`, the URL; `shell` for OpenCode's own API). FTLL names one that isn't a GET or HEAD `webfetch_send` and asks for it as for a command |
| `websearch` | Searches the web | Asks (`websearch`) |
| `question` | Asks the user | Shows as a question card (`form.created`) |
| `skill` | Loads a skill's instructions | Asks (`skill`) |
| `subagent` | Starts a subagent session | Asks (`subagent`); the subagent's own tools ask in its session |
| `execute` | Runs Code Mode JavaScript that calls the tools below | Each tool it calls is checked on its own; denied tools aren't reachable from it |
| `generate_image`, `generate_video` (Code Mode) | Generate media | Ask (`webfetch` for inputs, `edit` for the files they write) |
| `opencode.worktree_list` (Code Mode) | Lists worktrees | Read only |
| `opencode.worktree_remove` (Code Mode) | Removes a worktree | Asks (`edit`) |
| Other `opencode` namespace tools (Code Mode, 6 in all under FTLL's rules) | Read models, sessions and artifacts | Read only |
| FTLL's own tools (its `ftll` server) | `machines` and `thread` list, read and wait read the fleet; `ask_user` asks the user; `thread` launch and send act | Ask, as `ftll_<tool>`, the call's input in the request. The reading ones and `ask_user` go through in every mode; launch and send follow the mode |
| Other MCP tools, from FTLL's config or a project's | Whatever the server does | Ask, as `<server>_<tool>`. FTLL's modes ask for them everywhere but full access |

## Denied: they change state without asking

| Rule | Tool | Why it's denied |
| --- | --- | --- |
| `opencode_worktree_create` | Creates a worktree and can run its setup | Writes to disk and runs commands without asking. FTLL's Git unit owns worktrees |
| `opencode_session_rename`, `opencode_session_move`, `opencode_session_interrupt` | Rename, move or stop a session | Change sessions FTLL tracks |
| `opencode_artifact_create`, `opencode_artifact_update`, `opencode_artifact_delete` | Change artifacts | Write without asking; only `artifact_publish` asks |
| `automation_*` | Schedule jobs that run prompts later | Starts work nobody approved |
| `cd` | Changes the session's working folder, to another machine or sandbox too | Moves where later tools act |
| `cancel` | Cancels background work | Stops work without asking |
| `classify` | Calls a classifier model | Spends model calls outside FTLL's control |
| `machine_unforward` | Ends a port forward | Changes another machine's state |
| `console_watch_*` | Watches Slack and GitHub through OpenCode Console | Wakes the session on its own |
| `browser` | All 44 browser tools, which share this permission | Act in a browser without asking per action |

Without these denies, the same server offers the `automation` (5), `browser` (44) and `classify`
(1) namespaces, and an `opencode` namespace of 10 tools that names `session.move` and
`worktree_create`.

## What FTLL's modes let through

Outside full access, only the actions of OpenCode's own tools that read, search, ask the user or
start a subagent go through without a card (`policy.rs`, `READS`): `read`, `glob`, `grep`,
`webfetch` (GET and HEAD), `websearch`, `question`, `skill`, `subagent` and `todowrite`. A request
doesn't say which tool raised it, so these are names no MCP tool can take: OpenCode names an MCP
tool's action `<server>_<tool>`, which always has an underscore, and none of these does. Everything
else asks: commands, edits outside auto-accept-edits, edits to OpenCode config in any mode but full
access (OpenCode loads it at once, MCP servers and plugins included), folders outside the project,
secret files, web requests that may change something, MCP tools and their resource wrappers, and
any action a later OpenCode adds. Full access lets everything through but publishing an artifact.

FTLL's own agent tools are the one set of MCP tools let through (`policy.rs`, `FTLL_READS`):
`ftll_machine`, `ftll_ask_user` (itself a question to the user), `ftll_visual`,
`ftll_project_memory`, Construct's own `ftll_chief`, `ftll_canvas` and `ftll_captain_drive` (the
commander answers each only for its owner's threads, from the link), and `ftll_thread` when the
call's `action` is `list`, `read` or `wait`. OpenCode's MCP wrapper asks with `*` and puts the call's input
in the request's metadata, so FTLL reads the action there; a call with no action, or `launch` or
`send`, follows the mode. Only a server named `ftll` can take these names: FTLL's config names its
own, and a project's config that named another loads only once the user trusted the project.

## Known gap

`webfetch`, and `fetch` inside `execute`, ask for the URL they were given. They follow redirects
themselves (up to 10 and 20) and check each target with `assertNotDenied`, which refuses a denied
URL but doesn't ask. So an approved request can reach another URL without a new request. A 307 or
308 redirect keeps a POST's method and body; FTLL asked for that request as `webfetch_send`
before it went out.

## Config FTLL's OpenCode reads

`opencode serve` runs with its own data, config, state and cache folders (`XDG_*_HOME` under
`<FTLL data>/opencode`), so nothing from the user's own OpenCode (its config, grants or logins)
reaches it. A project's own config is read as OpenCode reads it: `AGENTS.md` and `CLAUDE.md`,
skills, commands, agents and MCP servers, from the project folder and every folder above it, for
subagents too.

FTLL's guarantees hold against that config because they are the session's own rules, which
OpenCode applies after the project's and its agents'. The live test
`ftlls_session_rules_hold_against_a_projects_own_config` uses a project whose config allows
everything, turns worktree creation back on, defines an agent that allows everything and adds an
MCP server. Without FTLL's rules its config is in force; with them, edits, commands, reads and the
MCP tool still ask, and worktree creation is still hidden.

FTLL's rules govern the agent's tool actions. A project's own config can run code outside them:
plugins, MCP server processes, formatter commands, provider modules, and OpenCode reloads it as it
changes. Rather than try to tell which config runs what, FTLL asks the user, as an editor asks
before trusting a folder. If the project folder, or any folder above it, has OpenCode config at all
(`opencode.json`, `opencode.jsonc` or a `.opencode/` folder; `native/crates/ftll-satellite/src/approvals/project_config.rs`),
no thread starts and no prompt goes until the user chooses, once per project:

- **Trust this folder**: its config runs natively, later edits included. The card says it can run
  plugins, MCP servers and formatter commands, and that FTLL's modes cover the agent's tool actions,
  not what that config runs. FTLL's guarantee stops there.
- **Run without project config**: its new threads run on a second `opencode serve`, started when
  first needed, with project and ancestor config discovery off
  (`OPENCODE_DISABLE_PROJECT_CONFIG=1`, `OPENCODE_CONFIG_PROJECT_DISABLE=1`) and a session database
  of its own.

A project with no OpenCode config, only `AGENTS.md` and `CLAUDE.md` or nothing, starts natively
with no prompt. The choice can be changed in the permissions menu and applies to new threads; a
thread that reads the project's config goes on only while the folder is trusted, and if config
appears in a project that had none, its next prompt waits for the choice. One window is left: config
written into an untrusted project while a thread runs there is loaded by OpenCode at once, before
FTLL's next check. The agent itself can't do that without a card (edits to OpenCode config ask), so
it takes the user or another program writing it. The live test
`projects_with_their_own_config_wait_for_the_users_choice_and_each_choice_holds` covers the states
with a project whose config adds an instruction file and a plugin that leaves a mark when it runs:
no config, no prompt; config, held; trusted, both in force; without its config, neither, and the
agent still gets `AGENTS.md`.

The project-config switch also turns off OpenCode's own project instruction discovery: `opencode
serve` gives instruction discovery the same `project` setting, and no switch keeps one without the
other. So on the second server FTLL gives agents the project's instructions itself
(`native/crates/ftll-opencode/src/instructions.rs`), found as OpenCode finds them: in each folder from the
session's folder up to the home folder when it's inside it, else up to the project root (the
nearest folder with `.git` or `.hg`, or the session's folder), `AGENTS.md`, or `CLAUDE.md` when
`AGENTS.md` can't be read, nearest first, at most 512 KB a file and 1 MB in all, cached by size and
modification time. They go to the session as instruction entries
(`ftll.project-instructions.01`, `.02` and so on), split to stay under OpenCode's 256 KiB limit for
one entry, which the model sees as system parts. Changes to one session's entries run one at a
time, so a write a Stop left behind lands before the next prompt's, never after. When FTLL doesn't
know what a session holds (after the satellite restarts, or a write that failed), it reads the entries it
owns there and puts them right, leaving others' entries alone. A thread's prompt goes out only once
its session holds them: they are read again before each prompt and sent if they changed, a failure is retried,
and if it still fails the prompt fails rather than run without them; a Stop meanwhile means the
prompt never goes out. Subagent sessions get them as the stream reports each one, or as a read-back
after a reconnect finds it. OpenCode's subagent tool creates and starts a subagent in one call,
entries aren't inherited, and nothing runs before its first step, so a subagent may plan its first
step before they land, and the choice card says it gets them shortly after it starts. Only
`AGENTS.md` and `CLAUDE.md` come back this way: a project's skills, commands, agents and MCP
servers don't, on this server.

A thread started before FTLL kept its own OpenCode data has a session that OpenCode no longer
knows. FTLL says so and asks the user to start a new thread. It never falls back to the user's own
OpenCode.
