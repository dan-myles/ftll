# Designs

FTLL's designs are [Bleed](https://bleed.build) projects. Each folder here is one project, saved as
plain text: a file per page in `pages/`, variables in `tokens.json`, pictures in `assets/`.

`app` holds current work. The `legacy-` projects are the Paper file as it was on 29 December 2026,
one project per Paper page and marked `Legacy - ` in the editor. Copy a screen into `app` before
changing it. Their layers sit at fixed positions, animated pictures are stills, and Geist Pixel text
is shapes.

## Open them

One host opens the folders and saves every change. Browsers and agents connect to it, so several of
them can work in the same file.

```sh
mise run design:setup   # once per machine; mise brings the tools and builds the pinned Bleed
mise run design         # keep it running
```

- **Browser:** <http://127.0.0.1:29980> lists the projects and opens them in the editor.
- **Agents:** `http://127.0.0.1:29980/mcp`, already in `.mcp.json` and `.codex/config.toml`.

`--public https://HOST` sends browsers on other machines to that address for the editor. The proxy
there has to forward to port 48995. The agent address answers only on this machine.

A tab that lost its connection, for example after the host restarted, does not save any more. Open
the project from the list again.

Do not run `bleed` on a folder the host has open. Each process keeps the whole document in memory
and overwrites what the other one saved.

## Work in them

- An agent starts in `app`, already open. `project_list`, `project_open` and `project_create`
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
- Keep a project under about 10 MB of pages. Bleed can't send a larger one to a browser.
- Commit `design/` with the change it belongs to. The host writes to the checkout it was started in.
  This repository is public, and so is everything in the files.
- Opening a project in the browser updates its date and sometimes a measured text width. If that is
  all `git diff` shows, discard it.
