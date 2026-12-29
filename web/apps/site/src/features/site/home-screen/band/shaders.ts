/*
 * The band's shaders. One surface, drawn three ways: a dark liquid chrome
 * skin, the threads combed along it, and the motes it sheds. All of them bend
 * it with `flow`, a field over space rather than over (u, v), so the half
 * twist never shows a seam.
 */

/** Threads across half the band. Each one closes after two turns, so it covers both halves. */
export const THREADS = 170
/** Segments along a thread's two turns. */
export const SEGMENTS = 840
/** The skin's grid, around the loop and across it. */
export const AROUND = 400
export const ACROSS = 30
export const MOTES = 1500

const SURFACE = `
uniform float u_time;
uniform float u_wake;
uniform vec2 u_fit;
uniform vec3 u_pointer;
uniform vec3 u_turn;

const float TAU = 6.28318530718;
const float WIDTH = 0.56;
const float CAMERA = 4.4;
// Raises the band, so it never reaches the words below it.
const float LIFT = 0.15;

float hash(float n) { return fract(sin(n * 127.1) * 43758.5453); }

mat3 pose() {
  float cs = cos(u_turn.x), ss = sin(u_turn.x);
  float ct = cos(u_turn.y), st = sin(u_turn.y);
  float cy = cos(u_turn.z), sy = sin(u_turn.z);
  mat3 spin = mat3(cs, ss, 0., -ss, cs, 0., 0., 0., 1.);
  mat3 tilt = mat3(1., 0., 0., 0., ct, st, 0., -st, ct);
  mat3 yaw = mat3(cy, 0., -sy, 0., 1., 0., sy, 0., cy);
  return yaw * tilt * spin;
}

vec3 flow(vec3 p) {
  float t = u_time;
  vec3 q = p * 1.25;
  q += 0.60 * sin(q.yzx * 1.6 + vec3(0.31, 0.27, -0.23) * t);
  q += 0.32 * sin(q.zxy * 2.7 + vec3(-0.37, 0.33, 0.29) * t);
  return 0.105 * sin(q.yzx * 1.9 + 0.42 * t) + 0.035 * sin(q.zxy * 4.3 - 0.55 * t);
}

vec3 band(float u, float v, mat3 m) {
  float w = WIDTH * (1. + 0.12 * sin(u + 0.35 * u_time));
  float r = 1. + v * w * cos(u * 0.5);
  vec3 p = vec3(r * cos(u), r * sin(u), v * w * sin(u * 0.5));
  p = m * (p + flow(p));
  // The pointer leans on whatever passes beneath it, like a hand on silk.
  vec2 d = p.xy - u_pointer.xy + vec2(0., LIFT);
  float near = exp(-dot(d, d) * 1.5) * u_pointer.z;
  p.z -= near * 0.42;
  p.xy += d * near * 0.22;
  return p;
}

void frame(float u, float v, mat3 m, out vec3 p, out vec3 n, out vec3 along) {
  const float E = 0.012;
  p = band(u, v, m);
  along = normalize(band(u + E, v, m) - band(u - E, v, m));
  vec3 over = band(u, v + E * 2., m) - band(u, v - E * 2., m);
  n = normalize(cross(along, over));
}

vec4 project(vec3 p) {
  float k = CAMERA / (CAMERA - p.z);
  return vec4((p.xy * k + vec2(0., LIFT)) * u_fit, -p.z * 0.2, 1.);
}
`

/*
 * What the metal reflects: the wordmark's chrome sky. White overhead falls
 * through blue to a black horizon, and rose and amber light it from below.
 */
const SKY = `
vec3 sky(vec3 r) {
  float e = r.y + 0.18 * r.x + 0.07 * sin(r.x * 4. + r.z * 3.);
  vec3 c = vec3(0.002, 0.003, 0.008);
  c = mix(c, vec3(0.03, 0.10, 0.55), smoothstep(0.08, 0.34, e));
  c = mix(c, vec3(0.20, 0.46, 1.00), smoothstep(0.32, 0.54, e));
  c = mix(c, vec3(1.00, 1.04, 1.12), smoothstep(0.54, 0.70, e));
  c = mix(c, vec3(0.02, 0.04, 0.10), smoothstep(0.72, 0.90, e));
  c = mix(c, vec3(0.80, 0.05, 0.26), smoothstep(-0.16, -0.38, e));
  c = mix(c, vec3(1.00, 0.36, 0.10), smoothstep(-0.40, -0.60, e));
  c = mix(c, vec3(0.01, 0.005, 0.01), smoothstep(-0.62, -0.84, e));
  return c;
}
`

export const SKIN_VERTEX = `#version 300 es
precision highp float;
${SURFACE}
in vec2 a_uv;
out vec3 v_p;
out vec3 v_n;
void main() {
  vec3 along;
  frame(a_uv.x, a_uv.y, pose(), v_p, v_n, along);
  gl_Position = project(v_p);
}`

export const SKIN_FRAGMENT = `#version 300 es
precision highp float;
${SKY}
uniform float u_wake;
in vec3 v_p;
in vec3 v_n;
out vec4 color;
void main() {
  vec3 view = normalize(vec3(0., 0., 4.4) - v_p);
  vec3 n = normalize(v_n);
  if (dot(n, view) < 0.) n = -n;
  float facing = dot(n, view);
  float rim = pow(1. - facing, 3.);
  vec3 c = sky(reflect(-view, n)) * (0.10 + 0.55 * rim);
  float depth = smoothstep(-1.7, 1.2, v_p.z);
  color = vec4(c * mix(0.18, 1., depth) * u_wake, 1.);
}`

export const THREAD_VERTEX = `#version 300 es
precision highp float;
${SURFACE}
uniform float u_threads;
uniform float u_segments;
uniform vec2 u_screen;
out vec3 v_p;
out vec3 v_n;
out vec3 v_along;
out float v_light;
out float v_room;
void main() {
  float id = float(gl_InstanceID);
  float seed = hash(id + 1.);
  float u = float(gl_VertexID) / u_segments * TAU * 2.;
  float v = pow((id + 0.5) / u_threads, 0.82);
  v += 0.020 * sin(u * 1.5 + seed * TAU + u_time * 0.5) * (1. - v * v);
  frame(u, v, pose(), v_p, v_n, v_along);
  // Light runs along each thread at its own pace.
  float run = 0.5 + 0.5 * cos(u * 0.5 - u_time * (0.24 + 0.30 * seed) + seed * TAU);
  v_light = pow(run, 26.) * step(0.45, seed) + 0.55 * smoothstep(0.98, 1., v);
  // On waking, the threads draw themselves around the loop.
  float drawn = u_wake * 1.25 - 0.25 * seed;
  v_light *= smoothstep(0., 0.08, drawn - u / (TAU * 2.));
  // Where threads crowd closer than a pixel or so, seen edge on or on a small
  // screen, their light would pile up. Dim them by how little room they have.
  vec4 here = project(v_p + v_n * 0.001);
  vec4 next = project(band(u, v - 0.02, pose()));
  float gap = length((here.xy - next.xy) * u_screen) * 0.5 / (0.02 * u_threads);
  v_room = clamp(gap * 0.66, 0.05, 1.15);
  gl_Position = here;
  gl_Position.z -= 0.004;
  if (u / (TAU * 2.) > drawn) v_light = -1.;
}`

export const THREAD_FRAGMENT = `#version 300 es
precision highp float;
${SKY}
in vec3 v_p;
in vec3 v_n;
in vec3 v_along;
in float v_light;
in float v_room;
out vec4 color;
void main() {
  if (v_light < 0.) discard;
  vec3 view = normalize(vec3(0., 0., 4.4) - v_p);
  vec3 n = normalize(v_n);
  if (dot(n, view) < 0.) n = -n;
  // Silk: a thread shines where the light crosses it, all along its length.
  vec3 along = normalize(v_along);
  vec3 key = normalize(vec3(-0.35, 0.85, 0.55));
  vec3 low = normalize(vec3(0.55, -0.75, 0.35));
  float a = dot(along, normalize(key + view));
  float b = dot(along, normalize(low + view));
  float sheen = pow(max(1. - a * a, 0.), 120.) * 1.15;
  float ember = pow(max(1. - b * b, 0.), 140.) * 0.8;
  vec3 r = reflect(-view, n);
  vec3 c = sky(r) * 0.36;
  c += vec3(0.62, 0.80, 1.) * sheen * smoothstep(-0.2, 0.7, n.y + 0.35);
  c += vec3(1., 0.30, 0.34) * ember * smoothstep(-0.3, 0.7, -n.y + 0.2);
  c += vec3(0.85, 0.93, 1.) * v_light * 1.2;
  float depth = smoothstep(-1.7, 1.25, v_p.z);
  color = vec4(c * mix(0.07, 1., depth * depth) * v_room, 1.);
}`

export const MOTE_VERTEX = `#version 300 es
precision highp float;
${SURFACE}
uniform float u_pixel;
out float v_glow;
out float v_warm;
void main() {
  float id = float(gl_VertexID);
  float a = hash(id + 0.13), b = hash(id + 7.7), c = hash(id + 31.3);
  float life = fract(c + u_time * (0.020 + 0.030 * a));
  vec3 p, n, along;
  frame(a * TAU + u_time * 0.05, b * 2. - 1., pose(), p, n, along);
  float away = life * life * 0.85 * (c > 0.5 ? 1. : -1.);
  p += n * away + 0.16 * life * sin(p.zxy * 3. + u_time * 0.3 + c * TAU);
  v_glow = sin(life * 3.14159) * (0.15 + 0.85 * pow(b, 4.)) * u_wake;
  v_warm = step(0.78, hash(id + 91.));
  float k = CAMERA / (CAMERA - p.z);
  gl_Position = project(p);
  gl_PointSize = u_pixel * (0.8 + 1.7 * a * a) * k;
}`

export const MOTE_FRAGMENT = `#version 300 es
precision highp float;
in float v_glow;
in float v_warm;
out vec4 color;
void main() {
  float d = length(gl_PointCoord - 0.5);
  float a = smoothstep(0.5, 0.05, d) * v_glow;
  color = vec4(mix(vec3(0.62, 0.80, 1.), vec3(1., 0.42, 0.40), v_warm) * a * 0.42, 1.);
}`

export const SCREEN_VERTEX = `#version 300 es
out vec2 v_uv;
void main() {
  v_uv = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  gl_Position = vec4(v_uv * 2. - 1., 0., 1.);
}`

/** One step down the bloom's pyramid; the first keeps only what is bright. */
export const DOWN_FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D u_image;
uniform vec2 u_texel;
uniform float u_first;
in vec2 v_uv;
out vec4 color;
void main() {
  vec3 c = texture(u_image, v_uv).rgb * 4.;
  c += texture(u_image, v_uv + u_texel * vec2(1., 1.)).rgb;
  c += texture(u_image, v_uv + u_texel * vec2(-1., 1.)).rgb;
  c += texture(u_image, v_uv + u_texel * vec2(1., -1.)).rgb;
  c += texture(u_image, v_uv + u_texel * vec2(-1., -1.)).rgb;
  c /= 8.;
  float peak = max(c.r, max(c.g, c.b));
  c *= mix(1., smoothstep(0.45, 1.5, peak), u_first);
  color = vec4(min(c, 6.), 1.);
}`

/** One step back up, spread wide and added to the level above. */
export const UP_FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D u_image;
uniform vec2 u_texel;
in vec2 v_uv;
out vec4 color;
void main() {
  vec2 t = u_texel;
  vec3 c = texture(u_image, v_uv + vec2(-t.x * 2., 0.)).rgb;
  c += texture(u_image, v_uv + vec2(t.x * 2., 0.)).rgb;
  c += texture(u_image, v_uv + vec2(0., t.y * 2.)).rgb;
  c += texture(u_image, v_uv + vec2(0., -t.y * 2.)).rgb;
  c += texture(u_image, v_uv + t).rgb * 2.;
  c += texture(u_image, v_uv - t).rgb * 2.;
  c += texture(u_image, v_uv + vec2(t.x, -t.y)).rgb * 2.;
  c += texture(u_image, v_uv + vec2(-t.x, t.y)).rgb * 2.;
  color = vec4(c / 12. * 0.72, 1.);
}`

/** Film response, then an ordered dither, so the falloff into black never bands. */
export const FINISH_FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D u_image;
uniform sampler2D u_bloom;
in vec2 v_uv;
out vec4 color;
float bayer(vec2 p) {
  ivec2 q = ivec2(p) & 7;
  int v = 0;
  for (int i = 0; i < 3; i++) {
    int x = (q.x >> i) & 1, y = (q.y >> i) & 1;
    v |= ((x ^ y) << (5 - 2 * i)) | (y << (4 - 2 * i));
  }
  return (float(v) + 0.5) / 64. - 0.5;
}
void main() {
  vec3 c = texture(u_image, v_uv).rgb + texture(u_bloom, v_uv).rgb * 0.26;
  c = (c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14);
  c = pow(clamp(c, 0., 1.), vec3(1. / 2.2));
  color = vec4(c + bayer(gl_FragCoord.xy) / 200., 1.);
}`
