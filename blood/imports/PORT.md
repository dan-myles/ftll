# Loadout imports

The host calls serve_setup(cache, dir, machine, move work, link) in place of the
setup handler. This supplies ftll.setup.Import for one request. The CLI
can call scan(home, project, machine, sources) and defer close(move result).
Setup exposes only result.shown. The local CLI also reads result.deadbolt(index) for validated references. Scan.item stages files for a selection.
Use Scan.secret only for the named secret, then wipe it.

| Rust loadout/import.rs | Blood | Remaining |
| --- | --- | --- |
| Source discovery, JSONC and TOML | sources.blood | registered in ftll.cli |
| MCP references and secret detection | servers.blood | migration of tokens in command arguments or URLs is refused |
| Markdown agents, rules and skills | files.blood, scan.blood | file symlinks skipped to keep imports inside the selected tree. Size uses Rust’s B, KB and MB formatting |
| Apply | setup.blood provides ftll.setup.Import | CLI and setup use the scanner. Preview caches display metadata and source stamps. Apply scans afresh |

Source trees are read only on a scan request. The host must supply the
construct's own home for onboarding. Use a fresh scan when applying changes.
The YAML and TOML parsers may retain intermediate copies until deallocation.
