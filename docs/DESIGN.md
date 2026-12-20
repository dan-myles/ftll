# FTLL design system

## Brand

Paper’s FTLL / Desktop file, page “00 Brand guide”, defines the night palette and
the artwork. Use `ftll_design::theme::brand` for new screens. The light palette uses
warm paper, dark ink and deeper versions of the same status colours. Both appearances
live in `theme/brand/palette.rs`. Keep the launch and app icons on their night ground.

### Colour and type

Use `brand::palette(th)`. The field names follow Paper’s CSS names in snake case.
Pair `primary`, `card` and `sidebar` with their matching foregrounds. Use `well` for
recessed content, `accent` for a selected row and `ring` for keyboard focus. Reserve
`signal` for a request that needs an answer and `live` for work in progress. Give
each state a shape or label. Set secondary text in `muted_foreground` and keep
`faint_foreground` for decoration or disabled controls. Use 2 pt corners for keys,
6 pt for cards and 12 pt for sheets.

Set titles in Geist 20/28, body text in 15/24 and captions in 12.5/18. Keep labels
and captions in sentence case without letter spacing. Use Geist Mono 13/20 for code
and paths, and Geist Pixel for display figures. Pass the styles through `Theme::text`
for system text scaling. Wrap long prose and keep the reading column within 704 pt.
Saved Studio documents continue to use the fonts named in their stylesheets.

### Marks and launch

Use `brand::wordmark` for the name and `brand::symbol` for the Lorenz attractor.
At 112 pt wide or smaller on a light surface, the wordmark starts in ink and drops
the offset shadow. Use `brand::construct` for the blue AI avatar and `brand::maya` for
the second construct in shared work. Each picks a drawing for the requested size.
The release app uses the Lorenz icon. Beta uses the blue Construct. Run
`scripts/app-icon.sh` on macOS with Pillow and NumPy to rebuild the wordmark, both
icon sets and the grain positions. The six colours
in the chrome ramp belong to the artwork. Keep product text and controls off the art.

Mount `brand::launch` across the window. Pass elapsed time divided by
`brand::LAUNCH_SECONDS` and stop the host clock at 1.6 seconds. The grains settle
into the attractor and the wordmark appears above it. Reduce Motion shows the final
frame immediately. Inspect the five stages in the gallery under `brand/wind`,
`brand/storm`, `brand/swirl`, `brand/coalesce` and `brand/launch`.

### Screen migration

The night frame takes its colours from the brand palette through `Theme`.
Use these checks as each screen moves to the shared parts.

| Surface | What to check in both appearances |
| --- | --- |
| Launch and onboarding | Check the handoff to role selection, the optional tour and the still frame with Reduce Motion. |
| Rail, title bar, sidebar and search | Check selection, focus, unread rows, long names and collapsed navigation. |
| Home and Inbox | Keep unanswered requests easy to find in empty and busy queues. |
| Machines and the fleet map | Check local and remote viewers, offline nodes and moving traffic. |
| Thread, approvals and composer | Check long replies, streaming, code, diffs and the narrow composer. |
| Side panels, files, terminal and builds | Check docking, keyboard focus and the program’s own terminal colours. |
| Swarms, Board, Construct and Studio | Check dense lists, empty states and existing documents. |
| Settings, menus, sheets and dialogs | Check disabled actions, error copy, reduced transparency and large text. |

Compare each change with dark and light snapshots, and measure frame times and idle wakes
on the affected screens. The layout and motion audits aren't run in the prototype phase. Retire the old roles
when the last screen has moved.

## Window frame

Code and Construct fill the window. Both keep the traffic lights in a small
pill at the upper left and the frosted mode rail halfway down the left edge.
Construct puts its canvas behind both controls. Code reserves 84 pt for the
rail over a dithered backdrop. Its 50 pt toolbar shares the traffic lights’ row.

The Code sidebar takes 252 pt. When the full reading width of 752 pt no longer
fits beside it, the list collapses and the branch moves below the composer.
The sidebar toggle can bring the list back. Widening the window restores the
previous sidebar preference.

### Controls and motion

The right panel opens at 540 pt for Files, Changes and Pull request. It narrows
to 360 pt before floating over a scrim. The conversation keeps at least 480 pt,
or 430 pt when opened alongside a diff. The terminal docks below the composer
and keeps the conversation at full width. Its height is 302 pt or 40% of the
window, whichever is smaller. Hiding it leaves the shells running.

Docking moves (A1): the panel slides in from the trailing edge on `GLIDE` and back out (under
Reduce Motion it fades). The conversation takes its new width at once, in the one commit where
the panel docks or undocks, a deliberate cut (`instant_changes`, `MotionIntent::STEP | CUT`),
and the composer is handed its new width in that commit so its toolbar folds in the same frame.
Reflowing the column a frame at a time was tried: every paragraph that wraps a line further drops
the text under it a line in one frame, a cascade of pops down the transcript, so it was cut (the
Rune ask is in RUNE-UPSTREAM).

Join panels and tables on square 1 pt rules. A switch is a hardware slide: a square track (2 pt corner) and a square knob; off, a recess with a firm edge. Use square hairline keys for secondary
actions, 2 pt corners on fields, and one filled primary action. The rail highlight moves
behind the selected key. The focus ring stays outside the key. Use the short hand and
press curves for pointer feedback. Only the top transient layer can sample the background.
Reduce Transparency makes it opaque.

The activity sweep steps at 12 Hz. Reduce Motion holds the crest in the middle.
Each matrix number uses one Rune canvas with a numeric accessibility label. A change
steps directly to the new pattern. Neither a count nor a history meter runs a clock.

After changing tokens, regenerate the two stylesheets the construct uses for agent visuals from
`theme::visual::css_tokens` (see [VISUALS.md](VISUALS.md)). Check the app with `--snap` in both
appearances.

## 8. Performance

At 120 Hz each frame has 8.33 ms. While a reply streams, keep CPU p99 under 2 ms
and GPU p99 under 4 ms. A settled page draws zero frames. Keyboard focus, scrolling,
content changes and one-shot transitions can wake it.

The sidebar worker decodes each photograph, prepares the print and solves the tint for
legible text. It can read a prepared print from the disk cache. Keep the texture through
scrolls and animate only the reveal mask. The compositor stops requesting frames when
the reveal ends. Live status marks step at 12 Hz while visible. Reduce Motion skips the
reveal and holds the active marks still.

In paired release runs over 1,000 threads, moving photo preparation off the UI thread
cut median first paint from 42.66 to 18.52 ms in dark mode and 34.56 to 9.25 ms in
light mode. Dark mode ran first in each process. A separate palette check over 50,000
threads and 5,000 turns compared retained and freshly blurred frames at 800, 960,
1,180 and 1,440 pt, at 2× in both themes. All eight pairs matched byte for byte.
First open took at most 6.46 ms CPU and 7.51 ms including the offscreen GPU wait.

A 120 Hz scroll test used the same 5,000 turns at 1,440 × 900 pt and 2×. The
two frosted controls took total frame p99 from 1.66 to 1.94 ms in dark mode
and 1.69 to 1.96 ms in light mode. These are medians of four runs per theme
with the controls over text, including the GPU wait. None of the 24 trials
drew a frame at rest. These headless measurements exclude display presentation.

The sidebar (sidebar-virtual, U1's 690 ms overlay frame): the list is a Rune `virtual_rows`
column over `sidebar::list::Index`, one row per heading, swarm, project header and thread, each
with its key and a height known without layout. The index is built once per change to what the
list holds (the shell's seq, folds, grouping, view), never per frame, selection or overlay; rows
are built only near the view and memoised; the panel's memo key leaves out the overlays.
Release, headless, the whole window, median of 21 frames:

| Threads | Frame | Before (2026-12-10) | After |
| --- | --- | --- | --- |
| 10,000 | Settings opening or closing | 390 ms | 0.82 ms |
| 10,000 | Scroll step | 62 ms | 0.24 ms |
| 50,000 | Settings opening or closing | 2,153 ms | 0.81 ms |
| 50,000 | Scroll step | 373 ms | 0.25 ms |

### 8.1 Runtime budgets and the benchmark suite (Q2)

The app runs against budgets, and a release test asserts each one, so a regression fails the
gate. `native/crates/ftll-ui/tests/it/perf.rs` drives the real `State` and view in a headless runtime
over fixed, seeded data. Its report prints one JSON line per metric, with the machine's load
average, so runs compare:

```sh
cargo test --release -p ftll-ui --test it perf::report -- --ignored --nocapture   # every metric
cargo test --release -p ftll-ui --test it perf::                                  # the budgets
```

Compare runs only within the same load band, or run before and after back to back.

Why, measured (A1, 2026-12-11): the motion budgets read about twice as high in a low-lane run at
load 26 as at load 21 (`sidebar` 1.08 to 1.90 ms, `move` 0.50 to 1.08). Run back to back in one
gate slot, alternating three times at load 17 to 19, `58f26f7c` and main read alike (`sidebar`
0.88 to 1.12 ms against 0.88 to 0.93, `move` 0.48 to 0.56 against 0.44 to 0.63): load, not a
regression. The same A/B judged a change too: memoising the batch view's rows left its p99 where
it was (1.65 to 1.74 ms either way), so it wasn't shipped. A beat's cost there is layout, not
the view function (0.16 ms of it).

| Metric | Budget |
| --- | --- |
| Frame CPU while streaming or scrolling | p99 under 2 ms (§7.1); never over one 120 Hz frame (8.33 ms) |
| Input to paint (a key, a click, a live item arriving) | under one frame |
| Thread switch, click to transcript painted | under 50 ms |
| Launch to an interactive window | under 500 ms |

Rule: nothing per frame, per delta or per item may cost the whole transcript or the whole
thread list. The transcript's timeline rebuilds from the turn a change reached
(`thread::timeline`, a full build from scratch checks every partial one in debug builds). A
shell event that leaves its thread where the sidebar has it keeps the list's index, and only the
thread's row redraws. An older event can move a row in either direction within its section.
A thread in a closed fold only shifts places when it rises to the top. A seeded simulation
checks these moves against a fresh sort. During a reconnect the badge counts once per poll.
After 32 moves without a read, the next read rebuilds once for the burst. The release guard
`perf::backdated_replay` allows 100 ms for 3,000 events and the next paint at 50,000 threads.
Run the sidebar budgets with `cargo test --release -p ftll-ui --lib sidebar::` and the palette
budgets with `cargo test --release -p ftll-ui --test it palette::`.

The current baseline, Q2's quiet-load run on main b59792c (release, headless, Apple silicon):

| Metric | Size | Now |
| --- | --- | --- |
| Launch to an interactive window | 50,000 threads | 20.7 ms |
| Thread switch, click to transcript painted | 5,000 turns | 10.8 ms |
| Palette open | 50,000 threads | 1.7 ms |
| Palette keystroke | 50,000 threads | p50 1.0 ms, p99 2.5 ms |

The history of each fix, measured under load when it landed:

Release, headless, 1440×900@2x, Apple M5 Max shared with other builds (load average 16 to 21):

| Metric | Size | Before (2026-12-10) | After |
| --- | --- | --- | --- |
| A tool call arriving, then finishing, to painted | 5,000 turns (35,000 items) | p50 344 ms, p99 536 ms | p50 0.67 to 1.6 ms, p99 1.5 to 3.6 ms |
| Thread opened: snapshot arriving to painted | 5,000 turns | 262 ms | 15 to 16 ms |
| Launch to first frame / interactive | 50,000 threads | 55 ms | 58 to 66 ms (unchanged) |
| Keystroke in the composer | 5,000 turns | p99 1.3 ms | same |
| Scroll frame | 5,000 turns | p99 1.5 ms | same |
| Palette open / keystroke | 50,000 threads | 12.5 / 4.3 ms | same |
| Palette open after a shell change, key to painted | 50,000 threads | 10.5 to 17 ms (2026-12-10) | 5.2 to 7.4 ms |
| Palette open over a 5,000-turn thread after a shell change, key to painted | 50,000 threads | not measured | 6.3 to 9.3 ms (about 3 ms ours; the rest Rune mounting the overlay and stepping its motion) |
| Scroll frame, every turn open, a picture and a visual every fifth turn | 5,000 turns | not measured | p50 0.8 to 1.0 ms, p99 1.2 to 2.0 ms quiet (budget p99 under one frame; mostly Rune's layout and paint) |
| A swarm's Artifacts page rebuilt (a hover, a key in a comment) | 1,000 artifacts (the most a swarm keeps) | p99 0.7 to 1.2 ms, every row built (2026-12-11) | p99 0.22 to 0.28 ms, the index virtual (budget under 1 ms) |
| The top thread's status changes, to painted | 10,000 / 50,000 threads | 97 ms / 4,103 ms (2026-12-10) | 1.3 to 2.3 / 2.5 to 3.9 ms |
| An idle thread starts a run and moves to the top of its project | 10,000 / 50,000 threads | 97 ms / 4,103 ms; 19 ms at 50k (2026-12-11) | 2.0 to 3.6 / 6.9 to 10 ms (half of it Rune re-keying every virtual row; budget at 50k: one 60 Hz frame) |
| A waiting thread starts a run and leaves the Inbox | 10,000 / 50,000 threads | 97 ms / 4,103 ms; 15.5 to 21 ms at 50k, the list built again (main 5008761) | 3.3 to 5.4 / 8.3 to 13.4 ms, its row moved in the list (budget at 50k: one 60 Hz frame) |
| The top thread asks for an approval, then works again | 10,000 / 50,000 threads | 14 to 19 ms at 50k, the list built again (main 5008761) | 2.9 to 4.1 / 5.2 to 7.3 ms |
| A thread in the closed Settled fold changes, under a swarm's page | 50,000 threads, 4,500 of the swarm's settled | 9.2 to 9.5 ms, the list built again (2026-12-11) | 0.9 to 1.5 ms, the list kept |
| A long-lived swarm's Threads tab with Settled open, a frame | 4,500 settled threads | 4.0 to 5.7 ms, every row built (2026-12-11) | 0.14 to 0.21 ms, the rows virtual (budget p99 under 2 ms) |
| A1's motion after those events (rows rising, words cross-fading, counts rolling), each frame | 10,000 / 50,000 threads | (A1, 7a941a0) | p50 0.13 to 0.15 ms, p99 about 0.6 ms |

Pages added on 2026-12-15, each built 60 times and then left for 120 frames. A release test
asserts every one at a best p99 of three runs under 2 ms and no draws at rest. Run them by filter:
`cargo test --release -p ftll-ui --test it perf::the_new_settings` and
`perf::the_issues_screen`. The page probe opens each page with a real ⌘K, so it goes through
the same guard as a person and waits for a sheet to close first.

| Page or path | Measured (2026-12-15, release) |
| --- | --- |
| Settings: Worker tools, This Mac, Secrets, Updates | p99 under 2 ms, 0 draws at rest |
| Issues, the screen and a page of issues | p99 under 2 ms, 0 draws at rest |
| A swarm's batch view, a frame (quiet machine) | p99 0.69 ms |
| A live device mirror, a new picture of the same size | 0.16 to 0.31 ms, the picture repainted without building the view again |
| The 3D tab: a frame arriving / orbiting / one step | p50 0.64 / 0.18 / 0.30 ms; 0 draws at rest, and closing it drops the lane |

The daemons (`native/apps/cli/tests/it/perf.rs`): the real `ftll` binary and a scripted satellite as child
processes in throwaway data folders, the app's `ftll-client` linked to the construct, one JSON line
per metric. `cargo test --release -p ftll-cli --test it perf:: -- --nocapture`. Its asserts are
regression guards about ten times past what it measures. Release, load 13 to 44:

| Metric | Measured | Guard |
| --- | --- | --- |
| `ftll up` (no OpenCode), exec to listening / to its satellite online | 62 / 77 ms | under 500 ms |
| Send to first token, app linked to the construct | p50 1.8 to 2.6 ms, max 3.7 to 6.2 ms | p50 under 50 ms |
| A thread of 2,000 tool calls opened by another app, through the construct's mirror | 3.9 ms (load 30) | under 50 ms, the thread switch's budget |
| 20,000 streamed deltas, send to the app seeing the run end | 27 to 37 ms (joined into 84 log events) | |
| 2,000 tool calls (4,005 log events), send to the app seeing the run end | 106 ms, about 38,000 events/s | over 5,000 events/s |
| The construct's mirror catching up on those 4,005 events after a restart | 172 ms | under 3 s |
| Memory at rest: `ftll up` / construct / satellite | 40 / 36 / 20 MiB | |
| Memory under that load: construct / satellite | 46 / 41 MiB | under 200 MiB each |

The construct's Board (`native/crates/ftll-commander/tests/it/perf.rs`): every page the Board tab asks
for, read as each change reads it again for every watcher, over 10,000 tasks and 2,000 posts, best
of five. `cargo test --release -p ftll-commander --test it perf:: -- --nocapture`. Budget: every
page under 5 ms. A page picks its 50 tasks from index columns and reads only those whole, counts
labels from the labels' index (or from the few tasks a filter keeps, or, when a status holds most
tasks, by taking the other statuses' labels away), and finds waiting reviews by a partial index.

| Page, 10,000 tasks | Before (2026-12-11) | After |
| --- | --- | --- |
| Tasks by priority (the default) | 7.5 ms | 2.0 ms |
| Newest / updated | 6.5 / 6.3 ms | 1.3 to 1.6 ms |
| To do (8,000 of them) | 10 ms | 3.6 ms |
| One label / two labels | 17.5 / 17.4 ms | 1.7 / 1.4 to 1.9 ms |
| The last page | 11.5 ms | 3.5 to 3.9 ms |
| A task open | 8.2 ms | 1.9 to 2.3 ms |
| Posts | 1.0 ms | 0.5 ms |

## 17. Navigation and setup

The window has a 44 pt title bar. Its left side holds the traffic lights, sidebar toggle,
history and New thread. Over the conversation, the project comes before the title. Agent
state stays beside the tools at the far end. Tabs take the title's place with the sidebar
closed. The alternative frames in the scene catalogue remain available for comparison.

The rail holds keys for Construct, Code, Swarms, Machines and Issues, with Settings at
the foot. Inbox and its count of unanswered requests sit in the Code sidebar below New
thread, and Search is the sidebar's search button and ⌘⇧F; neither is on the rail. The rail stays in place when the list folds away. The title bar and rail
share a ground and meet at a square joint. The sidebar shows the connected construct beside the wordmark.

A new install starts with a solid panel. The optional Match theme setting prints Pillars of Creation in dark mode and Sounion at sunset in light mode.
Each 1 pt dot comes from a 4 × 4 Bayer pattern. Average a cell at a time, blur that small
image and mix it back into the print below the wordmark. Cache the texture by picture,
frost, theme and width. The list has one continuous tint, solved for the hardest dot.
Texture Quiet softens the picture. Off and Reduce Transparency use a solid panel without
changing the saved choice. Space, either photo, the Lookout strip and None are also in
Settings under Appearance.

Setup opens and closes with a phase portrait. On the first welcome it rotates nine
degrees as the mark resolves. Reduce Motion and the last step use the resting pose.
The facing page lists the build, agent and connected construct. Show a satellite
count only when the fleet is known.

Swarms come first in the list, followed by Threads grouped by project. A plain thread fits its
title and time on one 34 pt line. For a branch, pull request, remote machine or a state
that needs explaining, use a 50 pt row. Align times on the right and thread names on the
left. Project names and counts divide groups. Use Geist 14/19 for thread titles,
Geist 13/17 for groups and Geist Mono 12/17 for times and thread details.
Use Geist Mono for branches and counts. The active search hit, palette entry and filled thread selection share
one square outline. The last 24 pt fade into the footer as you scroll. Dragging uses the list's
cached row heights. A drop applies only while the section still has the same threads in
the same order.

Three rising bars mean the agent is running. A filled square marks an online machine.
The amber target asks for a decision. Use `signal` for words and `signal_mark` for the small
target. Pair `signal_fill` with `signal_foreground` on a filled answer or Inbox count.
A red cross means failure. Use heavier type for unread titles. Preserve the user's choice
of fill, outline or lift for the selected row.

Onboarding opens with a 48 pt heading, a short explanation and one action. The panel
narrows to the step list when the user starts. Sign completed steps with a check and the
result. Use a bold name and a moving highlight for the current step. Leave future steps
unmarked. A failed step keeps its cross. Activity bars belong to running agents. The list
and the welcome share a panel so its width can glide as the page changes.

Give each check a checkmark, cross or information icon. When the executable changes while
the supported server keeps answering, lead with the running version. Explain which version
a restart would try and how to prepare for it. A failed start still offers the install fix.

## 18. Workspaces

### Home and Inbox

Before the first project list arrives, show the server icon and the construct’s name.
After five seconds show the connection method and public address. Offer Try again and,
where pairing is available, Connect to another construct. Automatic reconnects keep the same deadline.
Only a confirmed empty list offers the folder picker. Keep a cached thread readable if
the link drops later. If the first project has no threads yet, name the project that
⌘N will use and offer New thread. Leave the activity counts for the first turn.

Home keeps the Construct avatar, the current workload and New thread in one header.
Show the first five requests in Inbox order with a Review button for each. Until the
queue arrives, link directly to waiting threads and swarms. Home, the dock and Inbox
share the waiting count. Keep failures apart from decisions. Show at most five threads
per group, with 66 pt for updates and 49 pt for recent threads in an 836 pt column.
Under each running title, show the activity from the thread list or the project name
until it arrives. Align the machine and elapsed time at the right.

New thread centers the composer in a 770 pt column. Name the project and branch above it.
Below it, list the last three visible threads in that project. Hide the list once a draft starts.

Machines uses numbered headings with a continuous band of meters.
A machine's tile reads in layers. Under the meter, its roles run as one recessed strip of
channels, like a mixer's: Threads, Builds, Devices, 3D and Drain, always all five, so tiles in a
row line up. Each channel has its name, a lamp (filled when on, live while busy, open when off,
the dotted mark when this machine can't have it) and a figure (1/4, on, off, n/a); its whole
state is its label and tooltip. An admin presses a channel to switch its role; one the machine
can't have takes no press and says why. Below, one status line (the route), then only what needs
a person: a backend in trouble, a pending or failed loadout, an update, a problem, a tool to set
up. A quiet Details holds the rest: the agent's version, a loadout in sync, what this kind of
machine can't do, and its labels.

A pairing phrase is a readout: six numbered cells, two rows of three, in a recessed strip
(`parts::phrase`) that keeps its cells' width. The Machines row and the approve sheet use the
same part, so the words sit in the same cells on both screens. Transfer sizes are figures.
Keep the current run count beside the last hour of activity.

Inbox pairs a list of requests with one reading column. Head the decision with its place
in the queue as a small matrix number (`instrument::INDEX`) and "of N", then who asked,
where and when in the caption face, all on one rule. Bracket the active question in amber.
Keep the command, edit, or choices visible above the answer controls. The question keeps
the transcript's reading size; its quiet header is a caption. The brief after a pause is a
list with numbered headings, counts and a rule between items.

### Swarms and Board

Name the swarm and its state in the window bar. Start the overview with Goal,
the goal in bold, then the number of agents and how many need a decision. Give the
overview 23% of the window by default, between 280 and 340 pt. The user can adjust it.
Use two lines for agents and wakes, with the result or machine on the second line.
Show the agent’s reply in the same column used by threads. An empty swarm offers one
Start swarm action and no Wake or Stop.

Anything that waits on you (an approval, a question, a review grant, a swarm stopped until
you resume it) uses the one bracketed card, `approvals::waiting_request`; nothing else is
tinted amber. A pull request reads as its number and repository, and opens on press.
Board filters are hairline keys with their counts as figures; one that is on stays down.
Task and post meta, artifact meta and comment bylines are captions; linked task titles stay
in the sans. Board keeps the task and post switch next to the sort order. Wrap the compact filters
and counts before the list. Keep state and time at the right of each row.
Empty Board and Artifacts tabs share a heading, one line and Open the chat.
Keep the tab name in the tab strip.

### Pull requests and issues

Give the list its own search field and filters. Use the detail pane for a wrapping title,
number, state and actions. Pull requests show the counts and ratio of added and removed
lines in the same order as a turn's file changes.

### Unavailable content

Every empty, error and recovery state keeps one form. A fault is a card: its mark (a cross,
or a clock for a limit), a short heading, a next step and Show details. Empty is a heading,
one sentence and one action, never a picture. A page's fact leads even when it is empty, so
Machines with only this Mac reads "No other machines yet" above its tile. No state is amber
unless the user must answer.

Keep the transcript visible during a disconnect. Use the neutral offline ring
when the construct or a machine goes away. Offer Try again for the connection
while reconnecting. A refused message shows a short preview, Queue message and
Cancel. The construct can keep it for up to 24 hours. Confirm the queue only after
the construct accepts it. During reconnect, the app holds commands in
memory. The composer says when the message will go and reminds the writer to
keep FTLL open. Show the connection error only on request.

A failed read belongs in the space where its result would appear. Use a pixel X,
a short heading, the reason on a separate line and one label-width Try again
button. Leave the field or filter in place. On retry, show loading until a
reply arrives. A thread the construct says is gone leaves the sidebar immediately.
Keep its explanation and Back to threads in the open pane. A missing project folder
can be archived without deleting its threads. Keep that action away from private
worktrees and projects with other checkouts. A failed visual offers Show source
and keeps the complete source available to copy.

Wait for the first Accounts response before offering to add the first account.
An empty diff keeps the scope and Refresh. Hide zero counts, split controls and Find.

### Search

A nonempty search field has a clear button at the end. Clearing keeps the field
focused, drops old results and restores the previous settings page or the palette's
initial rows. Keep Escape available to close the palette. Show “Searching…” while
the construct is still checking messages and no local matches are available.
When the construct confirms there are no results, offer New thread with the
query as an unsent draft. Keep a failed search distinct from an empty one.
Clear keeps a selected issue or pull request filter, stops any active file search
and removes find highlights. A file or branch picker can open only results that
belong to the current query.

### Machines and Settings

Settings choose a place (everywhere, a machine, a project) with hairline keys; the one shown
stays down. A page's first rows sit under a rule without a heading when the title already
names them. Steppers read their value as a figure, singular for one ("1 build").

Machines opens on Map. The construct sits in the middle, with satellites and paired apps around it.
Settings, the map and the machine cards share the five satin device images from onboarding.
Viewers and MacBooks use the laptop. Other Macs use the Studio, Boat rentals use the VM,
and other machines use the server for build or device hosts and the terminal for workers.
The route changes the link while the device keeps its image. In Settings, selecting a machine
opens its inspector on the map.
One static dither field fills the map below the tabs. Node captions sit directly on the field.
Pairing, the tour and the fleet map share a medium Geist 13/18 name, a 1 pt gap and
an optional regular Geist 12/16 detail. The construct role uses mint. Rate readouts
and inspector cards keep their own backgrounds.
Routes stop at the edge of the Construct. A quiet link shows a dot in place of its rate.
Hover either for the route and round trip, or press it for lane rates. Arrow keys move
between nodes and Return opens a card. Drag to pan, pinch or use the wheel to zoom, and double-click
to fit. The filters follow the transport channels. Turns includes control messages and loadout
pushes. Files includes build artifacts and updates. Logs, Terminals, Devices and 3D each have their
own lanes. Under Reduce Motion, figures and steady line weights carry the rates. The Machines
list uses the same link samples for round trips. The animation stops when you leave the map.
The move sheet also uses these samples for destination routes. The app drops the subscription
when none of these views are visible or the window is hidden. Opening a card fits the ring beside
it. Close gives the ring the full stage again. The route and round trip wrap in the link card.
A dot marks each idle direction, including kinds absent from the latest sample.

When a machine joins or leaves, the other nodes glide straight to their new places on
`GLIDE`. Each curve, rate and card follows the same position. A second change starts from the
position on screen. Busier lanes carry more dots and move them faster. A new sample changes
their speed without resetting their position. The pulse stays faster than the dots. Only the
traffic canvas repaints between samples once the map settles. See `motion-fleet-map`.

Show “Loading machines” until the construct sends its list. When only the home
machine has registered, show its card before “No other machines yet”. If no machine
has registered, show how to add the first worker. Give administrators
Pair a machine first. Other users can connect to another construct when the app allows it.

Each machine gets one column in a grid of up to two. A short last row keeps the same
widths as the first. Show route and running count below the channel strip. Keep
faults visible and put healthy services and the load meter in Details.
Each load sample covers part of the last hour. Height shows peak runs relative to the
busiest sample or four runs, whichever is larger. Use twelve segments per sample. Without samples the display stays unlit. Show a run count only when the machine reports its load.

Settings groups destinations in a second column with search at the top. Use a rule below
each section name and lighter rules between settings. Keep the explanation beside the
control when it fits. Let the control wrap below the explanation when space runs out.

### Sheets and dialogs

Use `glass::sheet` over a scrim for a modal sheet. Keep fields opaque. A sheet ends in one action row,
`parts::sheet_actions`: a rule, then Cancel (with esc) and the filled action at the right. The palette,
menus, pickers and sheets share a 12 pt blur, a 90% tint, a fine top highlight and a soft shadow.
Mount floating pickers in the window overlay list so they sample the whole page.
Only one of these panels can blur at a time, including during dismissal. While it
is open, the controls over the transcript use solid fills. Reduce Transparency
makes every panel and control solid.

Rune downsamples the area under the panel. Keep a single GPU copy of the filtered
rectangle, up to four megapixels. Reuse it when the controls above it change. Refresh
it when the print, text, marks, clip or geometry underneath change. Live images and
untracked effects inside the sampled area use Rune's own blur each time. Ignore a
layer only when its final clip misses the whole area, including the blur's reach.
Enable Rune's image marks before the first frame in compositor benchmarks, as the
desktop host does. At narrow widths the palette can overlap the sidebar. Wait for
that exact print’s reveal to finish before retaining the blur. Changing the print
or appearance starts a new reveal. Dismissal releases the copy.

Put the action in the title, with a brief consequence or destination below.
Keep the final actions together below a rule
using `parts::sheet_actions`. Leave Cancel on the left of the commit action. For a
destructive confirmation, spell out the verb and keep Escape bound to Cancel.
Menus and pickers use the smaller card radius.

## 19. Turns and the composer

An empty thread names the project and its assigned machine when known. Ask for the
first task and leave the composer as the place to start.

A new exchange starts 40 pt below the previous turn. Right-align the user's words on
a tinted surface with one tight corner. Keep the words selectable and wrap long lines.
Show Edit from here on hover. Leave 20 pt before the reply and 16 pt between its parts.
Adjacent tool calls share an edge. The space belongs to the lower row so a growing row
above the viewport leaves the reader's position alone.

At the end of a streaming reply, pair the pixel bars with the current action and the
live sweep. A completed turn has a stepped check beside its elapsed time and disclosure.
Use a clock at a usage limit, a dotted ring for an interruption and a cross for a failure.
File changes share one list. Lead with the basename and
give the folder less emphasis. Show exact signed counts beside eight cells showing their
proportions. Keep at least one cell for each kind of change present.

When the last turn fails, keep any partial reply. Give the last error a short heading,
a next step and a disclosure for the original message. Offer Accounts for refused keys.
OpenCode restarts automatically after a crash. Focus the draft so the user can decide
what to continue. A limit reset and a scheduled resume are different promises. Only say
“Resumes at” when the machine has scheduled this turn. Use a clock and neutral ink for a usage pause. Put Resume at and Cancel resume in
the card. The meter reports status and carries the action only without a card.

When reading older replies, let the transcript show through Jump to latest and
the top 56 pt of the composer. Rune samples just the area under each control
and its filter margin from the GPU scroll output. Use a 5 pt Gaussian sigma,
a fine top highlight and a raised tint at 42% in dark mode or 46% in light.
Use secondary ink for the placeholder. Keep the toolbar and the rest of a
multiline draft solid. The extra scroll padding matches the overlap so the
last reply still clears the field.

Use solid fills at the latest reply, near images and agent visuals, and under
Reduce Transparency. When attachments, queued messages, limits or machine
status appear above the field, give the whole composer a solid backing.

The message field and its controls share a single outline: the control strip draws the
sides and foot itself, so its recessed fill never breaks the frame. Model, effort and access
are square hairline keys; a key whose menu is open stays down (select fill, firmer edge).
Context use reads as eight cells beside its figure, the same cells as a diff's ratio; the
cells step aside before any key gives up a letter, and the figure stays. Durations, counts
and diff totals use `text::figure`, which never truncates; state words use `text::caption`. Group attachments and dictation
before the model, effort, host and access controls. Send becomes Queue or Steer during a
run. A separate Stop control remains available then. On narrow panels the toolbar wraps.

Show a still thumbnail in place of the Image label on a pending attachment.
Use the same corner radius as a sent picture. Keep the filename, size and
remove control visible. If decoding fails, leave the Image label in place.
Decode from the paste or the device worker’s existing read. Keep one handle
with the draft so a refused send restores the same preview. A sent image
keeps its place while it loads. Show its name with a quiet clock and
“Loading…” until the picture arrives. If the read or decode fails, give the
reason in the tile without opening a page-wide banner.

## 20. The motion language (A1)

The user, 2026-12-11: "really focus on beautiful animations for these things like dreaming etc and
everything in the app, and constantly hillclimb performance, has to be snappy". Earlier:
"floating, everything animated subtly, always high fps". Motion in FTLL is one designed system:
every state change the user sees moves with intent, and nothing moves to decorate.

### 20.1 Five intents

Under the Industrial instrument (R2, #353) motion is mechanical: short, critically damped,
precise. Nothing overshoots (every spring has zero bounce), arrivals rise a few points at most,
and floats seat rather than drift down. The instrument settles; it never bounces.

A view says what kind of change it makes and never picks a duration. Helpers live in
`ftll_design::theme::motion`.

| Intent | Spring | What moves | Helper | Where |
| --- | --- | --- | --- | --- |
| **Enter** | `ENTER` 0.22 s; cards `SETTLE`; floats `FLOAT_IN` 0.24 s | opacity, and a short rise: 4 pt for a row (`ROW_RISE`), 8 for a card (`RISE`), 8 into the dock; a float seats from 0.985 scale and 4 pt | `enter`, `appear`, `arrive`, `rise`, `float_in` | sidebar and Inbox rows, Board tasks and posts, swarm agents, the stop button, a dream's files |
| **Exit** | `EXIT` 0.14 s | opacity only, where it stood, quicker than any entrance | built into the above, `swap`, `screen` | a settled row, an answered approval |
| **Move** | `SNAP` 0.20 s in a list or control; `GLIDE` 0.34 s for panes | place, springing from where it was drawn | `moves`, matched shapes | rows reordering, corner ticks, the selected tab's pill (`GLIDE` keeps its first step short across several tabs) |
| **Emphasise** | `PRESS` 0.18 s | a press releasing (to 0.98 scale and back), a count rolling | `press`, `count` | buttons, section counts, a dream's and a batch's tally |
| **Settle** | `SETTLE` 0.28 s | a shape resolving into its rest form | `settle`, `swap` | a dream ending, a batch into its summary |

Five patterns cover most of the app.

- **Swap** (`motion::swap(key, form, child)`): one thing changing form in place. The old form
  fades out where it was on `EXIT` while the new one fades in on `ENTER`. Use this for controls
  such as Send becoming Queue or Steer.
- **Words** (`motion::words`) clears the old label before its replacement settles 2 pt (`WORDS_RISE`) at full
  contrast. Under Reduce Motion the new words appear in place. Landing whole is a deliberate cut and step: words that land as their sheet re-centres around
  content arriving with them (a join's six words) ride the sheet, and that ride is the sheet's.
- **Screen** (`motion::screen`): one region replacing another wholesale (Settings, a swarm, the
  Inbox, a thread; a project swarm's tabs; each Settings page). The
  new one fades in on `ENTER` and the old one goes at once, so two pages of text never show
  through each other.
- **Unfold** (`motion::unfold`): a card that opens in the flow and pushes the page down (the Pull
  requests merge and close cards). It wipes open from its top edge as the content below makes
  room, so it never draws over what hasn't moved yet, and wipes shut as its slot closes.
- **Replace** (`motion::replace`): the next of a kind in the same place (the Inbox's next decision
  after the one you answered). It lands at once, children too: a fade would blink what both share
  (a button where a button was), a cross-fade would show two cards through each other.

### 20.2 Four rules

1. **Interruptible.** A new target mid-flight springs on from the value drawn now. Rune's springs
   retarget; nothing here uses timed tweens that would restart.
2. **Reduce Motion.** Entrances become a short crossfade or nothing, travel lands at once, matched
   shapes fade instead of flying, counts change in place, live dither holds one pose.
   Status labels stay readable in both modes. `motion::tests` plays every beat in both modes.
3. **Input is never delayed.** The action happens now and the motion follows. Even on Welcome,
   Get started appears with the page while the wordmark finishes its reveal.
4. **Zero frames at rest.** Live dither steps at 12 fps only while visible work runs.
   The activity timer stops when the window is hidden, the reader scrolls past the mark,
   another page covers the thread or Reduce Motion is on. While a run waits for an approval
   or an answer, Stop remains available and the sweep rests until work resumes.
   Each live effect Rune draws should tick on the window clock, and still scenes should draw
   nothing and schedule no wake; no audit or test checks either in the prototype phase.

### 20.3 Beats: when the machine changes something

Rune gives motion a cause: a commit no input caused (data a construct sent) lands at once. That
is right for a reconnect's catch-up or a snapshot, but it froze every change the user should see
happen. `ftll_ui::motion::beat` names those, one update at a time, and the connection asks for
motion for them (`Tx::animated`):

- thread created, imported or launched, deleted, placed (settled, snoozed, pinned), reordered,
  changing status or unread, named (the agent's title, a rename from another device); a project
  added, renamed or pinned, or trusted; a run starting or finishing; an item arriving or changing in a
  transcript; a thread's queue changing or failing, and its messages' delivery while their
  machine is away; a PR linked, unlinked or changing state, an issue linked, Resumes at set, a
  worktree parked; what a thread is set to (its agent, model and mode) and its permissions;
- a whole-value stream replacing one the app already showed: the Inbox's queue, a Board page or its
  selected task, the swarms, the fleet, the automations, a thread's git status (an agent writing
  a file, a commit: the bar's ↑ and the git action's label);
- the answer to an act the user waits on (`motion::ui_beat`): git actions (a commit message
  written, a commit or push done, a link, a pull request found, a thread made), scripts (a run,
  a clone started, a restore), a named swarm or a batch made, a sheet's save (an account, a tool,
  an automation), the app's update, onboarding's steps (the doctor's check, a fix, a scan, an
  install, a machine joining), the Machines screen's acts (pairing, a device approved or
  revoked, a rename, an SSH add, an update), a setting saved, a sign-in started, a drive file
  saved, an approval answered, the swarm's memory changed or saved, a dream started, reverted or
  configured, a fresh session started; and a read again over one shown (a clone's progress, the
  accounts after a sign-in), New project and Publish, Pull requests and Issues acts and the
  page and list read again after them. Each module says which of its requests those are
  (`waits_on`). First values usually land at once. In Accounts, Pull requests, Issues and
  Artifacts, the answer replaces a visible loading message and fades in.

Streamed text has its own word reveal. Usage, settings and snapshots land at once.
Scenes play beats from a scripted `motion::Feed` (`motion-sidebar`,
`motion-inbox`, `motion-thread`, `motion-approval`, `motion-approval-arrive`, `motion-pulls`, `motion-publish`, `motion-working`, `motion-groups`), through the
same path; a
`Step::Answer` replies to the request the app is waiting on, as its machine would.

### 20.4 Dreaming and batches (for H8 and H10)

Both were drawn first as parts with fake timelines, so they arrived designed; H8 and H10 replaced
the fake runs with their state and keep calling the parts (scenes `motion-dream`, `dream-settled`,
`motion-batch`, `batch-settled`).

**A dream** (`parts::dream`), at the top of a swarm's Memory tab while it consolidates:

- A 56 pt band of Bayer landscape (`Mode::Drift`) drifting one whole pixel every two live steps
  (6 pixels a second): weather passing over the memory. The landscape and its Bayer cells travel
  together so the field holds steady at its edges. The clock stops as the band scrolls out of
  view or Texture turns off. When the dream ends the field holds its last position. Under Reduce
  Motion it stays still. The GPU draws the field at the same 12 fps as the thinking strip.
- Head: the running mark, "Dreaming" and the plan bar after it (one pixel square per file,
  left-anchored, so a new square appears at its end and nothing moves), and a rolling counter on
  the heading's baseline in tabular figures, its room reserved for its widest form. While the
  dream runs the counter names the step ("step 3"): how many files it touches isn't known yet,
  so it never shows a total that grows. Once it ends it says "5 of 5". One sentence of what it
  does.
- The card is a fixed instrument (Industrial): it reserves three lines (`WINDOW`) from its first
  frame and never changes height, so the page under it never moves while the dream runs. The
  window is a ticker: the file the dream reaches rises in 4 pt at the foot on `ENTER`, and the
  lines above step up one place at once (`MotionIntent::STEP`) as the oldest steps out. Nothing
  slides, so no line fades under another and no new words land on a moving line. The plan bar
  and the count say how many files in all.
- The journal label uses the UI face; file paths are mono. When a revision lands the mark becomes
  a check. Its result replaces "rewriting" at full contrast and settles 2 pt into place on
  `ENTER` (`motion::words`).
- The heading and summary use the same rise when the run ends. The old text clears on the
  first frame, so only one line of words is visible in each slot. Reduce Motion changes
  the text in place.
- As built (H8): the card is the real run (`hub::dreams::card`), fed by the swarm's hub stream; a
  file being read shows "rewriting" until its revision lands. The plan bar has a pixel per step
  reached, never one for a file not reached yet: how many a dream touches isn't known until it
  ends, so its count never claims a total (deslop review). The card stays for the visit that
  first shows the dream ended, then leaves. Partial and failed dreams settle the same way, their sentence saying why.

**A batch** (`parts::batch`), in the swarm's overview while one ask fans out to many agents:

- Head: the running mark and the batch's title.
- One pixel mark per agent, in order. A mark swaps the moment its agent's state changes (marks
  never fade: the silhouette is the news), so the grid fills in like a board.
- The card and the open batch reserve the width of the total in tabular digits.
  Digits roll in place. When the count gains a digit, `motion::tally` replaces the
  whole number so 9 goes straight to 10 without flashing 19.
- Each new result rolls in from the top as earlier results slide down on `SNAP`. Rows
  falling out of the last three clear first, even when several agents finish together.
  Reduce Motion replaces each result in place.
- When the batch finishes, the count clears before the summary fades in. The card keeps its
  size and the last three results stay visible. The summary gives the totals and elapsed
  time, such as "12 agents · 11 done · 1 failed · 4m 12s". An X marks each failure in the
  grid. The card's own mark means that the batch finished.
- As built (H10): the card is the real batch (`captains::swarm::card`), fed by the swarm's hub
  stream, in a Batches section of the swarm's overview (its running batches and its latest settled
  one, then Start a batch); pressing it opens the batch view in the page's right column. A queued
  agent is the idle pixel; a canceled one lands as the dotted ring (`Status::Offline`), counted in
  the summary's words ("2 canceled"), never as a failure's X. The scenes play real batches through
  the hub stream; the prototype is gone.

### 20.5 Audit, screen by screen

| Screen | What moves now | How |
| --- | --- | --- |
| Sidebar rows | At the top of Threads and Inbox, new rows open as old rows close on the same spring. Farther down, the visible row stays anchored. A new title clears the old one and rises 4 pt. On a detailed row, only the changed status fades in. The clock and project stay put. A thread moving within its section carries the same backing as a move to Working. The clock clears before the running mark appears. Counts roll. | `sidebar::list::row` (enter), `threads::row_for` (words), `motion::count` |
| Inbox | The count rolls as decisions arrive and leave. Consecutive requests share a frame. Its brackets and buttons follow the bottom edge while the question opens above them. The new controls take input at once. | `motion-inbox`, `approvals::card::frame`, `queue::view::decision` |
| Transcript | Tool calls and replies open a row beneath the last message. That message keeps its place in the tree as the live strip moves on. Writing and Working share the width of the longer word. The pixel bars stay still and the sweep continues. Each tool reserves the wider of its two translated verbs so the command stays put when the call finishes. | `motion-thread`, `thread::live`, `thread::tools::line_row` |
| Side conversations | A split lays out its two columns at their final width. Selection actions appear when the drag ends. Read aloud keeps pause and speed in reach while the transcript moves. Pausing or stopping cancels its timer. | `motion-side`, `thread::quote` |
| Sent images | The viewer and scrim open separately. The sheet, picture and controls resize together as the percentage changes. Next opens the new picture at fit. Retry replaces the error with the loading status in the same row. The thumbnail fades in when it decodes. | `motion-images`, `motion-image-retry` |
| Reading a thread | Tool output and reasoning open under the pressed line. The transcript row controls the height. Find keeps its field and arrows mounted while the match count changes. Details replaces each changed value in its own row. | `motion-reading`, `motion-details` |
| Composer pickers | Model, effort and permission menus open from their controls. Filtering down to no matches keeps the model field in place. The chip changes when the thread confirms the choice. | `motion-pickers` |
| Thread goal | Each step updates the progress line under the objective. Pause changes the lamp and status together. Clear removes the strip when the agent confirms. | `motion-goal` |
| Completed turn | When a run finishes, the work clears as its rows close. The final answer slides into place under “Worked for…” on one spring. | `motion-thread`, `fold_glide` on `SNAP` |
| Jump to latest | The button rises above the composer and wipes shut towards it. Its backing follows the glass rules in §19. The transcript keeps its height and scroll anchor. | `thread::footer`, `widgets::above_composer` |
| Subagent card | When a card keeps its result visible, the result follows the prompt as it unfolds. The prompt clears as its slot closes so the two lines never cross. The space between them folds with the prompt. | `thread::items::subagent`, `fold_glide` on `SNAP` |
| Approvals | The card rises into place while the sweep rests. The card clears before the outcome and header status rise together. The sweep returns when the construct reports that the agent has resumed. | `motion-approval`, `approvals::card::settled` |
| Clone a repository | The progress edge steps with the activity clock. Hide or finish the clone and its animation stops. | `clone-progress`, `scripts::view::clone_progress` |
| Composer | send, queue and steer cross-fade their glyph; stop arrives beside send with a run and leaves with it | `parts::send_disc`, `composer::pickers` |
| Multiline composer | The viewport follows the measured draft height on `SNAP`. Typing stays immediate, the toolbar stays put and long drafts scroll to the caret. Under Reduce Motion the field takes its new height at once. | `composer::input`, `motion-composer` |
| Terminal tabs | When a tab closes, the others slide together on `SNAP`. A background tab closing leaves the focused pane and keyboard input in place. | `motion-terminal-tabs`, `terminal::view::strip` |
| Main column | Settings, Machines, a swarm, the Inbox and a thread replace each other as screens; each Settings page too. The thread's bar names another thread at once, and clears before a new title rises on the open one | `app::view`, `settings::view`, `thread::bar` |
| Swarm page | its tabs' lit pill slides between Chat, Memory and Board; the overview and the Memory index replace each other as screens; agents rise in | `parts::panel_tabs`, `hub::view`, `hub::overview` |
| Board | Tasks and posts rise into the list. The list stays visible until the requested task arrives. The detail and list replace each other at full contrast. Renewing a lease changes its caption. Granting another review round folds the request away. | `hub::board::view`, `motion-board`, `motion-board-review` |
| Artifact Studio | Retry replaces the error with the live status. Expanding or restoring the reader clears the old header and keeps the preview visible. | `hub::artifacts::view`, `motion-studio` |
| Swarms | A new swarm or batch unfolds as the rows below make room. The rule travels under the selected filter. Each running batch reserves space for its final count. The last item closes the running card. New swarm uses the shared solid sheet. | `motion-swarm-filters`, `motion-swarms` |
| Connection | The chrome horizon travels four pixels down the wordmark and back once at 12 fps. The outline stays still. Hiding the window, closing the sidebar or turning on Reduce Motion ends the sweep. The lamp changes its line when the link drops or returns. The details unfold below the lamp. The strip folds away two seconds after reconnection. Retry counts and round-trip times update in place. | `connection`, `app::banner`, `motion-connection` |
| Add a machine over SSH (P2) | Each step enters once. When a copy ends, its figures clear before the next step enters. The result and its check follow the same baseline as the sheet resizes. The form, progress and outcome each replace the previous screen. | `machines::ssh` (screen, enter, replace, appear) |
| Memory | Switching between the changed block and the full file replaces each text in its own well. Dream steps arrive in discovery order. Each segment changes colour as the worker finishes that step. | `motion-memory-compare`, `motion-dream-progress` |
| Drive | The rule follows the selected tab. History keeps its place while the selected revision loads. Returning to Rules brings back the current text. | `motion-drive-history` |
| Named swarm page | The selection glides between Chat, Board and Drive. Keys keep each icon and label in place. The incoming page rises at full contrast (`motion::page`). See `motion-swarm`. | `captains::view`, `parts::panel_tabs` |
| Batch view (H10) | an open batch is a place: a "Batch" crumb at the end of the swarm's tabs the lit pill moves to, and any other tab leaves it; while it runs the landed count rolls and items' words cross-fade; settled, the summary takes the standing line's place at once and the report rises in | `captains::swarm::view`, `hub::memory::tabs`, `captains::view::tabs` |
| Thread move (H9) | the move card rises in above the composer; its progress steps as the fleet reports; moving, moved and couldn't are its forms, each its own screen (the new rises in, the old goes at once) | `machines::transfer::line` |
| Backups (P3) | "Back up now" clears before "Backing up" rises into place. When the construct answers, the button returns and the new row rises into Kept. | `settings::backups` (words, enter), `motion::ui_beat` |
| Diagnostics | A visible machine's check makes room for its findings as the card opens. Changed sentences fade in, and each verdict has its own mark. A failed check stays in the card so a second banner never pushes the page down. | `settings::diagnostics`, `motion-diagnostics` |
| Prompt links | The machine picker springs in on an opaque panel, even when the project list arrives late. It wipes shut so the two lists never show through each other. The new row can arrive first. The matching reply opens the thread with its draft focused and unsent. | `motion::ui_beat`, `motion-prompt-link` |
| Side chats | Opening the parent clears the link at once. Returning uncovers it from the title. The project stays put. | `thread::bar`, `side-chat`, `side-nested` |
| Composer search | Commands and skills lift into place above the field. Filtering keeps up with typing. Only the answer to the open `#` or `@` search changes the results. Its top edge moves up to reveal matches. The bottom stays just above the field. A late model appears above the files without moving or fading the selected file. The arrow keys and Return work on the first frame. | `motion-references`, `motion-mentions` |
| Model comparison | The selected marks fade in their rows. The send control stays put as the second model makes it available. Send and move waits for acceptance before opening the next thread or machine picker. | `composer::pickers`, `motion-compare` |
| Next prompt | The editor keeps its place and focus. Only the Tab hint fades in when a suggestion arrives. Typing or accepting clears the hint at once so it cannot cover the draft. | `composer::input`, `motion-suggestion` |
| Move to project | A solid sheet keeps the destination legible over the transcript. The check appears beside the choice. The Move button keeps its width while the construct replies. | `motion-relocate`, `organize::relocate` |
| Import conversation | The preview opens on a solid backing when its file finishes loading and wipes shut like the machine picker. Pages keep messages together where possible. The old page clears before the next rises at full contrast. Previous and Next dim at the ends without shifting. | `motion::device`, `motion-import` |
| Segmented controls | the selection is one pill under the segments that springs to the segment picked on `SNAP` (every one of them: the Board's view and sort, Settings' pickers, the Pull requests filter and merge method). Each segment is as wide as its name in bold, so picking one never resizes the others; one element moving, not a hand-over, so a long slide starts from where the pill was drawn | `parts::segmented_on`, `parts::segmented_with` |
| Tab strips | the selected tab's rule is one element under the strip that springs to the tab picked; tabs keep their bold width | `parts::tabs`, `parts::tabs_within` |
| Pull requests (N3) | The filter pill and tab rule slide within a shared header. Merge and close confirmations unfold below the last result. Close stays put as the merge button fades out and gives the action to the form. Actions stay disabled until GitHub returns the updated page. A merged row clears before the rest of the list slides up. | `pulls::view`, `motion::unfold`, `motion::ui_beat` |
| List results | In Accounts, Pull requests and Issues, the loading message clears before the rows, empty message or retry action fade in. A late answer for a hidden tab leaves the visible list alone. | `motion::ui_beat`, `motion::screen` |
| Artifacts | Retry shows Reading immediately. The error, empty message or document fades in when the request finishes. A comment refresh keeps the document and scroll position in place. Reply fields accept input immediately. New text appears as the controls clear its space. Resolving a thread clears its words before the remaining cards move up together. | `motion-artifacts-retry`, `motion-artifact-comments`, `motion::ui_beat` |
| Connection and recovery | When the connection times out, the heading changes in place. Show details and Hide details share the same hit area as the error unfolds in a turn or the connection banner. A failed thread or folder read and its retry replace each other in place. Sidebar search clears the previous message before the current results appear. | `motion-search`, `motion::screen`, `motion::unfold` |
| Review guide | Previous and Next stay together above each excerpt. The old code clears before the next file fades in. Stack layers unfold under the summary. The swarm picker opens over the results and wipes back to its anchor. | `motion-pulls-guide`, `pulls::stack`, `widgets::below_picker` |
| Batch reviews | Each finished item makes room for its reviewer. Only the report requested by the open batch fades into the reader. | `motion-batch-review`, `motion::ui_beat` |
| Issues (N3) | as Pull requests: the Pull requests and Issues pill slides; the close card unfolds; an act or a thread start holds the page's buttons in place, dimmed, until GitHub answers and the page is read again, so a closed issue never offers Close again for a moment; the card goes as the issue shows closed; the answers are beats | `pulls::issues_view`, `motion::ui_beat` |
| Working section (N1) | a thread that starts working is one row travelling up out of its project into Working, and back down when it finishes, fails or needs you. A moving row paints above its neighbors (`paint_order`). An opaque panel expands beneath it as it starts moving and fades after one `SNAP` (`motion::Motion::crossing`). | `sidebar::list::row`, `sidebar::threads::row_for`, `motion-working` |
| Thread groups (N1) | A thread joining or leaving a group travels above the rows it passes, just as it does in Working. The backing extends past both edges and fades out over neighbouring lines. When the project name displaces the time, the old line clears before the new one fades in. Reduce Motion skips the lift. | `sidebar::list::row`, `sidebar::threads::row_for`, `motion-groups` |
| A thread's 3D tab (B1) | A new take fades in over the last, which stays drawn under it, so the well never shows between takes; across a reframe (`Frame::reframed`, B1's steady camera having to pull back) the well cuts instead (`instant_changes`), since two framings cross-faded read as a ghosted double; a take still decoding waits while the one drawn stays, and a new picture of the same take (a turn of the camera) changes in place. The take line and the count change as words. Stepping back or picking a take moves the filmstrip's one outline there (`matched`); following the newest, the outline arrives with the new take. A take joins the strip once decoded; on a full strip the rest move along and the newest shows once its place is clear (`motion::after_room`). "Drag to orbit" fades on the first turn. The 3D tab joins the panel's strip once the tabs after it have moved over (`motion::between`). The stage's updates are beats. Scripted in `motion-3d` | `three_d::view`, `parts::panel_tabs` |
| Settings, Backups (P3) | The page's answers are beats. Back up now becomes Backing up as words; the last backup's line ("Just now", its size and why) replaces the last as words (`settings::view::action_row_words`). A new backup unfolds at the top of Kept as the others make room, and the oldest folds away as it's pruned. A failure unfolds and folds away. Scripted in `motion-backup` | `settings::backups` |
| Settings, Updates (U7) | The page's answers are beats. The construct's version and where its update is change as words (`settings::view::action_row_words`): checking, up to date or a new version out, downloading, ready, waiting for turns, applying, the new version once it restarts; the control and a phase's state change as words too. A newer release's notes unfold in and fold away once in place, as do a failed update and why this construct can't update itself. As the machines follow the construct, each row takes its turn down the list (40 ms a row, 240 ms at most): its version and state change then. Scripted in `motion-updates` | `settings::updates` |
| Settings, Machines, Boat | Replace key opens a Settings sheet. The connection status, Checking label, spend and machine counts change in place. Limits and key scope expand below the account. Disconnect asks for confirmation and reports what remains. Scripted in `motion-boat-settings` | `settings::view::boat` |
| Issues (I1) | The screen's answers are beats. A new issue unfolds at the top of the list as the rows below make room, and a row a filter lets go folds shut; sorting moves the rows that stay to their new places as one. A report count (another agent hitting the same issue) rolls up in place, as do the status chips' counts and the bar's open count; a chip's mark shows once its count is more than none. An issue's page and the list replace each other as pages (`motion::page`: the new one lands readable and rises as the old goes). Triage's pills slide, the status in the page's head swaps in place, and Make a task becomes "Board task #N" as a change of form. The side panel's meters fill cell by cell (`parts::level_meter`), their numbers rolling. Scripted in `motion-issues` | `feedback::view`, `parts::level_meter` |
| Settings, Worker tools (B1) | When a tool's default flips, each machine that follows it takes its turn down the grid, 40 ms a row and 240 ms at most (`parts::switch_after`: the knob slides on `SNAP` and the colours land after the delay); a machine set here changes at once. A cell's figure, under its switch with what it counts ("1/4 busy", the full sentence its tooltip and label), changes as words, and where the row waits, a flip's figure waits with its switch. The tool's state (installing, its version) changes as words. "Set here" and "Use default" unfold under the switch and fold away. A cell moving between its switch and why the tool can't run here fades the new form in where the old stood. Scripted in `motion-worker-tools` | `settings::worker_tools`, `parts::switch_after` |
| Machines, a tile's channels (F1, R2) | Each role is a channel: its lamp is one square whose fill and edge settle as it turns on or off (filling, emptying), and a status mark (installing, failed, unavailable's dotted square) cross-fades with it in place; the figure ("1/4", "off", "n/a") changes as words and the name's ink settles. A press uses `motion::press`. Details unfolds and folds (`motion::unfold`), its chevron cross-fading. Exceptions (a problem, a failed 3D install with Retry) unfold | `fleet::view`, `machines::view` |
| Machines, Boat (V1) | A rented machine still on its way unfolds into its place in the Boat strip and folds out of it; when it registers it folds out of the strip as its fleet tile unfolds into the Machines grid (`motion::unfold_late`: on the glide, its contents showing once what it pushes is past), with its Boat block from then on. Provider and FTLL readouts, the spend and the op line change as words; the 80% chip fades. A rented machine's Stop, Drain, Resume and Delete confirm unfolds over its tile's foot row and folds back into it (`motion::unfold_over`, `motion::folded`). | `boat::view` |
| Machines, Waiting for you | A join request's section unfolds into its room from the top and folds out of it; the numbers of the sections after it change as words (`instrument::heading_numbered`); the page's fact and line change as words. Scripted in `motion-machines`, `motion-baku` and `motion-boat` | `machines::view`, `scenes::motion::machines` |
| Settings, This Mac (O2) | Change role and Remove each have a closed form (a screen of its own) and a confirm that unfolds from its top as its room grows (`motion::unfold`), so its buttons settle last, and folds shut the same way on Cancel or Esc, its words gone before the closed form fades in where they were (`motion::unfold_over`, `motion::folded`) | `settings::this_mac` |
| Settings, Secrets (K2) | the bracketed "Authorise this construct" card unfolds as it arrives and folds as Check again finds the construct authorised, never over the Store card; Replace's secure field unfolds under its row, and Save (which wipes it) or Cancel folds it shut; the page's answers are beats | `settings::secrets` |
| Joining a construct (O2) | picking a construct and asking one are two forms of the connect sheet, each a screen (the new fades in, the old goes at once); while asking, the title and lead change as words (reaching, the six words arrived, refused). A construct found or gone on this network, the six words arriving and the join answered are beats though they come from the device, not the construct | `machines::dialogs::connect_body`, `lib.rs` connector |
| Self-update (U6) | a machine's Update gives way to Updating in place as it is pressed; the card loses it when the fleet reports the machine on the construct's build (a beat on `Fleet`) | `machines::update` |
| Regions (N2, F6) | focus moves region to region and Rune's focus ring goes with it; the transcript draws its ring inside its edges | `a11y::step_region` |
| New project and Publish (N1) | GitHub's answers are beats (`motion::ui_beat`): whose account fills in after "Under", which stays put (the value is a screen of its own, so "Checking…" never shows through the choice); Publish's form and its published result are screens, the sheet resizing around them; a refusal rises in | `create::view` (screen, enter), `motion-publish` |
| Read aloud (N2) | Read aloud and Stop cross-fade their glyph in place, as any icon button does when it changes what it does (`parts::icon_button_at`); a reading ending gives Stop back to Read aloud as motion, though no input caused it. Dictate has no state of its own: the system runs dictation | `speech` |
| Quote (N2) | the toolbar over a settled selection floats in as a menu does (`FLOAT_IN`) and out when let go; the chip it leaves joins the composer's | `thread::quote` |
| Diagrams and math (N2) | A Mermaid diagram draws with its message. While a display formula renders, its TeX and Copy share a row that reserves space for the notation. A sum with limits gets more room than an ordinary equation. If rendering fails, the source stays readable and selectable. | `thread::markdown::code_card`, `math_height` |
| Right panel | its tabs' pill slides as the swarm's does; docked, it slides in from the trailing edge on `GLIDE` while the conversation reflows once to its new width, a deliberate cut | `parts::panel_tabs`, `git::panel::view`, `git::panel::docking_changed` |
| Edit project | The highlight follows the chosen icon. An invalid name shows a hint beside the label so the field and Save stay under the pointer. | `project-identity-edit`, `organize::identity` |
| Start a batch | Advanced fields open above the brief. Choosing a result type replaces only its help and label. The button keeps its width while the request runs. | `motion-batch-options`, `captains::swarm::start` |
| Palette, menus, sheets | Menus float in and out. Batch and project dialogs rise over a fading scrim. The closing wipe keeps the same frost until the sheet disappears. | `widgets::text_sheet` |
| Onboarding | The launch wordmark docks in the title bar as the role choices become active. Skipping early opens the choices directly. Reduce Motion skips the storm and all travel. The Construct moves with the role, and the pairing signal advances along the same wire as the link opens and the connection arrives. A nearby machine keeps its row by identity. A refusal clears all six words together. Pasting a link keeps the field mounted as it moves above the nearby machines. Each form and tour page rises once as the previous words clear. | `motion-first-run`, `motion-pairing-retry`, `motion-tour`, `motion-onboarding`, `theme::onboarding::topology` |
| Local setup | Opening the agent report makes room above the buttons. Choosing imports changes the ticks and totals in place. The network switch slides when the Construct confirms access. The QR code appears whole and clears immediately on dismissal. | `motion-local-setup`, `parts::action_switch` |
| Accounts and Ready | Saved accounts keep their place while provider choices open below. A changed limit replaces the reading on its own login in setup and Settings. A late subscription joins the summary by account ID. Refreshes behind the tour or the login decision stay still. | `motion-accounts`, `motion-usage`, `motion-setup-usage` |
| Queue | Clear and Cancel trade places beside the send button. The count and the reason for waiting change in place. A retry clears the old actions before its status appears. | `motion-queue-changes`, `motion-delivery`, `motion-retry-limit` |
| Thread recovery | Retry returns to the loading line. A reported reset time replaces the guidance under the error. Details stays open as the meter arrives. Resume and Cancel wait for confirmation. | `motion-retry-thread`, `motion-capacity` |
| Connection changes | A route change lifts the new label. Latency samples change only the number. Details unfolds under the retry controls. A reconnect keeps the draft in place. | `motion-connection`, `motion-upgrade` |
| Project workspace | Pause and Resume change on confirmation. A question replaces the chart below its notice. Activity keeps the same events as tools are filtered. The chat brings its overview in from the right. | `motion-workspace` |
| Home | A new thread fades in where it belongs as its neighbors make room. Each section keys its own rows and matches by thread, so a thread moving between sections travels as one row. Only the changed activity line rises. Review requests fold away as they resolve. Recent threads fade below the new draft without moving the editor. | `motion-home`, `motion-recent`, `home::row_for` |
| Rail and tabs | The selection glides behind the keys and retargets on a second press. The pinned Construct replaces its status on one line. When a tab closes its title clears before the others slide together. | `motion-frame`, `sidebar::rail::buttons`, `SNAP` |
| Backdrop | The panel tint lifts off the prepared photo in Bayer order over 400 ms. Changing the theme or photo starts a new reveal. Folding the list keeps the settled print. Reduce Motion shows the photo at once. | `dither::resolve_print`, `PRINT_REVEAL` |

Left as they are, each with its reason (follow-ups):

- **A sheet leaving** uses `FLOAT_OUT`. The scrim leaves a little sooner on `EXIT`.
  Keep the sheet's tint and blur steady through the wipe. A confirmation over an open
  sheet uses a solid fill so the two never compete for the blur.
- **Display math** uses an estimate until rune-kit returns the bitmap. In the diagrams scene
  the next paragraph shifts 1 pt, down from 21 pt. Long source that wraps across several
  lines and unusually tall formulas can still move the paragraph. The estimate is a minimum
  so it never hides source text.
- **Board lanes.** The Board lists tasks (H3); a task changing status slides within the list. A
  lane view, when it comes, should move a card between lanes with `matched` (move).

### 20.6 Proof

`ftll_ui::motion::tests`:

- `beats_are_the_changes_a_user_sees_happen`: what is and isn't a beat.
- `every_motion_scene_comes_to_rest_in_full_and_reduced_motion`: each scripted scene, played to its
  end, draws nothing and asks for no wake. Only a visible activity mark in full motion keeps
  its 12 fps tick. The clock resumes when the user returns to the thread or enables motion.
- `the_beats_spring_without_snapping`: Rune's motion gate over every script. No snap, flash,
  pop, jump, reversal, remount or late wake. The gate has no scene exceptions. Deliberate
  steps such as pixel marks and live dither carry `MotionIntent::STEP` or `CUT`.
- `the_common_moments_spring_without_snapping`: starting setup and returning to Welcome, the palette, the right panel, the sidebar folding,
  Settings, the Inbox and Threads views, opening a thread, the model picker, a row's menu,
  the group dialog, tool output, reasoning, subagent cards, Markdown details, Find,
  attachments, switching between Queue and Steer, a
  swarm's Threads tab, For me against All activity, an image zoomed, Snooze until…, and the
  Pull requests tabs, filter, merge method, merge and close cards and another pull request, the
  Quote toolbar and chip, New project and Publish sending, refused, published and finding whose
  account, Issues against Pull requests with its close card and another issue, F6 from region to
  region, a machine's Update becoming Updating, and Read aloud becoming Stop, each done and undone under the gate: no snap, blink or pop.
- `under_reduce_motion_nothing_travels`: every scripted scene and every common moment under
  Reduce Motion, frame by frame: nothing's box or scale changes on two frames in a row (a cut
  changes it on one), so each change cross-fades or cuts. The same check finds the right panel's
  and the palette's travel in full motion, so it can see travel where there is some.
- `a_pill_and_a_tab_rule_sit_exactly_under_what_they_mark`: a segmented control's pill and a tab
  strip's rule land on what they mark, at rest and after a pick.
- `motion_holds_the_frame_budget` (release): CPU per frame at 120 Hz over each script, three
  runs each, the median run's p99 under 8 ms (§8's budget). Wall clock on a shared machine: one
  run the scheduler stalls shows the stall, not the frame.

Strips: `cargo desktop -- --scene motion-sidebar --script <(echo '{"events":[]}') --strip out.png
--frames 210 --every 6`.
