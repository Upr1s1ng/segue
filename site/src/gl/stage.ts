// The page has one picture that moves at a time. A `Scene` is a place where one can be; `play` puts it on stage and takes
// the one before off, at rest. Off stage, off screen or in a hidden tab nothing is drawn, and neither is a picture at rest.
import { Engine, type Look } from './engine';
import { Gpu, type Paint } from './gpu';

export const calm = matchMedia('(prefers-reduced-motion: reduce)');

let gpu: Gpu | null | undefined;
/** Null means still pictures only. */
export const graphics = () => {
  if (gpu === undefined) gpu = Gpu.open();
  return gpu?.lost ? null : gpu;
};

/** Sizes to fall back to while things rush by, and then half the frames, if this device cannot keep up. */
const SIZES = [0.8, 0.65, 0.5];
const budget = { level: 0, slow: false, average: 16 };

let active: Scene | null = null;
let raf = 0;
let last = 0;

export class Scene {
  readonly engine = new Engine();
  private old: { paint: Paint; look: Look } | null = null;
  private seen = false;
  private stale = true;
  /** Called after every frame. */
  onframe = () => {};

  /** `cap`: most pixels ever drawn here. */
  constructor(readonly canvas: HTMLCanvasElement, public paint: Paint, private cap: number) {
    new IntersectionObserver(([e]) => {
      this.seen = e.isIntersecting;
      if (!this.seen && active === this) this.leave();
      else if (this.seen && this.stale) this.show();
    }).observe(canvas);
    let timer = 0;
    new ResizeObserver(() => {
      clearTimeout(timer);
      timer = window.setTimeout(() => { this.stale = true; if (this.seen) this.show(); }, 100);
    }).observe(canvas);
  }

  private fit() {
    const { canvas: c } = this, k = Math.min(devicePixelRatio || 1, 2);
    let w = c.clientWidth * k, h = c.clientHeight * k;
    const s = Math.min(1, Math.sqrt(this.cap / Math.max(1, w * h)));
    w = Math.max(2, Math.round(w * s));
    h = Math.max(2, Math.round(h * s));
    if (c.width !== w || c.height !== h) { c.width = w; c.height = h; }
  }

  private draw(scale = 1) {
    const { old } = this.engine;
    if (!old) this.old = null;
    const ok = graphics()?.draw(this.canvas, this.paint, this.engine.look, this.old && { ...this.old, share: old }, scale);
    if (ok) this.canvas.classList.add('on');
    return !!ok;
  }

  /** The picture as it is now, once. False without WebGL. */
  async show(): Promise<boolean> {
    if (!(await graphics()?.load(this.paint))) return false;
    if (active === this && this.engine.moving) { this.fit(); return true; }
    this.fit();
    const ok = this.draw();
    graphics()?.rest();
    this.stale = !ok;
    this.onframe();
    return ok;
  }

  /** The driver finishes a shader when it is first used. Better now, at rest, than in the first moments of an unlock. */
  warm() {
    const g = graphics(), { width, height } = this.canvas;
    if (!g || active === this || !this.seen) return;
    const scratch = document.createElement('canvas');
    scratch.width = width;
    scratch.height = height;
    for (const [blur, scale] of [[0.6, 1], [0.05, 1], [0, SIZES[0]]]) {
      g.draw(scratch, this.paint, { ...this.engine.look, blur }, null, scale);
      // Asking for a pixel makes the browser do its own part, the copy, as well.
      createImageBitmap(scratch, 0, 0, 1, 1).then((b) => b.close(), () => {});
    }
    g.rest();
  }

  /** Change something and let it move. */
  async play(change: (e: Engine, now: number) => void, paint = this.paint): Promise<boolean> {
    const g = graphics();
    if (!g || !(await g.load(paint)) || g.lost) return false;
    if (active !== this) { active?.leave(); active = this; }
    this.fit();
    const now = performance.now();
    this.engine.tick(now);
    const before = { paint: this.paint, look: this.engine.look };
    this.paint = paint;
    change(this.engine, now);
    if (this.engine.old) this.old = before;
    if (calm.matches || !this.seen) this.engine.finish();
    last = 0;
    if (!this.engine.moving) { this.draw(); this.onframe(); return true; }
    run();
    return true;
  }

  /** Off the stage, with everything where it was going. */
  leave() {
    if (active !== this) return;
    active = null;
    if (this.engine.moving) { this.engine.finish(); this.draw(); this.onframe(); }
    graphics()?.rest();
  }

  frame(now: number) {
    this.engine.tick(now);
    const rush = this.engine.rush;
    if (!this.draw(1 - (1 - SIZES[budget.level]) * rush)) this.engine.finish();
    this.onframe();
  }
}

function judge(ms: number) {
  if (ms > 200) return;
  // One hiccup is not a slow device.
  budget.average += (Math.min(ms, 50) - budget.average) / 12;
  if (budget.average < 25) return;
  budget.average = 16;
  if (budget.level < SIZES.length - 1) budget.level++;
  else budget.slow = true;
}

function run() {
  if (!raf) raf = requestAnimationFrame(tick);
}

function tick(now: number) {
  raf = 0;
  const s = active;
  if (!s) return;
  if (graphics()?.busy) return run();
  const gap = Math.max(s.engine.gap, budget.slow ? 30 : 0);
  if (now - last >= gap - 1) {
    if (last && gap === 12) judge(now - last);
    last = now;
    s.frame(now);
  }
  if (s.engine.moving) run();
  else graphics()?.rest();
}
