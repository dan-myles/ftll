// FTLL Desktop / Launch. The destination cells and Bayer colours come from
// scripts/brand.py. Each grain is one instanced quad, including its wind trail.
struct Grain {
    @builtin(position) pos: vec4<f32>,
    @location(0) colour: vec3<f32>,
}

fn random(seed: u32) -> f32 {
    var v = seed * 747796405u + 2891336453u;
    v = ((v >> ((v >> 28u) + 4u)) ^ v) * 277803737u;
    return f32((v >> 22u) ^ v) / 4294967296.0;
}

@vertex
fn sand_vs(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32,
           @location(0) packed: u32) -> Grain {
    let dest = vec2<f32>(f32(packed & 32767u), f32((packed >> 15u) & 32767u)) / 32.0;
    let ramp = array<vec3<f32>, 4>(vec3<f32>(255.), vec3<f32>(143.,184.,255.),
        vec3<f32>(255.,95.,162.), vec3<f32>(255.,178.,36.));
    let colour = ramp[packed >> 30u];
    let t = p.m.w;
    let delay = dest.x / 720. * 0.45 + random(id*5u) * 0.25;
    let duration = 0.55 + random(id*5u+1u) * 0.30;
    let remaining = 1. - clamp((t-delay)/duration, 0., 1.);
    let wind = remaining * remaining * remaining;
    let corner = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    var point = dest;
    var ink = colour;
    if remaining > 0. {
        // Keep a stable subset in the air. All grains join the field on landing.
        if random(id ^ 0xad21fe17u) > 0.35 {
            return Grain(vec4<f32>(-2.,-2.,0.,1.), vec3<f32>(0.));
        }
        let start = vec2<f32>(-800. + random(id*5u+2u)*680. + (dest.y-225.)*0.5 + t*760.,
            (-40. + random(id*5u+3u)*530.)*0.7 + dest.y*0.3);
        let phase = random(id*5u+4u)*6.2831853;
        let swirl = vec2<f32>(sin(phase + t*9. + dest.y*0.03), cos(phase*1.3 + t*7.)*0.6);
        point = mix(dest, start + swirl*26., wind);
        point.x -= (1. - corner.x) * 13.2 * wind;
        let landed = 1. - wind;
        ink = mix(vec3<f32>(216.,176.,120.), colour, landed*landed*landed);
        ink *= 1. - (1. - corner.x) * 0.67 * wind;
    }
    // The art starts 60 points below the top of a 1440 by 900 window.
    let grid = vec2<f32>(720.,450.);
    let unit = min(p.rect.z/grid.x, p.rect.w/grid.y);
    let origin = p.rect.xy + vec2<f32>((p.rect.z - grid.x * unit)*0.5, p.rect.w/15.);
    let xy = origin + (floor(point) + corner) * unit;
    let ndc = xy / p.view.xy * 2. - 1.;
    return Grain(vec4<f32>(ndc.x, -ndc.y, 0., 1.), ink/255.);
}

@fragment
fn sand_fs(grain: Grain) -> @location(0) vec4<f32> {
    return out(grain.colour, clip_alpha(grain.pos.xy, p.clip, p.fade));
}
