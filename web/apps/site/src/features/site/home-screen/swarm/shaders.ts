import { LIT_COUNT, LIT_PIXELS, NAME_PLACE } from "./name.ts"

/** Points along the attractor's path, kept in a square texture this wide. */
export const PATH_SIDE = 256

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

/** The night behind the swarm: thin gas, and smoke drifting through it. */
export const NIGHT_FRAGMENT = `#version 300 es
precision highp float;
uniform float u_time;
uniform float u_aspect;
uniform vec2 u_look;
in vec2 v_uv;
out vec4 color;
${TOOLS}
void main() {
  vec2 p = (v_uv * 2. - 1.) * vec2(u_aspect, 1.) + u_look * vec2(0.020, 0.012);
  float t = u_time;
  float gas = fbm(p * 1.1 + fbm(p * 1.7 + t * 0.03, 3) * 1.4, 5);
  float tone = 0.15 * smoothstep(0.40, 0.80, gas) + 0.15 * exp(-2.2 * dot(p, p));
  vec2 q = p * vec2(0.50, 1.15) + vec2(-t * 0.16, t * 0.05);
  vec2 bend = vec2(fbm(q + t * 0.10, 3), fbm(q + vec2(5.2, 1.3) - t * 0.08, 3)) - 0.5;
  q += bend * 2.4;
  float broad = 1. - abs(2. * fbm(q * 0.9, 4) - 1.);
  float fine = 1. - abs(2. * fbm(q * 1.7 + 3., 4) - 1.);
  float body = smoothstep(0.34, 0.66, fbm(p * 0.8 + vec2(-t * 0.12, 7.), 3));
  tone += (0.40 * pow(broad, 9.) + 0.30 * pow(fine, 16.)) * (0.15 + 0.85 * body);
  color = vec4(tone, 0., 0., 1.);
}`

/** What the swarm drew a moment ago, fading. */
export const FADE_FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D u_image;
uniform float u_keep;
out vec4 color;
void main() {
  color = vec4(texelFetch(u_image, ivec2(gl_FragCoord.xy), 0).r * u_keep, 0., 0., 1.);
}`

/**
 * One speck. It flies in one of a few flocks, each strung out behind a leader,
 * then lands on the Lorenz attractor and is carried along it for good.
 */
export const SPECK_VERTEX = `#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;
uniform sampler2D u_path;
uniform float u_time;
uniform float u_landing;
uniform float u_leaving;
uniform float u_name;
uniform float u_aspect;
uniform float u_weight;
uniform float u_gust;
uniform vec2 u_gust_at;
uniform vec2 u_size;
uniform vec3 u_pointer;
out float v_tone;
${TOOLS}
${NAME_PLACE}
const float PATH = ${(PATH_SIDE * PATH_SIDE).toFixed(1)};
const vec2 LIT[${LIT_COUNT}] = vec2[${LIT_COUNT}](${LIT_PIXELS});

// A different number for every speck and every use, with no pattern to see.
float rand(uint salt) {
  uint n = uint(gl_VertexID) * 747796405u + salt * 2891336453u;
  n = ((n >> ((n >> 28u) + 4u)) ^ n) * 277803737u;
  return float((n >> 22u) ^ n) / 4294967296.;
}

float ease(float x) {
  x = clamp(x, 0., 1.);
  return x * x * x * (x * (x * 6. - 15.) + 10.);
}

vec3 path(float at) {
  float i = floor(at);
  ivec2 a = ivec2(mod(i, ${PATH_SIDE}.), mod(floor(i / ${PATH_SIDE}.), ${PATH_SIDE}.));
  float j = mod(i + 1., PATH);
  ivec2 b = ivec2(mod(j, ${PATH_SIDE}.), floor(j / ${PATH_SIDE}.));
  return mix(texelFetch(u_path, a, 0).xyz, texelFetch(u_path, b, 0).xyz, at - i);
}

// Air that turns: smooth, never still, and different everywhere.
vec3 air(vec3 p, float t) {
  return vec3(
    sin(p.y * 2.3 + t * 0.9) + cos(p.z * 1.9 - t * 0.7),
    sin(p.z * 2.1 - t * 0.8) + cos(p.x * 2.4 + t * 0.6),
    sin(p.x * 1.8 + t * 0.7) + cos(p.y * 2.6 - t * 0.9)) * 0.5;
}

vec3 leader(float flock, float t) {
  return vec3(
    1.35 * sin(t * 0.83 + flock * 1.31) + 0.55 * sin(t * 1.61 + flock * 2.17),
    0.62 * sin(t * 1.07 + flock * 2.63) + 0.30 * cos(t * 2.03 + flock * 0.91),
    0.75 * cos(t * 0.71 + flock * 1.93));
}

void main() {
  float a = rand(1u), b = rand(2u), d = rand(4u), e = rand(5u);
  // Spread along the path as evenly as can be, so the wings are threads, not clumps.
  float c = float(uint(gl_VertexID) * 2654435769u) / 4294967296.;
  float flock = floor(a * 6.);
  float lag = b * b * 0.6 + b * 1.7;

  // In flight. The flock swells and tightens, and dark waves run down it.
  float t = u_time * 0.62 - lag;
  vec3 loose = pow(vec3(rand(10u), d, rand(11u)) * 2. - 1., vec3(3.));
  float swell = 0.24 + 0.34 * (0.5 + 0.5 * sin(t * 1.3 + flock * 1.7));
  vec3 fly = leader(flock, t) + loose * swell;
  fly += 0.20 * air(fly * 1.6 + flock, u_time * 0.8);
  // The first time, they come from beyond the edges.
  fly *= 1. + 2.2 * exp(-u_time * 0.85) * vec3(1., 0.7, 0.2);
  float wave = 0.62 + 0.38 * sin(lag * 9. - u_time * 3.2 + flock * 2.);

  // Landed, and carried along the path.
  vec3 rest = path(mod(c * PATH + u_time * 62., PATH));
  rest += 0.016 * loose + 0.010 * air(rest * 4. + a * 6., u_time);

  // The head of each flock lands first and the rest pour in behind it.
  float land = ease((u_landing - flock * 0.42 - lag * 1.25 - e * 0.7) / 3.0);
  float lift = ease((u_leaving - flock * 0.30 - (2.3 - lag) * 0.9 - e * 0.6) / 3.2);
  float home = land * (1. - lift);
  // It sways, but always with its wings toward the visitor.
  float turn = -0.40 + 0.36 * sin(u_time * 0.13 + 2.2);
  float ct = cos(turn), st = sin(turn);
  rest.xz = mat2(ct, st, -st, ct) * rest.xz;
  // Nothing flies straight: every speck swings round on its way.
  float mid = 4. * home * (1. - home);
  vec3 p = mix(fly, rest, home);
  p += mid * (0.30 * air(p * 1.4 + flock, u_time * 0.9) + 0.22 * vec3(-p.y, p.x, 0.));

  float k = 2.8 / (2.8 - clamp(p.z, -1.6, 1.6));
  float fit = min(1., u_aspect * 0.86);
  vec2 at = p.xy * k * fit * 1.12 + vec2(0., 0.05);

  // The pointer parts them, and a press sends a ring of wind through.
  vec2 away = at - u_pointer.xy;
  at += normalize(away + 1e-4) * 0.13 * exp(-dot(away, away) * 11.) * u_pointer.z;
  vec2 out_ = at - u_gust_at;
  float far = length(out_), ring = far - u_gust * 1.5;
  at += normalize(out_ + 1e-4) * 0.34 * exp(-ring * ring * 9.) * exp(-u_gust * 1.1) * (0.5 + d);

  // Some of them leave the wings to spell the name.
  float called = 0.;
  if (e < 0.30) {
    vec2 pixel = LIT[int(d * ${LIT_COUNT}.) % ${LIT_COUNT}];
    float unit = name_unit(u_size);
    vec2 corner = name_corner(u_size, unit);
    vec2 cell = corner + vec2(pixel.x + rand(6u), 9. - pixel.y - rand(7u)) * unit;
    vec2 spot = (cell / u_size * 2. - 1.) * vec2(u_aspect, 1.);
    called = ease(u_name * 1.9 - 0.45 * pixel.x / 30. - 0.45 * rand(8u));
    float swing = 4. * called * (1. - called);
    vec2 toward = spot - at;
    at = mix(at, spot, called) + swing * (0.16 * vec2(-toward.y, toward.x) + 0.06 * air(vec3(at * 3., a * 4.), u_time).xy);
  }

  // Light travels the path, so it reads as something still being written.
  float run = pow(0.5 + 0.5 * cos(6.2832 * (c * 26. - u_time * 0.16)), 10.);
  float depth = smoothstep(-1.1, 1.0, p.z + 0.2);
  float tone = mix(0.30 * wave, 0.10 + 0.46 * run, home) * (0.35 + 0.9 * depth);
  tone *= 1. + 1.1 * mid;
  tone = mix(tone, 0.16, called);
  float bold = step(0.975, rand(9u)) * (1. - called);
  v_tone = tone * u_weight * (1. + 1.8 * bold);
  gl_Position = vec4(at / vec2(u_aspect, 1.), 0., 1.);
  gl_PointSize = 1. + bold + step(1.25, k) * bold;
}`

export const SPECK_FRAGMENT = `#version 300 es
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
