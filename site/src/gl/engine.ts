// The app's timing (src/engine.rs), as much of it as a page needs. Everything that moves is a critically damped spring:
// it leaves smoothly, never overshoots, and can be sent somewhere else at any moment without a jump.

/** The lock picture blurs, as Windows does behind the sign-in box, and waits a moment. */
const BLUR = 260, HOLD = 420;
/** The surge. What lies on the desktop fades in during its last 30 %. */
const ANIM = 1500;
/** Fluid clock where the desktop comes to rest. The lock picture is 0. */
const REST = 6;
const SURGE = 420, DRIFT = 900, KICK = 1.2, SWAP = 900;
/** From desktop back to the lock picture. */
const LOCK = 420;
const MAX_STEP = 100;

export interface Look { clock: number; pose: number; energy: number; blur: number }
export const LOCKED: Look = { clock: 0, pose: 0, energy: 0, blur: 0 };
export const RESTING: Look = { clock: REST, pose: 1, energy: 0, blur: 0 };

export const smooth = (a: number, b: number, x: number) => {
  const t = Math.min(1, Math.max(0, (x - a) / (b - a)));
  return t * t * t * (t * (t * 6 - 15) + 10);
};

class Spring {
  v = 0;
  constructor(public x: number) {}
  /** Exact solution over `dt`, so the frame rate makes no difference. */
  step(goal: number, tau: number, dt: number) {
    const d = this.x - goal, j = this.v + d / tau, e = Math.exp(-dt / tau);
    this.x = goal + (d + j * dt) * e;
    this.v = (this.v - (j * dt) / tau) * e;
    if (Math.abs(this.x - goal) < 2e-3 && Math.abs(this.v * tau) < 2e-3) this.set(goal);
  }
  set(x: number) { this.x = x; this.v = 0; }
}

export class Engine {
  phase: 'locked' | 'play' | 'live' = 'live';
  private clock = new Spring(REST);
  private pose = new Spring(1);
  private goal = REST;
  private tau = DRIFT;
  private began = 0;
  private now = 0;
  private fading: { span: number; age: number } | null = null;

  /** Back to the lock picture. Whoever draws fades the old frame out over it. */
  lock(now: number) {
    this.tick(now);
    this.phase = 'locked';
    this.clock.set(0);
    this.pose.set(0);
    this.fading = { span: LOCK, age: 0 };
  }

  unlock(now: number) {
    this.tick(now);
    if (this.phase === 'play') return;
    this.phase = 'play';
    this.began = now;
    this.fading = null;
    this.clock.set(0);
    this.pose.set(0);
    this.goal = REST;
    this.tau = SURGE;
  }

  /** Another look: the old one fades while the fluid gets a push. */
  restyle(now: number) {
    this.tick(now);
    this.fading = { span: this.phase === 'locked' ? LOCK : SWAP, age: 0 };
    if (this.phase !== 'live') return;
    this.goal += KICK;
    this.tau = DRIFT;
  }

  /** Be where everything is heading. */
  finish() {
    if (this.phase === 'play') this.phase = 'live';
    if (this.phase === 'live') { this.clock.set(REST); this.goal = REST; this.pose.set(1); }
    this.fading = null;
  }

  tick(now: number) {
    const dt = Math.min(MAX_STEP, Math.max(0, now - this.now));
    this.now = now;
    if (this.fading && (this.fading.age += dt) >= this.fading.span) this.fading = null;
    if (this.phase === 'locked') return;
    if (this.phase === 'play') {
      if (now - this.began < HOLD) return;
      if (now - this.began >= HOLD + ANIM) this.phase = 'live';
    }
    this.clock.step(this.goal, this.tau, dt);
    this.pose.step(1, Math.min(this.tau, SURGE), dt);
  }

  get moving() {
    return this.phase === 'play' || !!this.fading || (this.phase === 'live' && (this.clock.x !== this.goal || this.pose.x !== 1));
  }

  /** Fluid speed as a share of the fastest the surge ever gets. */
  private get speed() { return Math.min(1, Math.max(0, (this.clock.v * Math.E * SURGE) / REST)); }
  /** How much of the detail the eye loses to the movement. */
  get rush() { return smooth(0.03, 0.25, this.speed); }

  /** Shortest useful time between two frames. Slow drifting looks the same with fewer. */
  get gap() {
    if (this.phase === 'play' || this.fading) return 12;
    return this.speed < 0.012 ? 62 : this.speed < 0.1 ? 30 : 12;
  }

  get look(): Look {
    let blur = 0;
    if (this.phase === 'play') {
      const t = this.now - this.began;
      blur = smooth(0, BLUR, t) * (1 - smooth(0, 0.32 * ANIM, t - HOLD));
    }
    return { clock: this.clock.x, pose: this.pose.x, energy: this.speed ** 2, blur };
  }

  /** How much of the frame before a change still shows, 1..0. */
  get old() { return this.fading ? 1 - smooth(0, this.fading.span, this.fading.age) : 0; }

  /** How much of what lies on the desktop shows, 0..1. */
  get desk() {
    if (this.phase === 'locked') return this.fading ? 1 - smooth(0, 0.5 * LOCK, this.fading.age) : 0;
    return this.phase === 'live' ? 1 : smooth(0.7 * ANIM, ANIM, this.now - this.began - HOLD);
  }

  /** The same for the clock and the hint on the lock screen. */
  get front() {
    if (this.phase === 'locked') return this.fading ? smooth(0.3 * LOCK, LOCK, this.fading.age) : 1;
    return this.phase === 'live' ? 0 : 1 - smooth(0, BLUR, this.now - this.began);
  }
}
