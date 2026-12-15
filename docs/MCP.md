# FTLL's tools for agents

Every agent FTLL runs, and any agent you run yourself (Claude Code, Codex, a script), can do what you
can do in FTLL's app through one MCP server named `ftll`: start threads on any of your machines,
talk to them, wait for their results, and use projects, git, files, terminals, swarms, the Inbox,
automations, settings and accounts. Agents in different threads, and outside agents, can message
each other.

The design is in [COMMANDER.md](COMMANDER.md) §3.7. This page is how to use it.

## Who gets it

- **Agents in FTLL threads** get the `ftll` server automatically. OpenCode shows its tools as
  `ftll_thread`, `ftll_project`, and so on. They act for their thread: they read their own
  project's threads, change themselves and the threads they launched, and message any thread they
  can read. Decisions that are yours (approvals, runtime modes, project trust, answering the Inbox)
  and admin changes are never a thread's.
- **Agents outside FTLL** connect as a paired device and act with that device's scopes: `read`
  looks, `operate` (or `act`) also acts, `admin` also changes settings, loadouts and accounts. An
  agent never gets `admin` unless you name it.

## Pair an agent

On the commander's machine:

```sh
ftll pair --agent claude                    # read and operate
ftll pair --agent ci --scopes read          # look only
ftll pair --agent ops --scopes read,act,admin
```

This mints a device named `claude`, redeems it at once, and keeps its token in your keychain (the
pairing lives in `~/.ftll/agents/claude/`). It prints the snippets below.

For an agent on another machine, `ftll pair --agent NAME --remote` prints a one-time link; on that
machine run `ftll join --agent NAME '<link>'`. `ftll devices` lists agents beside your other
devices; `ftll devices revoke NAME` cuts one off at once.

## Claude Code

`.mcp.json` in a project (or `claude mcp add`):

```json
{
  "mcpServers": {
    "ftll": { "command": "ftll", "args": ["mcp", "serve", "--agent", "claude"] }
  }
}
```

Or over HTTP, straight to the commander's own port, with the device's token: `ftll pair --agent
claude --http` prints it once. Plain HTTP is taken from this machine only; from the LAN only over
TLS. Nothing else reaches it.

```json
{
  "mcpServers": {
    "ftll": {
      "type": "http",
      "url": "http://127.0.0.1:7420/mcp",
      "headers": { "Authorization": "Bearer ${FTLL_AGENT_TOKEN}" }
    }
  }
}
```

## Codex

`~/.codex/config.toml`:

```toml
[mcp_servers.ftll]
command = "ftll"
args = ["mcp", "serve", "--agent", "codex"]
```

## From the shell

```sh
ftll tools                                   # the tools and their actions
ftll tools --json                            # with descriptions and argument schemas
ftll call thread '{"action":"list","scope":"all"}' --agent ci
ftll call thread '{"action":"delegate","project":"prj_…","brief":"Run the tests and report",
                   "output_schema":{"type":"object","required":["passed"]}}' --agent claude
ftll call machine                            # on the commander, without --agent: as you
```

`ftll call` prints the result as JSON and exits 1 when the tool refused. Without `--agent` it runs as
this machine's owner through the local commander's token, so keep that for your own scripts on the
commander.

## The tools

Each tool takes an `action`. Most actions are one protocol command each, taking that command's own
fields, exactly as the app sends them (`native/crates/ftll-mcp/src/tools/commands.rs`); `ftll tools --json`
documents every field.

| Tool | Actions |
| --- | --- |
| `thread` | `launch`, `delegate`, `list`, `search`, `read`, `wait`, `send`, `steer`, `interrupt`, `organize`, `settle`, `move` (to `machine`, `interrupt` to stop its turn first; waits for the move), and `rename`, `retitle`, `fork`, `clear`, `compact`, `rewind`, `delete`, `resume`, `configure`, `runtime_mode`, `revoke_grant`, `slash`, `queued_*`, `retry_delivery`, `discard_delivery` |
| `machine` | `list`, `status`, `network`, `doctor`, `fix`, `rename`, `remirror` |
| `chief` | Only Commander's own thread can call this tool. Use `errand` with a `brief` for work without a repository. Optional `minutes` and `turns` each default to 30. Name a text file in `output` or return the final reply. Follow the id in `today` and read `errands/<id>.md` with `captain_drive`. Other actions are `activity`, `follow_up`, `follow_ups` and `close_follow_up`. |
| `project` | `list`, `add`, `pin`, `archive`, `trust`, `models`, `slash_commands`, `worktrees`, `resolve_pr`; `clone` and `scripts` are not in FTLL yet |
| `swarm` | `list`, `enable`, `disable`, `configure`, `wake`, `reset`; named swarms by `captain` id: `create_named`, `promote`, `configure_named`, `archive`, `restore`, `demote`, `delete`, `add_thread`, `release_thread`, `wake_named`, `reset_named`, `drive_list`, `drive_read`, `drive_history`, `drive_write`; batches: `launch` (from a thread it belongs to the caller's swarm, resolved from the link), `status`, `cancel`, `report` |
| `queue` | the Inbox: `list`, `answer`, `pause`, `questions`, `answer_question` |
| `automation` | `list`, `create`, `update`, `pause`, `resume`, `delete`, `run`, `preview` |
| `git` | `status`, `diff`, `commits`, `refs`, `branch`, `switch`, `remove_worktree`, `draft_message`, `act` (commit, push, PR), `forge`, `pr`, `link_pr`, `unlink_pr`, `watch_pr`, `refresh_pr`, `refresh` |
| `files` | `list`, `read`, `write` (only over the version read, inside the scope), `find`, `search`, `grep`, `editors`, `open` |
| `terminal` | `list`, `open`, `run`, `read`, `close` |
| `settings` | `get`, `set`, `default_runtime_mode`, `mcp_assignments`, `mcp_assign` |
| `account` | names and states only: `list` (a machine's providers and accounts), `vault` (the commander's accounts), `local` (what a machine's OpenCode holds outside FTLL) |
| `loadout` | loadouts, the MCP catalog and Executor (`list`, `get`, `put`, `assign`, `status`, `sync`, `secret_names`, `mcp_*`, `executor_*`, `catalog_*`, …) |
| `memory` | outside agents only: a swarm's memory as you edit it (`list`, `read`, `history`, `diff`, `write`, `revert`, `habit`, `request_open`, `request_set`) |
| `artifact` | outside agents only: a swarm's artifacts as you review them (`list`, `read`, `history`, `pin`, `archive`, `tag`, `comment`, `resolve`) |
| `inbox` | outside agents only: your mailbox (`read`, `wait`) |
| `ask_user`, `project_hub`, `project_memory`, `project_artifact`, `captain_drive` | agents in threads only (a dream's worker also gets `project_memory`'s `dream_inputs` and `dream_finish`; `captain_drive`: a named swarm's Drive, for its chat and, read-only for `CREW.md` and `skills/`, its agents) |

Values never travel through tools: adding keys, signing in, setting a secret and a webhook's secret
are left out by construction, and accounts are only listed (managing them is yours, in the app); and any secret field in a reply is blanked.

## Talking to each other

`thread send` sends a message to any thread the caller may read. The receiving agent sees, before
the message:

```text
[FTLL: the agent in thread "Fix the login bug" (thr_…) sent this, not the user.]
[To answer, use the thread tool: action send, thread thr_…. Hop 2 of 8.]
```

An outside agent's message says `[FTLL: the agent claude sent this, not the user.]` and names
`agent:claude` as where to answer: a thread's `send` to `agent:claude` lands in that agent's
mailbox, which it reads with `inbox read` or waits on with `inbox wait`. A thread can write only to
the mailbox of an agent that messaged it or launched it.

- **Modes.** `auto` (after the thread's current turn, or now; the default), `queue`, `steer` (into
  the running turn), `restart` (stop the turn, then send). `fresh_context` clears the thread's
  memory of the conversation first. Steering, restarting and clearing are acting on the thread:
  for a thread's agent, only on the threads it launched.
- **Results.** `wait` blocks until the thread's turn ends (up to `timeout_secs`, then call again)
  and returns its last message. With `output_schema` (on `launch`, `delegate`, `send` or `wait`)
  the thread is asked to end with one JSON value matching the schema, and `wait` returns it as
  `output`, checked; a result that doesn't match is an error saying where. `delegate` is `launch`
  and `wait` in one call; if the thread isn't done in time it returns the thread id to wait on.
- **Bounds.** A conversation between agents goes at most 8 hops (each message or launch is one
  more; a person's own message starts again at 0), and one agent sends one thread or mailbox at
  most 12 messages in 10 minutes. Past either, the call is refused, saying why.
- **Once.** Every action that changes something runs once per call, however its link drops: the
  call's request id is kept with its result, and the commands it sends go under ids derived from
  it.
