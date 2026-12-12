# FTLL design system, version 5

## Lookout

A commander can have agents working on several machines. Lookout makes it easy to see which
ones are busy, which need an answer and what changed since you last looked.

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

Budget unchanged from v2 §7.1: 120 Hz, 8.33 ms frame, CPU p99 under 2 ms and GPU p99 under 4 ms
while streaming in the thread layout, and zero frames at rest.

Measured on the prototype (Apple M5 Max, release, headless, virtual clock at 120 fps, 1440×900@2x;
traces in `proto-v3/perf/`):

| Scenario | Frames | CPU p50 | CPU p95 | CPU p99 | Over 8.33 ms |
| --- | --- | --- | --- | --- | --- |
| Thread, reply streaming at 40 words/s + thinking strip (3 runs) | 359 each | 0.17–0.20 ms | 0.75–0.83 ms | 0.82–1.04 ms | 0 |
| Palette open over the thread (1 blur) | 119 | 0.33 ms | 0.78 ms | 0.95 ms | 0 |
| Onboarding hero, full reveal | 359 | 0.085 ms | 0.12 ms | 0.14 ms | 0 |
| Fleet at rest, 5 s | 599 | (none drawn) | | | 0 |
| Hero at rest after reveal, 6.6 s | 792 at rest | (none drawn) | | | 0 |
| Glyph field as Rune text (rejected path) | 239 | 0.11 ms | 3.05 ms | 3.19 ms | 0 |

GPU cost of the dither, measured as in §3.2: hero 0.54 ms, empty-state band 0.16 ms, Fleet meters
0.005 ms, thinking strip 0.001 ms, against an empty 2880×1800 pass of 0.02–0.03 ms. The hero is
the most expensive dither screen and spends at most 13% of the 4 ms GPU budget, only during its
1.4 s reveal.

What is not measured, plainly: GPU time for the rest of the frame (text, rects, the palette's
blur) and presentation on a real 120 Hz display. There is no window server in this session.
`scripts/perf-native.sh` from D1 remains the native proof. v3 removes all persistent blur, so the
glass cost D1 measured for v2 is the upper bound.

Rules added to v2 §7.2:

1. Dither draws only at effect slots through the one compositor; no `El::pixels` animation.
2. `Compositor::animating` is true only while a reveal runs. Live dither is stepped by `poll` at
   12 fps.
3. At most one full-width field per screen (onboarding only); in-app dither slots together cover
   under 10% of the window.
4. Dither slots are culled when clipped away (Rune skips slots whose scissor is empty).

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
thread's row redraws; one that lifts it to the top of its section moves its row inside the list,
also when it starts or stops waiting on you; one that lifts a thread in a closed fold only shifts
places (`sidebar::list::Keep`, all held to a rebuild by a seeded simulation). The sidebar
budgets: `cargo test --release -p ftll-ui --lib sidebar::`. The palette's: `cargo test --release -p ftll-ui --test it
palette::`.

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

## Layout during the Lookout rollout

## 17. The L frame and the rows (v4)

The user, on v3.2: "swarms and threads section and thread section is by project! like synara!
larger threads as well with branch etc and if a PR is going", "sidebar rail extending to the top
going across under ftll", then "the siderail should then turn and go UNDER the logo! like
beautiful design like synara!", "status indicators on the top right ... how synara does the
sidebar thread handling with TIME! but instead of time we are going to be having PROJECTS", and
"swarms and threads need some better styling". Each choice below won a blind round.

**The L** (`Frame::L`, `parts::l_frame`). The icon rail runs down the left and turns into the top
bar across the window: one solid surface (`well`), no seam. Inside it, under a 12 pt rounded
corner, the sidebar panel (over the frosted backdrop, §16) and the main column share one inset,
a hairline along its top and left round the corner, another between the two. Four variants were
judged: this one won, two separate insets came second, the title row inside the content wasted
48 pt, and frost on the L itself read as "materials backwards: loud chrome, flat sidebar"
(`window::{Inset, ChromeMaterial, TitlePlace}` keep the losers for the record).

**The top bar.** The traffic lights at (15, 17): the close button on the rail's column (centre
22), the row on the bar's centre line. Then the sidebar toggle (⌘B), Back and Forward (⌘[ and ⌘],
through the threads opened in this window), and, over the main column, the open thread's title
row. With the sidebar closed the panel slides away, the rail stays, and the bar carries the open
threads as tabs; the title row comes down atop the thread without its title.

**The rail** holds Inbox (an amber capsule counting what waits on you), Threads, Search, and
Settings at its foot. Settings opens a sheet (`settings`): Texture, the sidebar backdrop, how
threads group, and About FTLL. The settings unit grows it into the full screen.

**The sidebar panel.** The wordmark at its top-left, at the rows' text edge, a new-thread button
at its right (judged clearer than centred). Then two sections, each headed by a quiet glyph, its
name in `text::SECTION` (13/600, ink), its count and its actions; a hairline closes Swarms before
Threads (it beat plain labels, a glyph alone and fold chevrons). Under Threads the projects head
their rows as Synara's time headers do: the name alone, 12 pt, ink3, the rows straight beneath at
the same left edge.

**Rows** (threads and swarms alike). 48 pt, two lines: the title, and its state mark in the
trailing slot at the top right (the menu takes it under the pointer); then the second line, the
pull request (`parts::pr_badge`: the number in its state's colour, open green, merged violet,
draft quiet, closed red, and a 6 pt checks mark), the worktree, the words for what needs you, the
machine when it isn't home, and the time at its right end. A row with nothing else keeps its two
lines with the time alone ("5h"): judged calmer than folding to one line, where the time jumped
between lines. Swarms read "12 agents · 1 waiting on you", or "3 agents · 7 of 9 steps done" while nothing
waits (plain words, as H1 has them). Pull requests come from
`Sidebar::prs`, which only scenes fill until the protocol carries them (G2).

**The backdrop photographs** (`theme::photo`, `backdrop::{DARK_DEFAULT, LIGHT_DEFAULT}`). The
user, after a drawn temple and photographs printed in grey were rejected: "need it to be beautiful
like monocode". The sidebar prints a photograph the way Monocode prints its chat backgrounds (its
algorithm, MIT, ported natively): 2 by 2 blocks (a point each) through a 4 by 4 Bayer matrix,
each block the source colour pushed to full brightness or the floor (x0.08 on the dark ground,
x0.6 on paper), so a vivid picture becomes a glowing pixel print of itself; then Monocode's Haze,
its overlay about 30% lighter so the picture carries down the sidebar, baked into the alpha over
the panel. The user picked from a contact sheet of six: the Pillars of Creation (JWST, public
domain) in dark, Sounion's columns at sunset (rumer279, CC BY 2.0) in light. Settings offers
Theme default, Space (the generated horizon), each photograph and None. It renders once per theme
and size and is cached.

The list sits on one sheet of the panel colour (`theme::sheet`, `Theme::row_ground`), from the
wordmark's row down, its top fading in over 28 pt under the wordmark (`theme::sheet_fade`). Rows
and headers draw nothing of their own; only the selected row fills (in light the selection is laid
twice, so it holds over the frosted picture). The sheet's opacity is solved against the hardest
dot the picture can print at any size (`photo::dots`, every pixel lit and unlit at its row's fade:
the brightest in dark, the darkest in light), so every ink clears 4.6:1 while the picture shows
as much as that allows; `backdrop::tests` checks every pixel through it. (design-polish: v4 laid a
feathered wash per row, which over Sounion broke into a frosted pill per row and header; a blind
judge preferred the one sheet in both themes.)

**Sections, revised.** The rule between Swarms and Threads is gone at the user's word; the glyph,
the 13/600 name and the count stay. The gap from a section's header to its first row is one
token, `size::SECTION_GAP` (4 pt), Swarms to its first swarm as Threads to its first project, and
`audit::render::section_gaps` holds it to half a point in every scene.



## 18. The swarm page (hub-polish)

H1's page for a project's swarm: the Overview column, then the orchestrator's chat. The top bar
already names the swarm and its state, so the Overview doesn't repeat them.

- **Overview width.** About a fifth of the window (`hub::overview_width`): the sidebar's 280 at
  1180, 331 at 1440, at most 340, so the chat keeps the transcript's measure.
- **Head.** "Goal" in `FIGURE` `ink3`, the goal in `READ` `ink` (a prompt in `ink3` when there
  is none), then one `FIGURE` `ink2` line of where it stands: "3 agents · 1 waiting on you".
- **An alert** (paused or stopped) is a `glass::waiting` card under the head: why, in `UI`, and
  Resume or Dismiss.
- **Sections** head themselves as the sidebar's Swarms and Threads do: a quiet glyph, the name
  in `text::SECTION`, the count. Agents (`BOT`), Wakes (`CLOCK`), Session (`SERVER`).
- **Rows** are `parts::two_line_row`, the sidebar's 48 pt anatomy: the title with its state
  mark at the right, then a quiet meta line with a figure at its right end. An agent: "working ·
  this-mac". A wake: what became of it ("handled", "with the orchestrator", "didn't reach it"),
  or for several events the first of them ("… and 1 more", opening to each on a hairline); the
  queued wake says "wakes it next … queued". Session: "Turn 12 of 40", then "on this-mac ·
  model". They are their own alignment family (`audit::render::PANE_ROW_TRACE`).
- **Never started** (`hub-empty`): the chat's side says "Start a swarm" in `TITLE`, what an
  orchestrator does in `READ` `ink2` at 440 pt, and one primary Start swarm. The Overview has no
  Wake or Stop until it runs.

A blind judge, against Synara, picked this over H1's first page at 1440 live, 1440 paused, the
empty state, and (after the wake meta was made to clip before its time) at 1180.

## 19. The transcript's rhythm and the home (transcript-home)

**Rhythm.** A conversation reads as exchanges, not one column: a turn starts 40 pt clear of the
one before it (`thread::TURN_GAP`, above your message), the answer starts 20 pt under your
message, and inside an answer its parts keep the 16 pt row gap (tool lines 0, settled requests
4). The space sits on top of the lower row, as §11.2's anchoring fix needs. "Edit from here"
under your message is there when the message is under the pointer (`group_opacity`), not on
every message at rest. The "Worked for 6m 34s ›" fold over a hairline stays as Synara has it.

**Home** (`crate::home`, scene `home`): what the content area shows with no thread open, and
behind ⌘K. No card and no own bar in the L frame (its top bar holds the window).

- A headline of where things stand in `TITLE`: "2 waiting on you", "2 agents working" or "All
  quiet"; under it in `READ` `ink2` the rest ("2 agents working · on studio", or "12 threads in
  3 projects"); then the one primary, New thread (⌘N).
- Then, as the sidebar heads its sections (`parts::pane_heading`), Waiting on you (`INBOX`),
  Running (`SERVER`), Failed (`X`) and Recent (`CLOCK`), each up to five `parts::two_line_row`s.
  Only an approval or an answer, or a swarm with an agent asking or its brake tripped, waits on
  you; a failed thread has its own group. One number counts it
  (`sidebar::list::waiting_on_you`, from the list's cached index): the rail's badge, the dock's
  badge and the home's headline all show it, and Waiting on you lists those swarms and threads.
  Once H4's decision queue is in the store, that count and the list read its entries, one
  source. Each row has the title and
  its mark, then the project and what it needs or where it works, the time at the right. A row
  opens its thread; past five, "N more in the sidebar".
- With no project yet: "Start with a project", one sentence, Choose folder….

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

Two compound forms cover most of the app:

- **Swap** (`motion::swap(key, form, child)`): one thing changing form in place. The old form
  fades out where it was on `EXIT` while the new one fades in on `ENTER`; neither travels. A
  thread row's second line as its state changes, send becoming queue or steer, writing becoming
  thinking, an approval becoming "Allowed once".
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
   shapes fade instead of flying, counts change in place, live dither holds one pose, labels
   don't decode. `motion::tests` plays every beat in both modes.
3. **Input is never delayed.** The action happens now and the motion follows. No entrance waits
   (`enter_delay` only on the onboarding hero's card, under a reveal nobody acts on), and a
   motion that made the app feel slower was cut (the fold, §20.5).
4. **Zero frames at rest.** Live dither steps at 12 fps only while visible work runs.
   A covered thread and the still pose under Reduce Motion keep no activity timer.
   `design::scenes_at_rest_draw_nothing...` and `motion::tests::every_motion_scene_comes_to_rest...`
   hold it.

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
  (`waits_on`); a list or page read fresh is a first value and lands at once.

Not beats: streamed text (it has its own word reveal), usage, settings, snapshots, a first value,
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
  together, so it never shimmers; its edges hold. When the dream ends the field stops where it is;
  under Reduce Motion it never moves. GPU only; the view rebuilds at 12 fps like the thinking strip.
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
| Inbox | decisions arrive and leave, the count rolls; the next decision replaces the answered one in place, at once | beats on `Queue`, the same rows, `queue::view::decision` (replace) |
| Transcript | tool calls and replies arrive (growth rows open), writing and thinking cross-fade | beats on `ItemUpserted`, `thread::live` (swap) |
| Subagent card | When a card keeps its result visible, the result follows the prompt as it unfolds. The prompt clears as its slot closes so the two lines never cross. The space between them folds with the prompt. | `thread::items::subagent`, `fold_glide` on `SNAP` |
| Approvals | the card rises into place; answered, it fades where it stood as its one line fades in | `motion::rise`, `approvals::card::settled` (swap) |
| Composer | send, queue and steer cross-fade their glyph; stop arrives beside send with a run and leaves with it | `parts::send_disc`, `composer::pickers` |
| Main column | Settings, Machines, a swarm, the Inbox and a thread replace each other as screens; each Settings page too. The thread's bar names another thread at once, and cross-fades a new title of the open one | `app::view`, `settings::view`, `thread::bar` |
| Swarm page | its tabs' lit pill slides between Chat, Memory and Board; the overview and the Memory index replace each other as screens; agents rise in | `parts::panel_tabs`, `hub::view`, `hub::overview` |
| Board | tasks and posts rise in, move when they change place, fade when they leave the view; a task's words cross-fade when its status changes (a grant landing, a lease taken); the list and a task's detail replace each other as screens | `hub::board::view` (enter, swap, screen) |
| Add a machine over SSH (P2) | the sheet's forms are screens: the form, the steps while it adds, how it ended (a title and its lead never cross-fade); each step the commander reports rises in, its words cross-fade as it lands, the thinking strip fades as it goes; a failure's fix rises in | `machines::ssh` (screen, enter, swap, appear) |
| Batch view (H10) | an open batch is a place: a "Batch" crumb at the end of the swarm's tabs the lit pill moves to, and any other tab leaves it; while it runs the landed count rolls and items' words cross-fade; settled, the summary takes the standing line's place at once and the report rises in | `captains::swarm::view`, `hub::memory::tabs`, `captains::view::tabs` |
| Thread move (H9) | the move card rises in above the composer; its progress steps as the fleet reports; moving, moved and couldn't are its forms, each its own screen (the new rises in, the old goes at once) | `machines::transfer::line` |
| Backups (P3) | "Back up now" and "Backing up" swap in place; a finished backup's row rises into Kept, as a beat when the commander answers | `settings::backups` (swap, enter), `motion::ui_beat` |
| Diagnostics | A visible machine's check makes room for its findings as the card opens. Changed sentences fade in, and each verdict has its own mark. A failed check stays in the card so a second banner never pushes the page down. | `settings::diagnostics`, `motion-diagnostics` |
| Prompt links | The machine picker springs in on an opaque panel, even when the project list arrives late. It wipes shut so the two lists never show through each other. The new row can arrive first. The matching reply opens the thread with its draft focused and unsent. | `motion::ui_beat`, `motion-prompt-link` |
| Segmented controls | the selection is one pill under the segments that springs to the segment picked on `SNAP` (every one of them: the Board's view and sort, Settings' pickers, the Pull requests filter and merge method). Each segment is as wide as its name in bold, so picking one never resizes the others; one element moving, not a hand-over, so a long slide starts from where the pill was drawn | `parts::segmented_on`, `parts::segmented_with` |
| Tab strips | the selected tab's rule is one element under the strip that springs to the tab picked; tabs keep their bold width | `parts::tabs`, `parts::tabs_within` |
| Pull requests (N3) | the filter's pill and the tabs' rule slide; the Conversation, Checks and Files tabs keep one header between them; the merge and close cards unfold; an act on its way holds the page's buttons in place, dimmed, until GitHub answers and the page is read again, so a merged pull request never offers Merge again for a moment; the answer's words cross-fade ("Approving" to "Approved"), the review lands in the conversation, the cards close as the state turns Merged, and a merged pull request leaves the open list, each as a beat (`motion::ui_beat`) | `pulls::view`, `motion::unfold`, `motion::ui_beat` |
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
| Palette, menus, sheets | unchanged: `FLOAT_IN` and `FLOAT_OUT` already speak the language | |
| Onboarding | a step is a screen: the new one rises 16 pt on `GLIDE`, the old one goes at once (a fade let two pages of text show through each other); the ledger's lit row is one shape that slides down to the next step (`matched`); a step's second line cross-fades from what it is doing to what it found | `motion::stage_in`, `onboarding::view::ledger` |
| Home | a thread new to the home rises in; one that moves between sections (it starts waiting on you, it stops running) is one row flying to its new place: each section keys its own rows (`home-running-thread-…`) and the thread is matched, so the row leaving never shares a key with the row arriving; the headline's count rolls | `home::row_for`, `home::swarm_row`, `motion::count` |
| Backdrop | unchanged: no life at rest. A drifting backdrop would burn frames for decoration; the dream band is where the machine layer is alive | |

Left as they are, each with its reason (follow-ups):

- **Virtual lists land inserted rows at once** (Rune): a row the commander adds to the sidebar or
  the Inbox rises in, but the rows below it move down in one frame, where a plain growth stack
  grows the row open. Removals already close the gap on a spring. Asks Rune to grow inserted
  virtual rows open.
- **The fold** ("Worked for…") lands at once when a run finishes, as on main: Rune's growth stack
  holds the folded rows' room while they fade as the fold's head grows open, so the answer dips
  40 pt before it rises. It needs a collapse that fades and closes in one move (Rune, then the
  transcript).
- **A growing transcript row lays its contents out at once**: the thinking strip under an
  answered card moves with the row's height instead of gliding. Not Rune's: a child at the foot
  of a plain growth row glides with it. It is the transcript's own layout; `animate_layout` on
  that row is the transcript owner's call.

- **A sheet leaving** (every `float_layer`: sheets, confirms): its frosted glass blurs what is behind
  it, the fading scrim too, so what sits under the glass dips about a tenth in value for three
  frames on the way out. The scrim now leaves ahead of the glass (`EXIT` against `FLOAT_OUT`),
  which made the dip smaller; it can't be seen in strips. Gone for good only if the glass stops
  sampling the scrim while it leaves (a material change). `motion-named-swarm` allows it by name.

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
- `the_common_moments_spring_without_snapping`: the palette, the right panel, the sidebar folding,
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
