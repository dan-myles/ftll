# The generative canvas

Construct mode is a conversation beside a canvas. The icon rail and the conversation with the
Construct (Iris, below) stay where they are. Iris draws the rest of the window, as it talks, from
a small catalog of house-style blocks: dither fields, particle strands, dials, slabs, graphs,
figures, labels and the one decision the screen asks for.

**It is a decision interface.** Iris can draw anything, but every composition is shaped as a
decision the user makes: the situation (just enough live state to judge), the options, what each one
changes (time, cost, risk, who waits) and whether it can be undone, Iris's recommendation and
why, then one explicit confirm. When nothing needs deciding, the canvas says so in one calm line
and shows only what would change that. Iris's first question for any canvas is "what does the user
need to decide, and what would they need to see to decide it well and fast?" (Dan, 2026-12-18:
"a general way for UI for ANYTHING, but it should be a decision interface really.")

The Construct owns the canvas. Iris writes a compact line language inside a fenced block of its
reply, the Construct compiles each finished line into a patch of a typed document, stores it and
sends it to every connected app, and each app draws the document natively with Rune. Nothing on
the canvas is code, nothing is HTML, and nothing on it acts without the person.

Contents: [1 How it feels](#1-how-it-feels) · [2 The model](#2-the-model) ·
[3 The language](#3-the-language) · [4 Blocks](#4-blocks) · [5 Actions](#5-actions-and-the-security-boundary) ·
[6 Motion](#6-motion) · [7 Performance](#7-performance) · [8 Protocol, storage and sync](#8-protocol-storage-and-sync) ·
[9 Iris's tools and skill](#9-iriss-tools-and-skill) · [10 What it replaces](#10-what-it-replaces) ·
[11 Code map](#11-code-map) · [12 Decisions](#12-decisions)

## 1. How it feels

**Opening.** The user presses ⌘0. The rail stays. The conversation sits on the left, 400 pt wide,
as it always does. To its right is graphite with a faint dither drifting across it: the canvas Iris
left last time, or, on a first open, the seeded "Today" composition (what runs, what waits on
them, the fleet), drawn from live blocks.

**Composing.** The user asks "Can the west coast take any of this load?". Iris starts answering, and
its reply carries a canvas block:

````text
Yes. I'd send one US feed west and keep Europe in Frankfurt.

```canvas
clear
ground drift
east = strand from=4%,62% to=100%,18% lanes=6 n=2400 flow=@machine:east.load
west = strand from=east:42% to=100%,72% n=500 tone=copper enter=draw
split = tag "1 feed west" at=east:42% tone=copper
east.l = label "East · 7 → 6 feeds" "3,500 → 3,000 events/s" at=78%,34%
west.l = label "West · 0 → 1 feed" "600/s available" at=74%,62%
go = decide notice:route-west
alt = say "Keep all 7 east"
```
````

The first line clears the last composition: its nodes fade out where they stood. As soon as the
`east` line ends, six silver strands draw in from the left and start to flow at the rate the east
machine reports. The copper strand peels off at 42 % of the way along. Labels rise 8 pt into place
as their lines land. Last come the two chips: "Route 1 US feed west", worded by the decision Iris
filed in the queue, and the quiet "Keep all 7 east". The transcript shows Iris's words and a small
"Drew on the canvas" marker where the block was.

**Changing.** The user asks "and if East drops to five?". Iris doesn't redraw; it moves what is
there:

```canvas
east -> lanes=5 via=glide
east.l -> "East · 7 → 5 feeds" "3,500 → 2,500 events/s"
west -> n=900
```

The strands glide from six lanes to five on the house spring, the label's words swap in place,
and the copper strand thickens. Nothing else moves.

**Moving the chat.** Iris wants the whole width for a rollout timeline:

```canvas
chat right w=360
rim = timeline from=-90deg to=200deg now=@run:t-412.progress at=8%,10% w=62% h=80%
```

The conversation glides to the right edge and narrows to 360 pt; the timeline grows in where it
was. The user drags the conversation back to the left. That choice is theirs: it holds on this
device until they pick "Use Iris's layout" from the conversation's grip, and Iris's next `chat`
line changes nothing they can see.

**Clearing.** "Thanks, that's all." Iris writes `clear` and the canvas empties to its ground
over 0.14 s. A still canvas draws nothing: no frames, no timers, until the next line arrives or a
live block's value changes.

**When a line is wrong.** Iris writes `west -> tone=amber`. Amber means only "waiting on you", so
the line is refused and nothing changes. The rest of the block runs. Iris sees the refusal, with
its line number and the reason, the next time it reads the canvas (`describe`) and in the result of
its next tool call.

## 2. The model

```text
  Iris's reply (streamed text)            ftll_canvas tool (describe, apply, clear)
        │  ```canvas lines                        │  the same language
        ▼                                         ▼
  ┌────────────── Construct (ftll-commander/src/canvas) ──────────────┐
  │ Stream: finds the fence, cuts finished lines (ftll-canvas::lang)  │
  │ Compiler: line → ops, checked against the catalog and the doc     │
  │ Store: one transaction per line: patch, document, source position │
  └──────────────┬────────────────────────────────────────────────────┘
                 │  SubscribeCanvas: snapshot, then patches
                 ▼
  ftll-client Store.canvas (Document, folded with Document::apply)
                 │
                 ▼
  ftll-ui chief/canvas.rs ──▶ ftll-canvas::view(document, chat El, live data) ──▶ Rune
```

- **The document is the model and the wire format.** Iris never sends it; it sends lines. Apps
  never see lines; they see the document and its patches.
- **One writer.** Only the Construct writes a canvas, in one place (`canvas::write`), whoever asked:
  a streamed line, a tool call, a person's Clear. Apps never write the document; the person's chat
  placement is the app's own state (§5.4).
- **One catalog.** `ftll-canvas::catalog` lists every block once: its name, its props with types
  and defaults, its doc line and its drawer. The compiler, `describe`, the skill text and the
  renderer all read that list. Adding a block is one file and one line there, and no protocol
  change: the wire carries a block's kind and props generically (§8.1).

### 2.1 Document

A document is a flat list of nodes in paint order, the chat's layout, the ground and the
definitions Iris made.

| Part | What it is |
| --- | --- |
| `revision` | Counts every committed patch, from 0 for an empty canvas. |
| `ground` | What lies under everything: `graphite` (flat), `drift` (a quiet dither that moves while the canvas does), `field` (a still dither), `none`. |
| `chat` | Where Iris wants the conversation: docked left or right at a width, or floating at a point with a size. |
| `nodes` | Each with a stable `id`, an optional `parent`, a block `kind`, positional `text`, `props`, an optional `act`, and the `rev` it last changed at. |
| `defines` | The components Iris made with `define`, as source, so `describe` can show them. |
| `notes` | The newest 32 refusals and warnings, each with its line and reason. |

**Ids.** `[a-z][a-z0-9_-]{0,31}`, joined by dots: `east.l` is the child `l` of `east`. A child is
placed, faded and removed with its parent. A path is at most 4 deep and 96 bytes. `chat` and
`ground` are reserved words, not ids.

**The chat is not a node anyone can write.** It is drawn by the app from its own conversation
view; the document holds only Iris's wish for its place. It is always drawn above every
generated node, is never transparent, and generated content can't take its pointer events.

### 2.2 Layout

The canvas is the window to the right of the rail. Iris doesn't know its size, so every place
can be written relative to it:

- `at=x,y`: the node's top-left corner (or the pin named by `pin=`), each coordinate in points
  from the parent's top-left (`24`) or a share of the parent's size (`40%`). Top-level nodes'
  parent is the canvas minus the chat when the chat is docked, or the whole canvas when it floats.
- `w=` and `h=`: points or shares; each block has a default size.
- `at=id:pin[+dx,dy]`: hang on another node. Pins are `tl t tr l c r bl b br` on its box, or a
  share along its path for blocks that have one (a strand, a path, a timeline): `at=east:42%`.
  An anchor must name a node created earlier, so layout is one forward pass over the list.
- `pin=`: which point of this node sits at `at` (default `tl`; labels hung on paths default `c`).

Layout is arithmetic over at most 400 nodes and never measures text: a text block wraps inside
its width and clips at its height. Layout runs once per patch, not per frame.

Narrow windows: below 900 pt of canvas, a docked chat keeps its width and the canvas behind it
scales its shares to what's left; below 640 pt the chat takes the full width and the canvas
shows behind it at 40 % opacity, still and unclickable.

## 3. The language

One statement per line. A statement is complete at its newline, and each complete line becomes
one patch, committed and on its way to every app before the next line has finished arriving.

### 3.1 Grammar

```text
line      := statement? comment?            comment := "#" any
statement := create | set | animate | remove | pulse | chat | ground | clear
           | define | end | use
create    := path "=" kind arg*             # make or replace the node
use       := path "=" name arg*             # an instance of a component
set       := path arg+                      # change props; lands at once
animate   := path "->" arg+                 # change props on a spring
remove    := "-" path ("," path)*           # exit, then gone, with its children
pulse     := "pulse" path                   # a one-shot emphasis
chat      := "chat" ("left" | "right" | "float") arg*
ground    := "ground" ("graphite" | "drift" | "field" | "none")
clear     := "clear" ("keep" path ("," path)*)?
define    := "define" name "(" param ("," param)* ")"   # body lines until "end"
param     := name ("=" value)?
arg       := value | key "=" value         # positional values fill the block's slots in order
path      := id ("." id)*                   id := [a-z][a-z0-9_-]{0,31}
value     := item ("," item)*               # two items make a point; more make a list
item      := number unit? | number "%" | word | string | ref | key | binding
           | "{" expr "}" | "$" name
key       := word ":" (word | number | string) (":" (word | number))*
                                            # notice:route-west, pr:ftll/412, approval:t1:a1,
                                            # api:"API schema"
word      := [a-z_.][a-z0-9_./>-]*         # tokens, ids, and edges such as cap>api
number    := "-"? digits ("." digits)?      unit := "pt" | "ms" | "s" | "deg"
string    := '"' (any but '"' and "\" | "\" any)* '"'
ref       := path ":" (pin | number "%") (("+" | "-") number "," number)?
                                            # go:b+0,8, go:b-24,0, east:42%
binding   := "@" source ":" id ("." field)?   e.g. @machine:east.load, @run:t-412.progress
```

Positional values fill the block's slots in order: `label "East · 7 feeds" "3,500 events/s"` sets
its title and its second line. A slot takes a binding as well as words, so Iris binds instead of
copying: `label "Web" @swarm:web.state`, `metric "CPU" @machine:forge.cpu`. A slot can also be
named: `metric "CPU" value=@machine:forge.cpu`. A chip's target is its last slot: `decide
notice:route-west`, `open "Open #412" pr:ftll/412`. A word that names a block's true-or-false prop
sets it: `say "Hold" primary`. Anything a block doesn't name is refused for that line.

### 3.2 Components

```canvas
define stat(name, value, note="")
  .k = text $name style=label
  .v = text $value style=figure at=0,20
  .n = text $note style=caption at=0,48
end
cpu = stat name="CPU" value=@machine:forge.cpu at=70%,8%
mem = stat name="Memory" value=@machine:forge.memory at=70%,24% note="of 64 GB"
```

Body lines start with `.`; `cpu = stat …` makes the group `cpu` with children `cpu.k`, `cpu.v`
and `cpu.n`. `$name` is replaced by the argument's value, so a parameter can carry text, numbers,
bindings and expressions. The Construct expands a component when it is used, so the document holds
plain nodes and apps never see `define`. At most 32 components, 24 body lines each, one level of
components inside a component, and 64 nodes per instance. Redefining a component changes later
uses only. Arguments that aren't parameters (`at`, `w`, `delay`, `stagger`, `enter`) go to the
group, which places and fades its parts together; parts don't inherit `tone` or `style`, so a
component passes them as parameters when it wants them shared.

### 3.3 Expressions

Braces hold a small expression for props that may move or vary per item:

```canvas
orbit = grains n=1800 x={.5 + .36*cos(t*.15 + i*.0035)} y={.5 + .36*sin(t*.15 + i*.0035)*.6} size={1 + 1.5*noise(i, t*.2)} tone=silver for=12s
pull = strand from=10%,70% to=96%,30% wobble={sin(u*6.28 + t)*8} n=1200
```

| Has | |
| --- | --- |
| Numbers and operators | `+ - * / % ^`, comparisons, `a ? b : c`, parentheses |
| Variables | `t` seconds since the node entered, `i` item index, `n` item count, `u` = i/n, `w` `h` the node's size, `$param`, `@binding` (its number) |
| Functions | `sin cos tan abs min max clamp floor fract sqrt pow lerp mix step smooth noise(x[,y[,z]]) hash(x) ease(name, x)` with easings `in out inout spring` |

It has no assignment, loops, strings, calls of its own, or way to read or write anything else.
The Construct checks an expression when its line compiles (at most 256 bytes and 64 operations);
each app compiles it once into a flat instruction list and runs it per item per frame inside a
frame budget (§7). An expression that divides by zero or overflows gives 0.

### 3.4 Notes from writing the gallery (G3)

G3 wrote sixteen canvases against this contract (`docs/canvas/gallery/`) before the parser
existed. What came of its review:

| Point | Resolution |
| --- | --- |
| Chip targets `chief:x`, `pr:ftll/412` | A `key` item; a chip's target is its last slot (§3.1). |
| List items `id:"Label"`, `a:b`, edges `a>b` | `key` items and words with `>` (§3.1). |
| Binding in positional text | Allowed in any slot (§3.1); no string interpolation. |
| Offsets `-24,0` | `go:b-24,0` and `east:42%-24,0` read as negative offsets. |
| Component arguments | Non-parameters go to the group; no inherited tone (§3.2). |
| Sources for disk, a host's queue, a move's progress, a swarm's spend; spark history | Added to `Source` (§4.3), no protocol bump; G2 reads them in `LiveData` and draws them. History comes through `Live::series`. |
| Graph items as anchors (`at=tree:api`) | Name the item as the graph's child: `at=tree.api:c`. The compiler accepts it; G2's layout resolves the spot. |
| A strand's child placed against its bounding box | Hang a strand's labels on its curve instead: `at=east:0%`, `east:100%`, `east:42%+0,-28`. |
| `field hole=` | Dropped; text over a field sits on a `panel`. |
| Labels over moving grain (coordinator) | Grain is knocked out under every block's words, padded 12 pt, by default. |
| `flow=@machine:forge.threads` | `flow` is relative speed: 1 is calm (3.5 % of the length a second), a bound count multiplies it up to 6, 0 holds the strand still. |

### 3.5 Errors stay local

A line that doesn't parse, names an unknown block or prop, breaks a bound, refers to a node that
doesn't exist, or uses a token reserved for something else (amber) is skipped: nothing of it is
applied, the lines around it still run, and a note with its line number goes in the document's
`notes`. An unfinished last line (the reply stopped mid-line) is dropped. A `define` whose body has
a bad line keeps its good lines. A fence that never closes ends with the message.

### 3.6 Where it runs

Only the Construct's own conversation draws. In any other thread a ```canvas fence is ordinary
text. In Iris's messages the app hides each canvas fence, including one still streaming, behind a
"Drew on the canvas" marker; the text remains in the message, so search and the rotation brief
still see it.

## 4. Blocks

Every block takes the common props: `at w h pin` (§2.2), `tone`, `alpha` (0..1), `enter exit via
delay` (§6), `for while` for anything that moves continuously, and `label` (what a screen reader
says; a text block's own words otherwise). Tones are tokens: `ink` `muted` `faint` `silver`
`copper` `sage` `live` `fail` `ok`; amber (`signal`) is reserved for queue chips (§5). Type styles
are tokens: `display title heading body label caption figure mono`.

Built so far: `text label tag metric panel rect group field strand grains say decide open`
(G1), `dial timeline slabs graph` and the shared chart painter (G2), and the decision blocks
`option compare whatif deadline waiting decided calm` (G1, §4.4). A line naming a block that doesn't
exist yet is refused with the list of blocks that do.

### 4.1 Primitives

| Block | Positional | Props | Notes |
| --- | --- | --- | --- |
| `text` | words | `style` (body), `align` | Wraps in `w`, clips at `h`. |
| `label` | title, second line | `style` | "Name · value" over a muted line, the studies' label. |
| `tag` | words | | A small pill on a strand or a dial, in its tone. |
| `rect` | | `r` corner (token: `key card sheet pill`), `fill`, `line` | |
| `circle` | | `fill`, `line` | |
| `line` | | `from to` (points or refs), `weight`, `dash` | |
| `path` | | `d` (`M L Q C Z` in shares of the box), `fill`, `line`, `trim` | `trim` animates drawing. |
| `image` | | `blob` (a blob id), `fit` | Bytes come over a lane, never inline. |
| `group` | | | Places and fades its children together. |
| `panel` | | `glass` (`frosted smoked solid`) | A frosted plate: what text sits on over a field. |

### 4.2 Signature blocks

| Block | Props | From the studies |
| --- | --- | --- |
| `field` | `mode` (`drift still`), `density` | The dither under a composition; a GPU slot of the dither engine. Text over it sits on a `panel`. |
| `strand` | `from to bend` (points or refs), `lanes`, `spread`, `n` (grains), `flow` (relative speed, 1 calm, up to 6; a number, binding or expression), `wobble` (expression) | The westbound strand: grains streaming along a curve. |
| `grains` | `n`, `x y size alpha` (expressions over `i u t`), `tone` | Any particle field: orbits, piles, clouds. |
| `dial` | `value` (0..1 or binding), `from to` (angles), `ticks`, `marks` (list of `angle:label`) | Turn the key, quiet hours. |
| `timeline` | `from to` (angles for a rim, or omit for a line), `now`, `events` (list of `share:label`) | Back to the reset. |
| `slabs` | `n`, `lift` (index lifted out), `depth`, `labels` | A shelf for the index. |
| `graph` | `nodes` (list of `id:label`), `edges` (list of `a>b`), `layout` (`tree flow radial`) | Swarm trees, routes. |
| `chart` | `spec` (an `ftll_chart` spec as JSON) or `series` + `kind` | Charts as VISUALS.md draws them. |
| `spark` | `values` (list or binding), `n` | A small trend line. |
| `metric` | name, value | `value` (number, string or binding), `unit`, `delta` | One figure in Geist Pixel. |

### 4.3 Live blocks

Any prop that takes a number or text can take a binding instead: `@machine:forge.load`. A
binding names a source by its id and a field; the app fills it in from data it already holds and
redraws only the blocks that use it when that data changes. Iris writes it once; the value keeps
itself current.

| Source | Id | Fields |
| --- | --- | --- |
| `thread` | thread id | `title status running waiting` |
| `run` | thread id | `progress elapsed tokens` |
| `swarm` | captain id | `name state running waiting spend history` |
| `machine` | machine id or name | `name online load cpu memory disk threads queue` (builds waiting on a build host) |
| `pr` | `project/number` | `state checks reviews` |
| `build` | build id | `state progress` |
| `queue` | `all` or an entry key | `waiting title` |
| `usage` | `today` | `tokens budget share` |
| `fleet` | `all` | `online offline running` |
| `move` | thread id | `progress state` (a thread moving to another machine) |

A new source or field is no protocol bump: an older app resolves it to nothing, and only a
Construct that knows it compiles a line naming it. Histories (`swarm history`, a `spark` over a
bound number) come through `Live::series`. A graph's items are anchors as children of the graph:
`at=tree.api:c`.

A binding that the app can't resolve (unknown id, a source this device can't read, data not
loaded) shows as blank text, as 0 in a number and as an idle strand. It never asks the
machine for anything.

### 4.4 Decision blocks

The forms G3 wrote the gallery in, adopted as they were.

| Block | Line | What it is |
| --- | --- | --- |
| `option` | `cmp.a = option "Give 8 GB" "Maps can spare it" time="2:13 → 1:56" waits="Maps, 9 min" undo=undoable recommended entry=notice:cache pick=1` | One choice: its title and why, what it changes as typed deltas (`time cost risk waits load data`, at least one), `undo` (`undoable`, `costly` or `one-way`, required) and Iris's pick. Its confirm answers `entry`'s option `pick` in the queue's own words; with no entry it says its title as a `say` chip does. |
| `compare` | `cmp = compare "Ship tonight or wait?"` then `cmp.a = option …`, `cmp.b = option …` | Two or three options side by side in its width. |
| `whatif` | `pull = whatif "Threads to atlas" stops="1:Forge 84%, atlas 30%","2:Forge 66%, atlas 41%" value=1 on=atlas prop=lanes entry=chief:spread-ios` | A control the person drags or scrubs across `stops`, each `value:projection`: Iris's projection shows at the stop, and with `on` and `prop` the stop's value previews on that node, on this device only. Only its confirm commits, answering the entry's option at the stop's index. |
| `deadline` | `due = deadline "If you do nothing" "iOS builds queue past 18:00" by="18:00"` | What happens if the user does nothing, and by when (`by` may be a binding). Amber, since it waits on them. |
| `waiting` | `held = waiting "Web and Mobile" @swarm:web.waiting` | Who waits on the decision, and on what. |
| `decided` | `trail = decided items="14:52 kept Europe in Frankfurt, as promised"` | The trail of earlier decisions on this canvas, each as written. The Construct keeps one itself, id `decided`: a confirm pressed through `canvas.act` adds its time and words there (the last five), and `clear` keeps it. |
| `calm` | `quiet = calm "Nothing needs you." "I'll bring it here if forge's queue passes 10."` | Nothing to decide: one line, and what would change that. |

Direct manipulation is preferred when it maps one to one onto the decision (drag a shelf, pull a
strand, scrub a rim, as in the studies): a `whatif` that `drives` the slab, strand or dial in
question. A drag only proposes; the confirm commits.

### 4.5 One decision in focus

Decisions (`option`, `compare`, `whatif`, `decide`, with what is drawn under them) are shown one
at a time. The one in focus is the one the user brought forward, else the one Iris marked `focus`,
else the newest. Each other decision waits as a small tag along the top-right; pressing a tag brings it
forward, and Iris can with `id focus=true`. Within the one in focus, the filled default is Iris's
recommendation, and never an option marked `one-way`, even when recommended: then nothing is
filled and the user picks explicitly.

The confirms of the decision in focus sit by the conversation, under its composer, left-aligned
(Paper's Construct study 01): the recommendation filled, the alternatives as hairline chips. A
whatif's steps are its alternatives. The field keeps the figure and the controls that only
preview (a whatif's track, an option's card); `Canvas::confirms` builds the chips for the host.

### 4.6 Defaults are the house style

The shortest line is already in style: `x = strand from=0,60% to=100%,20%` draws 600 silver grains
in four lanes with the house spread, enters by drawing along its path on `SETTLE`, and flows only
while something drives it. Colours, type, corners, materials and springs come from `ftll-design`
tokens; a line can choose among tokens and never give a raw colour, a font or a duration beyond
`delay`. Fields under text get a hole or a panel, so words stay readable.

## 5. Actions and the security boundary

The canvas is drawn by an AI next to buttons, so the rule is structural: **document content is
data, and the only things that cause an effect are the person's presses, mapped through one
function in the app to one of three effects.**

| Block | Line | What a press does |
| --- | --- | --- |
| `say` | `alt = say "Keep all 7 east"` | Sends exactly the words on the chip to Iris as the person's message. |
| `decide` | `go = decide notice:route-west` | Answers that decision-queue entry with the option shown, through the Inbox's own `queue.answer`. |
| `open` | `o = open "Open the iOS swarm" swarm:ios` | Opens that thread, swarm, machine, pull request or build in the app. |

The rules, and where each is enforced:

1. **No command in the document.** `canvas::Intent` has three variants (`Say`, `Decide { entry,
   option }`, `Open { target }`) and no field that can carry a command, a URL, a path or a script.
   An unknown intent kind decodes as inert. (Protocol type; wire test.)
2. **A decision's words aren't Iris's.** A `decide` chip's label is read from the queue entry the
   app holds (its options, its recommended one as the primary chip), never from the document.
   When that entry isn't in this device's queue (answered, unknown, not visible), the chip shows
   nothing and takes no press. An approval entry, or any entry with a command, detail or secret,
   opens the Inbox's card instead of answering, so the person reads the same card the Inbox shows.
   (`ftll-canvas` `act::chip` and `act::press`; security test.)
3. **What a `say` chip sends is what it shows.** The message is the chip's text, byte for byte,
   read again by the Construct from its own document. (`act::said`; security test.)
4. **Only a press acts.** Effects are made only inside a press handler (`on_press`, keyboard
   activation). Applying a patch, binding a value, an expression or an animation finishing never
   produces one (`Canvas::take` returns no effect type). A chip takes presses only after it has
   been drawn unchanged for 400 ms, so a chip can't be slid under a pointer that is about to click.
   (`Effect` has a private field, so only `act::press` makes one; arming in `act::press`.)
5. **Bindings read nothing new.** The app resolves a binding only from its own client store,
   which already holds just what this device's scopes allow; a binding never starts a request,
   and a source outside the closed list resolves to nothing. (`ftll-ui` `LiveData`, which holds
   only `&ftll_client::Store`; the `Live` trait has no way to ask a machine.)
6. **The person's own controls win.** The chat stays drawn above generated content and is never
   covered or made unclickable. A `say` press goes through `canvas.act`, which re-reads the node
   from the stored document at the revision the app showed, and refuses if it changed since.
   (`ftll-commander/src/canvas`; security test.)

7. **A drag never commits.** A `whatif`'s control changes only a step in the app (`Local`); pressing
   the control makes no effect. Its confirm (`act::confirm`) answers the queue entry's option at
   that step in the queue's words, or opens the card for an approval. (Security test.)
8. **An option's confirm is the queue's.** Its title and deltas are Iris's explanation; its
   confirm wears the entry's option words and answers through `queue.answer`. A one-way option is
   never the filled default. (`act::chip`; security test.)

Iris uses `decide` for anything that changes the fleet: it files the decision with its own tools
(`ftll_chief` decisions, CHIEF.md §7.2), then draws the chip. A `say` chip is a quick reply, not
an approval.

### 5.4 The chat's place

Iris's wish (`chat left|right|float …`) is in the document; the person's own drag or resize of the
conversation's edge is the app's, per device. The app merges them when it draws: the person's
placement wins until they choose "Use Iris's layout". The bounds live in one function
(`ftll-canvas::chat::place`): width at least 520 pt (40 % of a narrower canvas, never under 400 pt) up to the smaller of 560 pt and 45 % of the canvas; height
at least 60 % of the canvas or 420 pt; a floating chat stays fully inside the canvas. Construct
mode is full screen: the canvas is the whole window and the rail floats over its left edge, so a
conversation on the left starts 104 pt in, clear of it. Docked, the conversation lies on the field
with no panel: who speaks in a gutter (Iris's mark or "You"), Iris's words in 21 pt, then the
composer pill. Keyboard: ⌥⌘[ docks the conversation left.

## 6. Motion

Motion is declared; the app runs it on Rune's springs, keyed by node id, so a change mid-flight
springs on from where it is drawn. Views name an intent, never a duration, as DESIGN.md §20 says.

| Prop | Values | Default | Under Reduce Motion |
| --- | --- | --- | --- |
| `enter` | `rise fade grow draw none` | `rise` (8 pt, `ENTER`); `draw` for paths and strands | crossfade, no travel |
| `exit` | `fade sink none` | `fade` (`EXIT`) | crossfade |
| `via` (on `->`) | `glide snap settle` | `glide` (`GLIDE`) | lands at once |
| `delay` | 0 to 2000 ms | 0 | ignored |
| `stagger` (on a group or component use) | 0 to 200 ms per child | 0 | ignored |
| `for` (anything moving) | 1 s to 30 s | 8 s | holds the pose at `t = 0` |
| `while` | a binding that is true while it should move | none | holds |
| `pulse` statement | | `PRESS` | a tone change only |

- **Set or animate.** `east lanes=5` lands at once; `east -> lanes=5` springs. Text changes swap
  their words in place (`motion::words`). Geometry, colour and opacity spring; counts that change
  the number of grains add or remove grains at the ends of a strand, never re-deal them.
- **Continuous motion rests.** A strand's flow, a field's drift and an expression over `t` run
  while the node is visible, the window is visible, Reduce Motion is off, and either its `while`
  binding is true or less than `for` has passed since it entered or last changed. Then it holds
  its pose and asks for no frames. Live dither steps at 12 fps (`motion::LIVE_FPS`); grains run at
  the display rate.
- **Patches from the Construct animate.** The app marks a live patch as a beat (`Tx::animated`).
  The snapshot a subscription starts with, and the patches it replays to catch up, land at once.

## 7. Performance

Budgets, each measured in a release build on the Construct Mac. §7.2 has the numbers.

| Budget | Target | How it is met |
| --- | --- | --- |
| Apply a typical patch | < 1 ms | `Document::apply` finds nodes through an id index: O(ops). It never clones, lays out or shapes text. |
| Compile a line on the Construct | < 1 ms | One pass, no allocation per token beyond the output. |
| First paint of a fresh canvas | < 16 ms | Layout is one forward pass with no text measurement; each top-level node is a memo keyed by its `rev`, so a patch rebuilds only what changed. |
| Thousands of grains at display rate | 8.3 ms frame at 120 Hz with 6,000 grains | One live canvas per moving block, repainted from a clock without rebuilding the view; expressions compiled once; a per-frame budget. |
| At rest | 0 frames | No timer exists unless something moves (§6). |

**Caps.** 400 nodes, 256 KiB of document, 48 KiB per patch (the only bound on its ops), 8 KiB per line, 2,000
characters per text, 6,000 grains per canvas and 4,000 per block, 64 operations per expression,
32 components, 32 notes. A line that would pass a cap is refused, except grains: over the frame
budget (2 ms of CPU for all expressions), each moving block's grain count is scaled down
together, newest grains first, and restored when frames are short again.

### 7.2 Measured

G1's slice, 2026-12-18, on the Construct Mac (Apple silicon, shared with other builds), release
builds. `cargo run -p ftll-canvas --no-default-features --release --example budgets --
docs/canvas/gallery` prints the first four.

| What | Result |
| --- | --- |
| Compile a line on the Construct | p50 0.0011 ms, p99 0.018 ms (97 gallery lines) |
| Apply a line's patch | p50 0.0003 ms, p99 0.013 ms |
| Apply a typical patch (one node's prop) on a 200-node canvas | p50 under 0.0001 ms, p99 0.0001 ms (10,000 runs) |
| A streamed line, from the delta that finished it to its patch applied | p50 0.0011 ms, p99 0.013 ms |
| First paint of Construct mode with a composed canvas (the whole window, chat included) | 9.1 to 13.0 ms over six runs (`canvas-composed`, 2,279 instances); one cold first run of the session took 117 ms |
| Frames at rest | 0, measured: the canvas's own meter (`FTLL_CANVAS_METER=1`, polls that asked for another frame, once a second) over 12 s. Today, decision and calm ask for every frame while their strands flow and none from 8 s on (`for`); compare asks for none at all; the working layer asks while Iris's run lasts. A strand bound to a value nobody reports rests. Rune's own meter can't see these requests |
| Frame time with 6,000 grains moving (`canvas-grains`, 6,505 instances) | CPU mean 1.2 ms, p99 1.85 to 1.97 ms over three runs; first paint 10.1, 11.7 and 18.3 ms (one of three over 16 ms) |
| Tokens: the language against the same canvases as JSON ops | 1,966 against 7,020: 3.6× fewer (seven canvases; Opus 5.5's tokenizer through `count_tokens`) |
| Tokens before the first line paints | 1 to 3 for the first statement, after the fence's 3 |

**Live runs** (`scripts/canvas-live.sh`, 2026-12-18): a throwaway `ftll up`, the gateway added
as an OpenAI-compatible endpoint account (the BYOK path), the Construct's thread on its model,
asked in Construct mode "Should I ship the iOS checkout fix tonight or wait?". Times run from
sending the question.

| Model | Working layer | First text | First canvas line | Last patch | Lines, refused | Drew |
| --- | --- | --- | --- | --- | --- | --- |
| Sonnet 5.5 | 13 ms | 3.6 s | 3.6 s | 13.3 s | 4, 1 | title and context; no options (the fix isn't in the fleet) |
| Sonnet 5.5 | 76 ms | 5.3 s | 5.3 s | 15.3 s | 9, 0 | title, context, compare of two options, verdict |
| Sonnet 5.5 | 93 ms | 2.4 s | 2.4 s | 3.1 s | 3, 0 | title and context |
| Haiku 5.5 | 11 ms | 4.2 s | 13.2 s | 15.6 s | 9, 3 | options and a compare, with syntax slips; it reasons first |
| Haiku 5.5 | 25 ms | 5.2 s | none | none | 0, 0 | answered in the chat only |

The line to patch time is p50 0.45 ms, max 0.71 ms in every run. Sonnet opens the fence with its
first tokens, before any tool call, then patches the block as tools answer. Haiku reasons before
writing, draws later and makes more mistakes, so it is not the faster model here.

The earlier runs (55.4 s to the first line, and 15 to 47 s on 2026-12-18 before the endpoint)
ran on OpenCode's free fallback model, not Sonnet. FTLL's OpenCode starts with a cleared
environment and its own config, so the script's provider config never reached it, and a thread
with no model of its own fell back to `opencode/big-pickle`. That model reasons at length before
drawing. Its 12-line block from the first run is the scene `canvas-live`; the block took 394
tokens in the language against 1,010 as JSON ops (2.6×).

What the runs fixed: the brief says to start the block with `clear` (one run left the Today seed
underneath and overwrote its `wait` metric), it shows `compare`'s options as `cmp.a`/`cmp.b`
lines (Iris copied `compare (ship, wait)` from it), `text=` rewords a block's first slot, and in
a patch a bare word sets a flag or is refused rather than replacing an option's title
(`cmp.b -> recommended` once retitled it "recommended").

**Seeded run** (`FTLL_LIVE_SEED=1`): the throwaway fleet holds a `shop-ios` repo with the fix on
`fix/checkout-double-charge` (a disabled Pay button and an idempotency key, and a test marked
flaky) and the thread that made it, imported with its history. Sonnet 5.5, same question: first
canvas line 1.6 s, last patch 24.2 s, 6 lines, none refused. Iris drew the frame first, read the
repo between tool calls, then reworded the context with `b -> words=…` and added two options
(wait, recommended, and ship staged) with time, risk and undo from what it read. It did not find
the imported thread: `ftll_thread`'s `list` and `search` kept a thread agent, the Construct's
conversation included, to its own project. The Construct's conversation now lists (`scope=all`)
and searches every project, reading only; other agents keep their project. After that, in three
runs Iris found "Fix iOS checkout double charge" and used its facts (Sam's 9:00 review, the 10:00
release, 8 of 10 test runs): first canvas line 3.1–3.5 s, last patch 18.7–27.1 s, 6 to 11 lines.
The fullest drew a timeline to the review and the release, a compare of three options and a
deadline, none refused. One run wrote `waits=Sam's review` unquoted and lost its recommended
option to the refusal; the brief now shows quoted values and the refusal says to quote. Nothing
was bound: the seeded thread is idle with no PR, run or filed decision to bind to. Two options
with no compare were one decision only after this round: before, the newer (riskier) one took
focus and the recommended one became a tag.

**The whole loop** (`FTLL_LIVE_SEED=1 FTLL_LIVE_RUN=1 FTLL_LIVE_PRESS=1`): the fix thread is
also running (a real run on the gateway's model rerunning the flaky test) when Iris is asked;
then the driver presses the recommended option's confirm the way the app does (`act::press` on
its copy of the canvas, then `canvas.act`) and snaps the app on the live Construct before and
after (scene `construct-live` over `--realtime`). Sonnet 5.5, two runs:

| What | Run 1 | Run 2 |
| --- | --- | --- |
| Question to first canvas line | 4.0 s | 3.5 s |
| A press on a revision older than the option | refused: "That chip changed after it was pressed; look again." | refused, the same |
| Press to the Construct's answer | not timed | 7.2 ms |
| Press to the user's words in Iris's thread | 3.9 ms | 4.1 ms |
| Press to the `decided` trail on the canvas | (no trail yet) | 0.6 ms |
| Press to Iris's message in the fix thread | 13.2 s | 18.4 s |

After the press Iris redrew the canvas around the choice, kept the trail, bound the fix
thread's state (`@thread:<id>.running`, showing 1) and briefed the thread: replace the empty
test, check the idempotency key, stay local until the user approves a push. Options with no queue
entry confirm through `canvas.act` as the user's words.

**Choices** (`ftll_chief decide`): Iris files a decision only the user can make (a question, 2 to 4
options as `{title, changes}`, the recommended index) and gets its queue key (`choice:<id>`) back
at once, without waiting. It is a queue entry like any other: in the Inbox, answerable from any
device, kept across restarts. Iris wires each option with `cmp.a -> entry=choice:<id> pick=0`; a
patch that changes what a press answers makes the node again, so its confirm re-arms. A press
answers the entry with the entry's own option. The answer, wherever it was given, goes on the
canvas trail under the same lock and to Iris as the user's message. Only one of the choice's own
options answers it, the first answer stands, a key this Construct never filed is refused, and no
agent answers one (Construct included). One set of confirms per entry: a `decide` chip for an
entry the options already answer is refused, and the other way round. With a decision on the
canvas, loose body text flows after it, so the decision stays under the title.

| The entry route, live (Sonnet 5.5) | Run 1 | Run 2 |
| --- | --- | --- |
| Question to first canvas line | about 3 s | 2.4 s |
| Press to the answer | 8.0 ms | 7.5 ms |
| Press to the entry leaving the queue (the Inbox) | 8.2 ms | 7.8 ms |
| Press to the trail on the canvas | 1.0 ms | 1.1 ms |
| Press to the user's answer in Iris's thread | 4.5 ms | 4.4 ms |
| Press to Iris's message in the fix thread | 12.5 s | 11.8 s |
| A second answer | refused: "already answered" | refused |

The JSON side is the compact JSON of the ops each canvas compiles to, the least a JSON tool call
would carry. A component's use counts once in the language and once per part in JSON, which is
why `16-fleet` is 7.2× smaller. Time to first paint while streaming is dominated by the model: a
line paints one link round trip after its newline arrives (the Construct's work on it is under
0.02 ms), so at 60 tokens a second the first line of a block paints about 0.1 s after the fence
opens.

## 8. Protocol, storage and sync

### 8.1 Wire types (`ftll-protocol/src/canvas.rs`, protocol 156)

- `Document { revision, ground, chat: ChatPlace, nodes: Vec<Node>, defines: Vec<Define>, notes:
  Vec<Note> }`, with `apply(&mut self, &Patch)` and `check()` (structural bounds) as methods, so the
  Construct and the app fold patches the same way.
- `Node { id, parent, kind: String, text: Vec<String>, props: BTreeMap<String, Value>, act:
  Option<Intent>, rev }`. `kind` and prop names are strings: an app that doesn't know a block
  draws nothing for it, and one that doesn't know a prop ignores it. Adding a block or a prop is
  not a protocol change.
- `Value`: `Num`, `Pt`, `Pct`, `Ms`, `Deg`, `Pair`, `Text`, `Word` (a token), `Ref { node, pin,
  dx, dy }`, `Live(Binding)`, `Expr(String)`, `List`. Compact externally tagged JSON (`{"pct":
  40}`).
- `Binding { source: Source, id: String, field: String }`, where `Source` is a closed enum of the
  sources in §4.3; an unknown source decodes as `Unknown` and resolves to nothing.
- `Intent`: `Say`, `Decide { entry: String, option: Option<u32> }`, `Open { target: Target }`.
- `Patch { conversation, base, revision, ops: Vec<Op>, origin: Origin }` with `Op`: `Put { node }`,
  `Set { id, props, text, via }`, `Remove { ids }`, `Pulse { id }`, `Chat { place }`, `Ground {
  ground }`, `Clear { keep }`, `Define { define }`, `Note { note }`. `Origin` is `Line { item, line
  }`, `Tool`, or `Person`.
- `Request::SubscribeCanvas { conversation, after: Option<u64> }` → `StreamItem::Canvas(Down)`,
  where `Down` is `Snapshot(Document)` or `Patch { patch, replay: bool }`. A subscription starts
  with a snapshot, or with the patches after `after` marked `replay` when the Construct still has
  them, then live patches.
- Commands (`canvas.*`): `canvas.act { conversation, node, revision }` (operate; a `say` press),
  `canvas.clear { conversation }` (operate), `canvas.describe { conversation }` (read; the same
  text Iris gets). A `decide` press is the existing `queue.answer`; an `open` press sends nothing.

The conversation id is `chief` today: one canvas per Construct, carried across the chief thread's
rotations (CHIEF.md §9). A later Construct with several conversations gives each its own id.

### 8.2 Storage (`ftll-commander/src/canvas`, subject `canvas`)

| Table | Holds |
| --- | --- |
| `canvas_log` | Every revision's patch: the source of truth. Kept back to the newest checkpoint, and at least the newest 256 per conversation for subscriptions that resume. |
| `canvas` | One row per conversation: a checkpoint of the document as JSON at a revision, written every 32 revisions and when a message ends. Opening folds the log after it. |
| `canvas_sources` | Per Iris message item: how many bytes of its text were consumed, the line number, whether inside a fence. |
| `canvas_receipts` | Tool and command request ids and their outcomes, kept 7 days. |

- **One transaction per line.** The patch and the message's source position are written
  together (`Core::write`), then the canvas signal wakes the subscriptions. The document itself
  lives in memory and is checkpointed, so a streamed line costs one small row, not a rewrite. A
  Construct that dies mid-reply resumes the message from its stored position, so no line is
  applied twice and none is skipped. A refused line is stored as a note with its position.
- **The stream.** The Construct sees Iris's reply as its satellite's events arrive in the
  mirror (`Core::ingest`), before any app does. For the chief's current thread only, the canvas
  feeder hands each `item.text_appended` (and a whole `item.upserted` body, when a read-back
  replaces one) to `ftll-canvas::lang::Stream`, which finds fences and cuts finished lines.
- **Rotation.** The conversation keeps its canvas; only lines from the chief's current thread
  are compiled. A late line from a rotated-away session is ignored.
- **Idempotency.** A tool call or command under a request id applies once; a repeat gets the first
  outcome. `canvas.act` carries the revision the person saw.

### 8.3 Sync

Every app with read scope subscribes while Construct mode is open (and keeps the subscription for
a minute after, so returning is instant). Each patch is a few hundred bytes. The client folds it
into `Store.canvas` with `Document::apply`; a patch whose `base` isn't the client's revision makes
it resubscribe from its revision. Every connected app shows the same canvas within one link
round trip of the Construct committing a line.

## 9. Iris's tools and skill

`ftll_canvas` is one MCP tool with an `action`, answered only for the chief's thread (resolved
from the link, never from arguments):

| Action | Does |
| --- | --- |
| `describe` | The skill (`skill.md`), the catalog (every block with its props), the current canvas written back as language with its components, and the latest notes. |
| `apply` | Runs language source outside a reply: the same compiler, the same one-patch-per-line commits. Returns the new revision and any notes. |
| `clear` | Empties the canvas (keeps nothing). |

`chat`, `->` and the rest are statements of the language, so there is one way to draw. The skill
is `ftll-commander/src/canvas/skill.md` (G3): the grammar in brief, examples and the house rules.
`describe` leads with it, the Construct seeds it into the chief's Drive as `skills/canvas.md` at
each open (written again when a build carries new text), and the chief's per-turn instruction
tells Iris to draw in its reply and call `describe` first. The rules:

- Start from the decision: what does the user need to decide, and what would they need to see to
  decide it well and fast? Situation, options with their deltas and undo, the recommendation and
  why, the confirm. Nothing to decide: `calm`.
- One decision in focus; others wait as tags. Every option says what it changes before the user
  commits.
- Draw what the conversation is about; clear what it has moved on from.
- Text sits on ground or a panel, never over a moving field.
- Copper or sage marks the one thing that changes; everything else is silver and ink.
- Prefer moving what's there (`->`) to drawing it again.
- Keep the conversation where the person put it.

The chief's per-turn instruction block has one line: the canvas is Iris's, drawn in a ```canvas
block, with `ftll_canvas describe` first.

## 10. What it replaces

Construct mode was a thread view with an inspector (Today, Memory, Activity). It becomes the
canvas:

- **Today** becomes the seeded composition the Construct writes at first open, from live blocks,
  and whatever Iris draws after.
- **Memory** and **Activity** open as sheets from the conversation's header.
- **Pause** and **Resume** stay in the header.
- The sidebar's Construct card and ⌘0 open it as before. While it is open, the sidebar panel
  folds away so the rail, the conversation and the canvas have the window, as in the studies.

## 11. Code map

| Where | What |
| --- | --- |
| `ftll-protocol/src/canvas.rs` | Wire types, bounds, `Document::apply`, `check` |
| `ftll-canvas/src/catalog.rs`, `blocks/` | The one list of blocks: props, defaults, docs, drawers |
| `ftll-canvas/src/lang/` | `Stream` (fences, lines), the parser, the compiler, components |
| `ftll-canvas/src/expr.rs` | Expression compiler and evaluator |
| `ftll-canvas/src/view/` (feature `view`) | Layout, motion, the chat's place, the clock, drawing |
| `ftll-canvas/src/act.rs` | Presses to effects, arming |
| `ftll-commander/src/canvas/` | Subject, writer, feeder, subscription, tool, commands |
| `ftll-mcp/src/tools/canvas.rs` | The tool's spec |
| `ftll-client` | `Topic::Canvas`, `Store.canvas` |
| `ftll-ui/src/chief/canvas.rs` | The replacement screen, `LiveData`, presses to commands |

`ftll-canvas` builds without Rune when its `view` feature is off: the Construct uses its language,
catalog and checks, and never links the renderer.

## 12. Decisions

Made here (G1, 2026-12-18), on top of the settled direction:

- **Generic props on the wire, typed intents and bindings.** Blocks evolve without protocol
  bumps; the parts the security boundary rests on are closed types.
- **The Construct compiles.** Apps never interpret agent text, so every app shows the same canvas
  and the language can change without updating apps.
- **One canvas per Construct**, carried across chief rotations, rather than one per chief thread.
- **The person's chat placement is per device** and never written to the document.
- **Continuous motion rests** after `for` (8 s by default, 30 s at most) unless a `while` binding
  holds it on, so a canvas reaches zero frames even with Iris's ambient fields.
- **Decision chips take their words from the queue**, and approvals open the Inbox card.
- **Considered and set aside:** JSON as Iris's authoring format (about 3× the tokens, §7.2);
  JSON Patch paths (break when siblings move); a typed block enum in the protocol (every new block
  is a protocol bump); interpreting fences in each app (apps would disagree); one canvas per chief
  thread (the screen would blank at every rotation).
