/*
 * The film's visions. Each is drawn in one tone, black to white, with a second
 * value naming the ramp of inks it is printed in; `print.ts` does the printing.
 */

const TOOLS = `
float hash(vec2 p) {
  vec3 q = fract(vec3(p.xyx) * 0.1031);
  q += dot(q, q.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
}

float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * (3. - 2. * f);
  return mix(
    mix(hash(i), hash(i + vec2(1., 0.)), f.x),
    mix(hash(i + vec2(0., 1.)), hash(i + vec2(1., 1.)), f.x), f.y);
}

float fbm(vec2 p, int octaves) {
  float sum = 0., weight = 0.5, all = 0.;
  mat2 turn = mat2(0.80, 0.60, -0.60, 0.80);
  for (int i = 0; i < octaves; i++) {
    sum += weight * noise(p);
    all += weight;
    p = turn * p * 2.03 + 17.3;
    weight *= 0.52;
  }
  return sum / all;
}
`

export const SCENE_FRAGMENT = `#version 300 es
precision highp float;
uniform float u_time;
uniform float u_part;
uniform float u_aspect;
uniform float u_take;
uniform float u_dt;
uniform vec2 u_from;
uniform vec2 u_focus;
uniform int u_scene;
uniform sampler2D u_last;
uniform vec2 u_look;
in vec2 v_uv;
out vec4 color;
${TOOLS}
const float PI = 3.14159265;

// Wind builds a dune up one long slope and drops it off a knife edge.
float dunes(vec2 p) {
  float bend = fbm(p * 0.045, 3);
  float s = fract(p.y * 0.060 + p.x * 0.040 + bend * 2.4);
  float ridge = s < 0.70 ? s / 0.70 : (1. - s) / 0.30;
  float tall = 0.55 + 1.2 * noise(p * 0.035 + 9.);
  float t = fract(p.y * 0.16 - p.x * 0.11 + 1.8 * noise(p * 0.10));
  float small = t < 0.7 ? t / 0.7 : (1. - t) / 0.3;
  return ridge * sqrt(ridge) * tall * 2.5 + small * 0.34;
}

// Tone of the sand along a ray, or -1 where the ray finds sky. y is its distance.
vec2 sand(vec2 p, float horizon, float high, vec3 sun, float forward) {
  vec3 eye = vec3(3., high, forward);
  vec3 ray = normalize(vec3(p.x, p.y - horizon, 1.45));
  float t = 1.5, was = t;
  bool hit = false;
  for (int i = 0; i < 64; i++) {
    vec3 q = eye + ray * t;
    float gap = q.y - dunes(q.xz);
    if (gap < 0.) { hit = true; break; }
    if (q.y > 5.5 && ray.y > 0.) break;
    was = t;
    t += max(0.08, gap * 0.45) + t * 0.012;
    if (t > 90.) break;
  }
  if (!hit) return vec2(-1., 90.);
  for (int i = 0; i < 6; i++) {
    float m = 0.5 * (was + t);
    vec3 q = eye + ray * m;
    if (q.y < dunes(q.xz)) t = m; else was = m;
  }
  vec2 q = (eye + ray * t).xz;
  float e = 0.03 + t * 0.005, here = dunes(q);
  vec3 n = normalize(vec3(here - dunes(q + vec2(e, 0.)), e, here - dunes(q + vec2(0., e))));
  float ripple = sin((q.x * 5. + q.y * 2.2 + 5. * noise(q * 0.5)) * 2.6) * exp(-t * 0.075);
  n = normalize(n + vec3(ripple * 0.10, 0., 0.));
  float lit = max(dot(n, sun), 0.);
  // The crest throws its shadow down the lee side.
  float shade = 1.;
  for (int i = 1; i <= 5; i++) {
    float s = float(i) * 0.55;
    shade = min(shade, smoothstep(-0.10, 0.22, here + sun.y / length(sun.xz) * s + 0.06 - dunes(q + normalize(sun.xz) * s)));
  }
  return vec2(0.05 + 0.90 * lit * shade + 0.05 * n.y, t);
}

// I. A drowned sun, and something perfectly round that has come to stand in it.
vec2 dawn(vec2 p) {
  p = p * (1. - 0.09 * u_part) + vec2(0., -0.02);
  const float H = -0.26;
  vec2 d = p - vec2(0.30, 0.10);
  float r = length(d), up = p.y - H;
  float veil = fbm(vec2(p.x * 0.7 - u_time * 0.03, p.y * 7.), 5);
  float tone = 0.40 * exp(-1.9 * up) * (0.40 + 0.60 * exp(-1.2 * d.x * d.x));
  tone += 0.34 * exp(-3.0 * max(r - 0.52, 0.));
  tone += 0.10 * smoothstep(0.46, 0.74, veil) * exp(-1.6 * up);
  float disc = smoothstep(0.520, 0.514, r);
  float cut = smoothstep(0.50, 0.60, veil + 0.10 * smoothstep(0.2, -0.3, d.y));
  tone = mix(tone, 0.99 - 0.34 * smoothstep(-0.2, 0.52, d.y), disc * (1. - 0.55 * cut));

  // The visitor. It does not reflect the sun so much as lean on it.
  vec2 c = p - vec2(-0.16 + 0.05 * u_part, 0.300 + 0.008 * sin(u_time * 0.4));
  float R = 0.265, q = length(c) / R;
  if (q < 1.) {
    vec3 n = vec3(c / R, sqrt(1. - q * q));
    float lit = pow(clamp(dot(n, normalize(vec3(0.86, -0.34, -0.12))), 0., 1.), 1.5);
    float seam = smoothstep(0.010, 0.0, abs(n.y - 0.02)) + 0.6 * smoothstep(0.008, 0., abs(n.y + 0.42));
    tone = 0.020 + 0.86 * lit + 0.05 * (fbm(n.xy * 9., 4) - 0.4) - 0.3 * seam * lit;
    tone += 0.10 * max(-n.y, 0.);
  }
  vec2 s = vec2(-1.);
  if (p.y < H + 0.24) s = sand(p, H, 4.3, normalize(vec3(0.74, 0.40, 0.16)), u_time * 1.6);
  if (s.x >= 0.) {
    float air = 1. - exp(-s.y * 0.020);
    float under = exp(-pow((p.x + 0.12) * 2.6, 2.)) * smoothstep(-0.95, -0.32, p.y);
    float haze = 0.38 * (0.40 + 0.60 * exp(-1.2 * d.x * d.x));
    tone = mix((0.05 + 1.05 * s.x) * (1. - 0.62 * under), haze, air * air);
  }
  return vec2(tone, 0.);
}

// II. The eclipse, twice: once above the water and once in it.
vec2 eclipse(vec2 p) {
  p *= 1.02 - 0.10 * u_part;
  const float H = -0.22;
  float below = step(p.y, H), depth = max(H - p.y, 0.);
  vec2 q = p;
  if (below > 0.5) {
    q.y = 2. * H - p.y;
    float k = 9. / (depth + 0.045);
    float swell = sin(k * 1.9 + u_time * 1.1 + 2. * noise(vec2(p.x * 3., k * 0.4)));
    q.x += swell * (0.004 + 0.075 * depth) + 0.05 * depth * (noise(vec2(p.x * 9. / (depth + 0.2), k - u_time)) - 0.5);
    q.y += 0.05 * depth * swell;
  }
  vec2 d = q - vec2(0., 0.215);
  const float R = 0.330;
  float r = length(d), a = atan(d.y, d.x);
  float hair = fbm(vec2(a * 2.6 + 0.5 * sin(r * 5. + u_time * 0.1), r * 1.3 - u_time * 0.07), 5);
  hair *= 0.35 + 1.5 * fbm(vec2(a * 11. + 20., r * 1.8 - u_time * 0.12), 4);
  float crown = exp(-2.7 * max(r - R, 0.)) * (0.10 + 1.9 * hair * hair * 2.2);
  float tone = 0.80 * crown + 0.9 * exp(-26. * abs(r - R)) + 0.02;
  // Baily's beads: the last light through the valleys at the edge.
  tone += 1.4 * exp(-900. * dot(d - R * vec2(0.80, 0.60), d - R * vec2(0.80, 0.60)));
  tone += 0.5 * exp(-28. * length(d - R * vec2(0.80, 0.60)));
  tone *= smoothstep(R - 0.008, R + 0.002, r);
  float star = step(0.9965, hash(floor(q * 260.))) * hash(floor(q * 260.) + 4.);
  tone += star * 0.7 * smoothstep(0.24, 0.02, tone) * step(R, r) * (1. - below);
  if (below > 0.5) {
    tone = tone * (0.74 - 0.55 * depth) + 0.025;
    float line = smoothstep(0.72, 1., sin((9. / (depth + 0.045)) * 1.9 + u_time * 1.1 + 3. * noise(vec2(p.x * 2.4, depth * 20.))));
    tone += 0.12 * line * exp(-abs(p.x) * 1.3) * smoothstep(0., 0.05, depth);
  }
  tone += 0.55 * exp(-abs(p.y - H) * 130.) * exp(-1.1 * abs(p.x));
  return vec2(tone, 1.);
}

// III. A hall too long to have been built.
float hall(vec3 q) {
  vec3 c = q;
  c.z = mod(q.z, 3.0) - 1.5;
  c.x = abs(q.x) - 2.35;
  float thick = 0.46 + 0.16 * smoothstep(0.35, 0., q.y + 1.) + 0.42 * smoothstep(3.0, 5.2, q.y);
  float flute = 0.020 * cos(atan(c.z, c.x) * 14.);
  float column = length(c.xz) - thick + flute;
  float plinth = max(max(abs(c.x), abs(c.z)) - 0.68, q.y + 0.80);
  float wall = 5.2 - abs(q.x);
  float vault = 6.4 - length(vec2(q.x * 0.9, max(q.y - 1.6, 0.) * 1.15));
  return min(min(min(column, plinth), q.y + 1.), min(wall, vault)) * 0.85;
}

float shaft(vec3 q) {
  float s = fract((q.z + (q.x + 2.35) * 0.62 + (q.y + 1.) * 0.50) / 3.0);
  return smoothstep(0.20, 0.30, s) * smoothstep(0.80, 0.70, s) * step(-2.2, q.x);
}

vec2 throne(vec2 p) {
  p.y += 0.06;
  vec3 eye_ = vec3(0.35 * sin(u_time * 0.13) + u_look.x * 0.3, 0.55, u_time * 3.4);
  vec3 ray = normalize(vec3(p.x, p.y, 1.25));
  float t = 0.05;
  for (int i = 0; i < 84; i++) {
    float d = hall(eye_ + ray * t);
    if (d < 0.002 * t || t > 70.) break;
    t += d;
  }
  vec3 q = eye_ + ray * t;
  float tone = 0.;
  if (t < 70.) {
    vec2 e = vec2(0.004 * t + 0.002, 0.);
    float h = hall(q);
    vec3 n = normalize(vec3(hall(q + e.xyy) - h, hall(q + e.yxy) - h, hall(q + e.yyx) - h));
    tone = 0.030 + 0.42 * max(n.z, 0.) * exp(-t * 0.020) + 0.10 * max(-n.x, 0.);
    float beam = shaft(q);
    float sun = max(dot(n, normalize(vec3(-0.76, 0.52, 0.)) ), 0.);
    tone += 0.85 * beam * sun * exp(-t * 0.028);
    if (n.y > 0.8) {
      float tile = max(step(0.96, fract(q.x * 0.9)), step(0.96, fract(q.z * 0.9)));
      tone = tone * (1. - 0.5 * tile) + 0.30 * exp(-abs(q.x) * 1.7) * smoothstep(2., 26., t);
    }
  }
  // Air with light in it.
  float air = 0.;
  for (int i = 0; i < 22; i++) {
    vec3 m = eye_ + ray * min(t, 34.) * (float(i) + hash(gl_FragCoord.xy)) / 22.;
    air += shaft(m) * smoothstep(4.6, 1.0, m.y) * (0.55 + 0.9 * noise(m.xz * 0.8 + vec2(0., u_time * 0.2)));
  }
  tone += air / 22. * 0.42;
  // What waits at the end.
  float r = length(p - vec2(-eye_.x * 0.03, 0.005));
  float door = smoothstep(0.172, 0.166, r);
  float far = smoothstep(24., 60., t);
  tone = mix(tone, 1., door * far);
  tone += 0.55 * exp(-6.0 * r) * (0.8 + 0.2 * sin(u_time * 1.3));
  return vec2(tone, 2.);
}

// IV. The night turns once around the stones.
vec2 trails(vec2 p) {
  p = p * (1.06 - 0.10 * u_part);
  vec2 pole = vec2(0., 0.20);
  vec2 d = p - pole;
  float r = length(d), a = atan(d.y, d.x);
  float gas = fbm(p * 1.3 + vec2(3., u_time * 0.02), 5);
  float tone = 0.03 + 0.26 * smoothstep(0.42, 0.80, gas) + 0.16 * exp(-2.4 * abs(p.y + 0.36));
  float turned = 0.7 + u_part * 2.4;
  for (int k = 0; k < 2; k++) {
    float n = r * (k == 0 ? 92. : 57.) + float(k) * 31.7;
    float ring = floor(n);
    for (int j = 0; j < 3; j++) {
      float seed = hash(vec2(ring, float(j + k * 7)));
      float at = mod(a / (2. * PI) + seed - u_part * 0.22, 1.) * 2. * PI;
      float bright = pow(hash(vec2(ring + 40., float(j + k * 3))), 2.6);
      float tail = smoothstep(turned, turned * 0.2, at) * step(at, turned);
      tone += bright * tail * smoothstep(0.5, 0.12, abs(fract(n) - 0.5)) * 1.15 * smoothstep(0.02, 0.10, r);
    }
  }
  // Two stones, and the light that has always stood between them.
  float ground = -0.44 - 0.05 * p.x * p.x + 0.010 * sin(p.x * 11.) + 0.03 * noise(vec2(p.x * 2.4, 3.));
  float beam = exp(-abs(p.x) * 95.) + 0.30 * exp(-abs(p.x) * 13.);
  tone += beam * step(ground, p.y) * (0.72 + 0.28 * noise(vec2(p.y * 14. - u_time * 2.2, 0.))) * 1.2;
  for (int side = -1; side <= 1; side += 2) {
    float s = float(side), top = 0.52 + (side < 0 ? 0.07 : 0.);
    float in_ = p.x * s - 0.150, wide = 0.215 - 0.045 * (p.y + 0.44);
    float stone = max(max(-in_, in_ - wide), p.y - top - 0.16 * in_);
    if (stone < 0.) {
      float rock = fbm(vec2(p.x * 9., p.y * 3.5) + s * 7., 5);
      float seam = smoothstep(0.02, 0., abs(fract(p.y * 3.1 + 0.2 * s) - 0.5) * 0.3);
      tone = 0.035 + 0.62 * exp(-in_ * 17.) * (0.55 + 0.8 * rock) + 0.10 * smoothstep(0.55, 0.75, rock) - 0.08 * seam;
    }
  }
  float land = p.y - ground;
  if (land < 0.) {
    float comb = 0.5 + 0.5 * sin((p.x * 30. + land * 120. + 6. * noise(p * 5.)));
    tone = 0.03 + 0.90 * exp(-abs(p.x) * 5.5 / (0.35 - land * 2.)) * (0.62 + 0.38 * comb) * exp(land * 3.2);
    tone += 0.10 * exp(land * 30.);
  }
  return vec2(tone, 3.);
}

// VI. A city built for something larger than people.
vec2 city(vec2 p) {
  p *= 1.06 - 0.12 * u_part;
  vec2 sun = vec2(-0.42, 0.34);
  float r = length(p - sun);
  float tone = 0.80 - 0.42 * smoothstep(-0.5, 1.1, p.y) + 0.12 * (fbm(vec2(p.x * 1.2 + u_time * 0.02, p.y * 4.), 4) - 0.5);
  tone = mix(tone, 1., smoothstep(0.205, 0.199, r));
  tone += 0.22 * exp(-3.6 * r);
  // Six ranks of slabs, each nearer one darker, with fog lying between them.
  for (int k = 0; k < 6; k++) {
    float n = float(k), near = n / 5.;
    float scale = mix(7.5, 1.25, near);
    float x = p.x * scale + n * 13.7 + u_time * 0.16 * (1. + near * 2.) + u_look.x * near * 0.25;
    float id = floor(x), f = fract(x);
    float seed = hash(vec2(id, n * 3. + 1.));
    float tall = mix(0.10, 0.62, pow(seed, 1.7)) + 0.06 - 0.56 * near * near;
    float wide = mix(0.26, 0.46, hash(vec2(id, n + 20.)));
    float lean = (hash(vec2(id, n + 5.)) - 0.5) * 0.16 * (p.y + 0.4);
    float at = abs(f - 0.5 + lean) - wide;
    // Some are cut on a slope; some carry a round void, as if a moon had been taken out.
    float top = p.y - tall - (seed > 0.55 ? 0.30 * (f - 0.5) : 0.);
    float slab = max(at / scale, top);
    vec2 v = vec2((f - 0.5 + lean) / scale, p.y - tall + 0.62 * wide / scale + 0.03);
    float hole = seed > 0.72 && near < 0.95 ? length(v) - 0.42 * wide / scale : 1.;
    float in_ = smoothstep(0.003, -0.003, max(slab, -hole));
    float dark = mix(0.62, 0.035, pow(near, 0.75));
    float face = smoothstep(-wide, wide, f - 0.5);
    float wall = dark + (0.17 - 0.10 * near) * (1. - face) * smoothstep(-0.4, 0.5, p.y);
    float course = smoothstep(0.86, 0.98, fract(p.y * scale * 2.2 + seed));
    wall -= 0.05 * course * (1. - near * 0.6);
    vec2 lamp = floor(vec2(f * mix(26., 90., near), p.y * scale * mix(17., 62., near)));
    wall += step(0.985, hash(lamp + id * 7.)) * (0.42 + 0.3 * near) * step(0.12, near)
      * step(0.3, hash(lamp + floor(u_time * 0.7 + 9. * hash(lamp))));
    float fog = smoothstep(0.10, -0.62, p.y + 0.30 * near - 0.16 * fbm(vec2(p.x * 1.6 + n * 3. - u_time * 0.05, n), 4));
    wall = mix(wall, mix(0.72, 0.40, near), fog * (1. - 0.45 * near));
    tone = mix(tone, wall, in_);
    tone = mix(tone, mix(0.74, 0.40, near), 0.35 * fog * (1. - near));
  }
  return vec2(tone, 6.);
}

// VII. The first render anyone ever loved: orbs over a chequered floor, forever.
float orbs(vec3 q, out float mirror) {
  vec2 cell = floor(q.xz / 5. + 0.5);
  float seed = hash(cell + 3.7);
  vec3 c = vec3(q.x - cell.x * 5., q.y - 0.5 - 1.6 * seed - 0.35 * sin(u_time * 1.6 + seed * 20.), q.z - cell.y * 5.);
  float ball = length(c) - (0.55 + 0.85 * seed);
  float floor_ = q.y + 1.4;
  mirror = ball < floor_ ? 1. : 0.;
  return min(ball, floor_);
}

float sky(vec3 d) {
  float up = max(d.y, 0.);
  float tone = 0.86 * exp(-5.5 * up) + 0.05;
  float moon = length(d.xy / max(d.z, 0.05) - vec2(0.0, 0.42));
  tone = d.z > 0. ? mix(tone, 1., smoothstep(0.262, 0.256, moon)) + 0.20 * exp(-5. * max(moon - 0.26, 0.)) : tone;
  return tone + 0.10 * smoothstep(0.5, 0.75, fbm(d.xz / (up + 0.12) * 0.7 + u_time * 0.2, 4)) * smoothstep(0.02, 0.2, up);
}

float tiles(vec3 q, float t) {
  vec2 k = floor(q.xz * 0.8);
  float check = mod(k.x + k.y, 2.);
  return mix(mix(0.05, 0.92, check), 0.55, smoothstep(14., 46., t));
}

vec2 orbit(vec2 p) {
  p += vec2(0., 0.06);
  vec3 eye_ = vec3(2.5 + 0.9 * sin(u_time * 0.7), 0.35, u_time * 5.2);
  vec3 ray = normalize(vec3(p + 0.05 * sin(p.yx * 3. + u_time), 1.15));
  float t = 0.1, mirror = 0.;
  for (int i = 0; i < 76; i++) {
    float d = orbs(eye_ + ray * t, mirror);
    if (d < 0.0015 * t || t > 60.) break;
    t += d * 0.86;
  }
  if (t > 60.) return vec2(sky(ray), 7.);
  vec3 q = eye_ + ray * t;
  float fog = smoothstep(10., 56., t), tone;
  if (mirror > 0.5) {
    vec2 e = vec2(0.002 * t, 0.);
    float m, h = orbs(q, m);
    vec3 n = normalize(vec3(orbs(q + e.xyy, m) - h, orbs(q + e.yxy, m) - h, orbs(q + e.yyx, m) - h));
    vec3 b = reflect(ray, n);
    float rim = pow(1. - max(dot(n, -ray), 0.), 3.);
    if (b.y < -0.01) {
      float far = (q.y + 1.4) / -b.y;
      tone = tiles(q + b * far, far * 2.) * 0.72;
    } else tone = sky(b);
    tone = tone * (0.62 + 0.38 * rim) + 0.35 * rim;
    tone += pow(max(dot(b, normalize(vec3(-0.4, 0.75, -0.5))), 0.), 60.);
  } else {
    vec2 cell = floor(q.xz / 5. + 0.5);
    float seed = hash(cell + 3.7);
    float under = length(q.xz - cell * 5.) / (0.55 + 0.85 * seed);
    tone = tiles(q, t) * (0.25 + 0.75 * smoothstep(0.35, 1.5, under));
  }
  return vec2(mix(tone, 0.80, fog), 7.);
}

// VIII. Down the throat: ring after ring of petals, or teeth.
vec2 throat(vec2 p) {
  vec2 d = p - 0.05 * vec2(sin(u_time * 1.3), cos(u_time * 1.1));
  float r = length(d), a = atan(d.y, d.x);
  float tone = 0.02;
  for (int k = 0; k < 3; k++) {
    float n = float(k);
    float l = log(r + 0.002) * 2.1 - u_time * 1.5 + n / 3.;
    float ring = floor(l), f = fract(l);
    float turn = a / (2. * PI) * 13. + ring * 0.5 + n * 0.33 + 0.55 * sin(l * 0.9 + u_time * 0.6);
    float side = abs(fract(turn) - 0.5) * 2.;
    float petal = 1. - f - pow(side, 1.8) * 0.9;
    if (petal > 0.) {
      float spine = exp(-side * 6.5);
      float lit = 0.10 + 0.72 * smoothstep(0., 0.55, petal) * (1. - 0.55 * side) + 0.30 * spine * f;
      lit += 0.75 * smoothstep(0.075, 0., petal);
      lit *= 0.55 + 0.45 * sin(a + ring * 1.7 + 1.0);
      tone = max(tone, lit * smoothstep(0.02, 0.55, r) * (1. - 0.14 * n));
    }
  }
  tone += 0.95 * exp(-r * 15.);
  return vec2(tone, 8.);
}

// IX. A window, and in it everything that has been on this screen until now.
vec2 windows(vec2 p) {
  float cloud = fbm(vec2(p.x * 1.1 - u_time * 0.12, p.y * 2.6), 5);
  float tone = 0.50 + 0.20 * p.y + 0.45 * smoothstep(0.48, 0.70, cloud);
  float hill = -0.52 + 0.13 * sin(p.x * 1.5 + 0.8) + 0.05 * sin(p.x * 3.3);
  if (p.y < hill) tone = 0.22 + 0.24 * (p.y - hill + 0.4) + 0.05 * noise(p * 60.);
  float ramp = 9.;
  float run = u_time * 0.95;
  for (int k = 0; k < 8; k++) {
    // From the nearest window to the farthest, each opening inside the last.
    float n = float(k) - fract(run), id = floor(run) + float(k);
    float s = exp2(1.35 - n * 0.82);
    vec2 half_ = vec2(0.66, 0.46) * s;
    vec2 at = 0.16 * s * vec2(sin(id * 2.4), cos(id * 1.7));
    for (int j = 4; j >= 0; j--) {
      vec2 q = p - at - float(j) * 0.050 * s * vec2(cos(id * 3.1), -0.8);
      vec2 b = abs(q) - half_;
      float out_ = max(b.x, b.y);
      if (out_ > 0.) continue;
      float bar = q.y - half_.y + 0.085 * s;
      tone = 0.80; ramp = 9.;
      if (out_ > -0.008 * s - 0.003) tone = 0.;
      else if (bar > 0.) {
        tone = 0.40 + 0.22 * step(0.5, fract(bar / s * 58.)) * step(q.x, half_.x - 0.17 * s);
        vec2 box = abs(q - half_ + vec2(0.055, 0.043) * s) - 0.024 * s;
        if (max(box.x, box.y) < 0.) tone = 0.98;
        if (max(box.x, box.y) < -0.007 * s) tone = 0.62;
      } else if (j == 0) {
        vec2 in_ = abs(q + vec2(0., 0.040 * s)) - half_ + vec2(0.024, 0.062) * s;
        if (max(in_.x, in_.y) < 0.) {
          vec2 uv = (q + vec2(0., 0.040 * s)) / (half_ - vec2(0.024, 0.062) * s) * 0.5 + 0.5;
          vec4 old = texture(u_last, uv);
          tone = old.r * 1.04; ramp = floor(old.g * 16. + 0.5);
        }
      }
    }
  }
  return vec2(tone, ramp);
}

// The dust the attractor is drawn over; its points are added afterwards.
vec2 swarm(vec2 p) {
  float gas = fbm(p * 1.1 + fbm(p * 1.7 + u_time * 0.03, 3) * 1.4, 5);
  float tone = 0.16 * smoothstep(0.40, 0.80, gas) + 0.20 * exp(-2.6 * dot(p, p));
  return vec2(tone, 4.);
}

float bayer(ivec2 q) {
  q &= 7;
  int v = 0;
  for (int i = 0; i < 3; i++) {
    int x = (q.x >> i) & 1, y = (q.y >> i) & 1;
    v |= ((x ^ y) << (5 - 2 * i)) | (y << (4 - 2 * i));
  }
  return (float(v) + 0.5) / 64.;
}

vec2 see(vec2 p) {
  if (u_scene == 0) return dawn(p);
  if (u_scene == 1) return eclipse(p);
  if (u_scene == 2) return throne(p);
  if (u_scene == 3) return trails(p);
  if (u_scene == 4) return swarm(p);
  if (u_scene == 5) return city(p);
  if (u_scene == 6) return orbit(p);
  if (u_scene == 7) return throat(p);
  return windows(p);
}

void main() {
  // A tall screen sees less to the sides, so the picture steps back a little.
  float back = mix(1.32, 1., smoothstep(0.5, 1.3, u_aspect));
  vec2 p = (v_uv * 2. - 1.) * vec2(u_aspect, 1.) * back;
  ivec2 at = ivec2(gl_FragCoord.xy);
  float grid = bayer(at);

  // The next vision opens in the heart of the last one, small and far away,
  // and the camera falls through.
  vec2 d = p - u_from;
  float away = length(d);
  float mouth = 3.3 * u_take * u_take;
  float torn = fbm(d * 2.2 / (0.25 + mouth) + float(u_scene) * 5.3, 4) - 0.5;
  float gap = away - mouth * (1. + 0.95 * torn) + 0.10 * (grid - 0.5) * (0.3 + mouth);
  // For a moment after, squares of the picture forget which vision they are in.
  float block = hash(floor(vec2(at) / 12.) + floor(u_time * 9.) * 1.7);
  float stale = step(block, 0.20 * (1. - smoothstep(0.55, 1., u_take)) * step(0.12, u_take));

  if (u_take < 1. && (gap > 0. || stale > 0.5)) {
    // The old one keeps rushing past, pulled into threads as it goes.
    vec2 wind = vec2(fbm(p * 1.6 + u_time * 0.8, 3), fbm(p * 1.6 + 7. - u_time * 0.8, 3)) - 0.5;
    vec2 q = u_from + d * exp(-u_dt * (2.4 + 5.0 * u_take)) + wind * u_dt * 1.5;
    vec2 uv = q / back / vec2(u_aspect, 1.) * 0.5 + 0.5;
    uv += (vec2(hash(vec2(at) + u_time), hash(vec2(at) - u_time)) - 0.5) / vec2(textureSize(u_last, 0)) * 0.9;
    vec4 old = texture(u_last, uv);
    float brim = smoothstep(0.42, 0., gap) * smoothstep(0., 0.12, u_take);
    old.r = clamp(old.r + 0.42 * brim * brim, 0., 1.);
    // Near the mouth it is already being repainted in the next vision's inks.
    if (grid < brim * 0.9) old.g = see(u_focus).y / 16.;
    color = old;
    return;
  }

  float near = 0.13 + 0.87 * u_take * u_take * (3. - 2. * u_take);
  vec2 q = (p - u_from * (1. - near)) / near;
  // Within a vision the camera leans in, and then it falls.
  float fall = 1.12 - 0.26 * u_part - 0.36 * pow(u_part, 4.);
  q = u_focus + (q - u_focus) * fall + u_look * vec2(0.030, 0.018);
  vec2 seen = see(q);
  // The foot of the frame stays dark enough to read a line of type on.
  float foot = 1. - 0.42 * smoothstep(0.17, 0.02, v_uv.y);
  color = vec4(clamp(seen.x, 0., 1.) * foot, seen.y / 16., 0., 1.);
}`

/** The Lorenz attractor, as sand: every point is one grain on one long path. */
export const GRAIN_VERTEX = `#version 300 es
precision highp float;
in vec3 a_at;
uniform float u_time;
uniform float u_part;
uniform float u_aspect;
uniform float u_gain;
uniform float u_count;
out float v_tone;
${TOOLS}
void main() {
  float id = float(gl_VertexID);
  float seed = hash(vec2(id, 3.)), other = hash(vec2(id, 7.));
  vec3 p = a_at;
  // It gathers out of the wind.
  float gather = smoothstep(0.02, 0.32, u_part - seed * 0.12);
  float loose = 1. - gather;
  p += loose * vec3(3.2 * (seed - 0.3), 1.6 * (other - 0.5), 2. * (hash(vec2(id, 11.)) - 0.5));
  p += 0.014 * (vec3(seed, other, hash(vec2(id, 5.))) - 0.5);
  float c = cos(0.9 * sin(u_time * 0.5)), s = sin(0.9 * sin(u_time * 0.5));
  p.xz = mat2(c, s, -s, c) * p.xz;
  float k = 2.6 / (2.6 - p.z);
  float fit = min(1., u_aspect * 0.86);
  // Light travels the path, so it reads as something still being written.
  float run = pow(0.5 + 0.5 * cos(6.2832 * (id / u_count * 26. - u_time * 0.8)), 10.);
  v_tone = (0.10 + 0.55 * run) * smoothstep(-1., 0.9, p.z + 0.3) * u_gain * (1. - 0.55 * loose);
  gl_Position = vec4(p.xy * k * fit * (1.02 + 0.30 * u_part + 0.9 * pow(u_part, 6.)) / vec2(u_aspect, 1.) + vec2(0., 0.04), 0., 1.);
  gl_PointSize = 1.;
}`

export const GRAIN_FRAGMENT = `#version 300 es
precision highp float;
in float v_tone;
out vec4 color;
void main() { color = vec4(v_tone, 0., 0., 0.); }`

export const SCREEN_VERTEX = `#version 300 es
out vec2 v_uv;
void main() {
  v_uv = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  gl_Position = vec4(v_uv * 2. - 1., 0., 1.);
}`
