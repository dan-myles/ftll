# FTLL design system, version 5

## The workbench

The rail keeps navigation in one place. A colour-dithered print sits behind the thread
list. The conversation has a plain ground so a reader can follow a reply, compare edits
and spot a request for a decision. Menus, sheets and the command palette float over the
work on frosted glass. The telescope belongs to setup. In the workbench, small pixel
marks distinguish activity, decisions and failures.

### Colour and type

Use the roles in `ftll_design::theme`. Dark mode pairs a blue-black ground with pale text.
Light mode uses white over a blue-grey panel. In either appearance, a recessed field uses
`well`, a document or decision uses `raised`, and the user's own words use `bubble`.

| Role | Use |
| --- | --- |
| `action` with `on_action` | Primary button and active switches. Mint in dark mode, deep teal in light mode. |
| `select` | The current row, tab or destination. Keep the title legible when the pointer leaves. |
| `live` | Cyan for running work and online machines. Pair it with a state mark or words. |
| `signal` | Amber only when someone needs to answer. A failure uses `fail` and an X. |
| `ok`, `fail`, `merged` | Additions and deletions, checks and pull request state. |

Use Geist at 15/24 for messages and the composer, 13/20 for controls, 12/16 for times and
counts. The two weights of running text share a line height. Use Geist Mono at 12.5/20 for
paths and code. Keep the reading column at most 704 pt. Scale through `Theme::text` and let
long prose wrap. Section names use `SECTION`, sheet titles 20/28, page titles 32/38 and the
first greeting 48/52. Use sentence case and plain words.

### Controls and motion

Use 8 pt corners on buttons, 5 pt on the moving selection in a segmented control, 12 pt on
cards and 16 pt on a floating sheet. The selected segment slides as one tile inside a recessed
track. Sheets have one quiet rim. Only the top transient layer may sample the background.
Reduce Transparency makes it opaque.

An active agent draws a short sweep of evenly spaced ticks. Its crest travels across the row
at 12 steps a second. It reports activity, so it has no percentage or completion track.
Reduce Motion holds the crest in the middle. Finished work schedules no frames.

Use `cargo test -p ftll-design --test it` for the gallery and contrast table. After changing
tokens, run `FTLL_BLESS=1 cargo test -p ftll-design --test it design::visuals_wear_the_same_tokens`
to regenerate the two stylesheets that the commander uses for agent visuals. Check the app
with `cargo test -p ftll-ui --test it design::` in both appearances.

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
Release, headless, the whole window, median of 21 frames
(`sidebar::tests::frames_over_a_huge_sidebar_stay_under_2_ms`):

| Threads | Frame | Before (main 43ec054) | After |
| --- | --- | --- | --- |
| 10,000 | Settings opening or closing | 390 ms | 0.82 ms |
| 10,000 | Scroll step | 62 ms | 0.24 ms |
| 50,000 | Settings opening or closing | 2,153 ms | 0.81 ms |
| 50,000 | Scroll step | 373 ms | 0.25 ms |

### 8.1 Runtime budgets and the benchmark suite (Q2)

The app runs against budgets, and a release test asserts each one, so a regression fails the
gate. `crates/ftll-ui/tests/it/perf.rs` drives the real `State` and view in a headless runtime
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

Release, headless, 1440×900@2x, Apple M5 Max shared with other builds (load average 16 to 21):

| Metric | Size | Before (main 9d70ed0) | After |
| --- | --- | --- | --- |
| A tool call arriving, then finishing, to painted | 5,000 turns (35,000 items) | p50 344 ms, p99 536 ms | p50 0.67 to 1.6 ms, p99 1.5 to 3.6 ms |
| Thread opened: snapshot arriving to painted | 5,000 turns | 262 ms | 15 to 16 ms |
| Launch to first frame / interactive | 50,000 threads | 55 ms | 58 to 66 ms (unchanged) |
| Keystroke in the composer | 5,000 turns | p99 1.3 ms | same |
| Scroll frame | 5,000 turns | p99 1.5 ms | same |
| Palette open / keystroke | 50,000 threads | 12.5 / 4.3 ms | same |
| Palette open after a shell change, key to painted | 50,000 threads | 10.5 to 17 ms (main b96795b) | 5.2 to 7.4 ms |
| Palette open over a 5,000-turn thread after a shell change, key to painted | 50,000 threads | not measured | 6.3 to 9.3 ms (about 3 ms ours; the rest Rune mounting the overlay and stepping its motion) |
| Scroll frame, every turn open, a picture and a visual every fifth turn | 5,000 turns | not measured | p50 0.8 to 1.0 ms, p99 1.2 to 2.0 ms quiet (budget p99 under one frame; mostly Rune's layout and paint) |
| A swarm's Artifacts page rebuilt (a hover, a key in a comment) | 1,000 artifacts (the most a swarm keeps) | p99 0.7 to 1.2 ms, every row built (main 696e181) | p99 0.22 to 0.28 ms, the index virtual (budget under 1 ms) |
| The top thread's status changes, to painted | 10,000 / 50,000 threads | 97 ms / 4,103 ms (main 10156ed) | 1.3 to 2.3 / 2.5 to 3.9 ms |
| An idle thread starts a run and moves to the top of its project | 10,000 / 50,000 threads | 97 ms / 4,103 ms; 19 ms at 50k (main 40e69e8) | 2.0 to 3.6 / 6.9 to 10 ms (half of it Rune re-keying every virtual row; budget at 50k: one 60 Hz frame) |
| A waiting thread starts a run and leaves the Inbox | 10,000 / 50,000 threads | 97 ms / 4,103 ms; 15.5 to 21 ms at 50k, the list built again (main 5008761) | 3.3 to 5.4 / 8.3 to 13.4 ms, its row moved in the list (budget at 50k: one 60 Hz frame) |
| The top thread asks for an approval, then works again | 10,000 / 50,000 threads | 14 to 19 ms at 50k, the list built again (main 5008761) | 2.9 to 4.1 / 5.2 to 7.3 ms |
| A thread in the closed Settled fold changes, under a swarm's page | 50,000 threads, 4,500 of the swarm's settled | 9.2 to 9.5 ms, the list built again (main 3ce64cf) | 0.9 to 1.5 ms, the list kept |
| A long-lived swarm's Threads tab with Settled open, a frame | 4,500 settled threads | 4.0 to 5.7 ms, every row built (main c591b44) | 0.14 to 0.21 ms, the rows virtual (budget p99 under 2 ms) |
| A1's motion after those events (rows rising, words cross-fading, counts rolling), each frame | 10,000 / 50,000 threads | (A1, 7a941a0) | p50 0.13 to 0.15 ms, p99 about 0.6 ms |

The daemons (`apps/cli/tests/it/perf.rs`): the real `ftll` binary and a scripted satellite as child
processes in throwaway data folders, the app's `ftll-client` linked to the commander, one JSON line
per metric. `cargo test --release -p ftll-cli --test it perf:: -- --nocapture`. Its asserts are
regression guards about ten times past what it measures. Release, load 13 to 44:

| Metric | Measured | Guard |
| --- | --- | --- |
| `ftll up` (no OpenCode), exec to listening / to its satellite online | 62 / 77 ms | under 500 ms |
| Send to first token, app linked to the commander | p50 1.8 to 2.6 ms, max 3.7 to 6.2 ms | p50 under 50 ms |
| 20,000 streamed deltas, send to the app seeing the run end | 27 to 37 ms (joined into 84 log events) | |
| 2,000 tool calls (4,005 log events), send to the app seeing the run end | 106 ms, about 38,000 events/s | over 5,000 events/s |
| The commander's mirror catching up on those 4,005 events after a restart | 172 ms | under 3 s |
| Memory at rest: `ftll up` / commander / satellite | 40 / 36 / 20 MiB | |
| Memory under that load: commander / satellite | 46 / 41 MiB | under 200 MiB each |

The commander's Board (`crates/ftll-commander/tests/it/perf.rs`): every page the Board tab asks
for, read as each change reads it again for every watcher, over 10,000 tasks and 2,000 posts, best
of five. `cargo test --release -p ftll-commander --test it perf:: -- --nocapture`. Budget: every
page under 5 ms. A page picks its 50 tasks from index columns and reads only those whole, counts
labels from the labels' index (or from the few tasks a filter keeps, or, when a status holds most
tasks, by taking the other statuses' labels away), and finds waiting reviews by a partial index.

| Page, 10,000 tasks | Before (main ca582b7) | After |
| --- | --- | --- |
| Tasks by priority (the default) | 7.5 ms | 2.0 ms |
| Newest / updated | 6.5 / 6.3 ms | 1.3 to 1.6 ms |
| To do (8,000 of them) | 10 ms | 3.6 ms |
| One label / two labels | 17.5 / 17.4 ms | 1.7 / 1.4 to 1.9 ms |
| The last page | 11.5 ms | 3.5 to 3.9 ms |
| A task open | 8.2 ms | 1.9 to 2.3 ms |
| Posts | 1.0 ms | 0.5 ms |

## 17. Navigation and setup

The window has a 48 pt title bar. Its left side holds the traffic lights, sidebar toggle,
history and New thread. Over the conversation, the project comes before the title. Agent
state stays beside the tools at the far end. Tabs take the title's place with the sidebar
closed. The alternative frames in the scene catalogue remain available for comparison.

A 44 pt rail runs down the left edge below the title bar. Keep Inbox, Threads, Search
and Machines together at the top and Settings at the foot. Inbox counts unanswered
requests. The rail stays in place when the 280 pt list folds away. The title bar and rail
share a ground. The inset turns a 12 pt corner where they meet.

Match theme prints Pillars of Creation in dark mode and Sounion at sunset in light mode.
Each 1 pt dot comes from a 4 × 4 Bayer pattern. Average a cell at a time, blur that small
image and mix it back into the print below the wordmark. Cache the texture by picture,
frost, theme and width. The list has one continuous tint, solved for the hardest dot.
Texture Quiet softens the picture. Off and Reduce Transparency use a solid panel without
changing the saved choice. Space, either photo, the Lookout strip and None are also in
Settings under Appearance.

Setup uses a tall landscape for the first and last screens and a wide one above the steps.
Use light lettering over the ridge in both themes and the theme's ink over the strip's
open sky. The images are embedded and decoded once. On the first welcome, the dish turns
nine degrees around its bearing as the wordmark resolves over 1.1 seconds. The final page
and Reduce Motion use the resting pose from first paint.

Swarms come first in the list, followed by Threads grouped by project. A plain thread fits its
title and time on one 36 pt line. For a branch, pull request, remote machine or a state
that needs explaining, use a 48 pt row. Align times on the right and thread names on the
left. The last 24 pt fade into the footer as you scroll. Dragging uses the list's
cached row heights. A drop applies only while the section still has the same threads in
the same order.

Three rising cyan bars mean the agent is running. A filled square marks an online machine.
The amber target asks for a decision. Use the darker `signal` for words and `signal_mark`
for the small target and Inbox count. A red cross means failure. Use heavier type for
unread titles. Preserve the user's choice of fill, outline or lift for the selected row.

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

Before the first project list arrives, show the server icon and the commander’s name.
After five seconds show the connection method and public address. Offer Try again and,
where pairing is available, Connect to another commander. Automatic reconnects keep the same deadline.
Only a confirmed empty list offers the folder picker. Keep a cached thread readable if
the link drops later. If the first project has no threads yet, name the project that
⌘N will use and offer New thread. Leave the activity counts for the first turn.

Lead with the number of decisions waiting, the number of agents working or “All quiet”.
Set New thread beside the headline where it fits. Keep failures separate from decisions.
Home, the dock and Inbox share the waiting count from the sidebar index. Show up to five
entries in each group on Home and let the reader open a thread from its row.

Inbox pairs a list of requests with one reading column. Lead with the project or swarm,
who asked, where the request came from and when. Bracket the active question in amber.
Keep the command, edit, or choices visible above the answer controls.

### Swarms and Board

Name the swarm and its state in the window bar. Start the overview with Goal,
the goal in bold, then the number of agents and how many need a decision. Give the
overview 23% of the window by default, between 280 and 340 pt. The user can adjust it.
Use two lines for agents and wakes, with the result or machine on the second line.
Show the agent’s reply in the same column used by threads. An empty swarm offers one
Start swarm action and no Wake or Stop.

Board keeps the task and post switch next to the sort order. Wrap the compact filters
and counts before the list. Keep state and time at the right of each row.
Empty Board and Artifacts tabs share a heading, one line and Open the chat.
Keep the tab name in the tab strip.

### Pull requests and issues

Give the list its own search field and filters. Use the detail pane for a wrapping title,
number, state and actions. Pull requests show the counts and ratio of added and removed
lines in the same order as a turn's file changes.

### Unavailable content

Keep the transcript visible during a disconnect. Use the neutral offline ring
when the commander or a machine goes away. Offer Try again for the connection
while reconnecting. A refused message shows a short preview, Queue message and
Cancel. The commander can keep it for up to 24 hours. Confirm the queue only after
the commander accepts it. During reconnect, the app holds commands in
memory. The composer says when the message will go and reminds the writer to
keep FTLL open. Show the connection error only on request.

A failed read belongs in the space where its result would appear. Use a pixel X,
a short heading, the reason on a separate line and one label-width Try again
button. Leave the field or filter in place. On retry, show loading until a
reply arrives. A thread the commander says is gone leaves the sidebar immediately.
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
the commander is still checking messages and no local matches are available.
When the commander confirms there are no results, offer New thread with the
query as an unsent draft. Keep a failed search distinct from an empty one.
Clear keeps a selected issue or pull request filter, stops any active file search
and removes find highlights. A file or branch picker can open only results that
belong to the current query.

### Machines and Settings

Show “Loading machines…” until the commander sends its list. When only the home
machine has registered, show its card before “No other machines yet”. If no machine
has registered, explain that the commander alone cannot run threads. Give administrators
Pair a machine first. Other users can connect to another commander when the app allows it.

Each machine gets one column in a grid of up to three. A short last row keeps the same
widths as the first. Show route, backend, configuration and approval above the actions.
Each load sample covers part of the last hour. Height shows peak runs relative to the
busiest sample or four runs, whichever is larger. Keep the cyan pattern visible at the
peak. A machine with no samples gets only the baseline.

Settings groups destinations in a second column with search at the top. Use a rule below
each section name and lighter rules between settings. Keep the explanation beside the
control when it fits. Let the control wrap below the explanation when space runs out.

### Sheets and dialogs

Use `glass::sheet` over a scrim for a modal sheet. Keep fields opaque. The palette,
menus, pickers and sheets share a 12 pt blur, a 64% tint, a fine top highlight and a soft shadow.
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

The message field and its controls share a single outline. Group attachments and dictation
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

A view says what kind of change it makes and never picks a duration. Helpers live in
`ftll_design::theme::motion`.

| Intent | Spring | What moves | Helper | Where |
| --- | --- | --- | --- | --- |
| **Enter** | `ENTER` 0.26 s; cards `SETTLE`; floats `FLOAT_IN` | opacity, and a short rise: 6 pt for a row (`ROW_RISE`), 16 for a card (`RISE`), 12 into the dock | `enter`, `appear`, `arrive`, `rise`, `float_in` | sidebar and Inbox rows, Board tasks and posts, swarm agents, the stop button, a dream's files |
| **Exit** | `EXIT` 0.16 s | opacity only, where it stood, quicker than any entrance | built into the above, `swap`, `screen` | a settled row, an answered card, the folded work |
| **Move** | `SNAP` in a list or control; `GLIDE` for panes | place, springing from where it was drawn | `moves`, matched shapes | rows reordering, the panel and swarm tabs' lit pill, corner ticks |
| **Emphasise** | `PRESS` 0.22 s, 0.18 bounce | the one overshoot: a press releasing, a count rolling | `press`, `count` | buttons, the rail's Inbox count, section counts, a dream's and a batch's tally |
| **Settle** | `SETTLE` 0.32 s | a shape resolving into its rest form | `settle`, `swap` | an approval into its one line, a dream ending, a batch into its summary |

Four patterns cover most of the app.

- **Swap** (`motion::swap(key, form, child)`): one thing changing form in place. The old form
  fades out where it was on `EXIT` while the new one fades in on `ENTER`; neither travels. A
  thread row's second line as its state changes, send becoming queue or steer, an approval becoming "Allowed once".
- **Screen** (`motion::screen`): one region replacing another wholesale (Settings, a swarm, the
  Inbox, a thread; a swarm's tabs; each Settings page; the Board's list and a task's detail). The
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
   The design audit checks the tick of each live effect Rune draws against the window clock.
   The motion tests check that still scenes draw nothing and schedule no wake.

### 20.3 Beats: when the machine changes something

Rune gives motion a cause: a commit no input caused (data a commander sent) lands at once. That
is right for a reconnect's catch-up or a snapshot, but it froze every change the user should see
happen. `ftll_ui::motion::beat` names those, one update at a time, and the connection asks for
motion for them (`Tx::animated`):

- thread created, imported or launched, deleted, placed (settled, snoozed, pinned), reordered,
  changing status or unread, named (the agent's title, a rename from another device); a project
  added, renamed or pinned, or trusted; a run starting; an item arriving or changing in a
  transcript; a thread's queue changing or failing, and its messages' delivery while their
  machine is away; a PR linked, unlinked or changing state, an issue linked, Resumes at set, a
  worktree parked; what a thread is set to (its agent, model and mode) and its permissions;
- a whole-value stream replacing one the app already showed: the Inbox's queue, a Board page of
  the same view, the swarms, the fleet, the automations, a thread's git status (an agent writing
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

Not beats: streamed text (it has its own word reveal), usage, settings, snapshots
and a run finishing (§20.5). Scenes play beats from a scripted `motion::Feed` (`motion-sidebar`,
`motion-inbox`, `motion-thread`, `motion-approval`, `motion-pulls`, `motion-publish`, `motion-working`, `motion-groups`), through the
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
- Head: the running mark, "Dreaming", the plan bar (one pixel square per file) and a rolling
  "2 of 5". One sentence of what it does.
- Each file arrives as a line when the dream reaches it (enter): mark, path in mono, what is
  happening. When its revision lands the mark swaps to done and the words cross-fade to what the
  revision did ("revision 4 · 2 notes merged"). Files not reached yet aren't listed.
- Ended: the head swaps to "Dreamt just now", the sentence to what it changed. H8 decides when the
  card leaves; it should stay until the user opens the Memory tab once after it ends.
- As built (H8): the card is the real run (`hub::dreams::card`), fed by the swarm's hub stream; a
  file being read shows "rewriting" until its revision lands. The plan bar has a pixel per step
  reached, never one for a file not reached yet: how many a dream touches isn't known until it
  ends, so its count never claims a total (deslop review). The card stays for the visit that
  first shows the dream ended, then leaves. Partial and failed dreams settle the same way, their sentence saying why.

**A batch** (`parts::batch`), in the swarm's overview while one ask fans out to many agents:

- Head: the running mark and the batch's title.
- One pixel mark per agent, in order. A mark swaps the moment its agent's state changes (marks
  never fade: the silhouette is the news), so the grid fills in like a board.
- A rolling count of agents landed. No progress track: the grid already is the progress, and a
  third way of saying it was decoration (deslop review).
- The last three to land fade in at the top of a short feed (appear: rising would fight the rows
  being pushed down).
- All landed: the card settles in its own shape. The tally becomes the summary in place,
  "12 agents · 11 done · 1 failed · 4m 12s", and the last three to land stay as the record. (A first cut collapsed the card to one line; the rows below it moved up faster than
  the card's frame shrank, so they slid under it. Keeping the shape keeps the layout still.) A failure shows as its X in the grid and in the
  words; the card's own mark is done, since the batch finished.
- As built (H10): the card is the real batch (`captains::swarm::card`), fed by the swarm's hub
  stream, in a Batches section of the swarm's overview (its running batches and its latest settled
  one, then Start a batch); pressing it opens the batch view in the page's right column. A queued
  agent is the idle pixel; a canceled one lands as the dotted ring (`Status::Offline`), counted in
  the summary's words ("2 canceled"), never as a failure's X. The scenes play real batches through
  the hub stream; the prototype is gone.

### 20.5 Audit, screen by screen

| Screen | What moves now | How |
| --- | --- | --- |
| Sidebar rows | a new title (the agent naming a thread, a rename) cross-fades in place; status words cross-fade, new rows rise in, settled and snoozed rows fade as the rest close up, reorders slide, the section counts and the rail's Inbox count roll | `sidebar::list::row` (enter), `threads::row_for` (swap), `motion::count` |
| Inbox | The count rolls as decisions arrive and leave. Consecutive requests share a frame. Its brackets and buttons follow the bottom edge while the question opens above them. The new controls take input at once. | `motion-inbox`, `approvals::card::frame`, `queue::view::decision` |
| Transcript | Tool calls and replies open a row beneath the last message. Writing and Working share the width of the longer word. The verb changes in place while the pixel bars stay still and the sweep continues. | `motion-thread`, `thread::live` |
| Jump to latest | The button rises above the composer and wipes shut towards it. Its backing follows the glass rules in §19. The transcript keeps its height and scroll anchor. | `thread::footer`, `widgets::above_composer` |
| Subagent card | When a card keeps its result visible, the result follows the prompt as it unfolds. The prompt clears as its slot closes so the two lines never cross. The space between them folds with the prompt. | `thread::items::subagent`, `fold_glide` on `SNAP` |
| Approvals | The card rises into place while the sweep rests. The settled line replaces it. The sweep returns when the commander reports that the agent has resumed. | `motion-approval`, `approvals::card::settled` |
| Clone a repository | The progress edge steps with the activity clock. Hide or finish the clone and its animation stops. | `clone-progress`, `scripts::view::clone_progress` |
| Composer | send, queue and steer cross-fade their glyph; stop arrives beside send with a run and leaves with it | `parts::send_disc`, `composer::pickers` |
| Multiline composer | The viewport follows the measured draft height on `SNAP`. Typing stays immediate, the toolbar stays put and long drafts scroll to the caret. Under Reduce Motion the field takes its new height at once. | `composer::input`, `motion-composer` |
| Main column | Settings, Machines, a swarm, the Inbox and a thread replace each other as screens; each Settings page too. The thread's bar names another thread at once, and cross-fades a new title of the open one | `app::view`, `settings::view`, `thread::bar` |
| Swarm page | its tabs' lit pill slides between Chat, Memory and Board; the overview and the Memory index replace each other as screens; agents rise in | `parts::panel_tabs`, `hub::view`, `hub::overview` |
| Board | tasks and posts rise in, move when they change place, fade when they leave the view; a task's words cross-fade when its status changes (a grant landing, a lease taken); the list and a task's detail replace each other as screens | `hub::board::view` (enter, swap, screen) |
| Add a machine over SSH (P2) | the sheet's forms are screens: the form, the steps while it adds, how it ended (a title and its lead never cross-fade); each step the commander reports rises in, its words cross-fade as it lands, the thinking strip fades as it goes; a failure's fix rises in | `machines::ssh` (screen, enter, swap, appear) |
| Batch view (H10) | an open batch is a place: a "Batch" crumb at the end of the swarm's tabs the lit pill moves to, and any other tab leaves it; while it runs the landed count rolls and items' words cross-fade; settled, the summary takes the standing line's place at once and the report rises in | `captains::swarm::view`, `hub::memory::tabs`, `captains::view::tabs` |
| Thread move (H9) | the move card rises in above the composer; its progress steps as the fleet reports; moving, moved and couldn't are its forms, each its own screen (the new rises in, the old goes at once) | `machines::transfer::line` |
| Backups (P3) | "Back up now" and "Backing up" swap in place; a finished backup's row rises into Kept, as a beat when the commander answers | `settings::backups` (swap, enter), `motion::ui_beat` |
| Diagnostics | A visible machine's check makes room for its findings as the card opens. Changed sentences fade in, and each verdict has its own mark. A failed check stays in the card so a second banner never pushes the page down. | `settings::diagnostics`, `motion-diagnostics` |
| Prompt links | The machine picker springs in on an opaque panel, even when the project list arrives late. It wipes shut so the two lists never show through each other. The new row can arrive first. The matching reply opens the thread with its draft focused and unsent. | `motion::ui_beat`, `motion-prompt-link` |
| Side chats | Opening the parent clears the link at once. Returning uncovers it from the title. The project stays put. | `thread::bar`, `side-chat`, `side-nested` |
| Composer search | Commands and skills lift into place above the field. Filtering keeps up with typing. Only the answer to the open `#` or `@` search changes the results. Its top edge moves up to reveal matches. The bottom stays just above the field. The arrow keys and Return work on the first frame. | `motion-references`, `motion-mentions` |
| Model comparison | The selected marks fade in their rows. The send control stays put as the second model makes it available. Send and move waits for acceptance before opening the next thread or machine picker. | `composer::pickers`, `motion-compare` |
| Next prompt | The editor keeps its place and focus. Only the Tab hint fades in when a suggestion arrives. Typing or accepting clears the hint at once so it cannot cover the draft. | `composer::input`, `motion-suggestion` |
| Move to project | A solid sheet keeps the destination legible over the transcript. The check appears beside the choice. The Move button keeps its width while the commander replies. | `motion-relocate`, `organize::relocate` |
| Import conversation | The preview opens on a solid backing when its file finishes loading and wipes shut like the machine picker. Turning the page replaces the text at full contrast. Previous and Next dim at the ends without shifting. | `motion::device`, `motion-import` |
| Segmented controls | the selection is one pill under the segments that springs to the segment picked on `SNAP` (every one of them: the Board's view and sort, Settings' pickers, the Pull requests filter and merge method). Each segment is as wide as its name in bold, so picking one never resizes the others; one element moving, not a hand-over, so a long slide starts from where the pill was drawn | `parts::segmented_on`, `parts::segmented_with` |
| Tab strips | the selected tab's rule is one element under the strip that springs to the tab picked; tabs keep their bold width | `parts::tabs`, `parts::tabs_within` |
| Pull requests (N3) | the filter's pill and the tabs' rule slide; the Conversation, Checks and Files tabs keep one header between them; the merge and close cards unfold; an act on its way holds the page's buttons in place, dimmed, until GitHub answers and the page is read again, so a merged pull request never offers Merge again for a moment; the answer's words cross-fade ("Approving" to "Approved"), the review lands in the conversation, the cards close as the state turns Merged, and a merged pull request leaves the open list, each as a beat (`motion::ui_beat`) | `pulls::view`, `motion::unfold`, `motion::ui_beat` |
| List results | In Accounts, Pull requests and Issues, the loading message clears before the rows, empty message or retry action fade in. A late answer for a hidden tab leaves the visible list alone. | `motion::ui_beat`, `motion::screen` |
| Artifacts | Retry shows Reading immediately. The error, empty message or document fades in when the request finishes. A comment refresh keeps the document and scroll position in place. | `motion-artifacts-retry`, `motion::ui_beat` |
| Connection and recovery | When the connection times out, the heading changes in place. Show details and Hide details share the same hit area as the error unfolds in a turn or the connection banner. A failed thread or folder read and its retry replace each other in place. Sidebar search clears the previous message before the current results appear. | `motion-search`, `motion::screen`, `motion::unfold` |
| Review guide | Previous and Next stay together above each excerpt. The old code clears before the next file fades in. Stack layers unfold under the summary. The swarm picker opens over the results and wipes back to its anchor. | `motion-pulls-guide`, `pulls::stack`, `widgets::below_picker` |
| Batch reviews | Each finished item makes room for its reviewer. Only the report requested by the open batch fades into the reader. | `motion-batch-review`, `motion::ui_beat` |
| Issues (N3) | as Pull requests: the Pull requests and Issues pill slides; the close card unfolds; an act or a thread start holds the page's buttons in place, dimmed, until GitHub answers and the page is read again, so a closed issue never offers Close again for a moment; the card goes as the issue shows closed; the answers are beats | `pulls::issues_view`, `motion::ui_beat` |
| Working section (N1) | a thread that starts working is one row travelling up out of its project into Working, and back down when it finishes, fails or needs you. A row crossing is lifted: it paints over the rows it passes (`paint_order`) and carries the raised surface under its words, there at once as it sets off so theirs never show through, fading after one `SNAP` (`motion::Motion::crossing`) | `sidebar::list::row`, `sidebar::threads::row_for`, `motion-working` |
| Thread groups (N1) | A thread joining or leaving a group travels above the rows it passes, just as it does in Working. The backing extends past both edges and fades out over neighbouring lines. When the project name displaces the time, the old line clears before the new one fades in. Reduce Motion skips the lift. | `sidebar::list::row`, `sidebar::threads::row_for`, `motion-groups` |
| Self-update (U6) | a machine's Update gives way to Updating in place as it is pressed; the card loses it when the fleet reports the machine on the commander's build (a beat on `Fleet`) | `machines::update` |
| Regions (N2, F6) | focus moves region to region and Rune's focus ring goes with it; the transcript draws its ring inside its edges | `a11y::step_region` |
| New project and Publish (N1) | GitHub's answers are beats (`motion::ui_beat`): whose account fills in after "Under", which stays put (the value is a screen of its own, so "Checking…" never shows through the choice); Publish's form and its published result are screens, the sheet resizing around them; a refusal rises in | `create::view` (screen, enter), `motion-publish` |
| Read aloud (N2) | Read aloud and Stop cross-fade their glyph in place, as any icon button does when it changes what it does (`parts::icon_button_at`); a reading ending gives Stop back to Read aloud as motion, though no input caused it. Dictate has no state of its own: the system runs dictation | `speech` |
| Quote (N2) | the toolbar over a settled selection floats in as a menu does (`FLOAT_IN`) and out when let go; the chip it leaves joins the composer's | `thread::quote` |
| Diagrams and math (N2) | A Mermaid diagram draws with its message. While a display formula renders, its TeX and Copy share a row that reserves space for the notation. A sum with limits gets more room than an ordinary equation. If rendering fails, the source stays readable and selectable. | `thread::markdown::code_card`, `math_height` |
| Right panel | its tabs' pill slides as the swarm's does | `parts::panel_tabs` |
| Edit project | The highlight follows the chosen icon. An invalid name shows a hint beside the label so the field and Save stay under the pointer. | `project-identity-edit`, `organize::identity` |
| Start a batch | Help for each result type replaces the previous text. The button keeps its width while the request runs. | `batch-start`, `captains::swarm::start` |
| Palette, menus, sheets | Menus float in and out. Batch and project dialogs rise over a fading scrim. The closing wipe keeps the same frost until the sheet disappears. | `widgets::text_sheet` |
| Onboarding | The drag strip follows the panel as the cover gives way to the steps. Going back brings Get started back at once. Each step rises 16 pt on `GLIDE` as the old step clears. The highlight slides to the next ledger row. Its second line cross-fades as the result comes in. | `motion::stage_in`, `onboarding::view::ledger` |
| Home | a thread new to the home rises in; one that moves between sections (it starts waiting on you, it stops running) is one row flying to its new place: each section keys its own rows (`home-running-thread-…`) and the thread is matched, so the row leaving never shares a key with the row arriving; the headline's count rolls | `home::row_for`, `home::swarm_row`, `motion::count` |
| Rail | The selection glides behind the five buttons and retargets on a second press. | `sidebar::rail::selected`, `SNAP` |
| Backdrop | The panel tint lifts off the prepared photo in Bayer order over 400 ms. Changing the theme or photo starts a new reveal. Folding the list keeps the settled print. Reduce Motion shows the photo at once. | `dither::resolve_print`, `PRINT_REVEAL` |

Left as they are, each with its reason (follow-ups):

- **Virtual lists land inserted rows at once** (Rune): a row the commander adds to the sidebar or
  the Inbox rises in, but the rows below it move down in one frame, where a plain growth stack
  grows the row open. Removals already close the gap on a spring. Asks Rune to grow inserted
  virtual rows open.
- **The fold** ("Worked for…") lands at once when a run finishes, as on main: Rune's growth stack
  holds the folded rows' room while they fade as the fold's head grows open, so the answer dips
  40 pt before it rises. It needs a collapse that fades and closes in one move (Rune, then the
  transcript).
- **A sheet leaving** uses `FLOAT_OUT`. The scrim leaves a little sooner on `EXIT`.
  Keep the sheet's tint and blur steady through the wipe. A confirmation over an open
  sheet uses a solid fill so the two never compete for the blur.

Checked against Rune `dev` 247b3eb (2026-12-11, 1,081 commits past our rev) with a probe crate
outside the workspace, both revs alike: an inserted virtual row moves the rows under it 48 pt in
one frame; a fold (a 20 pt head arriving above the answer as three 40 pt rows leave) sends the
answer 13.5 pt the wrong way first; a child pinned to a shrinking growth row's foot glides (7.5 pt
largest step). A Rune bump fixes neither of the first two; they need a change in Rune.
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
  pop, jump, reversal, remount or late wake, except the ones listed above and the design's own
  steps (pixel marks, live dither, status verbs), which carry `MotionIntent::STEP`/`CUT` or are
  allowed with their reason.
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
