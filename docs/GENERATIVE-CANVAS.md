# Canvas language

See the [gallery](canvas/gallery/) for examples.

## 1. Coordinates

Positions are relative to the canvas or the enclosing group. Use points
(`24`) or a share of the parent’s size (`40%`) for each coordinate.

## 2. Layout

### 2.1 Size

Set `w` and `h` in points or percentages. Omit them to use the block’s defaults.

### 2.2 Anchors

`at=x,y` places the top left corner of a node. Set `pin` to move another
point of the node there. Box pins are `tl t tr l c r bl b br`.
Use `at=id:pin` to attach to an earlier node. For example,
`at=east:42%+0,-28` places a label 28 points above the point 42% along
the strand named `east`.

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
frame budget of 400,000 operations. An expression that divides by zero or overflows gives 0.

### 3.4 Gallery examples

| Point | Resolution |
| --- | --- |
| Chip targets `chief:x`, `pr:ftll/412` | A `key` item; a chip's target is its last slot (§3.1). |
| List items `id:"Label"`, `a:b`, edges `a>b` | `key` items and words with `>` (§3.1). |
| Binding in positional text | Allowed in any slot (§3.1); no string interpolation. |
| Offsets `-24,0` | `go:b-24,0` and `east:42%-24,0` read as negative offsets. |
| Component arguments | Non-parameters go to the group; no inherited tone (§3.2). |
| Sources for disk, a host's queue, a move's progress, a swarm's spend; spark history | See the live bindings in §4.3. |
| Graph items as anchors (`at=tree:api`) | Name the item as the graph's child: `at=tree.api:c`. |
| A strand's child placed against its bounding box | Hang a strand's labels on its curve instead: `at=east:0%`, `east:100%`, `east:42%+0,-28`. |
| `field hole=` | Dropped; text over a field sits on a `panel`. |
| Labels over moving grain | Grain is knocked out under every block's words, padded 12 pt, by default. |
| `flow=@machine:forge.threads` | `flow` is relative speed: 1 is calm (3.5 % of the length a second), a bound count multiplies it up to 6, 0 holds the strand still. |

### 3.5 Errors stay local

A line that doesn't parse, names an unknown block or prop, breaks a bound, refers to a node that
doesn't exist, or uses a token reserved for something else (amber) is skipped: nothing of it is
applied, the lines around it still run, and a note with its line number goes in the document's
`notes`. An unfinished last line (the reply stopped mid-line) is dropped. A `define` whose body has
a bad line keeps its good lines. A fence that never closes ends with the message.

## 4. Blocks

Every block takes the common props: `at w h pin` (§2.2), `tone`, `alpha` (0..1), `enter exit via
delay` (§6), `for while` for anything that moves continuously, and `label` (what a screen reader
says; a text block's own words otherwise). Tones are tokens: `ink` `muted` `faint` `silver`
`copper` `sage` `live` `fail` `ok`; amber (`signal`) is reserved for queue chips (§5). Type styles
are tokens: `display title heading body label caption figure mono`.

Built so far: `text label tag metric panel rect group field strand grains say decide open`
(G1), `dial timeline slabs graph` and the shared chart painter (G2), and the decision blocks
`option compare whatif deadline waiting decided calm` (§4.4). A line naming a block that doesn't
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
(`ftll_chief` decisions, see the queue actions above), then draws the chip. A `say` chip is a quick reply, not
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

The [renderer](../blood/canvas/motion.blood) requests frames while a node
is arriving, changing or moving. Reduce Motion skips the transition and
shows the full path.

| Property | Effect |
| --- | --- |
| `delay` | Postpone the arrival by the given milliseconds. |
| `enter=draw` | Reveal a new path or strand over 1.2 seconds. This is the default for both. |
| `for` | Run continuous motion for 1 to 30 seconds, default 8 seconds. |
| `while` | Use a live condition in place of the time limit. |
| `flow` | Multiply the strand speed by a number from -6 to 6. Zero stops the flow. |
