//! Drawing a document with Rune: the app's side of the canvas.
//!
//! The host keeps one [`Canvas`] per conversation. It calls [`Canvas::take`] after each patch it
//! applies, [`Canvas::poll`] each frame, and [`Canvas::view`] to build the screen with its own
//! conversation view as the chat. A still canvas asks for no frames.

mod blocks;
pub mod chart;
mod chat;
mod confirms;
mod layout;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ftll_design::theme::{Theme, brand, dither, motion, space};
use ftll_protocol::canvas::{ARM_MS, Binding, Document, Ground, Node, NodeId, Op, Patch, Value, Via};
use ftll_protocol::queue::Entry;
use rune::{El, Transition, Tx, el};

pub use chat::{Hold, place as chat_place};

use crate::act::Effect;
use crate::expr::Program;

/// Live data the host fills bindings from: only what its own link already holds.
pub trait Live {
    fn number(&self, binding: &Binding) -> Option<f32>;
    fn text(&self, binding: &Binding) -> Option<String>;
    /// A decoded blob the host can already display. This must never start a fetch.
    fn image(&self, _id: &ftll_protocol::lane::BlobId) -> Option<rune::Image> {
        None
    }
    /// A history, oldest first (a swarm's `history`, a spark over a bound number). None by default.
    fn series(&self, _binding: &Binding) -> Option<Vec<f32>> {
        None
    }
}

/// No live data: every binding reads blank.
pub struct NoLive;

impl Live for NoLive {
    fn number(&self, _: &Binding) -> Option<f32> {
        None
    }
    fn text(&self, _: &Binding) -> Option<String> {
        None
    }
}

/// The clock moving blocks paint at: setting it repaints their canvases alone.
#[derive(Debug, Clone, Default)]
pub struct Clock {
    rev: rune::LiveRev,
    secs: Arc<AtomicU64>,
}

impl Clock {
    fn set(&self, secs: f64) {
        self.secs.store(secs.to_bits(), Ordering::Release);
        self.rev.bump();
    }

    fn get(&self) -> f64 {
        f64::from_bits(self.secs.load(Ordering::Acquire))
    }

    fn rev(&self) -> &rune::LiveRev {
        &self.rev
    }
}

#[derive(Debug, Clone)]
struct Seen {
    rev: u64,
    /// App time it entered or last changed.
    since: f64,
    /// Wall time of the same, for arming chips.
    at: Instant,
    via: Option<Via>,
    /// Whether its first drawing should play its entrance.
    fresh: bool,
}

/// Compiled expressions by node and prop, with the node revision they were compiled at.
type Programs = HashMap<(NodeId, String), (u64, Option<Rc<Program>>)>;

/// One conversation's canvas on this device.
#[derive(Default)]
pub struct Canvas {
    clock: Clock,
    seen: HashMap<NodeId, Seen>,
    hold: Option<Hold>,
    moving: HashSet<NodeId>,
    now: f64,
    /// Whatif steps the person dragged to, until they confirm or Iris changes the whatif.
    steps: HashMap<NodeId, usize>,
    /// The decision the person brought forward.
    focus: Option<NodeId>,
    /// Compiled expressions by node, prop and revision.
    programs: RefCell<Programs>,
    /// Changes to scalar bindings, only for sparks currently on this canvas.
    histories: RefCell<HashMap<NodeId, blocks::spark::History>>,
    meter: Meter,
}

/// How often the canvas asked for frames of its own: [`Canvas::poll`] calls, and those that
/// asked for another frame (a moving block or the working layer). Rune's frame meter counts
/// only its own animations, so a canvas at rest is checked here: `wakes` stays put.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Meter {
    pub polls: u64,
    pub wakes: u64,
}

/// What the person does on the canvas that stays on this device until they commit: the step a
/// whatif is dragged to, and which decision is in focus.
#[derive(Debug, Clone, PartialEq)]
pub enum Local {
    Step { node: NodeId, step: usize },
    Focus(NodeId),
}

/// What the host gives a frame.
pub struct Frame<'a, S> {
    pub theme: &'a Theme,
    /// The canvas, right of the rail, in points.
    pub size: [f32; 2],
    pub live: &'a dyn Live,
    /// The decision queue as this device has it.
    pub queue: &'a [Entry],
    /// The conversation, drawn where the chat goes.
    pub chat: El,
    pub on_effect: fn(&mut S, Effect),
    pub on_hold: fn(&mut S, Option<Hold>),
    /// A [`Local`] change: the host hands it to [`Canvas::local`].
    pub on_local: fn(&mut S, Local),
    /// What Iris is doing before its reply's first canvas line ("Calling a tool"): the canvas
    /// shows it moving, so the person sees work start within a second. `None` once Iris draws.
    pub working: Option<String>,
    /// The focused decision's confirms go by the conversation ([`Canvas::confirms`], which the
    /// host draws there), not on the field (Paper's Construct studies).
    pub confirms_by_chat: bool,
    /// The band along the canvas's top that the host's floating controls cover: the waiting
    /// decisions' tags go below it.
    pub top_clear: f32,
}

/// How a node moves on this frame.
pub(crate) struct Motion {
    pub since: f64,
    pub entering: bool,
    pub moving: bool,
    /// `t` for a node that holds still.
    pub rest_t: f32,
}

pub(crate) struct Ctx<'a> {
    pub theme: &'a Theme,
    pub live: &'a dyn Live,
    pub queue: &'a [Entry],
    pub clock: &'a Clock,
    pub size: [f32; 2],
    /// How much of each block's grains fit the frame budget, 0..1.
    pub scale: f32,
    /// Boxes of words on the canvas, in canvas points: grain is knocked out under them so text
    /// stays readable over a moving field without Iris asking.
    pub holes: Vec<[f32; 4]>,
    /// The decisions' confirms are drawn by the conversation, not in their blocks.
    pub docked: bool,
    canvas: &'a Canvas,
    primary: Option<&'a NodeId>,
    index: HashMap<&'a NodeId, usize>,
}

impl Ctx<'_> {
    pub fn number(&self, v: Option<&Value>) -> Option<f32> {
        match v? {
            Value::Num(n) | Value::Pt(n) => Some(*n),
            Value::Pct(p) => Some(p / 100.0),
            Value::Ms(ms) => Some(*ms),
            Value::Live(b) => self.live.number(b),
            Value::Expr(src) => {
                let p = Program::compile(src).ok()?;
                Some(p.eval(&crate::expr::Vars::default(), &self.values(&p.bindings)))
            }
            _ => None,
        }
    }

    pub fn values(&self, bindings: &[Binding]) -> Vec<f32> {
        bindings
            .iter()
            .map(|b| self.live.number(b).unwrap_or(0.0))
            .collect()
    }

    pub fn program(&self, node: &Node, prop: &str) -> Option<Rc<Program>> {
        let Value::Expr(src) = node.props.get(prop)? else {
            return None;
        };
        let key = (node.id.clone(), prop.to_owned());
        let mut cache = self.canvas.programs.borrow_mut();
        if let Some((rev, p)) = cache.get(&key)
            && *rev == node.rev
        {
            return p.clone();
        }
        let p = Program::compile(src).ok().map(Rc::new);
        cache.insert(key, (node.rev, p.clone()));
        p
    }

    pub fn seed(&self, node: &Node) -> f32 {
        crate::expr::hash(self.slot_id(node) as f32, 0.0, 0.0) * 100.0
    }

    pub fn slot_id(&self, node: &Node) -> u32 {
        dither::id::CANVAS + 1 + self.index.get(&node.id).copied().unwrap_or(0) as u32
    }
}

/// The CPU budget for every moving block's expressions on one frame, in instructions.
const FRAME_BUDGET: usize = 400_000;
/// How long a block moves on its own when it says nothing, and at most.
const MOVE_FOR: f32 = 8.0;

impl Canvas {
    /// Notes what `doc` changed, after the host applied a patch (`patch`, or `None` for a
    /// snapshot, which lands at once).
    pub fn take(&mut self, doc: &Document, patch: Option<&Patch>, now: f64) {
        self.now = now;
        let histories = self.histories.get_mut();
        if let Some(patch) = patch {
            for op in &patch.ops {
                if let Op::Put { node } = op {
                    histories.remove(&node.id);
                }
            }
        } else {
            histories.clear();
        }
        let via_of = |id: &NodeId| {
            patch.and_then(|p| {
                p.ops.iter().find_map(|op| match op {
                    Op::Set { id: i, via, .. } if i == id => *via,
                    _ => None,
                })
            })
        };
        for node in &doc.nodes {
            match self.seen.get_mut(&node.id) {
                Some(seen) if seen.rev == node.rev => {}
                Some(seen) => {
                    // Iris changed it: a step dragged on the old version no longer applies.
                    self.steps.remove(&node.id);
                    seen.rev = node.rev;
                    seen.since = now;
                    seen.at = Instant::now();
                    seen.via = via_of(&node.id);
                    seen.fresh = false;
                }
                None => {
                    self.seen.insert(
                        node.id.clone(),
                        Seen {
                            rev: node.rev,
                            since: now,
                            at: Instant::now(),
                            via: None,
                            fresh: patch.is_some(),
                        },
                    );
                }
            }
        }
        if self.seen.len() != doc.nodes.len() {
            let ids: HashSet<&NodeId> = doc.nodes.iter().map(|n| &n.id).collect();
            self.seen.retain(|id, _| ids.contains(id));
            histories.retain(|id, _| ids.contains(id));
            self.programs.borrow_mut().retain(|(id, _), _| ids.contains(id));
        }
        self.clock.set(now);
    }

    /// A step dragged to, or a decision brought forward.
    pub fn local(&mut self, change: Local) {
        match change {
            Local::Step { node, step } => {
                self.steps.insert(node, step);
            }
            Local::Focus(node) => self.focus = Some(node),
        }
    }

    pub fn meter(&self) -> Meter {
        self.meter
    }

    pub fn hold(&self) -> Option<Hold> {
        self.hold
    }

    pub fn set_hold(&mut self, hold: Option<Hold>) {
        self.hold = hold;
    }

    /// Keeps moving blocks moving while they should. True when the set of moving blocks changed,
    /// so the host rebuilds the view once to paint their rest.
    pub fn poll(
        &mut self,
        doc: &Document,
        now: f64,
        live: &dyn Live,
        reduced: bool,
        working: bool,
        tx: &mut Tx,
    ) -> bool {
        self.now = now;
        // The working layer moves while Iris works and nothing of this reply is drawn yet.
        self.meter.polls += 1;
        let working = working && !reduced;
        let moving: HashSet<NodeId> = if reduced {
            HashSet::new()
        } else {
            doc.nodes
                .iter()
                .filter(|n| self.moves(n, now, live))
                .map(|n| n.id.clone())
                .collect()
        };
        if working || !moving.is_empty() {
            self.meter.wakes += 1;
            self.clock.set(now);
            tx.wake_after(Duration::ZERO);
        }
        let changed = moving != self.moving;
        self.moving = moving;
        changed
    }

    fn moves(&self, n: &Node, now: f64, live: &dyn Live) -> bool {
        let Some(seen) = self.seen.get(&n.id) else {
            return false;
        };
        let age = (now - seen.since) as f32;
        let number = |v: Option<&Value>| match v {
            Some(Value::Num(x)) => Some(*x),
            Some(Value::Live(b)) => live.number(b),
            Some(Value::Expr(src)) => {
                let p = Program::compile(src).ok()?;
                let values: Vec<f32> = p.bindings.iter().map(|b| live.number(b).unwrap_or(0.0)).collect();
                Some(p.eval(&crate::expr::Vars::default(), &values))
            }
            _ => None,
        };
        let animated = match n.kind.as_str() {
            // A strand flows by default; one bound to a value nobody reports rests.
            "strand" => {
                let flow = match n.props.get("flow") {
                    None => 1.0,
                    flow => number(flow).unwrap_or(0.0),
                };
                flow != 0.0 || (seen.fresh && age < blocks::DRAW_SECONDS)
            }
            "path" => {
                let draw = seen.fresh
                    && age < blocks::DRAW_SECONDS
                    && match n.props.get("enter") {
                        Some(Value::Word(enter)) => enter == "draw",
                        _ => true,
                    };
                draw || matches!(n.props.get("trim"), Some(Value::Expr(src)) if Program::compile(src).is_ok_and(|p| p.moves))
            }
            "grains" => ["x", "y", "size", "fade"].iter().any(|p| match n.props.get(*p) {
                Some(Value::Expr(src)) => Program::compile(src).is_ok_and(|p| p.moves),
                _ => false,
            }),
            _ => false,
        };
        if !animated {
            return false;
        }
        if let Some(v) = n.props.get("while") {
            return number(Some(v)).unwrap_or(0.0) != 0.0;
        }
        let limit = match n.props.get("for") {
            Some(Value::Ms(ms)) => (ms / 1000.0).clamp(1.0, 30.0),
            _ => MOVE_FOR,
        };
        age < limit
    }

    /// Whether anything on the canvas moves now.
    pub fn moving(&self) -> bool {
        !self.moving.is_empty()
    }

    /// The canvas, with `frame.chat` where the conversation goes.
    pub fn view<S: 'static>(&self, doc: &Document, frame: Frame<'_, S>) -> El {
        // A whatif dragged to another step previews what it drives, on this device only.
        let preview = self.preview(doc);
        let doc = preview.as_ref().unwrap_or(doc);
        let th = frame.theme;
        let [cw, ch] = frame.size;
        let (chat_rect, docked) = chat::place(doc.chat, self.hold, frame.size);
        let work = if docked && chat_rect[0] + chat_rect[2] < cw {
            let left = chat::on_left(chat_rect, cw);
            let x = if left { chat_rect[0] + chat_rect[2] } else { 0.0 };
            let w = if left { cw - x } else { chat_rect[0] };
            [x, 0.0, w, ch]
        } else {
            [0.0, 0.0, cw, ch]
        };
        let cost: usize = doc
            .nodes
            .iter()
            .filter(|n| self.moving.contains(&n.id))
            .map(|n| {
                let k = ["x", "y", "size", "fade", "wobble"]
                    .iter()
                    .filter_map(|p| match n.props.get(*p) {
                        Some(Value::Expr(src)) => Some(src.len() / 3 + 1),
                        _ => None,
                    })
                    .sum::<usize>()
                    + 8;
                let count = match n.props.get("n") {
                    Some(Value::Num(v)) => *v as usize,
                    _ => 600,
                };
                k * count
            })
            .sum();
        let live = |v: &Value| match v {
            Value::Live(b) => frame.live.number(b),
            _ => None,
        };
        let geoms = layout::solve(doc, work, &live);
        let mut cx = Ctx {
            docked: frame.confirms_by_chat,
            primary: None,
            theme: th,
            live: frame.live,
            queue: frame.queue,
            clock: &self.clock,
            size: frame.size,
            scale: if cost > FRAME_BUDGET {
                FRAME_BUDGET as f32 / cost as f32
            } else {
                1.0
            },
            canvas: self,
            index: doc.nodes.iter().enumerate().map(|(i, n)| (&n.id, i)).collect(),
            holes: doc
                .nodes
                .iter()
                .filter_map(|n| geoms.get(&n.id).and_then(|g| blocks::words_box(n, g)))
                .collect(),
        };
        let p = brand::palette(th);
        let mut stage = el()
            .key("canvas")
            .w(cw)
            .h(ch)
            .clip_rounded(0.0)
            .fill(p.background);
        stage = match doc.ground {
            Ground::None => stage,
            Ground::Graphite => stage,
            Ground::Drift | Ground::Field => stage.child(
                dither::slot(
                    th,
                    dither::id::CANVAS,
                    dither::Spec::drift(th, 7.0, false, 0)
                        .place(dither::Place::Canvas)
                        .intensity(0.2)
                        .hole(chat_rect),
                )
                .absolute(0.0, 0.0)
                .w(cw)
                .h(ch),
            ),
        };
        if let Some(activity) = &frame.working {
            stage = stage.child(working(th, &self.clock, work, activity));
        }
        let now = self.now;
        let roots = roots(doc);
        let focused = self.focused(&roots);
        cx.primary = primary(doc, focused.as_ref(), frame.queue);
        // A long queue stays reachable by scrolling the tags in the top right.
        if roots.len() > 1 {
            let width = (work[2] * 0.55).max(220.).min((work[2] - space::X10).max(1.));
            let tags = rune::row().gap(space::X2).center_y().children(
                roots
                    .iter()
                    .filter(|n| Some(&n.id) != focused.as_ref())
                    .map(|n| blocks::decision::waiting(&cx, doc, n, frame.on_local)),
            );
            stage = stage.child(
                rune::row()
                    .absolute(
                        work[0] + work[2] - width - space::X5,
                        work[1] + space::X4.max(frame.top_clear),
                    )
                    .w(width)
                    .paint_order(11)
                    .child(rune::spacer())
                    .child(
                        rune::col()
                            .key("canvas.waiting")
                            .scroll_x()
                            .shrink()
                            .py(space::X1)
                            .child(tags),
                    ),
            );
        }
        for node in &doc.nodes {
            if node.kind == "group" {
                continue;
            }
            let root = root_of(doc, node);
            if root.is_some() && root != focused.as_ref() {
                continue;
            }
            // Its chip is by the conversation (`confirms`).
            if cx.docked && node.kind == "decide" {
                continue;
            }
            // Bringing a choice forward must not replay Iris's entrance delay. Cut
            // the old controls before the next ones rise so two answers never overlap.
            let show = |e| {
                if root.is_some() && roots.len() > 1 {
                    motion::page(th, e)
                } else {
                    enter(th, node, e)
                }
            };
            let Some(g) = geoms.get(&node.id) else { continue };
            let seen = self.seen.get(&node.id);
            if matches!(node.kind.as_str(), "option" | "whatif") {
                let armed_at = self.armed_at(&node.id);
                let default = crate::catalog::block(&node.kind).map_or(300.0, |b| b.size.0);
                let width = if g.rect[2] > 0.0 { g.rect[2] } else { default };
                let e = if node.kind == "option" {
                    blocks::decision::option(
                        &cx,
                        node,
                        doc.revision,
                        armed_at,
                        frame.on_effect,
                        width,
                        g.delta_rows,
                    )
                } else {
                    let step = self.step(node);
                    blocks::decision::whatif(
                        &cx,
                        node,
                        step,
                        armed_at,
                        frame.on_effect,
                        frame.on_local,
                        width,
                    )
                };
                let e = e
                    .absolute(g.rect[0], g.rect[1])
                    .key(format!("canvas.{}", node.id))
                    .paint_order(10);
                stage = stage.child(show(e));
                continue;
            }
            let moving = self.moving.contains(&node.id);
            let since = seen.map_or(now, |s| s.since);
            let limit = match node.props.get("for") {
                Some(Value::Ms(ms)) => (ms / 1000.0).clamp(1.0, 30.0),
                _ => MOVE_FOR,
            };
            let m = Motion {
                since,
                entering: seen.is_some_and(|s| s.fresh) && !th.reduced_motion,
                moving,
                rest_t: if th.reduced_motion {
                    0.0
                } else {
                    ((now - since) as f32).clamp(0.0, limit)
                },
            };
            let Some(e) = blocks::draw(&cx, node, g, &m) else {
                continue;
            };
            let mut e = if node.kind == "strand" {
                e
            } else {
                let [x, y, w, h] = g.rect;
                let mut e = e.absolute(x, y);
                // A chip keeps its own width; layout's estimate is only for what hangs on it.
                let chip = matches!(node.kind.as_str(), "say" | "decide" | "open");
                if w > 0.0 && !chip {
                    e = e.w(w);
                }
                if h > 0.0 {
                    e = e.h(h);
                }
                e
            };
            if let Some(Value::Num(a)) = node.props.get("alpha") {
                e = e.opacity(a.clamp(0.0, 1.0));
            }
            e = e.key(format!("canvas.{}", node.id));
            e = show(e);
            if let Some(via) = seen.and_then(|s| s.via) {
                e = e.motion(match via {
                    Via::Glide => motion::GLIDE,
                    Via::Snap => motion::SNAP,
                    Via::Settle => motion::SETTLE,
                });
            }
            if let Some(intent) = &node.act {
                let _ = intent;
                let node = node.clone();
                let revision = doc.revision;
                let queue = frame.queue.to_vec();
                let armed_at =
                    seen.map_or_else(Instant::now, |s| s.at) + Duration::from_millis(u64::from(ARM_MS));
                let on_effect = frame.on_effect;
                e = e.paint_order(10).on_press(move |s: &mut S| {
                    if let Some(effect) =
                        crate::act::press(&node, revision, &queue, Instant::now() >= armed_at)
                    {
                        on_effect(s, effect);
                    }
                });
            }
            stage = stage.child(e);
        }
        stage.child(self.chat(th, frame.chat, chat_rect, docked, cw, frame.on_hold))
    }

    fn chat<S: 'static>(
        &self,
        th: &Theme,
        chat: El,
        rect: [f32; 4],
        docked: bool,
        canvas_width: f32,
        on_hold: fn(&mut S, Option<Hold>),
    ) -> El {
        let [x, y, w, h] = rect;
        let left = chat::on_left(rect, canvas_width);
        let grip_x = if left { w - 4.0 } else { 0.0 };
        let side = if left {
            ftll_protocol::canvas::Side::Left
        } else {
            ftll_protocol::canvas::Side::Right
        };
        let grip = el()
            .key("canvas.chat.grip")
            .role("separator")
            .label("Conversation width")
            .absolute(grip_x, 0.0)
            .w(8.0)
            .h(h)
            .hit()
            .cursor(rune::Cursor::ResizeColumn)
            .on_drag(move |s: &mut S, d: &mut rune::Drag, _tx: &mut Tx| {
                let width = if left { w + d.dx } else { w - d.dx };
                if d.clicks >= 2 {
                    on_hold(s, None);
                } else {
                    on_hold(s, Some(Hold { side, width }));
                }
            });
        let body = el().w(w).h(h).child(chat.w(w).h(h));
        // Docked, the conversation lies on the field itself, as in Paper's Construct studies:
        // the work area beside it keeps the figure clear of it.
        let panel = if docked {
            body
        } else {
            ftll_design::theme::wallpaper::glass_panel(
                th,
                ftll_design::theme::wallpaper::Glass::Frosted,
                body,
                brand::RADIUS_SHEET,
            )
        };
        panel
            .key("canvas.chat")
            .absolute(x, y)
            .paint_order(20)
            .motion(motion::GLIDE)
            .child(grip)
    }
}

/// Iris at work before its first line: a quiet band of grain drifting along the bottom of the
/// work area, and what it is doing in words. Its own drawing, not Iris's.
fn working(th: &Theme, clock: &Clock, work: [f32; 4], activity: &str) -> El {
    use crate::expr::hash;
    let p = brand::palette(th);
    let ink = p.silver;
    let time = clock.clone();
    let [x0, y0, w, h] = work;
    let band = rune::canvas_with_live(clock.rev(), move |_size, _scale, mut shape: rune::Shape| {
        let t = time.get() as f32;
        for i in 0..WORKING_GRAINS {
            let k = i as f32;
            let speed = 0.015 + 0.03 * hash(k, 1.0, 0.0);
            let x = x0 + ((hash(k, 0.0, 0.0) + t * speed).fract()) * w;
            let lane = hash(k, 2.0, 0.0);
            let y = y0 + h * (0.72 + 0.16 * lane) + (t * 0.6 + k).sin() * 6.0;
            let size = 0.8 + 1.0 * hash(k, 3.0, 0.0);
            shape = shape.rect([x, y, size, size], ink.alpha(0.25 + 0.5 * hash(k, 4.0, 0.0)));
        }
        shape
    })
    .absolute(0.0, 0.0)
    .w(x0 + w)
    .h(y0 + h);
    let words = ftll_design::theme::text::line(
        th,
        format!("Iris · {activity}"),
        ftll_design::theme::text::CAPTION,
    )
    .color(p.muted_foreground)
    .key(format!("canvas.working.{activity}"));
    el().key("canvas.working")
        .absolute(0.0, 0.0)
        .w(x0 + w)
        .h(y0 + h)
        .transition(Transition::opacity())
        .transition_motion(motion::ENTER, motion::EXIT)
        .child(band)
        .child(motion::words(th, words).absolute(x0 + 48.0, y0 + h - 64.0))
}

/// Grains in the working layer.
const WORKING_GRAINS: u32 = 700;

/// The decision `node` belongs to: itself or its outermost ancestor that is a decision.
/// The decisions on the canvas: the nodes that are their own root.
fn roots(doc: &Document) -> Vec<&Node> {
    doc.nodes
        .iter()
        .filter(|n| root_of(doc, n) == Some(&n.id))
        .collect()
}

impl Canvas {
    /// One decision in focus: the one the person brought forward, else the one Iris marked
    /// `focus`, else the newest. The others wait as tags along the top.
    fn focused(&self, roots: &[&Node]) -> Option<NodeId> {
        self.focus
            .clone()
            .filter(|f| roots.iter().any(|n| &n.id == f))
            .or_else(|| {
                roots
                    .iter()
                    .filter(|n| matches!(n.props.get("focus"), Some(Value::Bool(true))))
                    .max_by_key(|n| n.rev)
                    .map(|n| n.id.clone())
            })
            .or_else(|| roots.iter().max_by_key(|n| n.rev).map(|n| n.id.clone()))
    }

    /// When `node`, first drawn as it is now, may be pressed.
    fn armed_at(&self, node: &NodeId) -> Instant {
        self.seen.get(node).map_or_else(Instant::now, |s| s.at) + Duration::from_millis(u64::from(ARM_MS))
    }

    /// The step a whatif shows: the one the person dragged to, else Iris's `value`.
    fn step(&self, node: &Node) -> usize {
        let first = match node.props.get("value") {
            Some(Value::Num(v)) => v.max(0.0) as usize,
            _ => 0,
        };
        self.steps.get(&node.id).copied().unwrap_or(first)
    }
}

/// A single filled action, reserved for the focused decision while one is on screen. The queue
/// still supplies its words and decides whether it can be offered at all.
fn primary<'a>(doc: &'a Document, focused: Option<&NodeId>, queue: &[Entry]) -> Option<&'a NodeId> {
    doc.nodes
        .iter()
        .find(|node| {
            node.act.is_some()
                && root_of(doc, node) == focused
                && (node.kind == "whatif" || crate::act::chip(node, queue).is_some_and(|chip| chip.primary))
        })
        .map(|n| &n.id)
}

fn root_of<'a>(doc: &'a Document, node: &'a Node) -> Option<&'a NodeId> {
    let mut root = None;
    let mut at = Some(node);
    while let Some(n) = at {
        if crate::catalog::DECISIONS.contains(&n.kind.as_str()) {
            root = Some(&n.id);
        }
        at = n.id.parent().and_then(|p| doc.node(&p));
    }
    // Options side by side with no compare are one decision: the first of the run stands for
    // them, so they are in focus together and the recommended one is never hidden behind a
    // tag by a riskier one drawn after it.
    let id = root?;
    let first = doc.node(id).filter(|n| loose_option(n)).and_then(|_| {
        let at = doc.nodes.iter().position(|n| &n.id == id)?;
        doc.nodes[..at]
            .iter()
            .rev()
            .filter(|n| n.id.parent().is_none() && crate::catalog::DECISIONS.contains(&n.kind.as_str()))
            .take_while(|n| loose_option(n))
            .last()
            .map(|n| &n.id)
    });
    Some(first.unwrap_or(id))
}

/// A top-level option outside any compare.
pub(crate) fn loose_option(node: &Node) -> bool {
    node.kind == "option" && node.id.parent().is_none()
}

impl Canvas {
    /// `doc` with each dragged whatif's `on` node's `prop` set to the dragged stop's value.
    fn preview(&self, doc: &Document) -> Option<Document> {
        let mut out: Option<Document> = None;
        for node in doc.nodes.iter().filter(|n| n.kind == "whatif") {
            let Some(step) = self.steps.get(&node.id) else {
                continue;
            };
            let (Some(Value::Text(target)), Some(Value::Text(prop)), Some(Value::List(stops))) = (
                node.props.get("on"),
                node.props.get("prop"),
                node.props.get("stops"),
            ) else {
                continue;
            };
            let Some(Value::Text(stop)) = stops.get(*step) else {
                continue;
            };
            let raw = stop
                .split_once(':')
                .map_or(stop.as_str(), |(value, _)| value.trim());
            let value = raw
                .parse::<f32>()
                .map_or_else(|_| Value::Text(raw.to_owned()), Value::Num);
            let Ok(target) = NodeId::parse(target) else {
                continue;
            };
            let copy = out.get_or_insert_with(|| doc.clone());
            if let Some(n) = copy.nodes.iter_mut().find(|n| n.id == target) {
                n.props.insert(prop.to_owned(), value);
            }
        }
        out
    }
}

/// A node's entrance and exit, from its `enter` and `exit` props and the house springs.
fn enter(th: &Theme, node: &Node, e: El) -> El {
    let word = |name: &str| match node.props.get(name) {
        Some(Value::Word(w)) => Some(w.as_str()),
        _ => None,
    };
    let delay = match node.props.get("delay") {
        Some(Value::Ms(ms)) if !th.reduced_motion => ms / 1000.0,
        _ => 0.0,
    };
    let exit = match word("exit") {
        Some("none") => Transition::opacity(),
        Some("sink") => Transition::offset(0.0, motion::RISE).combined(Transition::opacity()),
        _ => Transition::opacity(),
    };
    let enter = match (th.reduced_motion, word("enter")) {
        (true, _) | (_, Some("fade")) => Transition::opacity(),
        (_, Some("none")) => return e,
        (_, Some("grow")) => Transition::scale(0.985).combined(Transition::opacity()),
        // Paths and strands draw themselves in. Their elements only fade.
        _ if matches!(node.kind.as_str(), "strand" | "path") => Transition::opacity(),
        _ => Transition::offset(0.0, motion::RISE).combined(Transition::opacity()),
    };
    e.transition(Transition::asymmetric(enter, exit))
        .transition_motion(motion::SETTLE, motion::EXIT)
        .enter_delay(delay)
}
