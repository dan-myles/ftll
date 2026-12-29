import { NAME_BITS, NAME_PLACE } from "./name.ts"

/*
 * The press. The swarm and the night arrive as tone; each grain of the screen
 * gets one flat ink, chosen by an 8 by 8 ordered dither. The name is set in
 * the same grains, filling with chrome once the specks have landed on it.
 */

/** Inks, dark to light, as sRGB: the night's, then the wordmark's chrome, top to foot. */
const RAMPS = [
  ["#07070f", "#171c3a", "#3a4a92", "#a8648e", "#dca27c", "#f6e9d2"],
  ["#f4f1ea", "#a9c2e6", "#3f559f", "#12131f", "#cf6488", "#dfa06e"],
] as const

const ink = (hex: string) =>
  [1, 3, 5]
    .map((at) => (Number.parseInt(hex.slice(at, at + 2), 16) / 255).toFixed(4))
    .join(", ")

const INKS = RAMPS.flat()
  .map((hex) => `vec3(${ink(hex)})`)
  .join(",\n  ")

export const PRINT_FRAGMENT = `#version 300 es
precision highp float;
precision highp int;
uniform sampler2D u_image;
uniform sampler2D u_swarm;
uniform float u_cell;
uniform float u_time;
uniform float u_name;
uniform vec2 u_screen;
out vec4 color;

const vec3 INKS[12] = vec3[12](
  ${INKS});
const int NAME[9] = int[9](${NAME_BITS});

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

${NAME_PLACE}
bool lettered(ivec2 at) {
  if (at.x < 0 || at.x > 29 || at.y < 0 || at.y > 8) return false;
  return ((NAME[at.y] >> (29 - at.x)) & 1) == 1;
}

void main() {
  vec2 size = floor(u_screen / u_cell);
  vec2 grain = floor(gl_FragCoord.xy / u_cell);
  ivec2 here = ivec2(clamp(grain, vec2(0.), size - 1.));
  float night = texelFetch(u_image, here, 0).r, swarm = texelFetch(u_swarm, here, 0).r;
  // Behind the name, the picture sinks a little.
  swarm *= mix(1., 0.62, u_name);
  // However many specks share a grain, it brightens softly and never burns out.
  float tone = 1. - (1. - 0.80 * min(night, 1.)) * exp(-1.25 * swarm);
  float grid = bayer(ivec2(grain));
  vec3 c = pick(0, tone, grid);

  float unit = name_unit(size);
  vec2 corner = name_corner(size, unit);
  vec2 set = vec2(grain.x - corner.x, corner.y + 9. * unit - 1. - grain.y);
  ivec2 letter = ivec2(floor(set / unit));
  ivec2 shadow = ivec2(floor((set - vec2(floor(unit * 0.6))) / unit));
  // It arrives and leaves like breath on glass, once the specks are down.
  float burn = 0.58 * noise(set / unit * vec2(0.17, 0.55) + 3.) + 0.42 * grid;
  float there = smoothstep(burn - 0.30, burn + 0.30, u_name * 1.60 - 0.30);
  if (lettered(letter)) {
    float down = (set.y + 0.5) / (9. * unit);
    // Chrome shows you the room: the swarm, upside down and a little bent.
    vec2 room = vec2(grain.x + (set.x / (30. * unit) - 0.5) * size.x * 0.30, size.y * (0.92 - 0.80 * grain.y / size.y));
    float bend = texelFetch(u_swarm, ivec2(clamp(room, vec2(0.), size - 1.)), 0).r;
    float gleam = exp(-pow((set.x / (30. * unit) - fract(u_time * 0.30) * 2.2 + 0.6 + down * 0.12) * 12., 2.));
    vec3 chrome = pick(1, down + 0.26 * (min(bend, 1.2) - 0.20) - 0.10 * gleam, grid);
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
