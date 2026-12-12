// FTLL dither. One fragment shader, nine modes, no textures, no buffers: everything arrives as
// immediates. Positions are snapped to device pixels so every dither pixel is a whole pixel.
// Rune's `CLIP_WGSL` is prepended, so a slot is cut by its clip, soft edges and rounded corners
// exactly as Rune cuts its own primitives.

struct P {
    rect: vec4<f32>,      // slot rect in pass pixels
    view: vec4<f32>,      // target size xy, device px per pt, time (s)
    m: vec4<f32>,         // mode, sRGB-encoded output, progress 0..1, seed
    c1: vec4<f32>,        // body (sRGB, alpha)
    c2: vec4<f32>,        // highlight
    params: vec4<f32>,    // cell pt, intensity, fade start, mode value
    hole: vec4<f32>,      // text-safe rect in slot pt
    s: array<vec4<f32>, 6>,
    clip: vec4<f32>,      // the slot's clip rect in pass pixels (x0, y0, x1, y1)
    fade: vec4<u32>,      // its packed soft edges and rounded clip, as Rune packed them
    radii: vec4<f32>,     // its own corners
}
var<immediate> p: P;

struct Out { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> }

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    let corner = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    let at = (p.rect.xy + corner * p.rect.zw) / p.view.xy * 2.0 - 1.0;
    return Out(vec4<f32>(at.x, -at.y, 0.0, 1.0), corner);
}

fn sample_at(i: u32) -> f32 { return p.s[i / 4u][i % 4u]; }

fn bayer8(c: vec2<u32>) -> f32 {
    let x = c.x & 7u;
    let xy = x ^ (c.y & 7u);
    let v = ((xy & 1u) << 5u) | ((x & 1u) << 4u) | ((xy & 2u) << 2u) | ((x & 2u) << 1u) | ((xy & 4u) >> 1u) | ((x & 4u) >> 2u);
    return (f32(v) + 0.5) / 64.0;
}

fn hash(q: vec2<f32>) -> f32 {
    var r = fract(q * vec2<f32>(123.34, 456.21));
    r = r + dot(r, r + 45.32);
    return fract(r.x * r.y);
}

fn vnoise(q: vec2<f32>) -> f32 {
    let i = floor(q);
    let f = fract(q);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash(i);
    let b = hash(i + vec2<f32>(1.0, 0.0));
    let c = hash(i + vec2<f32>(0.0, 1.0));
    let d = hash(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm(q: vec2<f32>) -> f32 {
    var v = 0.0;
    var a = 0.5;
    var x = q;
    for (var k = 0; k < 4; k++) {
        v += a * vnoise(x);
        x = x * 2.03 + vec2<f32>(17.1, 9.2);
        a *= 0.5;
    }
    return v;
}

// Three ridge lines, far to near, each brighter than the one behind it, over a sparse sky. The
// tone is what decides glyph density or Bayer coverage.
fn landscape(uv: vec2<f32>, aspect: f32, seed: f32, drift: f32) -> f32 {
    let x = uv.x * aspect + drift;
    var tone = pow(fbm(vec2<f32>(x * 4.0, uv.y * 7.0) + seed * 3.0), 3.0) * 1.3 * smoothstep(0.55, 0.05, uv.y);
    for (var i = 0; i < 3; i++) {
        let fi = f32(i);
        let base = 0.30 + fi * 0.13;
        let ridge = base + (0.10 + fi * 0.03) * (fbm(vec2<f32>(x * (0.9 + fi * 0.7), seed + fi * 7.3)) - 0.5) * 2.4;
        let d = uv.y - ridge;
        if d > 0.0 {
            let body = fbm(vec2<f32>(x * (3.0 + fi * 2.0), d * 8.0) + seed + fi * 11.0);
            let bright = 0.45 + fi * 0.27;
            let lit = (0.30 + 0.80 * body) * exp(-d * (5.0 - fi * 1.2)) + 0.35 * exp(-d * 60.0);
            tone = max(tone, clamp(lit * bright, 0.0, 1.0));
        }
    }
    return clamp(tone, 0.0, 1.0);
}

// 5x7 glyphs by density, rows top first, 5 bits each (bit 4 = left). Packed: rows 0-3 in x,
// rows 4-6 in y.
const GLYPHS = array<vec2<u32>, 11>(
    vec2<u32>(0u, 0u),                                                       // ' '
    vec2<u32>(0u, (4u << 5u)),                                               // '.' row 5
    vec2<u32>((4u << 10u), (4u << 5u)),                                      // ':' rows 1, 5
    vec2<u32>(14u, 0u),                                                      // '-' row 3
    vec2<u32>((14u << 5u), 14u << 10u),                                      // '=' rows 2, 4
    vec2<u32>((12u << 15u) | (4u << 10u) | (4u << 5u) | 4u, (4u << 10u) | (4u << 5u) | 14u),   // 'l'
    vec2<u32>((4u << 10u) | (4u << 5u) | 31u, (4u << 10u) | (4u << 5u)),     // '+'
    vec2<u32>((4u << 15u) | (4u << 10u) | (31u << 5u) | 4u, (4u << 10u) | (4u << 5u) | 3u),    // 't'
    vec2<u32>((3u << 15u) | (4u << 10u) | (31u << 5u) | 4u, (4u << 10u) | (4u << 5u) | 4u),    // 'f'
    vec2<u32>((10u << 15u) | (10u << 10u) | (31u << 5u) | 10u, (31u << 10u) | (10u << 5u) | 10u), // '#'
    vec2<u32>((14u << 15u) | (17u << 10u) | (23u << 5u) | 21u, (23u << 10u) | (16u << 5u) | 15u), // '@'
);

fn glyph_on(g: u32, col: u32, row: u32) -> bool {
    if col >= 5u || row >= 7u { return false; }
    let packed = GLYPHS[g];
    var bits = 0u;
    if row < 4u { bits = (packed.x >> ((3u - row) * 5u)) & 31u; } else { bits = (packed.y >> ((6u - row) * 5u)) & 31u; }
    return ((bits >> (4u - col)) & 1u) == 1u;
}

fn out(rgb: vec3<f32>, a: f32) -> vec4<f32> {
    let c = select(pow(max(rgb, vec3<f32>(0.0)), vec3<f32>(2.2)), rgb, p.m.y > 0.5);
    let k = clamp(a, 0.0, 1.0);
    return vec4<f32>(c * k, k);
}

// How much of the field survives at a point: the vertical fade, soft side edges, the hole.
fn keep(lpt: vec2<f32>, size: vec2<f32>) -> f32 {
    var k = 1.0;
    let v = lpt.y / size.y;
    if p.params.z > 0.0 { k *= 1.0 - smoothstep(p.params.z, 1.0, v); }
    k *= smoothstep(0.0, 0.04, lpt.x / size.x) * smoothstep(0.0, 0.04, 1.0 - lpt.x / size.x);
    if p.hole.z > 0.0 {
        let c = p.hole.xy + p.hole.zw * 0.5;
        let q = abs(lpt - c) - p.hole.zw * 0.5;
        let d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0);
        k *= mix(0.12, 1.0, smoothstep(0.0, 56.0, d));
    }
    return k;
}

fn glyphs(px: vec2<f32>, size_px: vec2<f32>) -> vec4<f32> {
    let scale = p.view.z;
    let cw = max(6.0, floor(p.params.x * scale / 6.0) * 6.0);   // cell is 6 glyph pixels wide
    let gp = cw / 6.0;
    let ch = gp * 9.0;
    let cell = floor(px / vec2<f32>(cw, ch));
    let inner = floor((px - cell * vec2<f32>(cw, ch)) / gp);
    let centre = (cell + 0.5) * vec2<f32>(cw, ch);
    let uv = centre / size_px;
    let t = landscape(uv, size_px.x / size_px.y, p.m.w, 0.0);
    let lpt = centre / scale;
    let k = keep(lpt, size_px / scale);
    let b = bayer8(vec2<u32>(cell));
    let level = t * p.params.y + (b - 0.5) * 0.10;
    var g = u32(clamp(floor(level * 11.0), 0.0, 10.0));
    // Reveal: each cell arrives at its own moment; for a few frames before it settles it shows a
    // neighbouring glyph, stepped at 15 per second, so the field resolves rather than fades.
    let h = hash(cell + p.m.w);
    let pr = p.m.z;
    if h > pr * 1.15 { return vec4<f32>(0.0); }
    if h > pr * 1.15 - 0.18 && pr < 1.0 {
        let step = floor(p.view.w * 15.0);
        g = u32(clamp(f32(g) + floor(hash(cell + step) * 5.0) - 2.0, 0.0, 10.0));
    }
    if !glyph_on(g, u32(inner.x), u32(inner.y) - 1u) || inner.y < 1.0 { return vec4<f32>(0.0); }
    let col = mix(p.c1.rgb, p.c2.rgb, smoothstep(0.55, 0.95, t));
    return out(col, mix(p.c1.a, p.c2.a, t) * k);
}

fn mark_bit(col: u32, row: u32) -> bool {
    if row >= 9u || col >= 41u { return false; }
    let k = col / 24u;
    return ((u32(sample_at(k * 9u + row)) >> (23u - col % 24u)) & 1u) == 1u;
}

fn mark(px: vec2<f32>, size_px: vec2<f32>) -> vec4<f32> {
    let scale = p.view.z;
    let mp = max(1.0, floor(p.params.x * scale));
    let dims = vec2<f32>(41.0, 9.0) * mp;
    let o = floor((size_px - dims) * 0.5);
    let q = px - o;
    let cell = floor(q / mp);
    let sub = floor((q - cell * mp) / max(1.0, floor(mp / 4.0)));
    let b = bayer8(vec2<u32>(sub + cell * 4.0));
    let pr = p.m.z;
    let inside = all(cell >= vec2<f32>(0.0)) && all(cell < vec2<f32>(41.0, 9.0));
    if inside && mark_bit(u32(cell.x), u32(cell.y)) {
        // The wake after the last L stays dithered: density falls off column by column.
        var full = 1.0;
        if cell.x >= 30.0 { full = clamp(1.0 - (cell.x - 29.0) / 12.0, 0.06, 1.0); }
        let arrive = clamp(pr * 1.7 - hash(cell + 3.0) * 0.7, 0.0, 1.0);
        if b < full * arrive {
            return out(select(p.c1.rgb, p.c2.rgb, cell.x >= 30.0), p.c1.a);
        }
        return vec4<f32>(0.0);
    }
    // Before it settles, the mark's neighbourhood is loose dither that thins to nothing.
    let near = clamp(1.0 - length(max(abs(cell - vec2<f32>(20.0, 4.0)) - vec2<f32>(20.5, 4.5), vec2<f32>(0.0))) / 4.0, 0.0, 1.0);
    let noise = (1.0 - pr) * 0.42 * near * hash(cell + floor(p.view.w * 12.0));
    if b < noise { return out(p.c1.rgb, p.c1.a * 0.5); }
    return vec4<f32>(0.0);
}

fn bars(px: vec2<f32>, size_px: vec2<f32>) -> vec4<f32> {
    let scale = p.view.z;
    let ps = max(1.0, floor(p.params.x * scale));
    let n = max(1.0, p.params.w);
    let cell = floor(px / ps);
    let cols = floor(size_px.x / ps);
    let per = cols / n;
    let i = u32(min(floor(cell.x / per), n - 1.0));
    let within = cell.x - f32(i) * per;
    if within >= floor(per) - 1.0 { return vec4<f32>(0.0); }
    let v = sample_at(i);
    let rows = floor(size_px.y / ps);
    let from_bottom = rows - 1.0 - cell.y;
    let b = bayer8(vec2<u32>(cell));
    if from_bottom < floor(v * rows + 0.5) {
        // Keep a visible weave even at full load. Height carries the value.
        let dens = 0.30 + 0.50 * v;
        if b < dens { return out(p.c1.rgb, p.c1.a); }
        return vec4<f32>(0.0);
    }
    if from_bottom < 1.0 && b < 0.5 { return out(p.c1.rgb, p.c1.a * 0.35); }
    return vec4<f32>(0.0);
}

fn progress(px: vec2<f32>, size_px: vec2<f32>) -> vec4<f32> {
    let scale = p.view.z;
    let ps = max(1.0, floor(p.params.x * scale));
    let cell = floor(px / ps);
    let f = (cell.x + 0.5) * ps / size_px.x;
    let v = p.params.w;
    let b = bayer8(vec2<u32>(cell + vec2<f32>(floor(p.view.w * 12.0) * 3.0, 0.0)));
    let edge = 0.10;
    var dens = 0.07;
    if f < v - edge { dens = 1.0; } else if f < v { dens = mix(1.0, 0.12, (f - (v - edge)) / edge); }
    if b < dens {
        let c = select(p.c1, p.c2, f < v);
        return out(c.rgb, c.a);
    }
    return vec4<f32>(0.0);
}

fn thinking(px: vec2<f32>, size_px: vec2<f32>) -> vec4<f32> {
    let scale = p.view.z;
    let ps = max(1.0, floor(p.params.x * scale));
    let cell = floor(px / ps);
    // A sweep over a row of short ticks. It says the agent is busy, never how far along it is.
    let mid = floor(size_px.y / ps * 0.5);
    let lane = abs(cell.y - mid);
    let cols = floor(size_px.x / ps);
    if cell.x % 2.0 != 0.0 { return vec4<f32>(0.0); }
    // Reduced motion holds the same silhouette at the centre.
    let phase = floor(p.view.w * 12.0);
    let head = select((phase % (cols + 6.0)) - 3.0, floor(cols * 0.5), p.params.w > 0.5);
    let delta = abs(cell.x - head);
    let height = max(0.0, 2.5 - delta * 0.5);
    if lane > height { return vec4<f32>(0.0); }
    return out(p.c1.rgb, p.c1.a * (0.32 + 0.68 * min(height, 1.0)));
}

fn field(px: vec2<f32>, size_px: vec2<f32>) -> vec4<f32> {
    let scale = p.view.z;
    let ps = max(1.0, floor(p.params.x * scale));
    let cell = floor(px / ps);
    let centre = (cell + 0.5) * ps;
    let uv = centre / size_px;
    let t = landscape(uv, size_px.x / size_px.y, p.m.w, 0.0) * p.params.y;
    let k = keep(centre / scale, size_px / scale);
    let h = hash(cell + p.m.w);
    if h > p.m.z * 1.15 { return vec4<f32>(0.0); }
    if bayer8(vec2<u32>(cell)) < t * k {
        return out(mix(p.c1.rgb, p.c2.rgb, smoothstep(0.6, 1.0, t)), p.c1.a);
    }
    return vec4<f32>(0.0);
}

// A field drifting: the landscape and its Bayer cells slide together one whole pixel every few
// live steps, so the pattern travels and never shimmers. The edges and the hole stay put.
// Not live (time 0, or reduced motion), it holds the landscape it stopped on.
fn drift(px: vec2<f32>, size_px: vec2<f32>) -> vec4<f32> {
    let scale = p.view.z;
    let ps = max(1.0, floor(p.params.x * scale));
    let cell = floor(px / ps);
    let travel = floor(floor(p.view.w * 12.0 + 0.5) / max(p.params.w, 1.0));
    let src = cell + vec2<f32>(travel, 0.0);
    let uv = (src + 0.5) * ps / size_px;
    let t = landscape(uv, size_px.x / size_px.y, p.m.w, 0.0) * p.params.y;
    let k = keep((cell + 0.5) * ps / scale, size_px / scale);
    if hash(cell + p.m.w) > p.m.z * 1.15 { return vec4<f32>(0.0); }
    if bayer8(vec2<u32>(src)) < t * k {
        return out(mix(p.c1.rgb, p.c2.rgb, smoothstep(0.6, 1.0, t)), p.c1.a);
    }
    return vec4<f32>(0.0);
}

// The mark's wake running on: Bayer density falling from the start of the slot to nothing at
// its end, the same gesture as the wake inside the mark.
fn trail(px: vec2<f32>, size_px: vec2<f32>) -> vec4<f32> {
    let scale = p.view.z;
    let ps = max(1.0, floor(p.params.x * scale));
    let cell = floor(px / ps);
    let f = (cell.x + 0.5) * ps / size_px.x;
    let dens = pow(max(1.0 - f, 0.0), 1.6) * 0.16 * p.params.y;
    if bayer8(vec2<u32>(cell)) < dens { return out(p.c1.rgb, p.c1.a); }
    return vec4<f32>(0.0);
}

fn shade(px: vec2<f32>, size_px: vec2<f32>) -> vec4<f32> {
    let mode = u32(p.m.x + 0.5);
    switch mode {
        case 6u: { return trail(px, size_px); }
        case 0u: { return glyphs(px, size_px); }
        case 1u: { return mark(px, size_px); }
        case 2u: { return bars(px, size_px); }
        case 3u: { return progress(px, size_px); }
        case 4u: { return thinking(px, size_px); }
        case 7u: { return drift(px, size_px); }
        case 8u: {
            // One threshold per printed point. Overlap adjacent steps so the frost settles
            // without flashing a high-contrast checkerboard under the rows.
            let threshold = bayer8(vec2<u32>(floor(px / p.view.z)));
            let phase = 1.4 * p.m.z - 0.2;
            return out(p.c1.rgb, smoothstep(phase - 0.2, phase + 0.2, threshold));
        }
        default: { return field(px, size_px); }
    }
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let c = shade(floor(in.pos.xy - p.rect.xy), p.rect.zw);
    if c.a <= 0.0 { return c; }
    var a = clip_alpha(in.pos.xy, p.clip, p.fade);
    if any(p.radii != vec4<f32>(0.0)) {
        let half = p.rect.zw * 0.5;
        a *= clamp(0.5 - sd_rounded(in.pos.xy - p.rect.xy - half, half, p.radii), 0.0, 1.0);
    }
    return c * a;
}
