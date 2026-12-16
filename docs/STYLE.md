# Style

How FTLL's code and words are written. [AGENTS.md](../AGENTS.md) holds the same rules in short
form for coding agents; this page explains them. For colour, type, layout and motion, see
[DESIGN.md](DESIGN.md).

## Code

### Structure

- **Dependencies point down.** Hosts → `ftll-ui` → `ftll-client` → `ftll-protocol`. The CLI →
  the roles (`ftll-satellite`, `ftll-commander`) → `ftll-store`, `ftll-mcp`. `ftll-satellite` →
  the backends → `ftll-backend`. `ftll-ui` never depends on a role or a backend, and the
  construct never depends on a backend crate.
- **One subject per crate**, named `ftll-<subject>` under `native/crates/`. No catch-all crates: a new
  subject gets its own.
- **Hosts stay thin.** App logic goes in `ftll-ui`; `native/apps/` only starts it on a platform.
- **The UI never touches the machine.** No filesystem, git or process calls in `ftll-ui` or the
  desktop host: ask the construct through the protocol. `ftll-client` is the only app-side crate
  that reaches a machine.
- **A hub or swarm tool resolves its caller from the link**, never from its arguments.

### Protocol and data

- **Changing a message in `ftll-protocol` is a protocol change.** Bump `PROTOCOL_VERSION` if an
  older app or machine would misread it, and say what changed in the version's doc line.
- **A feature only one backend has goes behind a `Capabilities` flag**, not a new trait method.
  The UI hides what a backend can't do; an unsupported path returns an explicit error, never a
  silent success.
- **Migrations belong to a subject** (`ftll_store::Subject`). A step on main never changes: add
  the next one.
- **Bound everything** that crosses a link: payload sizes, list lengths, search results and the
  time every network call may take.

### Rust

- **No `unsafe`.** The workspace forbids it; the one exception is the video crate's VideoToolbox
  bindings.
- **Workspace dependencies only.** Add a version to the root `[workspace.dependencies]`, then
  `dep.workspace = true` in the crate.
- **Rune moves as a unit.** Change its rev in `Cargo.toml` and every `[patch.crates-io]` entry
  with it, in a commit of its own.
- **`cargo fmt`** with the repository's `rustfmt.toml` (110 columns), and **`cargo lint`** clean:
  clippy on every target, warnings as errors.
- **No blocking work on async threads.** Filesystem and process calls on the machines go through
  `spawn_blocking`; nothing on the UI thread waits on I/O.
- **Nothing per frame or per delta is proportional to a thread's length.** Long lists are
  virtual, and memo keys cover everything a subtree draws.
- **Name things for what they are.** Comments say why, not what; a doc comment opens with what
  the item is or does, in a sentence.
- **Tests**: see [CONTRIBUTING.md](CONTRIBUTING.md#test). Prefer a few tests at a high level,
  never sleep, and keep simulation, race and crash tests.

## Writing

This applies to docs, UI copy, commit messages and pull requests.

- **Sentence case** for headings, buttons, menus and titles.
- **Plain words.** Say what happens, in the order it happens. Prefer "you" and active verbs.
- **No em dashes.** Use a comma, a colon, parentheses or a new sentence.
- **Short.** One idea per sentence; cut words that carry nothing.
- **Exact.** Numbers with their units, names as the user sees them, and no claim the code
  doesn't back.
- **Calm.** No marketing adjectives, hype, exclamation marks or emojis. Don't apologise and
  don't cheer.
- **The user's words.** A long-lived orchestrator is a *swarm*. A fan-out of one ask is a
  *batch*. Amber means only "waiting on you".

### In the UI

- One primary action per view; its label says what happens ("Pair a machine", not "OK").
- Errors say what went wrong and what to do next, in that order, and keep the detail behind
  Show details.
- Empty states name the place, then offer one action. Nothing decorative stands in for content.

### Avoiding generated-looking UI

Every element must carry information or serve the moment. Reflexive decoration reads as
machine-made: gradient text, glowing orbs, blurred blobs, pulsing dots that aren't live, all-caps
microtext as a default, nested cards, sparkle icons, and pills for everything. FTLL's design
system builds this in (square rules, hairline keys, one accent for waiting); keep to its parts.
