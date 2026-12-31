// What the picture shaders need to know about two pictures, worked out once: a port of src/pair.rs. Runs in a worker
// (pair.worker.ts), so the page stays responsive, and nothing leaves the browser.

export interface Maps {
  w: number;
  h: number;
  /** When the change arrives, 0..1: ink, liquid, silk. Then how near things in A are. */
  arrive: Float32Array;
  /** Light of A and B, the order in which A opens, nearness in B. */
  relief: Float32Array;
  /** Movement from A to B as a share of half the picture's size, and how sure it is. */
  shift: Float32Array;
  /** 0 = nothing in common, 1 = the same shapes. */
  alike: number;
  /** What suits these two best, and what does if shapes are not to be moved. */
  turn: string;
  plain: string;
}
export interface Img { w: number; h: number; px: Uint8ClampedArray }

const clamp = (v: number, a: number, b: number) => (v < a ? a : v > b ? b : v);

/** One value per spot, on a grid much coarser than the screen. */
class Grid {
  constructor(readonly w: number, readonly h: number, readonly v = new Float32Array(w * h)) {}
  static of(w: number, h: number, f: (x: number, y: number) => number) {
    const g = new Grid(w, h);
    for (let y = 0, i = 0; y < h; y++) for (let x = 0; x < w; x++, i++) g.v[i] = f(x, y);
    return g;
  }
  at(x: number, y: number) { return this.v[clamp(y, 0, this.h - 1) * this.w + clamp(x, 0, this.w - 1)]; }
  smooth(x: number, y: number) {
    x = clamp(x, -1, this.w);
    y = clamp(y, -1, this.h);
    const X = Math.floor(x), Y = Math.floor(y), fx = x - X, fy = y - Y;
    const top = this.at(X, Y) * (1 - fx) + this.at(X + 1, Y) * fx;
    const low = this.at(X, Y + 1) * (1 - fx) + this.at(X + 1, Y + 1) * fx;
    return top * (1 - fy) + low * fy;
  }
  each(f: (v: number) => number) { return new Grid(this.w, this.h, this.v.map(f)); }
  with(o: Grid, f: (a: number, b: number) => number) { return new Grid(this.w, this.h, this.v.map((a, i) => f(a, o.v[i]))); }
  /** Mean over a square of `r` spots each way, in time that does not depend on `r`. */
  mean(r: number) {
    r = Math.floor(r);
    const line = (from: Float32Array, to: Float32Array, start: number, n: number, step: number) => {
      const get = (i: number) => from[start + clamp(i, 0, n - 1) * step];
      let s = 0;
      for (let i = -r; i <= r; i++) s += get(i);
      // The sum drifts by a hair. Unchecked, the mean of nothing but zeros can end up below zero.
      let lo = Infinity, hi = -Infinity;
      for (let i = 0; i < n; i++) { lo = Math.min(lo, get(i)); hi = Math.max(hi, get(i)); }
      for (let i = 0; i < n; i++) {
        to[start + i * step] = clamp(s / (2 * r + 1), lo, hi);
        s += get(i + r + 1) - get(i - r);
      }
    };
    const a = new Grid(this.w, this.h), b = new Grid(this.w, this.h);
    for (let y = 0; y < this.h; y++) line(this.v, a.v, y * this.w, this.w, 1);
    for (let x = 0; x < this.w; x++) line(a.v, b.v, x, this.h, this.w);
    return b;
  }
  /** Close to a Gaussian. */
  blur(r: number) { return this.mean(r).mean(r).mean(r); }
  /** Smooth inside shapes, but keep their outlines, which are taken from `by` (guided filter). */
  within(by: Grid, r: number, eps: number) {
    const mi = by.mean(r), mp = this.mean(r);
    const va = by.with(by, (a, b) => a * b).mean(r).with(mi, (a, m) => a - m * m);
    const cov = by.with(this, (a, b) => a * b).mean(r).with(mi.with(mp, (a, b) => a * b), (a, b) => a - b);
    const a = cov.with(va, (c, v) => c / (v + eps));
    const b = mp.with(a.with(mi, (a, m) => a * m), (p, q) => p - q);
    return a.mean(r).with(by, (a, i) => a * i).with(b.mean(r), (x, b) => x + b);
  }
  /** Spread over 0..1 so that every step covers the same area. */
  even() {
    const order = new Uint32Array(this.v.length).map((_, i) => i).sort((a, b) => this.v[a] - this.v[b] || a - b);
    const out = new Grid(this.w, this.h), n = Math.max(1, this.v.length - 1);
    order.forEach((at, i) => { out.v[at] = i / n; });
    return out;
  }
  stretch() {
    let lo = Infinity, hi = -Infinity;
    for (const v of this.v) { if (v < lo) lo = v; if (v > hi) hi = v; }
    return this.each((v) => (v - lo) / Math.max(hi - lo, 1e-6));
  }
  get average() { return this.v.reduce((s, v) => s + v, 0) / this.v.length; }
}
type Planes = [Grid, Grid, Grid];

function planes(i: Img, w: number, h: number): Planes {
  const out: Planes = [new Grid(w, h), new Grid(w, h), new Grid(w, h)], n = new Float32Array(w * h);
  for (let y = 0, p = 0; y < i.h; y++) {
    const row = Math.floor((y * h) / i.h) * w;
    for (let x = 0; x < i.w; x++, p += 4) {
      const at = row + Math.floor((x * w) / i.w);
      out[0].v[at] += i.px[p] / 255;
      out[1].v[at] += i.px[p + 1] / 255;
      out[2].v[at] += i.px[p + 2] / 255;
      n[at]++;
    }
  }
  for (const g of out) g.v.forEach((v, k) => { g.v[k] = v / Math.max(1, n[k]); });
  return out;
}

const light = (p: Planes) => new Grid(p[0].w, p[0].h, p[0].v.map((r, i) => 0.299 * r + 0.587 * p[1].v[i] + 0.114 * p[2].v[i]));

/** How strong the outlines are. */
function edges(p: Planes) {
  const one = (m: Grid) => Grid.of(m.w, m.h, (x, y) => Math.hypot(m.at(x + 1, y) - m.at(x - 1, y), m.at(x, y + 1) - m.at(x, y - 1)));
  return one(p[0]).with(one(p[1]), Math.max).with(one(p[2]), Math.max);
}

/** When a front that starts at `from` (spot, delay) reaches each spot, if crossing one costs `slow` (fast marching). */
function spread(slow: Grid, from: [number, number][]) {
  const { w, h } = slow, t = new Grid(w, h), done = new Uint8Array(w * h);
  t.v.fill(3e38);
  let when: number[] = [], where: number[] = [];
  const push = (k: number, i: number) => {
    let n = when.length;
    while (n > 0) {
      const up = (n - 1) >> 1;
      if (when[up] <= k) break;
      when[n] = when[up];
      where[n] = where[up];
      n = up;
    }
    when[n] = k;
    where[n] = i;
  };
  const pop = () => {
    const first = where[0], k = when.pop()!, i = where.pop()!, len = when.length;
    let n = 0;
    while (len) {
      let c = 2 * n + 1;
      if (c >= len) break;
      if (c + 1 < len && when[c + 1] < when[c]) c++;
      if (when[c] >= k) break;
      when[n] = when[c];
      where[n] = where[c];
      n = c;
    }
    if (len) { when[n] = k; where[n] = i; }
    return first;
  };
  for (const [i, d] of from) { t.v[i] = d; push(d, i); }
  while (when.length) {
    const i = pop();
    if (done[i]) continue;
    done[i] = 1;
    const x = i % w, y = (i - x) / w;
    const visit = (ok: boolean, j: number) => {
      if (!ok || done[j]) return;
      const jx = j % w, jy = (j - jx) / w;
      const get = (ok: boolean, k: number) => (ok && done[k] ? t.v[k] : 3e38);
      const a = Math.min(get(jx > 0, j - 1), get(jx + 1 < w, j + 1)), b = Math.min(get(jy > 0, j - w), get(jy + 1 < h, j + w)), s = slow.v[j];
      const n = Math.abs(a - b) < s ? (a + b + Math.sqrt(2 * s * s - (a - b) * (a - b))) / 2 : Math.min(a, b) + s;
      if (n < t.v[j]) { t.v[j] = n; push(n, j); }
    };
    visit(x > 0, i - 1);
    visit(x + 1 < w, i + 1);
    visit(y > 0, i - w);
    visit(y + 1 < h, i + w);
  }
  return t;
}

function hash(n: number) {
  let h = Math.imul(n, 0x9e3779b1);
  h = Math.imul(h ^ (h >>> 15), 0x2c1b3c6d);
  return ((h ^ (h >>> 13)) >>> 8) / 16777216;
}

/** Soft random values with about `nx` x `ny` bumps. */
function bumps(w: number, h: number, nx: number, ny: number, seed: number) {
  const at = (x: number, y: number) => hash(seed + x * 71 + y * 7919), s = (v: number) => v * v * (3 - 2 * v);
  return Grid.of(w, h, (px, py) => {
    const x = (px / w) * nx, y = (py / h) * ny, cx = Math.floor(x), cy = Math.floor(y), fx = s(x - cx), fy = s(y - cy);
    const row = (y: number) => at(cx, y) * (1 - fx) + at(cx + 1, y) * fx;
    return row(cy) * (1 - fy) + row(cy + 1) * fy;
  });
}

/** A guess, good enough to drift by: low in the picture and rich in detail is near, high and plain is far. */
function nearness(l: Grid, e: Grid) {
  const detail = e.blur(l.w / 40).each(Math.sqrt).stretch();
  return Grid.of(l.w, l.h, (x, y) => (0.22 * y) / l.h + 0.78 * detail.at(x, y)).within(l, l.w / 16, 0.002).stretch();
}

function pack(m: Grid[]) {
  const out = new Float32Array(m[0].v.length * 4);
  m.forEach((g, c) => g.v.forEach((v, i) => { out[i * 4 + c] = clamp(v, 0, 1); }));
  return out;
}

export function maps(a: Img, b: Img): Maps {
  const w = clamp(Math.floor(a.w / 4), 64, 480), h = Math.max(36, Math.floor((w * a.h) / a.w));
  const pa = planes(a, w, h), pb = planes(b, w, h), la = light(pa), lb = light(pb), ea = edges(pa), eb = edges(pb);
  const both = ea.with(eb, (a, b) => a + 0.8 * b).mean(1);

  // Ink starts where B is brightest and most colourful, at spots well apart, not all at once.
  const vivid = new Grid(w, h, pb[0].v.map((r, i) => {
    const g = pb[1].v[i], bl = pb[2].v[i], lo = Math.min(r, g, bl), hi = Math.max(r, g, bl);
    return 0.6 * hi + (hi - lo);
  })).blur(w / 30);
  const seeds: [number, number][] = [];
  while (seeds.length < 5) {
    let best = 0, top = -1;
    for (let y = Math.floor(h / 8) + 1; y < Math.floor((h * 7) / 8); y++) {
      for (let x = Math.floor(w / 10) + 1; x < Math.floor((w * 9) / 10); x++) {
        let far = w * 0.45;
        for (const [s] of seeds) far = Math.min(far, Math.hypot(x - (s % w), y - Math.floor(s / w)));
        const v = (vivid.v[y * w + x] + 0.15) * (far / w);
        if (v >= top) { top = v; best = y * w + x; }
      }
    }
    seeds.push([best, seeds.length * 0.05]);
  }
  const step = 1 / w;
  const paper = bumps(w, h, 26, 15, 3).with(bumps(w, h, 60, 34, 9), (a, b) => 0.6 * a + 0.4 * b);
  const ink = spread(both.with(paper, (e, p) => step * (0.35 + 1.1 * p + 9 * Math.min(e, 0.5))), seeds).blur(1).even();

  // Liquid runs down in streaks, sooner where A is bright, and hangs on outlines.
  const streaks = bumps(w, h, 13, 1.6, 21).with(bumps(w, h, 34, 2.5, 5), (a, b) => 0.7 * a + 0.3 * b);
  const slow = new Grid(w, h, streaks.v.map((s, i) => step * (0.25 + 2.2 * s * s + 0.6 * (1 - la.v[i]) + 4 * Math.min(both.v[i], 0.5))));
  const melt = spread(slow, Array.from({ length: w }, (_, x) => [x, 0.35 * streaks.v[x]])).blur(2).even().each((v) => 0.5 * (v + Math.sqrt(v)));

  // Silk is drawn from the lower left to the upper right. Light and shapes only bend the hem a little.
  const ra = la.within(la, w / 24, 0.01).blur(2), rb = lb.within(lb, w / 24, 0.01).blur(2);
  const bend = ra.with(rb, (a, b) => 0.5 * a + 0.5 * b).blur(w / 60), wide = w / h;
  const silk = Grid.of(w, h, (x, y) => ((0.86 * x) / h + 0.5 * (1 - y / h) + 0.22 * bend.at(x, y)) / (0.86 * wide + 0.72));

  const na = nearness(la, ea), nb = nearness(lb, eb);
  const first = na.with(ra, (n, l) => 0.8 * n + 0.2 * (1 - l)).blur(1).even();
  const { shift, score } = follow(a, b, w, h), alike = clamp(score, 0, 1);
  return { w, h, arrive: pack([ink, melt, silk, na.blur(w / 24)]), relief: pack([ra, rb, first, nb.blur(w / 24)]), shift, alike, ...suggest(alike, pa, pb, ea) };
}

/** How far the two pictures move against each other, spot by spot, from coarse to fine. Compares the direction of
 * outlines, not brightness: a sky that turns from bright to dark keeps its outline. */
function follow(a: Img, b: Img, w: number, h: number) {
  type Trait = [Grid, Grid];
  const traits = (i: Img, w: number, h: number): Trait => {
    const l = light(planes(i, w, h)).mean(1);
    const gx = Grid.of(w, h, (x, y) => l.at(x + 1, y) - l.at(x - 1, y)), gy = Grid.of(w, h, (x, y) => l.at(x, y + 1) - l.at(x, y - 1));
    const near = gx.with(gy, (x, y) => x * x + y * y).mean(Math.max(3, Math.floor(w / 16))), floor = near.average * 0.05 + 1e-6;
    // Twice the angle, so light on dark and dark on light are the same outline.
    const one = (f: (x: number, y: number) => number) => new Grid(w, h, gx.v.map((x, i) => f(x, gy.v[i]) / Math.max(Math.hypot(x, gy.v[i]), 1e-6) / Math.sqrt(near.v[i] + floor)));
    return [one((x, y) => x * x - y * y), one((x, y) => 2 * x * y)];
  };
  const level = (n: number) => [Math.max(16, w >> n), Math.max(9, h >> n)];
  const cost = (ta: Trait, tb: Trait, x: number, y: number, u: number, v: number, r: number) => {
    let s = 0;
    const step = r > 3 ? 2 : 1;
    for (let j = -r; j <= r; j += step) for (let i = -r; i <= r; i += step) for (let c = 0; c < 2; c++) {
      s += Math.min(2.5, Math.abs(ta[c].at(x + i, y + j) - tb[c].smooth(x + i + u, y + j + v)));
    }
    return s;
  };

  // First the whole picture at once: another crop or zoom of the same view.
  const [cw, ch] = level(3);
  let ta = traits(a, cw, ch), tb = traits(b, cw, ch);
  const mx = cw / 2, my = ch / 2;
  const whole = (z: number, u: number, v: number) => {
    let s = 0, n = 0;
    for (let y = 0, i = 0; y < ch; y++) for (let x = 0; x < cw; x++, i++) {
      const bx = (x - mx) * z + mx + u, by = (y - my) * z + my + v;
      if (bx >= 0 && by >= 0 && bx <= cw - 1 && by <= ch - 1) {
        s += ta[0].v[i] * tb[0].smooth(bx, by) + ta[1].v[i] * tb[1].smooth(bx, by);
        n++;
      }
    }
    return n < 0.45 * cw * ch ? -Infinity : (s / n) * (0.6 + (0.4 * n) / (cw * ch));
  };
  let best = [whole(1, 0, 0) * 1.05, 1, 0, 0];
  const U = Math.floor(cw / 4), Vv = Math.floor(ch / 4);
  for (const z of [0.71, 0.76, 0.82, 0.88, 0.94, 1, 1.06, 1.13, 1.21, 1.3, 1.4]) {
    for (let v = -Vv; v <= Vv; v++) for (let u = -U; u <= U; u++) {
      const s = whole(z, u, v);
      if (s > best[0]) best = [s, z, u, v];
    }
  }
  const [, z, u0, v0] = best;
  let fu = Grid.of(cw, ch, (x) => (x - mx) * (z - 1) + u0), fv = Grid.of(cw, ch, (_, y) => (y - my) * (z - 1) + v0);

  // Then every spot on its own, taking good answers over from its neighbours.
  let sure = new Grid(cw, ch), score = 0;
  for (const n of [3, 2, 1]) {
    const [lw, lh] = level(n);
    ta = traits(a, lw, lh);
    tb = traits(b, lw, lh);
    const kx = lw / fu.w, ky = lh / fu.h;
    const grow = (m: Grid, k: number) => Grid.of(lw, lh, (x, y) => m.smooth((x + 0.5) / kx - 0.5, (y + 0.5) / ky - 0.5) * k);
    [fu, fv] = [grow(fu, kx), grow(fv, ky)];
    const r = n === 3 ? 3 : 4;
    for (const turn of [0, 1]) for (let q = 0; q < lw * lh; q++) {
      const i = turn === 0 ? q : lw * lh - 1 - q, x = i % lw, y = (i - x) / lw, side = turn === 0 ? -1 : 1, step = turn === 0 ? 1 : 0.5;
      const u = fu.v[i], v = fv.v[i];
      let top = cost(ta, tb, x, y, u, v, r) * 0.98, bu = u, bv = v;
      const attempt = (u: number, v: number) => {
        const c = cost(ta, tb, x, y, u, v, r);
        if (c < top) { top = c; bu = u; bv = v; }
      };
      attempt(fu.at(x + side, y), fv.at(x + side, y));
      attempt(fu.at(x, y + side), fv.at(x, y + side));
      attempt(u + step, v);
      attempt(u - step, v);
      attempt(u, v + step);
      attempt(u, v - step);
      fu.v[i] = bu;
      fv.v[i] = bv;
    }
    // Sure where there is something to hold on to and it fits. Plain areas follow their surroundings.
    const hit = Grid.of(lw, lh, (x, y) => {
      const i = y * lw + x, bx = x + fu.v[i], by = y + fv.v[i];
      return ta[0].v[i] * tb[0].smooth(bx, by) + ta[1].v[i] * tb[1].smooth(bx, by);
    }).mean(4);
    const own = (t: Trait) => t[0].with(t[1], (a, b) => a * a + b * b);
    const sa = own(ta).mean(4), s = own(tb);
    const sb = Grid.of(lw, lh, (x, y) => s.smooth(x + fu.v[y * lw + x], y + fv.v[y * lw + x])).mean(4);
    const fit = hit.with(sa.with(sb, (a, b) => Math.sqrt(a * b)), (h, s) => h / (s + 0.05));
    let sum = 0, all = 0;
    fit.v.forEach((f, i) => { const k = Math.min(2, sa.v[i]); sum += f * k; all += k; });
    score = sum / Math.max(all, 1e-6);
    const weight = fit.with(sa, (f, s) => Math.max(f, 0) ** 2 * Math.min(s, 1.5) + 1e-4), R = Math.max(2, Math.floor(lw / 40)), total = weight.blur(R);
    const even = (m: Grid) => m.with(weight, (a, b) => a * b).blur(R).with(total, (a, b) => a / b);
    [fu, fv] = [even(fu), even(fv)];
    sure = fit;
  }
  const shift = new Float32Array(w * h * 4);
  for (let y = 0, i = 0; y < h; y++) for (let x = 0; x < w; x++, i += 4) {
    const px = ((x + 0.5) * fu.w) / w - 0.5, py = ((y + 0.5) * fu.h) / h - 0.5;
    shift[i] = clamp((2 * fu.smooth(px, py)) / fu.w, -1, 1);
    shift[i + 1] = clamp((2 * fv.smooth(px, py)) / fu.h, -1, 1);
    shift[i + 2] = clamp(sure.smooth(px, py), -1, 1);
  }
  return { shift, score };
}

/** Above this, shapes can be moved into place without anyone wondering where they went. */
const MATCHED = 0.62;

function suggest(alike: number, a: Planes, b: Planes, ea: Grid) {
  const apart = [0, 1, 2].reduce((s, c) => s + a[c].with(b[c], (x, y) => Math.abs(x - y)).average, 0) / 3;
  if (apart < 0.012) return { turn: 'rings', plain: 'rings' }; // the same picture has nowhere to move
  const la = light(a).average, lb = light(b).average;
  const plain = la - lb > 0.15 ? 'bleed' : lb - la > 0.15 ? 'silk' : ea.average > 0.04 ? 'depth' : 'melt';
  return { turn: alike > MATCHED ? 'match' : plain, plain };
}
