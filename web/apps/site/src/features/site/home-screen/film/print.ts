/*
 * The press. A vision arrives as tone; each grain of the screen gets one flat
 * ink from its ramp, chosen by an 8 by 8 ordered dither. The name is set in
 * the same grains, so it can burn into the picture and out of it again.
 */

/** Inks, dark to light, as sRGB. The last ramp is the wordmark's chrome, top to foot. */
const RAMPS = [
  ["#060309", "#34091f", "#8c1a22", "#e2511c", "#ffab45", "#fff3cf"],
  ["#020309", "#07164a", "#1439c8", "#2f9bff", "#9be8ff", "#ffffff"],
  ["#07040a", "#2a0d2c", "#7c1a4c", "#e23d62", "#ffa184", "#fff1e0"],
  ["#020705", "#04261f", "#0a5a48", "#1fae84", "#a5f0c4", "#fbffe9"],
  ["#040308", "#101a52", "#2f5fff", "#ff3f8e", "#ff9a3c", "#fff6e0"],
  ["#ffffff", "#8fc0ff", "#2747c9", "#0a0b1c", "#ff4f8f", "#ff9a4a"],
  ["#07090f", "#10303a", "#1f6a6e", "#e0674a", "#f9b78a", "#fff1d6"],
  ["#0a0530", "#2417c9", "#8a1fff", "#ff35c4", "#8ef0ff", "#ffffff"],
  ["#05030d", "#2a0f57", "#7420d6", "#ff4d9d", "#d6ff57", "#fdffe8"],
  ["#00060f", "#06345a", "#0a7f86", "#6fb9c4", "#d8d3c8", "#ffffff"],
] as const

const ink = (hex: string) =>
  [1, 3, 5]
    .map((at) => (Number.parseInt(hex.slice(at, at + 2), 16) / 255).toFixed(4))
    .join(", ")

const INKS = RAMPS.flat()
  .map((hex) => `vec3(${ink(hex)})`)
  .join(",\n  ")

/** The wordmark's letters: 30 pixels by 9, each row as bits, the first pixel highest. */
const NAME = [
  "######..######..##......##....",
  "######..######..##......##....",
  "##........##....##......##....",
  "#####.....##....##......##....",
  "#####.....##....##......##....",
  "##........##....##......##....",
  "##........##....##......##....",
  "##........##....######..######",
  "##........##....######..######",
]
  .map((row) =>
    Number.parseInt(row.replaceAll("#", "1").replaceAll(".", "0"), 2),
  )
  .join(", ")

export const PRINT_FRAGMENT = `#version 300 es
precision highp float;
precision highp int;
uniform sampler2D u_image;
uniform float u_cell;
uniform float u_time;
uniform float u_name;
uniform float u_shake;
uniform vec2 u_screen;
out vec4 color;

const vec3 INKS[60] = vec3[60](
  ${INKS});
const int NAME[9] = int[9](${NAME});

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

float bayer(ivec2 q) {
  q &= 7;
  int v = 0;
  for (int i = 0; i < 3; i++) {
    int x = (q.x >> i) & 1, y = (q.y >> i) & 1;
    v |= ((x ^ y) << (5 - 2 * i)) | (y << (4 - 2 * i));
  }
  return (float(v) + 0.5) / 64.;
}

vec3 pick(int ramp, float tone, float grid) {
  int step_ = int(clamp(floor(clamp(tone, 0., 1.) * 5. + grid), 0., 5.));
  return INKS[ramp * 6 + step_];
}

bool lettered(ivec2 at) {
  if (at.x < 0 || at.x > 29 || at.y < 0 || at.y > 8) return false;
  return ((NAME[at.y] >> (29 - at.x)) & 1) == 1;
}

void main() {
  vec2 size = floor(u_screen / u_cell);
  vec2 grain = floor(gl_FragCoord.xy / u_cell);
  float beat = floor(u_time * 18.);

  // A bad signal: whole rows slip sideways at the height of a change.
  float row = floor(grain.y / (3. + 6. * hash(vec2(beat, 2.))));
  float slip = step(1. - 0.30 * u_shake, hash(vec2(row, beat))) * (hash(vec2(row, beat + 9.)) - 0.5);
  vec2 from = grain + vec2(floor(slip * u_shake * size.x * 0.10), 0.);
  vec4 seen = texelFetch(u_image, ivec2(clamp(from, vec2(0.), size - 1.)), 0);
  int ramp_ = int(seen.g * 16. + 0.5);
  // Behind the name, the picture sinks a stop or two.
  seen.r *= mix(1., 0.46, u_name);
  float grid = bayer(ivec2(grain));
  vec3 c = pick(ramp_, seen.r, grid);

  // The name. One letter pixel is a whole number of grains.
  float unit = max(2., floor(min(size.x * 0.70 / 30., size.y * 0.36 / 9.)));
  vec2 corner = floor((size - vec2(30., 9.) * unit) * 0.5) + vec2(0., floor(size.y * 0.02));
  vec2 set = vec2(grain.x - corner.x + floor(slip * (1. - u_name) * 60.), corner.y + 9. * unit - 1. - grain.y);
  ivec2 letter = ivec2(floor(set / unit));
  ivec2 shadow = ivec2(floor((set - vec2(floor(unit * 0.6))) / unit));
  // It arrives and leaves the way frost does: from its own grain outward.
  float burn = 0.62 * noise(set / unit * 0.42 + 3.) + 0.38 * grid;
  float there = step(burn, u_name * 1.10 - 0.05);
  if (lettered(letter)) {
    float down = (set.y + 0.5) / (9. * unit);
    // Chrome shows you the room: the vision, upside down and a little bent.
    vec2 room = vec2(grain.x + (set.x / (30. * unit) - 0.5) * size.x * 0.30, size.y * (0.92 - 0.80 * grain.y / size.y));
    float bend = texelFetch(u_image, ivec2(clamp(room, vec2(0.), size - 1.)), 0).r;
    float gleam = exp(-pow((set.x / (30. * unit) - fract(u_time * 0.55) * 2.2 + 0.6 + down * 0.12) * 12., 2.));
    vec3 chrome = pick(5, down + 0.30 * (bend - 0.30) - 0.10 * gleam, grid);
    chrome = mix(chrome, vec3(1.), step(grid, gleam * 0.85));
    c = mix(c, chrome, there);
    // The burning edge.
    float edge = there - step(burn, u_name * 1.10 - 0.14);
    c = mix(c, vec3(1., 0.93, 0.80), edge * step(0.01, u_name) * step(u_name, 0.99));
  } else if (lettered(shadow) && grid < 0.5) {
    c = mix(c, vec3(0.02, 0.02, 0.05), there);
  }

  // Square grains with a hair of dark between them, like a screen seen close.
  vec2 in_ = fract(gl_FragCoord.xy / u_cell) * u_cell;
  float gap = u_cell > 3.5 && (in_.x > u_cell - 1. || in_.y > u_cell - 1.) ? 0.72 : 1.;
  color = vec4(pow(c, vec3(2.2)) * gap, 1.);
}`

export const DOWN_FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D u_image;
uniform vec2 u_texel;
in vec2 v_uv;
out vec4 color;
void main() {
  vec3 c = texture(u_image, v_uv).rgb * 4.;
  c += texture(u_image, v_uv + u_texel * vec2(1., 1.)).rgb;
  c += texture(u_image, v_uv + u_texel * vec2(-1., 1.)).rgb;
  c += texture(u_image, v_uv + u_texel * vec2(1., -1.)).rgb;
  c += texture(u_image, v_uv + u_texel * vec2(-1., -1.)).rgb;
  color = vec4(c / 8., 1.);
}`

/** The print, plus the light a bright screen spills into a dark room. */
export const FINISH_FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D u_image;
uniform sampler2D u_near;
uniform sampler2D u_far;
in vec2 v_uv;
out vec4 color;
void main() {
  vec3 c = texture(u_image, v_uv).rgb;
  vec3 near = texture(u_near, v_uv).rgb, far = texture(u_far, v_uv).rgb;
  c = c * 1.04 + near * near * 0.42 + far * far * 0.55;
  vec2 d = v_uv - 0.5;
  c *= 1. - 0.42 * dot(d, d);
  color = vec4(pow(clamp(c, 0., 1.), vec3(1. / 2.2)), 1.);
}`
