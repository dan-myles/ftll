# FTLL

FTLL is a native Blood app and the `ftll` command. Start with [the contributor guide](docs/CONTRIBUTING.md)
and [architecture](docs/ARCHITECTURE.md). The [website](web/AGENTS.md) is a separate Bun workspace.

## Work from the repository root

```sh
scripts/blood-check.sh                # packages changed since origin/main
scripts/check.sh                      # full checks in a temporary home
scripts/ui-snaps.sh demo sidebar      # inspect both themes on macOS
```

Use Blood 0.0.26. Run the full checks before shipping. For Linux use
`scripts/linux.sh` to select the correct native archives.
Run FTLL exercises with a temporary HOME and FTLL_DATA_DIR and FTLL_KEYCHAIN=file.
Never point tests at someone's service, login keychain, or working data.
Do not copy system executables into test installations on macOS.

## Boundaries

- Declare dependencies and capabilities in each package manifest. Regenerate
  package.lock with `blood pkg lock` after a dependency change.
- Keep host integration in desktop, state and views in ui, and connections in
  client. Send workspace operations through the protocol. The Construct
  routes work to satellites and never imports a backend.
- Resolve the caller and permissions from the authenticated link. Never
  accept caller identity in tool arguments. Keep secrets out of ordinary
  retries, logs and saved drafts.
- Preserve wire tags and defaults. Update protocol fixtures with a wire change.
  Bump PROTOCOL_VERSION if an older peer would misread the message.
- Add migration steps to the owning subject. Never change a published step.
- Put backend differences behind capabilities. Keep platform bindings small
  and explain why a native shim is needed. Ship every required library.
- Designs live in [design/](design/README.md) as Bleed files. Read and change them through
  the `bleed` MCP server while `mise run design` is running.
- Check UI changes with snapshots. Keep permanent tests for critical contracts
  such as wire formats, migrations, security, restart and update safety.
  Wait on conditions with deadlines. Hold reserved ports until handoff.

Keep repository skills under .agents/skills. The .claude/skills link shares
them. Keep .mcp.json and .codex/config.toml in sync.
