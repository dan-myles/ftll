/*
 * The press. A vision arrives as tone; each grain of the screen gets one flat
 * ink from its ramp, chosen by an 8 by 8 ordered dither. The name is set in
 * the same grains, so it can drift into the picture and out of it again.
 */

/** Inks, dark to light, as sRGB. The last ramp is the wordmark's chrome, top to foot. */
const RAMPS = [
  ["#0d0a10", "#2e1c28", "#6a3a3a", "#a8644a", "#d3a07a", "#ecdcc0"],
  ["#0a0d14", "#1a2740", "#34507a", "#6688ab", "#a6bccb", "#e6e8e2"],
  ["#0f0b12", "#2c2030", "#5c4150", "#946a6c", "#c9a08e", "#eadccb"],
  ["#090d0d", "#18282a", "#345250", "#66877c", "#a5bba4", "#e4e6d2"],
  ["#0a0a12", "#1d2342", "#42549a", "#a8688c", "#d6a080", "#efe2cc"],
  ["#f4f1ea", "#a9c2e6", "#3f559f", "#12131f", "#cf6488", "#dfa06e"],
  ["#0c1014", "#20343a", "#456466", "#b0776a", "#d9ae94", "#ece0cf"],
  ["#0d0c1e", "#2c2c5c", "#5d5590", "#a877a0", "#b9c6d6", "#eeeae0"],
  ["#0c0a14", "#2b2142", "#5c4682", "#a8688c", "#c9b98a", "#eeead4"],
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
uniform sampler2D u_next;
uniform float u_take;
uniform float u_cell;
uniform float u_time;
uniform float u_name;
uniform vec2 u_screen;
out vec4 color;

const vec3 INKS[54] = vec3[54](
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

// How far this grain has gone from the old vision to the new one. Wide enough
// that no edge ever crosses the screen, only a change of light.
float turned(vec4 seen) {
  float x = clamp(u_take * 1.9 - 0.9 * seen.a, 0., 1.);
  return x * x * (3. - 2. * x);
}

bool lettered(ivec2 at) {
  if (at.x < 0 || at.x > 29 || at.y < 0 || at.y > 8) return false;
  return ((NAME[at.y] >> (29 - at.x)) & 1) == 1;
}

void main() {
  vec2 size = floor(u_screen / u_cell);
  vec2 grain = floor(gl_FragCoord.xy / u_cell);
  ivec2 here = ivec2(clamp(grain, vec2(0.), size - 1.));
  vec4 old = texelFetch(u_image, here, 0), next = texelFetch(u_next, here, 0);
  float gone = turned(next);
  // Behind the name, the picture sinks a stop or two.
  float tone = mix(old.r, next.r, gone) * mix(1., 0.55, u_name);
  // Soft light: shadows never quite close and highlights never quite burn.
  tone = 0.045 + 0.84 * tone - 0.16 * tone * tone;
  tone += next.b * (0.62 - 0.45 * tone);
  float grid = bayer(ivec2(grain));
  // One tone, two sets of inks: the light changes first, then its colour.
  vec3 c = mix(
    pick(int(old.g * 16. + 0.5), tone, grid),
    pick(int(next.g * 16. + 0.5), tone, grid), gone);

  // The name. One letter pixel is a whole number of grains.
  float unit = max(2., floor(min(size.x * 0.70 / 30., size.y * 0.36 / 9.)));
  vec2 corner = floor((size - vec2(30., 9.) * unit) * 0.5) + vec2(0., floor(size.y * 0.02));
  vec2 set = vec2(grain.x - corner.x, corner.y + 9. * unit - 1. - grain.y);
  ivec2 letter = ivec2(floor(set / unit));
  ivec2 shadow = ivec2(floor((set - vec2(floor(unit * 0.6))) / unit));
  // It arrives and leaves the way the visions do: along the smoke.
  float burn = 0.58 * noise(set / unit * vec2(0.17, 0.55) + 3.) + 0.42 * grid;
  float there = smoothstep(burn - 0.30, burn + 0.30, u_name * 1.60 - 0.30);
  if (lettered(letter)) {
    float down = (set.y + 0.5) / (9. * unit);
    // Chrome shows you the room: the vision, upside down and a little bent.
    vec2 room = vec2(grain.x + (set.x / (30. * unit) - 0.5) * size.x * 0.30, size.y * (0.92 - 0.80 * grain.y / size.y));
    ivec2 seen = ivec2(clamp(room, vec2(0.), size - 1.));
    float bend = mix(texelFetch(u_image, seen, 0).r, texelFetch(u_next, seen, 0).r, gone);
    float gleam = exp(-pow((set.x / (30. * unit) - fract(u_time * 0.30) * 2.2 + 0.6 + down * 0.12) * 12., 2.));
    vec3 chrome = pick(5, down + 0.30 * (bend - 0.30) - 0.10 * gleam, grid);
    chrome = mix(chrome, vec3(0.957, 0.945, 0.918), step(grid, gleam * 0.5));
    c = mix(c, chrome, there);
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
  c = c + near * near * 0.16 + far * far * 0.22;
  vec2 d = v_uv - 0.5;
  c *= 1. - 0.34 * dot(d, d);
  color = vec4(pow(clamp(c, 0., 1.), vec3(1. / 2.2)), 1.);
}`
