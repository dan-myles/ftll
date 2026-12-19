//! The one list of blocks: what each is called, what it shows, the props it takes and their
//! kinds. The compiler checks lines against it, `describe` teaches it to Iris, and the renderer
//! draws by it. Adding a block is an entry here and a drawer in `view::blocks`.

/// What a prop holds, which decides how a line's value is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A plain number, or a live one, or an expression.
    Number,
    /// Points or a share (`24`, `40%`); a live or computed number reads as points.
    Length,
    /// `x,y` in lengths, or a reference to another node (`east:42%`, `go:b+0,8`).
    Point,
    /// Milliseconds (`120ms`, `1.5s`).
    Time,
    /// Degrees (`-90deg`).
    Angle,
    /// One of a fixed set of words.
    Word(&'static [&'static str]),
    /// One of [`TONES`].
    Tone,
    /// Words, or a live value shown as words.
    Text,
    /// A list of `share:label` or plain items.
    List,
    /// A number per item over `i`, `u` and `t`: an expression, a number or a live number.
    Field,
    Bool,
}

/// One prop a block takes.
#[derive(Debug, Clone, Copy)]
pub struct Prop {
    pub name: &'static str,
    pub kind: Kind,
    pub doc: &'static str,
}

/// What a press on the block may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    None,
    Say,
    Decide,
    Open,
}

/// One block.
#[derive(Debug, Clone, Copy)]
pub struct Block {
    pub name: &'static str,
    pub doc: &'static str,
    /// Names of its positional values, in order: strings become its text, anything else a prop.
    pub slots: &'static [&'static str],
    pub props: &'static [Prop],
    pub press: Press,
    /// Its size when a line gives none, in points.
    pub size: (f32, f32),
}

/// The colours a block may take, all design tokens. `signal` (amber) means "waiting on you" and
/// belongs to the decision queue's own chips.
pub const TONES: &[&str] = &[
    "ink", "muted", "faint", "silver", "copper", "sage", "live", "fail", "ok",
];

/// Type styles, all tokens.
pub const STYLES: &[&str] = &[
    "display", "title", "heading", "body", "label", "caption", "figure", "mono",
];

const fn p(name: &'static str, kind: Kind, doc: &'static str) -> Prop {
    Prop { name, kind, doc }
}

/// Every block takes these.
pub const COMMON: &[Prop] = &[
    p(
        "at",
        Kind::Point,
        "where its pin sits: x,y in points or %, or another node's spot",
    ),
    p("w", Kind::Length, "width"),
    p("h", Kind::Length, "height"),
    p("pin", Kind::Word(PINS), "which point of it sits at `at`"),
    p("tone", Kind::Tone, "colour token"),
    p("alpha", Kind::Number, "0..1"),
    p(
        "enter",
        Kind::Word(&["rise", "fade", "grow", "draw", "none"]),
        "how it arrives",
    ),
    p("exit", Kind::Word(&["fade", "sink", "none"]), "how it leaves"),
    p(
        "via",
        Kind::Word(&["glide", "snap", "settle"]),
        "how a change moves",
    ),
    p("delay", Kind::Time, "before it enters, up to 2s"),
    p(
        "stagger",
        Kind::Time,
        "between its children entering, up to 200ms",
    ),
    p(
        "for",
        Kind::Time,
        "how long it moves on its own, 1s to 30s (default 8s)",
    ),
    p("while", Kind::Number, "a live value: moves while it is not 0"),
    p("label", Kind::Text, "what a screen reader says"),
    p(
        "focus",
        Kind::Bool,
        "bring this decision into focus; the others wait as tags",
    ),
];

/// What an option may say it changes, in the order a card shows them.
pub const DELTAS: &[&str] = &["time", "cost", "risk", "waits", "load", "data"];

/// How far an option can be taken back.
pub const UNDO: &[&str] = &["undoable", "costly", "one-way"];

/// Blocks that are a decision the canvas puts in focus, one at a time.
pub const DECISIONS: &[&str] = &["option", "compare", "whatif", "decide"];

pub const PINS: &[&str] = &["tl", "t", "tr", "l", "c", "r", "bl", "b", "br"];

const POINT: Kind = Kind::Point;

/// The catalog.
pub const BLOCKS: &[Block] = &[
    Block {
        name: "text",
        doc: "Words that wrap in its width.",
        slots: &["words"],
        props: &[
            p("style", Kind::Word(STYLES), "type style (body)"),
            p("align", Kind::Word(&["start", "center", "end"]), "alignment"),
        ],
        press: Press::None,
        size: (320.0, 0.0),
    },
    Block {
        name: "group",
        doc: "Places and fades its children together; a component's use is one.",
        slots: &[],
        props: &[],
        press: Press::None,
        size: (0.0, 0.0),
    },
    Block {
        name: "label",
        doc: "\"Name · value\" over a muted second line: the studies' label.",
        slots: &["title", "note"],
        props: &[p("style", Kind::Word(STYLES), "the title's type style (heading)")],
        press: Press::None,
        size: (260.0, 0.0),
    },
    Block {
        name: "tag",
        doc: "A small pill on a strand or a dial, in its tone.",
        slots: &["words"],
        props: &[],
        press: Press::None,
        size: (0.0, 0.0),
    },
    Block {
        name: "metric",
        doc: "One figure in Geist Pixel with its name above.",
        slots: &["name", "value"],
        props: &[
            p("unit", Kind::Text, "after the value"),
            p("delta", Kind::Text, "a change beside it, such as +12%"),
        ],
        press: Press::None,
        size: (200.0, 76.0),
    },
    Block {
        name: "panel",
        doc: "A frosted plate: what text sits on over a field.",
        slots: &[],
        props: &[p(
            "glass",
            Kind::Word(&["frosted", "smoked", "solid"]),
            "material (frosted)",
        )],
        press: Press::None,
        size: (320.0, 200.0),
    },
    Block {
        name: "rect",
        doc: "A rectangle.",
        slots: &[],
        props: &[
            p("r", Kind::Word(&["key", "card", "sheet", "pill"]), "corner"),
            p("fill", Kind::Tone, "fill tone"),
            p("line", Kind::Tone, "outline tone"),
        ],
        press: Press::None,
        size: (120.0, 80.0),
    },
    Block {
        name: "field",
        doc: "A dither field: the ground of a composition. Text over it needs a panel or a hole.",
        slots: &[],
        props: &[
            p(
                "mode",
                Kind::Word(&["drift", "still"]),
                "drift moves while the canvas does",
            ),
            p("density", Kind::Number, "0..1 (0.6)"),
        ],
        press: Press::None,
        size: (480.0, 320.0),
    },
    Block {
        name: "strand",
        doc: "Grains streaming along a curve in lanes: the westbound strand.",
        slots: &[],
        props: &[
            p("from", POINT, "start"),
            p("to", POINT, "end"),
            p("bend", POINT, "a point the curve bends through"),
            p("lanes", Kind::Number, "parallel lanes (4)"),
            p("spread", Kind::Length, "distance between lanes (10)"),
            p("n", Kind::Number, "grains (600, at most 4000)"),
            p(
                "flow",
                Kind::Number,
                "speed in shares of its length per second (0.08); live values drive it",
            ),
            p(
                "wobble",
                Kind::Field,
                "sideways offset per grain in points, over u, i and t",
            ),
        ],
        press: Press::None,
        size: (0.0, 0.0),
    },
    Block {
        name: "grains",
        doc: "A particle field: each grain placed by expressions over i, u and t, in shares of its box.",
        slots: &[],
        props: &[
            p("n", Kind::Number, "grains (1200, at most 4000)"),
            p("x", Kind::Field, "0..1 across its box"),
            p("y", Kind::Field, "0..1 down its box"),
            p("size", Kind::Field, "grain size in points (1.4)"),
            p("fade", Kind::Field, "grain opacity 0..1"),
        ],
        press: Press::None,
        size: (480.0, 480.0),
    },
    Block {
        name: "dial",
        doc: "A graduated rim with a pointer. Angles run clockwise from the right.",
        slots: &[],
        props: &[
            p("value", Kind::Number, "progress from 0 to 1 (0)"),
            p(
                "readout",
                Kind::Word(&["percent", "off"]),
                "center percentage when a value is available, or off for a clock",
            ),
            p("from", Kind::Angle, "start (-225deg)"),
            p("to", Kind::Angle, "end (45deg)"),
            p("ticks", Kind::Number, "intervals (60, up to 180)"),
            p("marks", Kind::List, "quoted degree:label pairs"),
        ],
        press: Press::None,
        size: (400.0, 400.0),
    },
    Block {
        name: "timeline",
        doc: "A horizontal timeline. Give angles and a square box for a rim.",
        slots: &[],
        props: &[
            p("from", Kind::Angle, "start of the rim (-225deg)"),
            p("to", Kind::Angle, "end of the rim (45deg)"),
            p("now", Kind::Number, "progress from 0 to 1 (0)"),
            p("ticks", Kind::Number, "intervals (60, up to 180)"),
            p(
                "events",
                Kind::List,
                "quoted share:label pairs, such as \"25%:Ship\"",
            ),
        ],
        press: Press::None,
        size: (520.0, 88.0),
    },
    Block {
        name: "slabs",
        doc: "Stacked dithered shelves with one pulled forward.",
        slots: &[],
        props: &[
            p("n", Kind::Number, "shelves (6, up to 24)"),
            p(
                "lift",
                Kind::Number,
                "shelf to pull forward, counting from 1 at the top (0 for none)",
            ),
            p(
                "depth",
                Kind::Number,
                "projected depth as a share of height (0.16)",
            ),
            p("labels", Kind::List, "shelf names from the top"),
        ],
        press: Press::None,
        size: (460.0, 440.0),
    },
    Block {
        name: "graph",
        doc: "A directed graph. Anchor at 0% through 100% by node order.",
        slots: &[],
        props: &[
            p("nodes", Kind::List, "quoted id:label pairs (up to 64)"),
            p("edges", Kind::List, "quoted a>b links (up to 128)"),
            p(
                "layout",
                Kind::Word(&["tree", "flow", "radial"]),
                "top down, across or around the center",
            ),
        ],
        press: Press::None,
        size: (560.0, 320.0),
    },
    Block {
        name: "chart",
        doc: "A native chart. Supply a spec or a series of values with optional labels.",
        slots: &[],
        props: &[
            p("spec", Kind::Text, "quoted ftll_chart JSON"),
            p(
                "kind",
                Kind::Word(&["line", "bar", "area", "scatter"]),
                "chart type for series (line)",
            ),
            p(
                "series",
                Kind::List,
                "numbers, quoted label:value pairs or a live series",
            ),
        ],
        press: Press::None,
        size: (520.0, 300.0),
    },
    Block {
        name: "spark",
        doc: "A trend over a list of numbers or recent changes to one live reading.",
        slots: &[],
        props: &[
            p("values", Kind::List, "numbers or one live binding"),
            p("n", Kind::Number, "most recent readings to keep (64, up to 256)"),
        ],
        press: Press::None,
        size: (200.0, 56.0),
    },
    Block {
        name: "line",
        doc: "A straight connector between points or anchors. Without endpoints it spans its box.",
        slots: &[],
        props: &[
            p("from", Kind::Point, "start"),
            p("to", Kind::Point, "end"),
            p("weight", Kind::Number, "stroke in points (1.5)"),
            p("dash", Kind::Number, "dash length in points (0 for solid)"),
        ],
        press: Press::None,
        size: (180.0, 2.0),
    },
    Block {
        name: "circle",
        doc: "A circle centered in its box. Defaults to a silver outline.",
        slots: &[],
        props: &[
            p("fill", Kind::Tone, "fill tone"),
            p("line", Kind::Tone, "outline tone"),
            p("weight", Kind::Number, "outline width in points (1.5)"),
        ],
        press: Press::None,
        size: (80.0, 80.0),
    },
    Block {
        name: "path",
        doc: "Draw a path in shares of the box. Use M L Q C Z and absolute coordinates.",
        slots: &[],
        props: &[
            p("d", Kind::Text, "path data, up to 128 commands"),
            p("line", Kind::Tone, "stroke tone (silver)"),
            p("weight", Kind::Number, "stroke in points (2)"),
            p("fill", Kind::Tone, "fill tone"),
            p("trim", Kind::Number, "portion of the stroke to draw, 0..1"),
        ],
        press: Press::None,
        size: (260.0, 140.0),
    },
    Block {
        name: "image",
        doc: "An image already loaded from an artifact blob on this device.",
        slots: &[],
        props: &[
            p("blob", Kind::Text, "quoted SHA-256 blob id"),
            p(
                "fit",
                Kind::Word(&["contain", "cover", "stretch"]),
                "contain the image, crop to cover or stretch",
            ),
        ],
        press: Press::None,
        size: (360.0, 240.0),
    },
    Block {
        name: "say",
        doc: "A chip that sends its words to Iris as the person's message when pressed.",
        slots: &["words"],
        props: &[p("primary", Kind::Bool, "the one filled chip on the screen")],
        press: Press::Say,
        size: (0.0, 36.0),
    },
    Block {
        name: "decide",
        doc: "The chip for a decision-queue entry: its words are the entry's own option.",
        slots: &["entry"],
        props: &[p(
            "option",
            Kind::Number,
            "which of the entry's options (its recommended one)",
        )],
        press: Press::Decide,
        size: (0.0, 36.0),
    },
    // The decision interface (Addendum 2): a composition is a decision. These carry the
    // situation's choices, what each changes, and the person's commit through the queue.
    Block {
        name: "option",
        doc: "One choice: its title, why, what it changes (time cost risk waits load data), whether it \
              can be undone, and Iris's pick. Its confirm answers the queue entry in that entry's own \
              words; without an entry it says its title.",
        slots: &["title", "why"],
        props: &[
            p(
                "entry",
                Kind::Text,
                "the decision-queue entry it answers, such as chief:spread-ios",
            ),
            p("pick", Kind::Number, "which of the entry's options, from 0"),
            p(
                "time",
                Kind::Text,
                "what it does to time: \"-3 min\", \"until 19:10\"",
            ),
            p("cost", Kind::Text, "what it costs: \"$2\", \"40 GB\""),
            p("risk", Kind::Text, "what could go wrong"),
            p("waits", Kind::Text, "who waits, and how long"),
            p("load", Kind::Text, "what it does to a machine's load"),
            p("data", Kind::Text, "what it does to data"),
            p("undo", Kind::Word(UNDO), "undoable, costly or one-way (required)"),
            p(
                "recommended",
                Kind::Bool,
                "Iris's pick: the default focus, unless it is one-way",
            ),
        ],
        press: Press::Decide,
        size: (300.0, 0.0),
    },
    Block {
        name: "compare",
        doc: "Two or three options side by side (its children, such as cmp.a and cmp.b).",
        slots: &["title"],
        props: &[],
        press: Press::None,
        size: (0.0, 0.0),
    },
    Block {
        name: "whatif",
        doc: "A control the person drags across stops to preview the outcome Iris projected at each; \
              only its confirm commits, answering the entry's option at that stop.",
        slots: &["title"],
        props: &[
            p(
                "entry",
                Kind::Text,
                "the decision-queue entry; its options line up with the stops",
            ),
            p(
                "stops",
                Kind::List,
                "value:projection at each stop: \"2:Forge 66%, atlas 41%\"",
            ),
            p(
                "value",
                Kind::Number,
                "the stop shown first, from 0 (Iris's recommendation)",
            ),
            p("on", Kind::Text, "a node the drag previews on"),
            p(
                "prop",
                Kind::Text,
                "the prop of `on` set to the stop's value while dragging",
            ),
        ],
        press: Press::Decide,
        size: (420.0, 0.0),
    },
    Block {
        name: "deadline",
        doc: "What happens if the person does nothing, and by when.",
        slots: &["title", "outcome"],
        props: &[p("by", Kind::Text, "when: 18:00, tonight, or a live value")],
        press: Press::None,
        size: (420.0, 0.0),
    },
    Block {
        name: "waiting",
        doc: "Who waits on this decision, and on what.",
        slots: &["who", "what"],
        props: &[],
        press: Press::None,
        size: (360.0, 0.0),
    },
    Block {
        name: "decided",
        doc: "A compact trail of earlier decisions on this canvas, each with when and why.",
        slots: &[],
        props: &[p(
            "items",
            Kind::List,
            "\"14:52: kept Europe in Frankfurt, as promised\", newest last",
        )],
        press: Press::None,
        size: (360.0, 0.0),
    },
    Block {
        name: "calm",
        doc: "When nothing needs deciding: one calm line, and what would change that.",
        slots: &["line", "watch"],
        props: &[],
        press: Press::None,
        size: (520.0, 0.0),
    },
    Block {
        name: "open",
        doc: "A quiet chip that opens a thread, swarm, machine, pull request or build in the app.",
        slots: &["words", "target"],
        props: &[],
        press: Press::Open,
        size: (0.0, 36.0),
    },
];

/// The block called `name`.
pub fn block(name: &str) -> Option<&'static Block> {
    BLOCKS.iter().find(|b| b.name == name)
}

impl Block {
    /// The prop called `name`, its own or a common one.
    pub fn prop(&self, name: &str) -> Option<&'static Prop> {
        self.props.iter().chain(COMMON).find(|p| p.name == name)
    }
}

/// The catalog as Iris reads it in `describe`.
/// A live field's share of a whole, 0 to 1: a metric with `unit="%"` shows it as a percent.
pub const SHARE: &str = "a share 0-1";

/// What a live field's value is, in the words `describe` gives Iris, so a count is never shown
/// as a percent.
pub fn unit(source: ftll_protocol::canvas::Source, field: &str) -> &'static str {
    use ftll_protocol::canvas::Source as S;
    match (source, field) {
        (S::Thread | S::Swarm, "running" | "waiting") | (S::Machine, "online") => "0 or 1",
        (S::Queue, "waiting") => "a count for `all`, else 0 or 1",
        (S::Machine, "load") => "running runs, a count",
        (S::Machine, "threads") => "running threads, a count",
        (S::Machine, "queue") => "builds waiting, a count",
        (S::Machine, "cpu" | "memory" | "disk")
        | (S::Run | S::Build | S::Move, "progress")
        | (S::Usage, "share") => SHARE,
        (S::Run, "elapsed") => "seconds",
        (S::Run | S::Usage, "tokens") | (S::Usage, "budget") => "tokens, a count",
        (S::Swarm, "spend") => "dollars, the latest run",
        (S::Swarm, "history") => "dollars a run, a series",
        (S::Fleet, _) => "machines or runs, a count",
        _ => "words",
    }
}

/// The id of the trail the Construct keeps of what the user chose on the canvas; `clear` keeps it.
pub const TRAIL_ID: &str = "decided";

pub fn describe() -> String {
    let mut out = String::from("Blocks (every block also takes: ");
    out.push_str(&COMMON.iter().map(|p| p.name).collect::<Vec<_>>().join(" "));
    out.push_str(")\n");
    for b in BLOCKS {
        out.push_str(&format!("- {}", b.name));
        for s in b.slots {
            out.push_str(&format!(" <{s}>"));
        }
        out.push_str(&format!(": {}", b.doc));
        if !b.props.is_empty() {
            out.push_str(" Props: ");
            let props: Vec<String> = b
                .props
                .iter()
                .map(|p| format!("{} ({})", p.name, p.doc))
                .collect();
            out.push_str(&props.join("; "));
        }
        out.push('\n');
    }
    out.push_str(&format!(
        "Tones: {}. Styles: {}.\n",
        TONES.join(" "),
        STYLES.join(" ")
    ));
    out.push_str("Live values (`@source:id.field`; any number or text prop, and any slot, takes one):\n");
    for source in ftll_protocol::canvas::Source::ALL {
        let fields: Vec<_> = source
            .fields()
            .iter()
            .map(|f| format!("{f} ({})", unit(source, f)))
            .collect();
        out.push_str(&format!("- @{}:<id>.{}\n", source.name(), fields.join(", ")));
    }
    out
}
