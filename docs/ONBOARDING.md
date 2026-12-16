# FTLL onboarding

Section 10 describes the current flow and the Paper design. Sections 1 to 9 are the original design for unit O1, 2026-12-09. It follows `DESIGN.md` version 2 and the flow in
`DECISIONS.md`. A prototype in `/tmp/ftll-arch/proto-onboarding/` renders every step in dark and
light (section 8). It shares `theme.rs` and `parts.rs` with `proto-v2`, so it is the same system, not
a look-alike.

## 1. The idea

**Onboarding is a ledger of what is now true about your fleet.**

Setting up FTLL settles six things: a construct, a harness, models, a project, a thread, and
optionally a second machine. The screen has two parts. On the left, the ledger: six lines. A line
that is settled is a fact with a check ("Iris runs your construct", "OpenCode 2.4.6 is ready"). The
line being settled is marked and bold. The rest are plain words. On the right, one card with one
question in 44pt type.

That is the whole progress display. There are no step numbers, no dots and no bar. You can see how
much is left because you can read it, and what is behind you is stated as fact, not as "step 2
complete". The same six lines are what Settings shows later under "Set up again", so the ledger is
not a wizard prop: it is the fleet's actual base state.

The one live thing: the fifth card sends a real message to a real model and the reply streams in.
Onboarding ends on proof that the whole chain works on this machine.

## 2. Layout

- The field from DESIGN.md, nothing else behind the card. No glow, no illustration.
- Left rail, 380pt: "FTLL" beside the traffic lights; the ledger, vertically centred, 30pt lines in
  `UI`; at the foot, a `⌘,` key cap and "Settings can run this again".
- Right: one card, 760pt wide, `Glass::Pane` at 28pt radius, 40pt padding, centred in the remaining
  space. It holds a `HERO` line (at most one line at this width; every title in section 3 fits), one
  `READ` sentence or two capped at 640pt, the step's content, and a foot row.
- Foot row, always in the same place: the one filled button with `↵` inside it, then "Back" with
  `esc`, then on the right a quiet hint or "Skip for now" with `⌘.`.
- The card is the only translucent surface. Inside it there is at most one level of recess (a
  `well` for a path, a command, the six words, the QR code). A selected option is a `select` fill,
  not a card.
- This is the one roomy screen in the app, on purpose: it is where the user decides, not works.

## 3. The steps

Setup reads the machine’s actual name, hardware and available models. These examples use
Iris, a Mac with macOS 27.0, Apple M5 Max, 64 GB and OpenCode 2.4.6 at
`/opt/homebrew/bin/opencode`. Its network name is `iris.local`.

### 3.1 Command

- Title: "Run your construct on Iris" (the machine's own name).
- Lead: "The construct holds your projects, captains, memory and keys. Every other machine you add
  only runs threads for it."
- Two options. "Iris runs your construct", with the machine's facts and "Everything stays in ~/.ftll
  on this Mac", is chosen by default. "Connect to a construct you already run" takes a pairing link
  or a scanned code.
- Before this card appears, the app has already started its embedded `ftll up` with no prompt
  (DECISIONS.md). Choosing "Connect" stops it once the connection is made.
- Button: "Continue".

**Connect path.** The option opens a link field (paste works anywhere on the card; "Scan a code"
uses the camera where there is one). Once a link is given the card becomes "Check the six words":
the link in a `well`, then the six-word phrase derived from the construct's certificate in
`DISPLAY`, then the construct's name, system, FTLL version and certificate fingerprint. The button
is "They match, connect". The hint says what to do when they do not: "They differ? Go back and ask
for a new link". A client that connects to a construct skips Harness, Providers and Project when
that construct already has them; the ledger shows those lines settled with the construct's facts.

### 3.2 Harness

Three states, one card each.

- **Found and current.** "OpenCode 2.4.6 is ready". Facts: where it was found, the version and that
  it is the newest, how it runs ("A private server on this Mac with its own password"). "Use a
  different binary" is a plain button. "Continue".
- **Found and old.** Same card; the title is "OpenCode 2.3.1 needs an update", the version fact
  names the version FTLL needs, and the button is "Update to 2.4.6". "Keep 2.3.1" is offered only
  when FTLL can still run on it.
- **Missing.** "OpenCode is not on this Mac", one sentence on what it is, "Install OpenCode 2.4.6".
- **Installing.** "Installing OpenCode 2.4.6". "It goes into ~/.ftll/bin and needs no administrator
  password. Nothing else on this Mac changes." A labelled progress bar with real figures ("31 of 48
  MB, 6 s left"), then four lines that settle one by one: find the release, download, check the
  checksum, start it and ask its version. The button reads "Continue when it finishes" and is plain
  until it does. The ledger's mark breathes here, because work is running.
- **Failed.** "OpenCode did not install". What happened in words ("The connection to github.com was
  reset at 31 of 48 MB"), the raw error in mono beneath it, and that nothing changed. "Try again"
  resumes the download. "Use a binary I already have" and "Copy the details" are beside it. The
  ledger's mark is the failure cross.

Other failures get the same card with their own sentence: checksum mismatch (the file is deleted
and said to be), no write access to `~/.ftll/bin`, the binary starts but reports no version, the
port is taken.

### 3.3 Providers

- Title: "Free models work right now".
- Lead: "Add your own accounts now or later in Settings. FTLL uses the account you pick and never
  switches on its own."
- Three rows:
  - **OpenCode free models**: "big-pickle, deepseek-v4.1-flash-free, flint-40b-free and 10 more. No
    account needed." State: "Ready". The count and names come from the harness, not from a list in
    the app.
  - **Subscriptions** (as built, unit K1): sign in through OpenCode's own browser or device flow
    (ChatGPT, GitHub Copilot, xAI, OpenCode and the rest OpenCode 2.4.6 offers); the construct keeps
    the login and gives it to every machine ([BYOK.md](BYOK.md)). OpenCode 2.4.6 has no Claude
    subscription sign-in of its own (its `claude-agent` provider reads Claude Code's own login on
    each machine), so none is offered here.
  - **API keys**: "Anthropic, OpenAI, Google, OpenRouter and the rest." Several per provider, kept
    on the construct. A small form in place: provider, a name, the key (masked, never shown again).
  - **Custom endpoint**: an OpenAI-compatible base URL and key.
- The button names what will happen: "Continue with free models" when nothing was added, "Continue"
  once an account exists.
- Nothing here ever says or implies rotation. When two accounts exist for a provider, a line asks
  which one new threads use.

### 3.4 First project

- Title: "Where is the code?"
- Two options. "A folder on Iris" holds a path field and "Choose" (the system folder picker);
  "Threads work in worktrees beside it, so your own checkout is never touched." "Clone a repository"
  takes a URL and a destination under `~/ftll`.
- The hint reports what was found at the path: "Git repository on main", or "Not a git repository
  yet. FTLL will run `git init` when the first thread starts".
- Button: "Add ftll" (the folder's name). "Skip for now" is offered here, because a construct with
  no project is a valid state.
- Clone shows the same progress pattern as the install, and its failure the same failure card.

### 3.5 First thread

- The card first shows a composer with a suggested message already in it ("Reply with exactly:
  pong") and "Send". The user may type their own.
- The reply streams into the card with the app's real streaming text. When it settles, the title
  becomes "Your first thread answered" and the lead says what was proved: "That was a real reply from
  big-pickle, running through OpenCode on Iris."
- A line under the message gives the model id, the time and the token count.
- Button: "Open FTLL", which lands in that same thread in the main window. The hint offers the last
  step: "Or add another machine first".
- If the reply fails, the card says which link in the chain failed (harness not answering, model
  refused, no network) and offers "Send again" and "Pick another model".

### 3.6 Another machine (optional)

- Title: "Add another machine". Lead: "Run one line on it and it joins Iris. The link works
  once, for 15 minutes."
- A real QR code of the pairing link on the left. On the right, the one line to run
  (`ftll join ftll://…`) in a `well`, "Copy the line", "Add over SSH" (which asks for `user@host` and
  does the join itself), and a live line: "Waiting for a machine to join" with the time left.
- When a machine joins, its name, system and the six words appear for confirmation; once confirmed
  the ledger's sixth line becomes "forge joined".
- Button: "Finish". Nothing is lost by leaving: "You can add machines any time from Fleet".

## 4. Resume, skip, re-run

- **Resume.** Each settled line is a fact in the construct's log, not UI state. On launch the app
  reads which facts hold and opens on the first one that does not. The lead of that card says so
  once: "You stopped here on Tuesday. The construct was already set up, so this picks up where you
  left it." Nothing is asked twice. A download that was interrupted resumes from its bytes.
- **Quit midway** needs no confirmation. Closing the window during an install lets the install
  finish in the daemon.
- **Skip.** Project and Another machine can be skipped. Harness and the first thread cannot be
  skipped from the card, but `⌘.` held for a second on any card offers "Leave setup and open FTLL";
  the app then opens with a quiet line on Fleet naming what is unsettled and a button back.
- **Back** returns to the previous card with its choices intact. Going back never undoes a settled
  fact (it does not uninstall OpenCode); the card shows the settled state and lets the user change
  it.
- **Re-run from Settings.** "Set up again" shows the same ledger as a list. Each line opens its card
  alone, over Settings, and returns there. "Run everything again" walks all six without wiping data.

## 5. Keyboard

Everything is reachable without a pointer, and the keys are printed where they act.

| Key | Does |
| --- | --- |
| `↵` | The filled button |
| `esc` | Back; on the first card, nothing |
| `↑` `↓` | Move between options or rows on the card |
| `Tab` | Into the fields and plain buttons of the chosen option, in reading order |
| `⌘V` | On Command and Connect, pastes a pairing link from anywhere on the card |
| `⌘.` | Skip, where a skip is offered |
| `⌘,` | Settings |

Focus starts on the chosen option, or on the field when a card has one. The focus ring is the
system's 2pt ring from DESIGN.md.

## 6. Motion

- Card to card: the leaving card fades (`FLOAT_OUT`); the next rises 16pt with opacity (`GLIDE`).
  The ledger line's mark cross-fades to a check and its words change to the fact (`SETTLE`).
- Option selection: the `select` fill slides between options (`SNAP`).
- Progress: the bar's width springs to each new figure (`SETTLE`); the figures change at once and
  are tabular, so they do not jitter.
- The first reply streams with the app's word fade. This is the only place on these screens where
  text arrives over time.
- One mark breathes, and only while something is running (an install, a clone, waiting for a
  machine). Visible connection diagrams loop independently of the form.
  Hidden diagrams and idle forms draw no frames.
- Reduced motion: cards cross-fade, nothing travels, nothing breathes.

Performance: no blurred surface at all on these screens (the card is `Pane`: tint and rim over a
still field), so onboarding is the cheapest view in the app.

## 7. Copy rules used here

Titles state the decision or the fact in the user's terms and fit one line. The machine is called
by its name. Buttons say what happens ("Add ftll", "They match, connect", "Try again"). Failure text
says what happened, what did not change, and what to do, in that order. No "Welcome", no "Let's get
started", no "Step", no exclamation marks, no em dashes.

## 8. Prototype and critique

```sh
cd /tmp/ftll-arch/proto-onboarding
CARGO_TARGET_DIR=../proto/target cargo run -- --snap snaps/command-dark.png --scene command --theme dark --size 1440x900 --scale 2 --settle --chrome
```

Scenes, each rendered as `snaps/<scene>-dark.png` and `-light.png` at 1440×900@2x: `command`,
`connect`, `harness`, `installing`, `install-failed`, `providers`, `project`, `thread`, `machine`,
`resume`.

What the prototype fakes: the six words, the fingerprint, the pairing code, the download figures,
the reply's timing and the project path are sample values. The machine facts, OpenCode version and
path, and the model list are real. The QR code is a real encoding of the sample link.

**Round 1.** "FTLL" touched the traffic lights. The card sat on a nearly black field with nothing
to set it off. Fixed the first; for the second, added a soft glow behind the card.

**Round 2.** The six words were set at 20pt, smaller than the title, though they are the point of
that card. Fixed: `DISPLAY`. One lead ran to two lines for the sake of four words. Fixed by cutting.

**Round 3: deslop-ui review mode** on all twenty shots.

- Field, glow behind the card: spotlight hero. Fixed: removed, along with the field's second light.
- Option rows, leading glyphs (grid, link, folder, branch): decorative icons. Fixed: removed; the
  check on the right carries the selection.
- First-thread card, a message bubble inside a well inside the card: nested containers. Fixed: the
  exchange sits directly on the card.
- Ledger, a breathing blue dot on the current line of every step: pulse on something that is not
  live. Fixed: a still chevron marks the current line; the breathing mark appears only while an
  install or a wait is running.
- Foot row key hints: kept, every one is bound.
- `⌘,` cap at the foot of the rail: kept, it is how setup is reached again.
- Project card, a field inside a selected option inside the card: three levels. Kept, with the
  reason that the middle one is a selection fill, not a container. Worth another look in O1.

**AI Slop Test.** Shown these and told "AI made it", would someone believe it instantly? The frame,
a centred rounded card with a big title, a grey sentence and a white button, is the most common
shape there is, so at a glance: possibly. What argues against it is the content: the machine's own
name in the title, a ledger of facts instead of a stepper, six words to compare, a real model list,
a real `pong`. The card frame is the part O1 should push on; the ledger and the words are the part
to keep.

**What still falls short.** In dark mode the card barely separates from the field: after the glow
was removed there is little light for the glass to show. It is honest and a little flat; light mode
is the better-looking of the two. The rail's lower left is empty. No motion was captured for these
screens. After round 3, thread-dark and project-light were inspected at full size; the other
eighteen were re-rendered from the same code and not re-inspected. The first-thread composer before sending, the connect path's link entry,
the Claude sign-in return, the key form, clone progress and the machine-joined confirmation are
specified above but not drawn.

## 9. Evidence O1 must produce

From DECISIONS.md, unchanged: `--snap` of every step and state in dark and light; Runtime tests for
every path including skip, back and resume; a `--realtime --script` run of the real app from a wiped
data dir through all steps to a streamed `pong`; the verifier judges the snapshots against
DESIGN.md's checklist, including the deslop review and the AI Slop Test.

Added by this design:

1. A test that no step title wraps at 1440, 1100 and 900pt wide, and at text scale 1.3.
2. A test that every string shown as a fact (machine name, version, path, model count and names)
   comes from the construct or the harness, by running the flow against a testkit fleet whose values
   differ from the prototype's.
3. A Runtime test that walks the whole flow with keys only.
4. Idle: on every step with nothing running, no frame is requested for 5 s.
5. A test that kills the app at each step, relaunches, and lands on the same card with no repeated
   question.

## 10. What ships

The first launch plays the 1.6 s sandstorm. A click or Return skips it. Reduce Motion opens
the role choice immediately. Neither path starts a daemon.

The Onboarding page in Paper pairs a diagram on the left with a form on the right.
The artwork pairs the Lorenz field and network paths with the shared blue Construct and green Maya illustrations.
Five blue particle icons show the same machines throughout setup and the tour. The laptop
and monitor carry a small Construct. On the remote role choice a liquid-metal strand links
the laptop to Iris, the example Construct. Rune plays 72 frames in 3.6 seconds while the diagram is visible.
Pairing, Fleet online and the tour use 60-frame loops with the same duration. The two sync
links in the morning brief share one texture. Reduce Motion shows the matching still. On a
narrow window the diagram gives way to the form.
Rune lays out the labels and controls.
Short windows scroll. Arrow keys change roles, Return takes the primary action, Escape goes
back and ⌘. skips an optional step. The final page lists what the construct confirmed.

**Steps and what each runs** (`native/crates/ftll-ui/src/onboarding`, `ftll_protocol::setup`):

| Step | Runs | Settles as |
| --- | --- | --- |
| Welcome | “Connect to my construct” opens the pairing page. “Set up this Mac” starts `ftll up` and waits for it | "Iris runs your construct" |
| Construct | reached by Back or Settings › Set up again: this Mac, or C5's connect dialog | "Iris runs your construct" |
| Agent | `setup.doctor` on the home satellite: the `opencode` binary and its version, its server answering, a default model, the data folder. A failed check's fix runs with `setup.fix` (`npm install --global @opencode/cli@2.4.6` then a restart, or a restart alone) | "OpenCode 2.4.6 is ready" |
| Accounts | OpenCode lists available sign-ins. Users can also add keys and endpoints, import accounts or continue with free models. | Connected accounts or “No account yet” |
| Your setup | `setup.import_scan` (a dry run of `ftll loadout import` on the construct's machine; secrets are named, never sent), then `setup.import_apply` with the items the user kept, into the loadout `imported`, assigned everywhere | "Brought 3 items from Iris" |
| Tools | `executor.status`, then for Executor: `executor.configure` (managed), `executor.install`, `config.assign executor global`, one request at a time | "Executor holds your tools" or "Tools stay per machine" |
| First project | a repo URL or `owner/name`, `RepoAdd` and the choice of a worktree or the checkout | "ftll is the first project" |
| Other machines | Enable LAN access, then request a one-use link with `device.pair` (satellite). Copy command or ⌘C copies the full `ftll join` line. The screen masks the link unless you show the QR code. FTLL asks `machine.list` once a second until a worker joins or the link expires. | "forge joined" or "Only Iris, for now" |
| Done | Open FTLL immediately or take the feature tour. Opening FTLL creates the first thread if a repo was chosen. | |

Where onboarding is (`setup.state`, `setup.save`) lives on the construct, in the `setup` subject:
the app asks once per connection and opens the saved step, settled lines filled in. A construct
with projects and no saved progress predates onboarding and reads as finished. Settings has "Set
up again". Live waits (the doctor, the scan, the copy, the install, a pairing link) step the
thinking strip or the progress track on the app's 12 fps pacer and draw nothing at rest.

**Roles first (O2, 2026-12-14).** The app no longer starts `ftll up` on launch. `ftll_client::app_launch`
reads this Mac's role (`role.json` in the app's folder; a Mac set up before roles reads as a client
when it paired with a construct, as the construct when `~/.ftll/commander` exists) and hands the
window no connection when there is none. Until a role is chosen nothing runs, no folder is made
(the window's own files wait too) and nothing is probed. The welcome's keys (`1`, `2`, `↑` `↓`, `↵`)
select a role. A client pairs on the next page. A local construct starts `ftll up`, says what the link last heard if it takes over 8 s, then asks
`setup.state` and opens the agent check (or the app, when that construct is already set up).

The pairing page lists nearby constructs over mDNS (COMMANDER.md §1.6). When browsing starts,
the client asks once for FTLL announcements on the local IPv4 network, at most once every three
seconds. For a first reply within 250 ms it records the time since the question, including the
responder’s scheduling delay. A later announcement has no estimate. This measures discovery.
The connected link supplies its own round-trip time after pairing.

Select a construct, then compare the six words on its Machines screen before approving the request.
The request lasts up to 15 minutes. Escape cancels it. To pair by link instead, use Machines › Pair › App
or run `ftll pair --role client` on the construct. A bare `ftll pair` creates a satellite link.
Once connected, a client can open FTLL or take the tour. Neither action reads or saves the remote setup.

A Mac running a local construct asks "Start FTLL at login?" before the Ready page.
The switch starts on. Continue with the switch on runs `ftll service install --role up --replace`.
The service takes over from the local `ftll up` process, and `role.json` records the choice.
Later or Continue with the switch off leaves the service alone. Hide minimizes the window while
installation runs. If installation fails, setup stays open so you can retry or choose Later.
A paired client skips this question.

Settings › This Mac shows the role, whether this Mac runs agents, and everything FTLL keeps on it:
its folders and their sizes, its keychain items (every item under the `dev.ftll` service), its
login services, the `ftll` command on `PATH`, and the port it listens on. "Remove FTLL from this
Mac" asks once, saying what the role means for it (a construct's projects and threads go with
it; a client's construct keeps everything). Then it stops and removes the services, stops the
running FTLL, takes back the command and the keychain items, deletes the folders, and offers
Quit. A failed step says which; running it again finishes the rest (`ftll_client::this_mac`).

This Mac's "Change role" says what moves before anything does. A construct becoming a client
stops its FTLL and login service and keeps its folder (its projects and threads, with the way to
Backups to move them first), then setup opens on Connect. A client becoming the construct forgets
its construct, whose projects and threads stay there, and setup starts this Mac's own as the
welcome would (`ftll_client::this_mac::stop_commander`, `Connector::go_local`).

The welcome has two roles, not three. A satellite is set up headless (`ftll join <link>`, then
`ftll service install`), and a Mac with the app that should also run threads is a client that turns
on "Also run threads on this Mac" later. Both are still owed: O2's later PRs build and test them.

**Differences from sections 1 to 9, and why.**

- After the agent check, choose a subscription, an API key or free models. The account
  editor also offers custom endpoints and import. The first endpoint names the default
  model once the construct confirms the choice. Opening FTLL creates the first thread in
  the chosen repository. Setup never sends a message on your behalf.
- "Connect to a construct you already run" is the Construct step's second option. Continue opens
  the Fleet UI's connect dialog (C5: paste the link, compare the six words); once the app links to
  that construct, onboarding gives way to the app on it, whose own setup is its own.
- A Mac without OpenCode (or with a version FTLL can't drive) still runs `ftll up`: the satellite
  boots with its backend deferred (`ftll_satellite::deferred`), agent calls fail saying OpenCode
  isn't running and why, and the agent check reports "OpenCode isn't installed". Its fix installs
  OpenCode and starts it in place, with the config, secrets and sessions it would have had at
  boot, without restarting `ftll up`.

The optional tour covers the construct, shared setup, direct connections and how Construct
routes ideas to each project’s swarm. A swarm acts as its project’s chief of staff. The tour also
shows builds, agent issues, live devices, 3D scenes, review, Autopilot for pull requests and dreams.
The Autopilot example leaves the user’s pull requests alone. The tour previews shared constructs
and ends with the morning brief.
Sharing is marked “Coming soon”. Its conversation is an example with no actions.
The current page stays in memory. Back from the first page returns to Ready, where Open FTLL
bypasses the tour. Opening FTLL at the end has the same effect. Users choose their own accounts.

**Evidence.** Runtime tests (`onboarding::tests`): every step by keys alone, resume at the saved
step, a failing agent check and its fix, a cancelled import whose late answer is dropped, the
Executor chain in order, the optional tour and title layout at 1440, 1100 and 900 pt. The design audits cover
every `ob-*` scene. `scripts/e2e-onboarding.sh` drives the desktop app in two fresh homes with
`--realtime --script`. The first Mac starts `ftll up`, repairs OpenCode, imports a setup and opens
the first thread in a local fixture repo. The second pairs as a viewer and tries the tour.
The script saves `local.png` and `paired.png` in the rehearsal folder and checks the saved roles.
Its test launcher allows only `ftll up`, so neither path can install a login service.

