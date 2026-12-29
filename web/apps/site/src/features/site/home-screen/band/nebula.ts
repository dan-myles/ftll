/*
 * What hangs behind the band: a slow nebula, after the Pillars of Creation
 * the app prints behind its own windows. Columns of dust stand to either side
 * of an open sky, lit from where the band is, so their near edges burn and
 * their hearts stay black. It is thought out small and printed large: clouds
 * at a fraction of the screen, then an ordered dither at the screen's own size.
 */

export const NEBULA_FRAGMENT = `#version 300 es
precision highp float;
uniform float u_time;
uniform float u_aspect;
uniform vec2 u_drift;
in vec2 v_uv;
out vec4 color;

float hash(vec2 p) {
  vec3 q = fract(vec3(p.xyx) * 0.1031);
  q += dot(q, q.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
}

float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * f * (f * (f * 6. - 15.) + 10.);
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

// Dust: one slow fold for the great shapes, ridges on top for the torn edges.
float dust(vec2 p, int octaves) {
  float t = u_time * 0.008;
  vec2 q = p * vec2(1.05, 0.74);
  vec2 fold = vec2(fbm(q * 1.1 + t, 3), fbm(q * 1.1 + vec2(5.2, 1.3) - t, 3)) - 0.5;
  float body = fbm(q * 1.35 + fold * 1.5 + vec2(2.1, 4.4), octaves);
  float ridge = 1. - abs(2. * fbm(q * 3.6 + fold * 3.4 - t, octaves) - 1.);
  // Thick at the sides and the foot, open where the band turns.
  float side = abs(p.x + 0.06) / max(u_aspect, 0.75);
  float room = 0.40 * smoothstep(0.34, 1.0, side) + 0.24 * smoothstep(-0.30, -1.05, p.y)
    - 0.20 * smoothstep(0.75, 0.10, length(p * vec2(0.72, 1.) - vec2(0.05, 0.12)));
  return smoothstep(0.46, 0.80, body * 0.78 + ridge * 0.21 + room);
}

void main() {
  vec2 p = (v_uv * 2. - 1.) * vec2(u_aspect, 1.) + u_drift;
  vec2 to = vec2(0.10, 0.18) - p;
  float far = length(to);
  vec2 dir = to / max(far, 1e-3);

  float here = dust(p, 6);
  // What stands between this dust and the light.
  float between = 0.;
  for (int i = 1; i <= 5; i++) {
    float s = float(i) / 5.;
    between += dust(p + dir * min(far, 0.9) * s * s, 4);
  }
  float lit = exp(-between * 1.05);
  float near = 1. / (1. + 0.95 * far * far);
  // Edges that face the light: dust here, and less of it a little way on.
  float graze = clamp(here - dust(p + dir * 0.045, 6), 0., 1.);
  float brink = clamp(here - dust(p + dir * 0.014, 6), 0., 1.);

  float gas = fbm(p * 0.8 + vec2(7.7, 3.1) + u_time * 0.004, 5);
  vec3 sky = vec3(0.0006, 0.0014, 0.0042);
  sky += vec3(0.0024, 0.0135, 0.0400) * pow(gas, 2.6) * near * 3.4;
  sky += vec3(0.0260, 0.0060, 0.0170) * smoothstep(0.50, 0.82, gas) * near;

  // Where the light can't reach, a cold sheen still finds the folds.
  float fold = clamp((here - dust(p + vec2(-0.03, 0.05), 5)) * 2.5, 0., 1.);
  vec3 ember = mix(vec3(1.00, 0.47, 0.22), vec3(0.78, 0.17, 0.24), smoothstep(0.45, 1.35, far));
  vec3 cloud = vec3(0.0005, 0.0008, 0.0022);
  cloud += ember * lit * near * (0.012 + 0.46 * graze + 1.05 * brink);
  cloud += vec3(0.0030, 0.0085, 0.0240) * exp(-between * 0.42) * (0.4 + 1.2 * fold) * near;

  color = vec4(mix(sky, cloud, smoothstep(0.02, 0.40, here)), here);
}`

/** Prints the clouds at the screen's size, with stars behind them. */
export const PRINT_FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D u_image;
uniform float u_time;
uniform float u_wake;
uniform float u_cell;
uniform vec2 u_screen;
uniform vec2 u_drift;
in vec2 v_uv;
out vec4 color;

float hash(vec2 p) {
  vec3 q = fract(vec3(p.xyx) * 0.1031);
  q += dot(q, q.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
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

float stars(vec2 at, float size, float rare) {
  vec2 cell = floor(at / size), f = fract(at / size) - 0.5;
  float seed = hash(cell);
  if (seed < rare) return 0.;
  vec2 where = (vec2(hash(cell + 3.1), hash(cell + 7.7)) - 0.5) * 0.7;
  float bright = pow(hash(cell + 13.3), 5.);
  float d = length(f - where) * size;
  float twinkle = 0.78 + 0.22 * sin(u_time * (0.4 + seed) + seed * 90.);
  return (0.18 + bright) * twinkle * smoothstep(1.5, 0.2, d / (0.75 + 0.7 * bright));
}

void main() {
  vec2 dot_ = floor(gl_FragCoord.xy / u_cell);
  vec4 cloud = texture(u_image, (dot_ + 0.5) * u_cell / u_screen);
  vec4 smooth_ = texture(u_image, v_uv);
  // Print in a few inks, choosing between two by the dot's place in the grid.
  float light = max(cloud.r, max(cloud.g, cloud.b));
  float tone = pow(light, 0.4545) * 12.;
  float step_ = floor(tone + bayer(ivec2(dot_))) / 12.;
  vec3 printed = cloud.rgb / max(light, 1e-4) * pow(step_, 2.2);
  vec3 c = mix(smooth_.rgb, printed, 0.6);
  vec2 at = gl_FragCoord.xy / (u_cell * 0.5) + u_drift * 60.;
  float sky = 1. - smoothstep(0.02, 0.45, smooth_.a);
  c += (0.45 * stars(at, 34., 0.90) + 1.3 * stars(at + 400., 120., 0.82)) * sky * vec3(0.72, 0.84, 1.);
  color = vec4(c * u_wake, 1.);
}`
