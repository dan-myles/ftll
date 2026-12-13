//! Rune filters the padded source at half resolution and below. Keep the
//! resulting pixels *before* the sheet's tint, shadow and controls. Editing a
//! field can then redraw the sheet without filtering the same page again.

use rune::compose::Frame;
use rune::render::{EffectBackdropHook, Instance, Kind};
use rune::wgpu;

use super::dither;

// Only the immutable sidebar print gets a mark. Streaming images may replace
// their atlas pixels without changing any instance data.
pub(super) fn print_mark(pixels: &rune::Pixels) -> u32 {
    u32::try_from(pixels.signature().0).unwrap_or_default()
}

#[derive(Default)]
pub(super) struct Frost {
    saved: Option<Snapshot>,
    // Reuse both buffers when comparing a busy page frame by frame.
    next: Inputs,
    restore: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

struct Snapshot {
    inputs: Inputs,
    pixels: wgpu::Texture,
    binding: wgpu::BindGroup,
}

#[derive(Default, PartialEq)]
struct Inputs {
    viewport: (u32, u32),
    clear: [f32; 4],
    stops: [u32; 2],
    srgb: bool,
    resets: u64,
    records: Vec<[[u32; 4]; 8]>,
    prints: Vec<u32>,
    effects: Vec<dither::Spec>,
}

// Keep the packed clip, glyph UVs and all paint parameters bit for bit.
fn words(i: &Instance) -> [[u32; 4]; 8] {
    [
        i.rect.map(f32::to_bits),
        i.radii.map(f32::to_bits),
        i.fill.map(f32::to_bits),
        i.border.map(f32::to_bits),
        i.params.map(f32::to_bits),
        i.uv.map(f32::to_bits),
        i.clip.map(f32::to_bits),
        i.fade,
    ]
}

impl Inputs {
    fn collect(
        &mut self,
        instances: &[Instance],
        marks: &[u32],
        print_age: Option<(u32, f32)>,
    ) -> Option<usize> {
        let at = instances
            .iter()
            .rposition(|i| i.params[1] == rune::render::KIND_BACKDROP_BLUR)?;
        let blur = &instances[at];
        // Don't allocate new textures for each step of a scaling entrance.
        if at == 0 || blur.fill[3] < 1.0 {
            return None;
        }
        let [x, y, w, h] = blur.rect;
        let reach = 3.0 * blur.params[0] + 2.0;
        let outside = |[l, t, r, b]: [f32; 4]| {
            l >= x + w + reach || t >= y + h + reach || r <= x - reach || b <= y - reach
        };
        self.records.clear();
        self.prints.clear();
        self.effects.clear();
        self.records.push(words(blur));
        let mut depth = 0u32;
        let mut clipped = false;
        for (index, i) in instances[..at].iter().enumerate() {
            let kind = i.kind()?;
            match kind {
                Kind::BackdropBlur => return None,
                Kind::Layer => {
                    // Only a root clip is in target coordinates. It bounds the
                    // composite even if its children extend past the sidebar.
                    // Keep a pixel of leeway for fractional clip coverage.
                    if depth == 0 {
                        let [l, t, r, b] = i.clip;
                        clipped = outside([l - 1., t - 1., r + 1., b + 1.]);
                    }
                    depth += 1;
                    if !clipped && i.params[3] != 0.0 {
                        // A shader or retained layer can change off-list.
                        return None;
                    }
                }
                Kind::LayerEnd => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 && clipped {
                        clipped = false;
                        continue;
                    }
                }
                _ if depth == 0 && outside(i.layer_bounds()) => continue,
                _ => {}
            }
            if clipped {
                continue;
            }
            match kind {
                Kind::Image => {
                    let mark = *marks.get(index)?;
                    if mark == 0 {
                        return None;
                    }
                    self.prints.push(mark);
                }
                Kind::Effect => {
                    let id = i.effect_mark()?;
                    let spec = dither::registered(id)?;
                    // A narrow window puts the print under the palette. The
                    // mask stays in the list after its last visible frame.
                    if spec.reveal > 0.0
                        && !(spec.mode == dither::Mode::PrintMask
                            && print_age.is_some_and(|(mark, age)| mark == id && age >= spec.reveal))
                    {
                        return None;
                    }
                    self.effects.push(spec);
                }
                _ => {}
            }
            self.records.push(words(i));
        }
        (depth == 0).then_some(at)
    }
}

impl Frost {
    // Compile alongside the window's own compositor, before the first menu.
    pub(super) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        Self {
            restore: Some((format, pipeline(device, format))),
            ..Self::default()
        }
    }

    fn plan<S>(
        &mut self,
        f: &Frame<'_, S>,
        print_age: Option<(u32, f32)>,
    ) -> Option<(u32, wgpu::Origin3d, wgpu::Extent3d)> {
        let at = self.next.collect(&f.rt.instances, &f.rt.marks, print_age)?;
        let target = f.target.texture();
        if !f.rt.surfaces.is_empty()
            || target.format() != f.format
            || !target.usage().contains(wgpu::TextureUsages::COPY_SRC)
        {
            return None;
        }
        let i = &f.rt.instances[at];
        let [x, y, w, h] = i.rect;
        let [l, t, r, b] = i.clip;
        let x0 = x.max(l).floor() as u32;
        let y0 = y.max(t).floor() as u32;
        let x1 = ((x + w).min(r).ceil() as u32).min(f.size.0);
        let y1 = ((y + h).min(b).ceil() as u32).min(f.size.1);
        let width = x1.checked_sub(x0)?;
        let height = y1.checked_sub(y0)?;
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 4_194_304 {
            return None;
        }
        self.next.viewport = f.size;
        self.next.clear = f.rt.clear_color();
        self.next.stops = f.fade_stops().map(f32::to_bits);
        self.next.srgb = f.srgb_blend();
        self.next.resets = f.rt.text.atlas.resets();
        Some((
            at as u32,
            wgpu::Origin3d { x: x0, y: y0, z: 0 },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        ))
    }

    /// The host owns one cache per window and resets it with the device.
    pub(super) fn draw<S>(
        &mut self,
        f: &mut Frame<'_, S>,
        print_age: Option<(u32, f32)>,
        hook: &mut EffectBackdropHook<'_>,
    ) -> bool {
        let clear = f.rt.clear_color();
        let Some((at, origin, size)) = self.plan(f, print_age) else {
            self.saved = None;
            f.ui.draw_with_backdrop(f.encoder, f.target, clear, hook);
            return false;
        };
        if self.restore.as_ref().is_some_and(|p| p.0 != f.format) {
            self.restore = None;
            self.saved = None;
        }
        let (_, pipe) = self
            .restore
            .get_or_insert_with(|| (f.format, pipeline(f.device, f.format)));
        if self.saved.as_ref().is_some_and(|s| s.pixels.size() != size) {
            self.saved = None;
        }
        let hit = self.saved.as_ref().is_some_and(|s| s.inputs == self.next);
        let saved = self.saved.get_or_insert_with(|| {
            let pixels = f.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ftll-frost"),
                size,
                format: f.format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                dimension: wgpu::TextureDimension::D2,
                mip_level_count: 1,
                sample_count: 1,
                view_formats: &[],
            });
            let binding = f.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ftll-frost"),
                layout: &pipe.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&pixels.create_view(&Default::default())),
                }],
            });
            Snapshot {
                inputs: Inputs::default(),
                pixels,
                binding,
            }
        });
        let [r, g, b, a] = clear.map(f64::from);
        f.ui.encode_layers_with_backdrop(f.encoder, hook);
        f.ui.draw_target_range_with(
            f.encoder,
            f.target,
            f.format,
            wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
            0..at + u32::from(!hit),
            hook,
        );
        if hit {
            let mut pass = f.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("restore frost"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: f.target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_viewport(
                origin.x as f32,
                origin.y as f32,
                size.width as f32,
                size.height as f32,
                0.,
                1.,
            );
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &saved.binding, &[]);
            pass.draw(0..3, 0..1);
        } else {
            f.encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    origin,
                    ..f.target.texture().as_image_copy()
                },
                saved.pixels.as_image_copy(),
                size,
            );
            std::mem::swap(&mut self.next, &mut saved.inputs);
        }
        f.ui.draw_target_range_with(
            f.encoder,
            f.target,
            f.format,
            wgpu::LoadOp::Load,
            at + 1..f.rt.instances.len() as u32,
            hook,
        );
        hit
    }
}

// A window target need not support COPY_DST. Restore the crop with a
// one-to-one, unblended texel load, preserving even the rounded corners.
fn pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ftll-frost"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
            @group(0) @binding(0) var crop: texture_2d<f32>;
            struct Vertex { @builtin(position) pos: vec4f, @location(0) uv: vec2f }
            @vertex fn vs(@builtin(vertex_index) i: u32) -> Vertex {
                let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
                return Vertex(vec4f(uv * vec2f(2, -2) + vec2f(-1, 1), 0, 1), uv);
            }
            @fragment fn fs(v: Vertex) -> @location(0) vec4f {
                return textureLoad(crop, vec2i(v.uv * vec2f(textureDimensions(crop))), 0);
            }
        "#
            .into(),
        ),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("ftll-frost"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::theme::{Theme, glass};
    use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
    use rune::{Env, Runtime, el};

    #[test]
    fn overlapping_print_only_allows_reuse_after_its_own_reveal() {
        let mut rt = Runtime::new(
            (),
            |_, _| {
                let th = Theme::new(true);
                el().w_full()
                    .h_full()
                    .fill(th.base)
                    .child(dither::resolve_print(
                        &th,
                        crate::theme::backdrop::Picture::Pillars,
                        el().absolute(0., 0.).size(120., 160.).fill(th.panel),
                    ))
                    .child(glass::sheet(&th, el().absolute(60., 30.).size(136., 101.)))
            },
            (256., 160.),
            Env::new(true, 1.),
        );
        rt.frame(0.);
        rt.settle_all();
        rt.frame(0.);
        let mark = rt.instances.iter().find_map(Instance::effect_mark).unwrap();
        let duration = dither::registered(mark).unwrap().reveal;
        let mut inputs = Inputs::default();
        let mut admits = |age| inputs.collect(&rt.instances, &rt.marks, age).is_some();
        assert!(!admits(None));
        assert!(!admits(Some((mark, duration / 2.))));
        assert!(!admits(Some((mark + 1, duration))));
        assert!(admits(Some((mark, duration))));
    }

    #[test]
    fn reuse_matches_a_fresh_blur_and_only_the_backdrop_invalidates_it() {
        let Some(gpu) = Gpu::test_headless() else { return };
        let (device, queue) = (&gpu.device, &gpu.queue);
        let target = Offscreen::new(device, 256, 160);
        let mut ui = Renderer::new(device, OFFSCREEN_FORMAT);
        let mut frost = Frost::default();
        let mut rt = Runtime::new(
            (false, false),
            |&(behind, above), _| {
                let print = rune::Pixels::from_rgba(1, 1, vec![20, 80, 160, 255]);
                let th = Theme::new(true);
                el().w_full()
                    .h_full()
                    .fill(th.base)
                    // Like the app's sidebar, an unrelated image sits inside
                    // a clipped layer. A standalone Runtime has no image marks.
                    .child(
                        el().absolute(0., 0.)
                            .size(18., 160.)
                            .clip_rounded(2.)
                            .fill(th.panel)
                            .opacity(0.9)
                            .child(el().size(180., 160.).pixels(&print)),
                    )
                    .child(el().absolute(100., 36.).size(34., 87.).fill(if behind {
                        th.live
                    } else {
                        th.action
                    }))
                    .child(
                        glass::sheet(&th, el().absolute(60., 30.).size(136., 101.)).child(
                            el().size(20., 20.)
                                .absolute(40., 30.)
                                .fill(if above { th.ink } else { th.well }),
                        ),
                    )
            },
            (256., 160.),
            Env::new(true, 1.),
        );
        let mut draw = |behind, above, cached: bool| {
            rt.update(move |s, _| *s = (behind, above));
            rt.frame(0.);
            rt.settle_all();
            rt.frame(0.);
            ui.upload_images(device, queue, &mut rt.images);
            ui.prepare(device, queue, &mut rt.text.atlas, &rt.instances, (256, 160));
            let mut encoder = device.create_command_encoder(&Default::default());
            let hit = if cached {
                frost.draw(
                    &mut Frame {
                        device,
                        queue,
                        encoder: &mut encoder,
                        target: &target.view,
                        format: OFFSCREEN_FORMAT,
                        size: (256, 160),
                        dt: 0.,
                        update_ms: 0.,
                        rt: &mut rt,
                        ui: &mut ui,
                    },
                    None,
                    &mut |_, _| {},
                )
            } else {
                ui.draw_with(&mut encoder, &target.view, rt.clear_color(), &mut |_, _| {});
                false
            };
            target.copy(&mut encoder);
            ui.submit(queue, encoder);
            (hit, target.read(device))
        };
        let (hit, original) = draw(false, false, true);
        assert!(!hit);
        let (hit, edited) = draw(false, true, true);
        assert!(hit && original != edited);
        let reference = draw(false, true, false).1;
        assert!(edited == reference);
        let (hit, changed) = draw(true, true, true);
        assert!(!hit && edited != changed);
        assert!(changed == draw(true, true, false).1);
        let (hit, repeated) = draw(true, true, true);
        assert!(hit && repeated == changed);

        // With the same untracked image inside the sampling region, Rune
        // must filter it again. The layer's layout bounds are insufficient.
        let layer = rt
            .instances
            .iter_mut()
            .find(|i| i.kind() == Some(Kind::Layer))
            .unwrap();
        layer.clip[2] = 100.;
        assert!(Inputs::default().collect(&rt.instances, &[], None).is_none());
    }
}
