// Turns the app's own shader files (../src/*.hlsl) into WebGL 2 ones while the site is built, so the page draws what
// Segue draws. It knows only the HLSL those files use. Something new there fails the build or `npm run check`.
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const src = new URL('../../src/', import.meta.url);
const read = (f) => readFileSync(new URL(f, src), 'utf8').replace(/\r\n/g, '\n');

/** HLSL widens single numbers to vectors by itself, GLSL does not. */
const HEAD = `#version 300 es
precision highp float;
precision highp int;
uniform vec2 res;
uniform float t, pose, energy, beat, wave, wave_amp;
uniform vec4 col[4];
uniform vec3 tint;
uniform float sat, light, alpha;
uniform vec4 sound, turn, lean;
uniform highp sampler2D tex, cells, desk, arrive, relief, shift;
in vec2 at_uv;
out vec4 shown;
struct V { vec4 pos; vec2 uv; };
float sat1(float x) { return clamp(x, 0., 1.); }
vec3 sat1(vec3 x) { return clamp(x, 0., 1.); }
vec2 sat1(vec2 x) { return clamp(x, 0., 1.); }
float lerp(float a, float b, float x) { return a + (b - a) * x; }
vec2 lerp(vec2 a, vec2 b, float x) { return a + (b - a) * x; }
vec3 lerp(vec3 a, vec3 b, float x) { return a + (b - a) * x; }
vec3 lerp(vec3 a, float b, float x) { return a + (vec3(b) - a) * x; }
vec3 lerp(float a, vec3 b, float x) { return vec3(a) + (b - vec3(a)) * x; }
float over(float a, float b) { return max(a, b); }
vec2 over(float a, vec2 b) { return max(b, vec2(a)); }
vec2 over(vec2 a, vec2 b) { return max(a, b); }
vec3 over(float a, vec3 b) { return max(b, vec3(a)); }
vec3 over(vec3 a, float b) { return max(a, vec3(b)); }
float power(float a, float b) { return pow(a, b); }
vec3 power(vec3 a, float b) { return pow(a, vec3(b)); }
// GLSL leaves open what happens when the first edge is the higher one. The app uses that on purpose.
float ease(float a, float b, float x) { x = clamp((x - a) / (b - a), 0., 1.); return x * x * (3. - 2. * x); }
void sincos(float x, out float s, out float c) { s = sin(x); c = cos(x); }
void sincos(vec2 x, out vec2 s, out vec2 c) { s = sin(x); c = cos(x); }
`;

const FINISH = `vec4 finish(vec3 c, float ring, vec4 pos) {
    c = ring > 0. ? c * (1. + lerp(0.95, 0.55, paper()) * ring) + ring * 0.014 * col[3].rgb : lerp(vec3(luma(c)), c, 1. + 0.45 * ring) * (1. + 0.50 * ring);
    float across = (pos.x / res.x - 0.5) * 2. + 0.45 * (pos.y / res.y - 0.5);
    c *= 1. + 1.1 * turn.w * exp(-sq((across - lerp(1.5, -1.5, turn.z)) / 0.20));
    c *= (1. + 0.34 * sound.x * ease(0., 0.25, luma(c))) * (1. - 0.22 * turn.y);
    c = max(vec3(0), lerp(vec3(luma(c)), c, sat)) * tint * light;
    c = mix(0.8 + 0.2 * (1. - exp((0.8 - c) / 0.2)), c, lessThan(c, vec3(0.8)));
    c = mix(1.055 * pow(max(c, vec3(1e-6)), vec3(1. / 2.4)) - 0.055, c * 12.92, lessThan(c, vec3(0.0031308)));
    float n = fract(52.9829189 * fract(dot(floor(pos.xy), vec2(0.06711056, 0.00583715))));
    return vec4((c + (n - 0.5) / 255.) * alpha, alpha);
}
`;

function glsl(s) {
  s = s
    .replace(/\/\/.*$/gm, '')
    .replace(/\[(unroll|loop|branch)\]\s*/g, '')
    .replace(/cells\.Load\(int3\(int2\((.+?)\) & 255, 0\)\)/g, 'CELL<$1>')
    // Every whole number becomes a float, loop counters too. Only array places stay whole.
    .replace(/(?<![\w.]|\de-)(\d+)(?![\w.])/g, '$1.')
    .replace(/CELL<(.+?)>/g, 'texelFetch(cells, ivec2($1) & 255, 0)')
    .replace(/\bint (\w+)/g, 'float $1')
    .replace(/(\([\w. +]+\)|\b\w+) % (\d+\.)/g, 'mod($1, $2)')
    .replace(/\bcol\[(.+?)\](?=[.\s;,)])/g, 'col[int($1)]')
    .replace(/\bj\[(\d)\.\]/g, 'j[$1]')
    .replace(/float2x2 j = \{ (.+?) \};/, 'mat2 j = mat2($1);')
    .replace(/\((k == 1\.)\)/g, 'float($1)')
    .replace(/\bside \?/g, 'side > 0. ?')
    .replace(/\bstatic const /g, 'const ')
    .replace(/\w+\.SampleLevel\(smp, /g, (m) => `textureLod(${m.split('.')[0]}, `)
    .replace(/^(\s*)float([234]) ([^;(]*?)= 0\.;/gm, (_, pad, n, rest) => `${pad}float${n} ${rest.replaceAll('= 0.', `= float${n}(0.)`)}= float${n}(0.);`)
    .replace(/(?<=;\s*|\n\s*)float([234]) (\w+) = 0\.;/g, 'float$1 $2 = float$1(0.);')
    .replace(/\bmix\(/g, 'blend(')
    .replace(/\b(\w+)\(([^()]*)\)\.xxx/g, 'vec3($1($2))')
    .replace(/: SV_\w+/g, '');
  const names = { float2: 'vec2', float3: 'vec3', float4: 'vec4', saturate: 'sat1', frac: 'fract', max: 'over', pow: 'power', smoothstep: 'ease' };
  return s.replace(/\b(float[234]|saturate|frac|max|pow|smoothstep)\b/g, (w) => names[w]);
}

const main = (entry) => `void main() { shown = ${entry}(V(vec4(gl_FragCoord.x, res.y - gl_FragCoord.y, 0., 1.), at_uv)); }\n`;

export function shaders() {
  const scene = read('scene.hlsl');
  const between = (a, b) => {
    const from = scene.indexOf(a), to = b ? scene.indexOf(b) : scene.length;
    if (from < 0 || to < from) throw new Error(`scene.hlsl has no "${from < 0 ? a : b}" any more`);
    return scene.slice(from, to);
  };
  const basics = glsl(between('float sq(', 'float4 finish(')) + FINISH;
  const noise = glsl(between('float noise(', 'float4 ps_ink('));
  const common = HEAD + basics + noise;
  const out = {};
  const add = (name, body, entry) => (out[name] = common + glsl(body) + main(entry));

  add('ribbons', between('float4 ps_ribbons(', '// ---- Liquid blobs'), 'ps_ribbons');
  add('ink', between('float4 ps_ink(', '// ---- Overlay'), 'ps_ink');
  for (const f of readdirSync(fileURLToPath(new URL('styles/', src)))) add(f.replace('.hlsl', ''), read(`styles/${f}`), 'ps_style');

  // The drops are worked out once per frame, in the vertex shader, as in the app.
  const drops = glsl(between('float4 ps_blobs(', '// ---- Ink in water')).replaceAll('Drops i', 'V i').replace(/i\.at\[k\]/g, 'at[int(k)]').replace(/k < BLOBS/g, 'k < 8.');
  out.blobs = common + 'flat in vec3 at[8];\n' + drops + main('ps_blobs');
  const drop = glsl(between('float3 drop(int k)', 'Drops vs_blobs('));

  const pictures = read('pictures.hlsl');
  const parts = pictures.split(/^\/\/ ---- /m);
  const shared = parts[0].slice(parts[0].indexOf('static const float PI'));
  for (const p of parts.slice(1)) {
    const entry = /float4 (ps_(\w+))\(V i\)/.exec(p);
    add(entry[2], shared + p.slice(p.indexOf('\n')), entry[1]);
  }
  // Pictures come with their first row on top, as in the app, so they need no turning.

  const vs = `#version 300 es
precision highp float;
out vec2 at_uv;
void main() {
  at_uv = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  gl_Position = vec4(at_uv * vec2(2, -2) + vec2(-1, 1), 0, 1);
}
`;
  const vsBlobs = `#version 300 es
precision highp float;
uniform float t, pose, energy, beat;
uniform vec4 lean;
out vec2 at_uv;
flat out vec3 at[8];
float sq(float x) { return x * x; }
float lerp(float a, float b, float x) { return a + (b - a) * x; }
vec2 lerp(vec2 a, vec2 b, float x) { return a + (b - a) * x; }
${drop}
void main() {
  at_uv = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  gl_Position = vec4(at_uv * vec2(2, -2) + vec2(-1, 1), 0, 1);
  for (int k = 0; k < 8; k++) at[k] = drop(float(k));
}
`;
  // ps_overlay without its fade: what lies on the picture here is the page itself. Our own textures are upside down
  // compared to Direct3D, so they are read from below.
  const overlay = `#version 300 es
precision highp float;
uniform highp sampler2D tex;
uniform vec2 res, part;
uniform float blur, taps, lod;
in vec2 at_uv;
out vec4 shown;
vec3 source(vec2 uv) {
  uv = 1. - abs(1. - abs(uv));
  uv = min(vec2(uv.x, 1. - uv.y) * part, part - 0.5 * exp2(ceil(lod)) / res);
  return textureLod(tex, uv, lod).rgb;
}
void main() {
  if (blur < 0.12) { shown = vec4(source(at_uv), 1); return; }
  vec3 s = vec3(0);
  float ws = 0.;
  int n = min(int(taps), 48);
  for (int k = 0; k < 48; k++) {
    if (k >= n) break;
    float r = sqrt((float(k) + 0.5) / float(n)), th = float(k) * 2.39996323, w = exp(-2. * r * r);
    s += w * source(at_uv + vec2(cos(th), sin(th)) * r * blur / res);
    ws += w;
  }
  shown = vec4(s / ws, 1);
}
`;
  return { programs: out, vs, vsBlobs, overlay };
}

export function looks() {
  return read('looks.txt').trim().split('\n').map((l) => {
    const [style, a, b, c, d, ...name] = l.split(' ');
    return { style, colors: [a, b, c, d], name: name.join(' ') };
  });
}

/** `import { … } from 'virtual:segue-shaders'`, and the list of looks from 'virtual:segue-looks' */
export function segue() {
  const id = 'virtual:segue-shaders', own = '\0' + id, list = 'virtual:segue-looks';
  return {
    name: 'segue-shaders',
    resolveId: (s) => (s === id || s === list ? '\0' + s : undefined),
    load(s) {
      if (s === '\0' + list) {
        this.addWatchFile(fileURLToPath(new URL('looks.txt', src)));
        return `export const looks = ${JSON.stringify(looks())};`;
      }
      if (s !== own) return;
      for (const f of ['scene.hlsl', 'pictures.hlsl', 'looks.txt']) this.addWatchFile(fileURLToPath(new URL(f, src)));
      const { programs, vs, vsBlobs, overlay } = shaders();
      const small = (c) => c.replace(/[ \t]+/g, ' ').replace(/\n\s+/g, '\n').replace(/\n+/g, '\n');
      const js = (v) => JSON.stringify(small(v));
      return `export const programs = {${Object.entries(programs).map(([k, v]) => `${JSON.stringify(k)}: ${js(v)}`)}};\nexport const vs = ${js(vs)}, vsBlobs = ${js(vsBlobs)}, overlay = ${js(overlay)};\n`;
    },
  };
}
