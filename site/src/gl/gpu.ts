// One WebGL context for the whole page, drawing with the app's own shaders (tools/hlsl.mjs). The order of work and the
// shortcuts under the blur are those of src/gfx.rs. Whoever wants a picture hands over a plain canvas and gets it copied.
import { overlay, programs, vs, vsBlobs } from 'virtual:segue-shaders';
import type { Look } from './engine';
import type { Maps } from './pair';

export interface Style { style: string; colors: string[] }
export interface Pictures { a: HTMLCanvasElement; b: HTMLCanvasElement; maps: Maps; turn: string }
export type Paint = Style | Pictures;
export interface Old { paint: Paint; look: Look; share: number }

/** Blur radius on a screen 1080 pixels high. */
const BLUR_PX = 60;
/** Thin lines come out at another strength when drawn small, so these always get all their pixels. */
const FINE = new Set(['glass', 'threads', 'contours', 'dots']);

const isStyle = (p: Paint): p is Style => 'style' in p;
const programOf = (p: Paint) => (isStyle(p) ? p.style : p.turn);
const linear = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const linearOf = (hex: string) => [0, 2, 4].map((i) => linear(parseInt(hex.slice(i, i + 2), 16) / 255));
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

interface Program { p: WebGLProgram; at: (name: string) => WebGLUniformLocation | null }
interface Target { to: WebGLFramebuffer; tex: WebGLTexture; w: number; h: number }
interface Film { w: number; h: number; tex: WebGLTexture; steps: WebGLFramebuffer[]; soft: Target[] }

export class Gpu {
  lost = false;
  private ready = new Map<string, Program>();
  private coming = new Map<string, Promise<boolean>>();
  private cells: WebGLTexture;
  private film: Film | null = null;
  private pics: { of: Maps; tex: WebGLTexture[] } | null = null;
  private fence: WebGLSync | null = null;

  private constructor(readonly canvas: HTMLCanvasElement, private gl: WebGL2RenderingContext) {
    this.cells = this.noise();
    gl.disable(gl.DITHER);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.bindVertexArray(gl.createVertexArray());
    // Never start over: a graphics chip in trouble is best left alone. The page goes on with still pictures.
    canvas.addEventListener('webglcontextlost', () => { this.lost = true; });
  }

  /** Null where WebGL 2 is missing or would run on the processor. `?soft` allows the latter, for tests. */
  static open(): Gpu | null {
    const canvas = document.createElement('canvas');
    const soft = new URLSearchParams(location.search).has('soft');
    try {
      const gl = canvas.getContext('webgl2', { alpha: false, antialias: false, depth: false, stencil: false, powerPreference: 'low-power', failIfMajorPerformanceCaveat: !soft });
      return gl && new Gpu(canvas, gl);
    } catch {
      return null;
    }
  }

  // ---- Shaders, compiled when first needed and without holding up the page

  has(p: Paint) { return this.ready.has(programOf(p)) && this.ready.has('overlay'); }

  /** False if it cannot be had. */
  load(p: Paint): Promise<boolean> {
    return Promise.all([this.build(programOf(p)), this.build('overlay')]).then((v) => v.every(Boolean));
  }

  private build(name: string): Promise<boolean> {
    let c = this.coming.get(name);
    if (!c) this.coming.set(name, (c = this.compile(name)));
    return c;
  }

  private async compile(name: string): Promise<boolean> {
    const { gl } = this;
    const quiet = gl.getExtension('KHR_parallel_shader_compile');
    const p = gl.createProgram();
    for (const [kind, text] of [[gl.VERTEX_SHADER, name === 'blobs' ? vsBlobs : vs], [gl.FRAGMENT_SHADER, name === 'overlay' ? overlay : programs[name]]] as const) {
      const s = gl.createShader(kind);
      if (!s) return false;
      gl.shaderSource(s, text);
      gl.compileShader(s);
      gl.attachShader(p, s);
      gl.deleteShader(s);
    }
    gl.linkProgram(p);
    while (quiet && !this.lost && !gl.getProgramParameter(p, quiet.COMPLETION_STATUS_KHR)) await wait(16);
    if (this.lost) return false;
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) {
      const why = gl.getAttachedShaders(p)?.map((s) => gl.getShaderInfoLog(s)).join('\n');
      console.error(`Segue cannot draw ${name}: ${why || gl.getProgramInfoLog(p)}`);
      return false;
    }
    const places = new Map<string, WebGLUniformLocation | null>();
    const at = (n: string) => {
      if (!places.has(n)) places.set(n, gl.getUniformLocation(p, n));
      return places.get(n)!;
    };
    gl.useProgram(p);
    ['tex', 'cells', 'desk', 'arrive', 'relief', 'shift'].forEach((n, i) => gl.uniform1i(at(n), i));
    this.ready.set(name, { p, at });
    return true;
  }

  // ---- Textures

  private texture(edge: number, filter: number, mips = false) {
    const { gl } = this, t = gl.createTexture();
    gl.activeTexture(gl.TEXTURE7);
    gl.bindTexture(gl.TEXTURE_2D, t);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, edge);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, edge);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, mips ? gl.LINEAR_MIPMAP_LINEAR : filter);
    return t;
  }

  /** 256 x 256 noise cells, each with the random values of its four corners, as in gfx.rs. */
  private noise() {
    const { gl } = this;
    const hash = (x: number, y: number) => {
      let h = Math.imul(x & 255, 0x9e3779b1) ^ Math.imul(y & 255, 0x85ebca77);
      h = Math.imul(h ^ (h >>> 15), 0x2c1b3c6d);
      h ^= h >>> 13;
      return (h >>> 16) & 255;
    };
    const px = new Uint8Array(256 * 256 * 4);
    for (let i = 0; i < 65536; i++) {
      const x = i & 255, y = i >> 8;
      px.set([hash(x, y), hash(x + 1, y), hash(x, y + 1), hash(x + 1, y + 1)], i * 4);
    }
    const t = this.texture(gl.REPEAT, gl.NEAREST);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, 256, 256, 0, gl.RGBA, gl.UNSIGNED_BYTE, px);
    return t;
  }

  /** The smaller copies are made here and not by the driver: AMD's crashes in some cases, see the app's notes. */
  private picture(from: HTMLCanvasElement) {
    const { gl } = this, t = this.texture(gl.MIRRORED_REPEAT, gl.LINEAR, true);
    for (let level = 0, c = from; ; level++) {
      gl.texImage2D(gl.TEXTURE_2D, level, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, c);
      if (c.width === 1 && c.height === 1) return t;
      const small = document.createElement('canvas');
      small.width = Math.max(1, c.width >> 1);
      small.height = Math.max(1, c.height >> 1);
      small.getContext('2d', { willReadFrequently: true })!.drawImage(c, 0, 0, small.width, small.height);
      c = small;
    }
  }

  private map(m: Maps, px: Float32Array) {
    const { gl } = this, t = this.texture(gl.MIRRORED_REPEAT, gl.LINEAR);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA16F, m.w, m.h, 0, gl.RGBA, gl.FLOAT, px);
    return t;
  }

  private show(p: Pictures) {
    if (this.pics?.of === p.maps) return this.pics.tex;
    this.pics?.tex.forEach((t) => this.gl.deleteTexture(t));
    const { maps } = p;
    this.pics = { of: maps, tex: [this.picture(p.a), this.picture(p.b), this.map(maps, maps.arrive), this.map(maps, maps.relief), this.map(maps, maps.shift)] };
    return this.pics.tex;
  }

  /** What the blur reads. Only there during an unlock. */
  private filmOf(w: number, h: number): Film {
    if (this.film?.w === w && this.film.h === h) return this.film;
    this.rest();
    const { gl } = this;
    const levels = Math.floor(Math.log2(Math.max(w, h))) + 1;
    const target = (tex: WebGLTexture, level: number) => {
      const f = gl.createFramebuffer();
      gl.bindFramebuffer(gl.FRAMEBUFFER, f);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, level);
      return f;
    };
    const tex = this.texture(gl.MIRRORED_REPEAT, gl.LINEAR, true);
    gl.texStorage2D(gl.TEXTURE_2D, levels, gl.RGBA8, w, h);
    const soft = [1, 2].map((n) => {
      const t = this.texture(gl.MIRRORED_REPEAT, gl.LINEAR);
      gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, Math.max(1, w >> n), Math.max(1, h >> n));
      return { tex: t, to: target(t, 0), w: Math.max(1, w >> n), h: Math.max(1, h >> n) };
    });
    return (this.film = { w, h, tex, steps: Array.from({ length: Math.min(levels, 8) }, (_, i) => target(tex, i)), soft });
  }

  /** Nothing moves any more: give back what only moving pictures need. */
  rest() {
    const { gl, film } = this;
    if (!film) return;
    film.steps.forEach((f) => gl.deleteFramebuffer(f));
    film.soft.forEach((s) => { gl.deleteFramebuffer(s.to); gl.deleteTexture(s.tex); });
    gl.deleteTexture(film.tex);
    this.film = null;
  }

  // ---- Drawing

  /** Whether the chip still has a frame of ours to finish. There is never more than one. */
  get busy() {
    const { gl, fence } = this;
    if (!fence || this.lost) return false;
    if (gl.clientWaitSync(fence, 0, 0) === gl.TIMEOUT_EXPIRED) return true;
    gl.deleteSync(fence);
    this.fence = null;
    return false;
  }

  private pass(name: string, to: WebGLFramebuffer | null, w: number, h: number, values: Record<string, number | number[]>) {
    const { gl } = this, { p, at } = this.ready.get(name)!;
    gl.bindFramebuffer(gl.FRAMEBUFFER, to);
    gl.viewport(0, 0, w, h);
    gl.useProgram(p);
    gl.uniform2f(at('res'), w, h);
    for (const [k, v] of Object.entries(values)) {
      const u = at(k);
      if (typeof v === 'number') gl.uniform1f(u, v);
      else if (v.length === 2) gl.uniform2fv(u, v);
      else if (v.length === 3) gl.uniform3fv(u, v);
      else gl.uniform4fv(u, v);
    }
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  private bind(unit: number, t: WebGLTexture) {
    this.gl.activeTexture(this.gl.TEXTURE0 + unit);
    this.gl.bindTexture(this.gl.TEXTURE_2D, t);
  }

  private scene(to: WebGLFramebuffer | null, w: number, h: number, paint: Paint, look: Look, old: Old | null) {
    const { gl } = this;
    const one = (p: Paint, l: Look, alpha: number) => {
      const values: Record<string, number | number[]> = { t: l.clock, pose: l.pose, energy: l.energy, beat: 0, wave: 0, wave_amp: 0, tint: [1, 1, 1], sat: 1, light: 1, alpha };
      if (isStyle(p)) {
        this.bind(1, this.cells);
        values.col = p.colors.flatMap((c) => [...linearOf(c), 1]);
      } else {
        const [a, b, ...maps] = this.show(p);
        this.bind(0, a);
        this.bind(1, this.cells);
        this.bind(2, b);
        maps.forEach((m, i) => this.bind(3 + i, m));
      }
      this.pass(programOf(p), to, w, h, values);
    };
    one(paint, look, 1);
    if (old && old.share > 0 && this.has(old.paint)) {
      gl.enable(gl.BLEND);
      one(old.paint, old.look, old.share);
      gl.disable(gl.BLEND);
    }
  }

  private over(to: WebGLFramebuffer | null, w: number, h: number, from: WebGLTexture, blur = 0, taps = 0, lod = 0, part = [1, 1]) {
    this.bind(0, from);
    this.pass('overlay', to, w, h, { blur: (blur * BLUR_PX * h) / 1080, taps, lod, part });
  }

  /** One frame on `to`. `scale` below 1 works out fewer pixels while things move too fast to see them. */
  draw(to: HTMLCanvasElement, paint: Paint, look: Look, old: Old | null = null, scale = 1): boolean {
    if (this.lost || !this.has(paint)) return false;
    const { gl, canvas } = this, { width: W, height: H } = to;
    if (canvas.width !== W || canvas.height !== H) { canvas.width = W; canvas.height = H; }
    const fine = isStyle(paint) && FINE.has(paint.style);
    if (fine) scale = 1;
    const px = (look.blur * BLUR_PX * H) / 1080;
    let w = W, h = H;
    if (px < 0.12) {
      if (scale < 1) { w = Math.ceil((W * scale) / 2) * 2; h = Math.ceil((H * scale) / 2) * 2; }
      this.scene(null, w, h, paint, look, old);
    } else {
      const f = this.filmOf(W, H);
      let [step, soft] = px >= 32 ? [2, 1] : px >= 16 ? [2, 0] : px >= 7 ? [1, 0] : [0, -1];
      if (fine) step = Math.max(step, 1) - 1;
      const level = (n: number, i: number) => Math.max(1, n >> i);
      const cut = (n: number) => (step > 0 ? n : Math.min(n, Math.ceil((n * scale) / 2) * 2));
      const sw = cut(level(W, step)), sh = cut(level(H, step));
      this.scene(f.steps[step], sw, sh, paint, look, old);
      const taps = step > 0 ? 48 : Math.min(48, Math.max(10, 4 * px));
      const lod = Math.max(step, Math.log2(px * Math.sqrt(Math.PI / Math.floor(taps))));
      // The smaller copies the blur reads, each half of the one before.
      const last = Math.min(Math.ceil(lod), f.steps.length - 1);
      this.bind(0, f.tex);
      for (let i = step + 1; i <= last; i++) {
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_BASE_LEVEL, i - 1);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAX_LEVEL, i - 1);
        this.over(f.steps[i], level(W, i), level(H, i), f.tex);
      }
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_BASE_LEVEL, 0);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAX_LEVEL, 1000);
      const part = step > 0 ? [1, 1] : [sw / W, sh / H];
      if (soft >= 0) {
        const s = f.soft[soft];
        this.over(s.to, s.w, s.h, f.tex, look.blur, taps, lod, part);
        this.over(null, W, H, s.tex);
      } else {
        this.over(null, W, H, f.tex, look.blur, taps, lod, part);
      }
    }
    this.fence = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
    gl.flush();
    const c = to.getContext('2d', { alpha: false })!;
    c.imageSmoothingQuality = 'high';
    c.drawImage(canvas, 0, H - h, w, h, 0, 0, W, H);
    return true;
  }
}
