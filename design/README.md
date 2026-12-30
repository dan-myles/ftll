# Designs

FTLL's designs are one [Bleed](https://bleed.build) project in `ftll`, named FTLL, with 29 pages. It
is saved as plain text: a file per page in `pages/`, variables in `tokens.json`, pictures in
`assets/`.

`Threads` holds current work. The `Legacy - ` pages are the Paper file as it was on 29 December 2026,
one page per Paper page. Their layers sit at fixed positions, animated pictures are stills, and Geist
Pixel text is shapes.

## Open it

One host opens the folder and saves every change. Browsers and agents connect to it, so several of
them can work in the same file.

```sh
mise run design:setup   # once per machine; mise brings the tools and builds the pinned Bleed
mise run design         # keep it running
```

- **Browser:** <http://127.0.0.1:29980> opens FTLL in the editor. Other folders under `design/` open
  at `http://127.0.0.1:29980/<folder>`.
- **Agents:** `http://127.0.0.1:29980/mcp`, already in `.mcp.json` and `.codex/config.toml`.

`--public https://HOST` sends browsers on other machines to that address for the editor. The proxy
there has to forward to port 48995. The agent address answers only on this machine.

A tab that lost its connection, for example after the host restarted, does not save any more. Open
the file from the start address again.

Do not run `bleed` on a folder the host has open. Each process keeps the whole document in memory
and overwrites what the other one saved.

`design:setup` applies [`scripts/bleed-live.patch`](../scripts/bleed-live.patch) to the pinned Bleed
in a cache folder named for the patch hash. It raises Bleed's live message limits so the 29-page
file (about 3.9 MB compressed, 45 MB of page text) opens in a browser, serializes agent edits with
the live room, merges a lagging browser snapshot with local ops, and restores picture metadata a
browser snapshot omits. Opening it takes a few seconds and uses about 1.2 GB of browser memory. See
`scripts/design.py`.

## Work in it

- An agent starts in `ftll`, already open. `project_list`, `project_open` and `project_create`
  switch projects.
- Work on your own page or frame, and name it after the screen and state it shows.
- Use the `Colour` and `Size` variables. Their names and values are those in
  [`theme.blood`](../blood/design/theme.blood) and [`tokens.blood`](../blood/design/tokens.blood);
  when one changes, change the other with it.
- `agent_schema` lists every command and `exec` runs one that has no tool of its own:
  `{"cmd": "node.duplicate", "params": {"id": "n_1:47"}}` copies a frame and
  `{"cmd": "token.bind", "params": {"id": "n_1:48", "prop": "fill", "token": "background"}}` ties a
  layer to a variable.
- Look at `render_png` after a change. `history_undo_turn` takes back a whole turn.
- `export_code` with `lang: "blood"` writes code for the `ui` package. Use it for sizes and colours,
  then build the screen from the components in [`blood/design`](../blood/design/README.md).
- Commit `design/` with the change it belongs to. The host writes to the checkout it was started in.
  This repository is public, and so is everything in the files.
- Opening the file in the browser remeasures text widths and updates its date. If that is all
  `git diff` shows, discard it.
