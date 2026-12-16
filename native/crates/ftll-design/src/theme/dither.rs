//! The dither engine: a compositor for procedural fields and the launch grains.
//!
//! Every dither surface in FTLL is a slot: the view lays it out like any element and registers
//! what it shows ([`Spec`]: mode, colours, samples, a text-safe hole), and [`Dither`] paints it
//! inside Rune's own pass, cut by the slot's clip and rounded corners exactly as Rune cuts its own
//! primitives. Nothing is computed on the CPU per frame.
//!
//! - A **reveal** runs in the shader from the slot's birth time. While any slot's reveal runs,
//!   [`Dither::animating`] is true and the display link draws; when the last one ends the window
//!   draws nothing.
//! - **Live** slots (thinking, a download's edge) never hold the display link: the host steps them
//!   at [`motion::LIVE_FPS`] with a [`motion::Pacer`] and passes its tick in the spec, so they move
//!   in ticks, like a terminal.
//! - At rest, zero frames.
//!
//! A pixel field always means a machine thing. Fields never sit behind text you read: the
//! rendered lint (`audit::render`) fails text over a slot unless an opaque surface lies between or
//! the slot's hole covers it, and in-app fields together cover under 10% of the window.
//! The photo mask only covers the existing print with its own opaque panel colour.

use std::cell::RefCell;
use std::collections::HashMap;

use rune::compose::{Compositor, DeviceKey, Frame};
use rune::{El, el, wgpu};

use super::{Texture, Theme, mark, motion, size};

/// What a slot draws.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u32)]
pub enum Mode {
    /// A field of mono glyphs whose density follows a landscape: onboarding.
    Glyphs = 0,
    /// The FTLL mark, resolving out of ordered dither as its reveal runs.
    Mark = 1,
    /// A machine’s last hour in segmented columns. Offline leaves the segments unlit.
    Bars = 2,
    /// A progress track: dense fill, a dithered leading edge, sparse ahead.
    Progress = 3,
    /// The agent is writing: a short strip of pixels, a dense head walking across, stepped.
    Thinking = 4,
    /// Ordered Bayer dither of a landscape at 2 pt pixels: empty states, card bands.
    Field = 5,
    /// The mark's wake running on past it, thinning to nothing: the sidebar's brand row.
    Trail = 6,
    // Motion (A1)
    /// A Bayer landscape drifting one whole pixel at a time with the live tick: a swarm
    /// dreaming (consolidating its memory). Weather passing, never a crawl.
    Drift = 7,
    /// A temporary mask in the panel colour, between the photograph and the sidebar rows.
    PrintMask = 8,
    /// The launch artwork, driven directly by the host clock.
    Sand = 9,
}

impl Mode {
    /// Texture with nothing to measure: the Texture setting thins or removes it.
    pub fn decorative(self) -> bool {
        matches!(self, Mode::Glyphs | Mode::Field | Mode::Trail | Mode::Drift)
    }
}

/// Where a slot lives, for the coverage audit. Only onboarding may fill the window.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub enum Place {
    #[default]
    App,
    Onboarding,
    /// A static field clipped to the fleet map.
    Map,
}

/// The trace name of an in-app slot, of an onboarding slot, and of a slot's text-safe hole.
pub const TRACE: &str = "dither";
pub const TRACE_ONBOARDING: &str = "dither.onboarding";
pub const TRACE_HOLE: &str = "dither.hole";
pub const TRACE_MAP: &str = "dither.map";
pub const MAP_STAGE: &str = "fleet-map";

/// One slot's full description. The view registers it each build; the compositor reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub mode: Mode,
    /// Body and highlight, linear sRGB with alpha, as theme colours.
    pub lo: rune::Color,
    pub hi: rune::Color,
    /// Cell or pixel size in points.
    pub pixel: f32,
    /// 0..1: how much of the tone shows.
    pub intensity: f32,
    /// Vertical fade start, 0..1 of the height, 0 for none.
    pub fade: f32,
    /// Mode-specific: progress value, column count.
    pub value: f32,
    /// A rect in slot points where the field drops to almost nothing. Zero size: none.
    pub hole: [f32; 4],
    /// Up to 24 samples: load history, the mark's rows.
    pub samples: [f32; mark::SAMPLES],
    /// Seconds for the reveal; 0 shows the settled state at once.
    pub reveal: f32,
    /// Steps with the host's [`motion::Pacer`] tick (running work only).
    pub live: bool,
    pub tick: u64,
    pub seed: f32,
    pub place: Place,
}

impl Spec {
    pub(super) fn sand(progress: f32) -> Spec {
        let mut spec = Spec::new(Mode::Sand, rune::Color::TRANSPARENT, rune::Color::TRANSPARENT);
        spec.seed = progress * super::brand::LAUNCH_SECONDS as f32;
        spec.place(Place::Onboarding)
    }

    fn new(mode: Mode, lo: rune::Color, hi: rune::Color) -> Spec {
        Spec {
            mode,
            lo,
            hi,
            pixel: size::PIXEL,
            intensity: 1.0,
            fade: 0.0,
            value: 0.0,
            hole: [0.0; 4],
            samples: [0.0; mark::SAMPLES],
            reveal: 0.0,
            live: false,
            tick: 0,
            seed: 0.0,
            place: Place::App,
        }
    }

    /// The glyph landscape: onboarding's hero and card bands.
    pub fn glyphs(th: &Theme, seed: f32) -> Spec {
        Spec {
            pixel: 3.0,
            seed,
            place: Place::Onboarding,
            ..Spec::new(Mode::Glyphs, th.dither_lo, th.dither_hi)
        }
    }

    /// A Bayer landscape: empty states, bands, the texture preview.
    pub fn field(th: &Theme, seed: f32) -> Spec {
        Spec {
            seed,
            ..Spec::new(Mode::Field, th.dither_lo, th.dither_hi)
        }
    }

    /// The mark's wake running on for the slot's width, at the mark's `px` points per pixel.
    pub fn trail(th: &Theme, px: f32) -> Spec {
        Spec {
            pixel: px / 2.0,
            ..Spec::new(Mode::Trail, th.ink2, th.ink2)
        }
    }

    /// The mark at `px` points per pixel, resolving over `reveal` seconds.
    pub fn mark(th: &Theme, px: f32, reveal: f32) -> Spec {
        Spec {
            pixel: px,
            samples: mark::samples(),
            reveal: motion::dither_reveal(th, reveal),
            place: Place::Onboarding,
            ..Spec::new(Mode::Mark, th.ink, th.ink2)
        }
    }

    /// A load history: up to 24 values 0..1, oldest first. Empty leaves the meter unlit.
    pub fn bars(th: &Theme, load: &[f32]) -> Spec {
        let mut samples = [0f32; mark::SAMPLES];
        for (s, v) in samples.iter_mut().zip(load) {
            *s = v.clamp(0.0, 1.0);
        }
        Spec {
            samples,
            value: if load.is_empty() {
                mark::SAMPLES
            } else {
                load.len().min(mark::SAMPLES)
            } as f32,
            ..Spec::new(Mode::Bars, th.live, th.live)
        }
    }

    /// A progress track at `value` 0..1, stepping with `tick` while `live`.
    pub fn progress(th: &Theme, value: f32, live: bool, tick: u64) -> Spec {
        Spec {
            value: value.clamp(0.0, 1.0),
            live,
            tick,
            ..Spec::new(Mode::Progress, th.ink3, th.ink)
        }
    }

    /// The thinking strip, stepping with `tick`.
    pub fn thinking(th: &Theme, tick: u64) -> Spec {
        Spec {
            live: true,
            tick,
            ..Spec::new(Mode::Thinking, th.ink2, th.ink2)
        }
    }

    // Motion (A1)
    /// A field drifting with `tick` while `live`: a dream running. Still, it is the field it
    /// stopped on, so a dream that ends leaves its landscape where it was.
    pub fn drift(th: &Theme, seed: f32, live: bool, tick: u64) -> Spec {
        Spec {
            seed,
            live,
            tick,
            // Live steps per pixel of travel: 12 fps over 2 is 6 pixels a second.
            value: DRIFT_STEPS,
            ..Spec::new(Mode::Drift, th.dither_lo, th.dither_hi)
        }
    }

    pub fn reveal(mut self, th: &Theme, secs: f32) -> Spec {
        self.reveal = motion::dither_reveal(th, secs);
        self
    }

    pub fn intensity(mut self, k: f32) -> Spec {
        self.intensity = k;
        self
    }

    pub fn fade(mut self, from: f32) -> Spec {
        self.fade = from;
        self
    }

    pub fn hole(mut self, rect: [f32; 4]) -> Spec {
        self.hole = rect;
        self
    }

    pub fn pixel(mut self, pt: f32) -> Spec {
        self.pixel = pt;
        self
    }

    pub fn place(mut self, place: Place) -> Spec {
        self.place = place;
        self
    }
}

/// How the Texture setting and reduced motion change a spec, or `None` when the slot is not drawn
/// at all (decorative dither with Texture off).
pub fn resolve(th: &Theme, mut spec: Spec) -> Option<Spec> {
    if spec.mode.decorative() {
        match th.texture {
            Texture::Full => {}
            Texture::Quiet => spec.intensity *= QUIET,
            Texture::Off => return None,
        }
    }
    if th.reduced_motion {
        spec.reveal = 0.0;
        if spec.live {
            // One pose: the strip becomes a still ellipsis, progress stops stepping.
            spec.live = false;
            spec.tick = 0;
        }
    }
    Some(spec)
}

/// Live steps for each pixel a drift travels.
pub const DRIFT_STEPS: f32 = 2.0;

/// The Quiet texture's intensity.
pub const QUIET: f32 = 0.45;

thread_local! {
    /// The specs of the slots the view built, by slot id. Per thread: the view and the compositor
    /// that draws it run on the same thread (the compositor renders with the runtime), so two
    /// runtimes on two threads (tests run in parallel) never read each other's slots. A process
    /// global let one test's reveal replace another's live strip under the same id.
    static REGISTRY: RefCell<HashMap<u32, Spec>> = RefCell::new(HashMap::new());
}

/// The spec last registered for slot `id` on this thread.
pub fn registered(id: u32) -> Option<Spec> {
    REGISTRY.with(|r| r.borrow().get(&id).copied())
}

/// Slot ids, so slots on screen at once never share one. Hosts take ids from `HOST` up.
pub mod id {
    pub const HERO_FIELD: u32 = 1;
    pub const HERO_MARK: u32 = 2;
    pub const BAND: u32 = 10;
    pub const BAND_MARK: u32 = 11;
    pub const EMPTY: u32 = 20;
    pub const THINKING: u32 = 30;
    /// The sidebar's brand trail.
    pub const TRAIL: u32 = 31;
    pub const PROGRESS: u32 = 40;
    // Motion (A1)
    /// A swarm's dream: its drifting band.
    pub const DREAM: u32 = 50;
    /// One reveal clock per photograph and colour scheme. Resizing never restarts it.
    pub const PRINT: u32 = 60;
    /// Machine meters: `METER + n` for the nth machine, up to 64.
    pub const METER: u32 = 100;
    /// Texture previews: three.
    pub const PREVIEW: u32 = 200;
    /// Placements that give a screen its dither presence: the Fleet band, the panel edge.
    pub const PRESENCE: u32 = 300;
    /// The gallery's specimens.
    pub const SPECIMEN: u32 = 400;
    // The fleet map (V2): the field behind it.
    pub const MAP: u32 = 500;
    pub const SAND: u32 = 501;
    pub const HOST: u32 = 1000;
}

/// Uncover the prepared print on its first draw, including an unprompted worker wake.
/// The mask only subtracts colour from the photo. It can never add ink behind a label.
pub(super) fn resolve_print(th: &Theme, picture: super::backdrop::Picture, print: El) -> El {
    if th.reduced_motion || th.solid || th.texture == Texture::Off {
        return print;
    }
    let id = id::PRINT + 2 * picture as u32 + u32::from(th.dark);
    let mask = Spec::new(Mode::PrintMask, th.panel, th.panel).reveal(th, motion::PRINT_REVEAL);
    print.child(
        slot(th, id, mask)
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .transition(rune::Transition::none()),
    )
}

/// A dither slot showing `spec`, sized by its caller. `id` must be unique among slots on screen
/// at once (see [`id`]). With Texture off a decorative slot is a flat `well` of the same size.
pub fn slot(th: &Theme, slot_id: u32, spec: Spec) -> El {
    let key = format!("dither-{slot_id}");
    let Some(spec) = resolve(th, spec) else {
        // A band keeps its place as a flat recess; the brand's trail simply ends.
        return if spec.mode == Mode::Trail {
            el().key(key)
        } else {
            el().key(key).fill(th.well)
        };
    };
    REGISTRY.with(|r| r.borrow_mut().insert(slot_id, spec));
    let trace = match (spec.mode, spec.place) {
        (Mode::PrintMask, _) => "backdrop.mask",
        (_, Place::App) => TRACE,
        (_, Place::Onboarding) => TRACE_ONBOARDING,
        (Mode::Field, Place::Map) if slot_id == id::MAP && !spec.live => TRACE_MAP,
        (_, Place::Map) => TRACE,
    };
    let hole = (spec.hole[2] > 0.0 && spec.hole[3] > 0.0).then(|| {
        el().absolute(spec.hole[0], spec.hole[1])
            .size(spec.hole[2], spec.hole[3])
            .trace_name(TRACE_HOLE)
    });
    rune::effect(slot_id)
        .key(key)
        .trace_name(trace)
        // Motion (A1): live dither steps at 12 fps by design; a step is not a snap.
        .motion_intent(rune::MotionIntent::STEP)
        .effect_data([
            spec.mode as u32 as f32,
            spec.seed,
            spec.reveal,
            // The live tick changes the slot's record, so a stepped frame is a changed frame.
            (spec.tick % (1 << 20)) as f32,
        ])
        .children(hole)
}

/// Rune colours hold linear sRGB; the shader works in encoded sRGB like the frame blends.
fn srgb(c: rune::Color) -> [f32; 4] {
    let enc = |v: f32| {
        if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    };
    [enc(c.r), enc(c.g), enc(c.b), c.a]
}

const SHADER: &str = include_str!("dither.wgsl");

/// Floats of immediates: rect, view, mode, two colours, params, hole, 24 samples, clip, fade,
/// radii. 256 bytes, the most immediates a pipeline may take.
const FLOATS: usize = 64;

/// The immediates for one slot: `rect` in pass pixels, `clip` in pass pixels, `fade` and `radii`
/// as Rune packed them for the slot's instance.
struct Site {
    rect: [f32; 4],
    target: [f32; 2],
    scale: f32,
    srgb_blend: bool,
    clip: [f32; 4],
    fade: [u32; 4],
    radii: [f32; 4],
}

fn immediates(spec: &Spec, site: &Site, time: f32, progress: f32) -> [f32; FLOATS] {
    let mut imm = [0f32; FLOATS];
    imm[0..4].copy_from_slice(&site.rect);
    imm[4..8].copy_from_slice(&[site.target[0], site.target[1], site.scale, time]);
    imm[8..12].copy_from_slice(&[
        spec.mode as u32 as f32,
        if site.srgb_blend { 1.0 } else { 0.0 },
        progress,
        spec.seed,
    ]);
    imm[12..16].copy_from_slice(&srgb(spec.lo));
    imm[16..20].copy_from_slice(&srgb(spec.hi));
    // A resting sweep holds its centre pose.
    let still = if spec.mode == Mode::Thinking && !spec.live {
        1.0
    } else {
        0.0
    };
    imm[20..24].copy_from_slice(&[spec.pixel, spec.intensity, spec.fade, spec.value.max(still)]);
    imm[24..28].copy_from_slice(&spec.hole);
    imm[28..52].copy_from_slice(&spec.samples);
    imm[52..56].copy_from_slice(&site.clip);
    imm[56..60].copy_from_slice(&site.fade.map(f32::from_bits));
    imm[60..64].copy_from_slice(&site.radii);
    imm
}

/// When each slot was first drawn, and so how far its reveal has run. Pure: the compositor feeds
/// it the frame clock, and tests feed it a virtual one.
#[derive(Clone, Debug, Default)]
pub struct Reveals {
    time: f64,
    born: HashMap<u32, f64>,
    seen: Vec<u32>,
    print: Option<(u32, f64)>,
    animating: bool,
}

impl Reveals {
    /// Starts a frame `dt` seconds after the last.
    pub fn begin(&mut self, dt: f64) {
        self.time += dt.max(0.0);
        self.seen.clear();
        self.animating = false;
    }

    /// Slot `id`, revealing over `reveal` seconds, is drawn this frame: its age and progress
    /// 0..1.
    pub fn draw(&mut self, id: u32, reveal: f32) -> (f32, f32) {
        self.seen.push(id);
        let t0 = *self.born.entry(id).or_insert(self.time);
        self.progress(t0, reveal)
    }

    fn progress(&mut self, t0: f64, reveal: f32) -> (f32, f32) {
        let age = (self.time - t0) as f32;
        let progress = if reveal > 0.0 {
            (age / reveal).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if progress < 1.0 {
            self.animating = true;
        }
        (age, progress)
    }

    /// Keep the current print across folding and reopening the sidebar. A different
    /// photograph or theme gets a fresh start when its pixels first reach the GPU.
    pub fn print(&mut self, id: u32, reveal: f32) -> (f32, f32) {
        let (last, born) = self.print.get_or_insert((id, self.time));
        if *last != id {
            *last = id;
            *born = self.time;
        }
        let t0 = *born;
        self.progress(t0, reveal)
    }

    /// Ends the frame: slots not drawn forget their birth, so they reveal again if they return.
    pub fn end(&mut self) {
        let seen = &self.seen;
        self.born.retain(|k, _| seen.contains(k));
    }

    /// Whether a reveal still runs: the window keeps drawing only while it does.
    pub fn animating(&self) -> bool {
        self.animating
    }
}

const GRAINS: &[u8] = include_bytes!("../../assets/brand/sand.bin");

struct Engine {
    key: DeviceKey,
    module: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    pipes: HashMap<(wgpu::TextureFormat, bool), wgpu::RenderPipeline>,
    grains: Option<wgpu::Buffer>,
}

impl Engine {
    fn new(device: &wgpu::Device, key: DeviceKey) -> Engine {
        let source = format!(
            "{}\n{SHADER}\n{}",
            rune::render::CLIP_WGSL,
            include_str!("brand/sand.wgsl")
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ftll-dither"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ftll-dither"),
            bind_group_layouts: &[],
            immediate_size: (FLOATS * 4) as u32,
        });
        Engine {
            key,
            module,
            layout,
            pipes: HashMap::new(),
            grains: None,
        }
    }

    fn prepare(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, sand: bool) {
        if sand && self.grains.is_none() {
            use wgpu::util::DeviceExt;
            self.grains = Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Lorenz grains"),
                contents: GRAINS,
                usage: wgpu::BufferUsages::VERTEX,
            }));
        }
        let (module, layout) = (&self.module, &self.layout);
        self.pipes.entry((format, sand)).or_insert_with(|| {
            let grains = [Some(wgpu::VertexBufferLayout {
                array_stride: 4,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Uint32],
            })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ftll-dither"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(if sand { "sand_vs" } else { "vs" }),
                    compilation_options: Default::default(),
                    buffers: if sand { &grains } else { &[] },
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(if sand { "sand_fs" } else { "fs" }),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        });
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, format: wgpu::TextureFormat, imm: &[f32; FLOATS]) {
        let sand = imm[8] == Mode::Sand as u32 as f32;
        pass.set_pipeline(&self.pipes[&(format, sand)]);
        let bytes: Vec<u8> = imm.iter().flat_map(|v| v.to_le_bytes()).collect();
        pass.set_immediates(0, &bytes);
        if sand {
            let grains = self.grains.as_ref().expect("prepared launch buffer");
            pass.set_vertex_buffer(0, grains.slice(..));
            pass.draw(0..4, 0..(GRAINS.len() / 4) as u32);
        } else {
            pass.draw(0..4, 0..1);
        }
    }
}

/// Paints every dither slot; Rune draws the rest of the frame. Attach one per window
/// (`window::apply` does).
#[derive(Default)]
pub struct Dither {
    engine: Option<Engine>,
    frost: super::frost::Frost,
    reveals: Reveals,
    /// GPU cost probe (`FTLL_DITHER_BENCH=1`): replays the first frame's slots and prints their
    /// cost once.
    bench: Option<bool>,
}

fn bench_wanted() -> bool {
    std::env::var("FTLL_DITHER_BENCH").is_ok_and(|v| v == "1")
}

impl<S: 'static> Compositor<S> for Dither {
    fn features(&self) -> wgpu::Features {
        wgpu::Features::IMMEDIATES
    }

    fn render(&mut self, f: &mut Frame<'_, S>) {
        if self.engine.as_ref().map(|e| e.key) != Some(f.device_key()) {
            // Prepare the window pipeline with the shader. Otherwise the first
            // loading mark compiles it while the new thread is taking focus.
            let mut engine = Engine::new(f.device, f.device_key());
            engine.prepare(f.device, f.format, false);
            self.engine = Some(engine);
            self.frost = super::frost::Frost::new(f.device, f.format);
        }
        self.reveals.begin(f.dt);
        let specs = REGISTRY.with(|r| r.borrow().clone());
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let (device, queue) = (f.device, f.queue);
        f.ui.set_fade_stops(f.rt.fade_stops());
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, f.size);
        let reveals = &mut self.reveals;
        let mut drawn: Vec<([f32; FLOATS], f32)> = Vec::new();
        let print_age = reveals.print.map(|(id, born)| (id, (reveals.time - born) as f32));
        self.frost.draw(f, print_age, &mut |phase, site| {
            let rune::render::EffectPhase::Draw(pass) = phase else {
                return;
            };
            let Some(spec) = specs.get(&site.mark) else { return };
            let (age, progress) = if spec.mode == Mode::PrintMask {
                let timing = reveals.print(site.mark, spec.reveal);
                if timing.1 >= 1.0 {
                    return;
                }
                timing
            } else {
                reveals.draw(site.mark, spec.reveal)
            };
            // A drift that stopped holds the place its last tick left it at.
            let time = if spec.live || spec.mode == Mode::Drift {
                (spec.tick as f64 / motion::LIVE_FPS) as f32
            } else {
                age.min(spec.reveal)
            };
            let i = site.instance;
            let [ox, oy] = site.origin;
            let [x, y, w, h] = i.rect;
            let s = Site {
                rect: [x - ox, y - oy, w, h],
                target: [site.size[0] as f32, site.size[1] as f32],
                scale: site.scale,
                srgb_blend: site.srgb_blend,
                clip: [i.clip[0] - ox, i.clip[1] - oy, i.clip[2] - ox, i.clip[3] - oy],
                fade: i.fade,
                radii: i.radii,
            };
            // The outgoing overlay keeps its own playhead if another launch replaces it.
            let mut imm = immediates(spec, &s, time, progress);
            if spec.mode == Mode::Sand {
                imm[11] = site.data[1];
            }
            engine.prepare(device, site.format, spec.mode == Mode::Sand);
            engine.draw(pass, site.format, &imm);
            drawn.push((imm, w * h));
        });
        self.reveals.end();
        if !drawn.is_empty() && *self.bench.get_or_insert_with(bench_wanted) {
            self.bench = Some(false);
            if let Some(engine) = self.engine.as_mut() {
                bench(engine, device, queue, f.size, &drawn);
            }
        }
    }

    fn release_gpu(&mut self) {
        self.engine = None;
        self.frost = Default::default();
    }

    fn animating(&self) -> bool {
        self.reveals.animating()
    }
}

/// GPU cost of this frame's dither slots: the same draws replayed into a window-sized target, many
/// frames back to back with one wait at the end, against the same passes with no draws. Wall
/// clock of GPU-bound work, so an upper bound that includes submission.
fn bench(
    engine: &mut Engine,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    size: (u32, u32),
    drawn: &[([f32; FLOATS], f32)],
) {
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("dither-bench"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    for (imm, _) in drawn {
        engine.prepare(device, format, imm[8] == Mode::Sand as u32 as f32);
    }
    let frames = 600;
    let run = |with: bool| {
        let t0 = std::time::Instant::now();
        for _ in 0..frames {
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                if with {
                    for (imm, _) in drawn {
                        engine.draw(&mut pass, format, imm);
                    }
                }
            }
            queue.submit([enc.finish()]);
        }
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        t0.elapsed().as_secs_f64() * 1000.0 / frames as f64
    };
    run(true);
    let (mut base, mut with) = (Vec::new(), Vec::new());
    for _ in 0..5 {
        base.push(run(false));
        with.push(run(true));
    }
    base.sort_by(f64::total_cmp);
    with.sort_by(f64::total_cmp);
    let px: f32 = drawn.iter().map(|d| d.1).sum();
    eprintln!(
        "dither bench: {} slots, {:.2} Mpx shaded, {}x{} target; empty pass {:.3} ms, with dither {:.3} ms, dither costs {:.3} ms a frame (medians of 5 x {frames})",
        drawn.len(),
        px / 1.0e6,
        size.0,
        size.1,
        base[2],
        with[2],
        with[2] - base[2]
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reveal_stops_animating_within_its_duration_and_one_frame() {
        let dt = 1.0 / 120.0;
        let mut r = Reveals::default();
        let reveal = motion::FIELD_REVEAL;
        let mut frames = 0;
        loop {
            r.begin(if frames == 0 { 0.0 } else { dt });
            r.draw(1, reveal);
            r.draw(2, 0.0);
            r.end();
            frames += 1;
            if !r.animating() {
                break;
            }
            assert!(frames < 1000, "the reveal never ended");
        }
        let limit = (f64::from(reveal) / dt).ceil() as usize + 1;
        assert!(frames <= limit, "{frames} frames animated, limit {limit}");
        assert!(frames >= limit - 2, "{frames} frames: the reveal ran its length");
        for _ in 0..240 {
            r.begin(dt);
            r.draw(1, reveal);
            r.end();
            assert!(!r.animating(), "a settled slot never wakes the window");
        }
    }

    #[test]
    fn a_slot_that_leaves_reveals_again_when_it_returns() {
        let mut r = Reveals::default();
        r.begin(0.0);
        r.draw(7, 1.0);
        r.end();
        for _ in 0..200 {
            r.begin(0.01);
            r.draw(7, 1.0);
            r.end();
        }
        assert!(!r.animating());
        r.begin(0.01);
        r.end();
        r.begin(0.01);
        assert_eq!(r.draw(7, 1.0).1, 0.0, "a new birth");
        assert!(r.animating());
    }

    #[test]
    fn texture_and_reduced_motion_resolve_the_spec() {
        let th = Theme::new(true);
        let field = Spec::field(&th, 1.0).reveal(&th, 1.0);
        assert_eq!(resolve(&th, field), Some(field));
        let quiet = resolve(&th.texture(Texture::Quiet), field).unwrap();
        assert!((quiet.intensity - QUIET).abs() < 1e-6);
        assert_eq!(resolve(&th.texture(Texture::Off), field), None);
        let meter = Spec::bars(&th, &[0.5]);
        assert_eq!(
            resolve(&th.texture(Texture::Off), meter),
            Some(meter),
            "meters measure"
        );
        let reduced = th.reduced_motion(true);
        let thinking = resolve(&reduced, Spec::thinking(&reduced, 9)).unwrap();
        assert!(!thinking.live && thinking.tick == 0, "live dither holds one pose");
        assert_eq!(resolve(&reduced, field).unwrap().reveal, 0.0);
    }
}
