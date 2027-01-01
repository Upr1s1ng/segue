//! Travel: the things in picture A move to where they are in picture B, as if one camera moved through one place.
//! Worked out once, on the processor: what is in each picture, what lies behind it, and which thing is which.
//! Then, for every frame, only where each of them is. No GPU here.
use crate::alive::Alive;
use crate::blend::{layer, main_thing, Found, Layer};
use crate::depth::{self, Deep, Given};
use crate::discs::{self, Disc};
use crate::pair::{Img, Map};
use crate::things::{self, Grid};

/// Things looked for in one picture. Each has a colour channel of `Side::cut`.
pub const THINGS: usize = 4;
/// Things that move: pairs, and what leaves or enters alone.
pub const ACTORS: usize = 6;

/// A thing in one picture. Lengths are in heights of the picture, from its upper left corner.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
#[repr(C)]
pub struct Thing {
    pub x: f32,
    pub y: f32,
    /// Of the circle with the same area.
    pub r: f32,
    /// 1 = a disc, known all around even where it cannot be seen.
    pub round: f32,
}

/// One picture taken apart.
#[derive(Clone)]
pub struct Side {
    /// Size of the picture.
    pub w: u32,
    pub h: u32,
    /// The nearest first.
    pub things: Vec<Thing>,
    /// How cleanly each was cut out, 0..1.
    pub sure: Vec<f32>,
    /// How much of each thing covers a pixel, one channel per thing. As big as the picture.
    pub cut: Vec<[u8; 4]>,
    /// The picture without its things, half its size. Alpha: 255 where something was taken out.
    pub back: Img,
}

impl Side {
    /// Puts back what is not in `keep` and is not worth moving on its own next to something of size `most`.
    fn settle(&mut self, keep: &[usize], most: f32) {
        for n in (0..self.things.len()).filter(|n| !keep.contains(n)) {
            if self.things[n].r < 0.4 * most || self.sure[n] < 0.8 {
                self.cut.iter_mut().for_each(|c| c[n] = 0);
                self.things[n].r = 0.0;
            }
        }
    }
}

/// Something that moves. `NONE` = it is not in that picture.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Actor {
    pub a: u32,
    pub b: u32,
    /// Where it is in both, how much it grows and by which angle it turns.
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub grow: f32,
    pub turn: f32,
    pub r: f32,
    pub round: f32,
    /// How much brighter each colour is in B. It changes all along the way, so both pictures always agree.
    pub gain: [f32; 3],
}

pub const NONE: u32 = u32::MAX;

#[derive(Clone)]
pub struct Scene {
    pub a: Side,
    pub b: Side,
    pub path: Path,
    /// 0..1, see `TRUSTED`.
    pub trust: f32,
    /// What was found in A and in B, for the user to look at, and which of them belong together.
    pub found: [Vec<Thing>; 2],
    pub ties: Vec<[u32; 2]>,
    /// The user made some of the pairs.
    pub marked: bool,
    /// The main thing of each picture, with or without a partner, for the transitions from `Turn::Flight` on. Not kept
    /// with the rest: `Maps::with` takes it.
    pub main: [Option<Found>; 2],
    pub layers: Option<Box<[Layer; 2]>>,
    /// What B needs to react by itself. `Maps::with` takes this too.
    pub alive: Box<Alive>,
    /// How near everything is in A and B, on a coarse grid. Empty once `Maps::with` has used it.
    pub near: Vec<Map>,
}

/// From here on Auto may choose it.
pub const TRUSTED: f32 = 0.7;

/// How everything moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    /// The nearest first.
    pub cast: Vec<Actor>,
    /// The camera: it turns and grows around a point that stands still.
    pub camera: Actor,
    /// The same for the background.
    pub far: Actor,
    /// Light of the sky in both, if it is night in both.
    pub veil: Option<[[f32; 3]; 2]>,
    /// How unlike the backgrounds are, 0..1. The more, the further out of focus they go while one becomes the other.
    pub unlike: f32,
}

/// A turn, a size and a shift: `x' = m[0] x - m[1] y + m[2]`, `y' = m[1] x + m[0] y + m[3]`.
pub type Move = [f32; 4];

pub fn apply(m: &Move, p: [f32; 2]) -> [f32; 2] {
    [m[0] * p[0] - m[1] * p[1] + m[2], m[1] * p[0] + m[0] * p[1] + m[3]]
}

/// First `b`, then `a`.
fn after(a: &Move, b: &Move) -> Move {
    let t = apply(a, [b[2], b[3]]);
    [a[0] * b[0] - a[1] * b[1], a[1] * b[0] + a[0] * b[1], t[0], t[1]]
}

fn back(m: &Move) -> Move {
    let d = m[0] * m[0] + m[1] * m[1];
    let (c, s) = (m[0] / d, -m[1] / d);
    [c, s, -(c * m[2] - s * m[3]), -(s * m[2] + c * m[3])]
}

/// Puts `from` on `to`, grown and turned.
fn place(from: [f32; 2], to: [f32; 2], grow: f32, turn: f32) -> Move {
    let (c, s) = (grow * turn.cos(), grow * turn.sin());
    [c, s, to[0] - c * from[0] + s * from[1], to[1] - s * from[0] - c * from[1]]
}

/// What the shader gets for one frame.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    /// Screen to picture A and to picture B, for every actor and then for the background.
    pub to_a: [Move; ACTORS + 1],
    pub to_b: [Move; ACTORS + 1],
    /// Channel in A and in B (-1 = not there), radius on screen, whether it is a disc.
    pub what: [[f32; 4]; ACTORS],
    /// Middle on screen, and how far it moved on screen in the last bit of the way.
    pub at: [[f32; 4]; ACTORS],
    /// What to multiply the light of A and of B by.
    pub gain_a: [[f32; 4]; ACTORS],
    pub gain_b: [[f32; 4]; ACTORS],
    pub veil: [f32; 4],
    /// How many actors, how far they are, shape and height of the pictures.
    pub rest: [f32; 4],
}

impl Frame {
    /// The same buffer on the GPU also takes smaller things.
    pub fn carrying<T: Copy>(v: &T) -> Self {
        const { assert!(size_of::<T>() <= size_of::<Self>() && align_of::<T>() <= align_of::<Self>()) };
        let mut f = Self::default();
        // Both are plain numbers without gaps.
        unsafe { std::ptr::copy_nonoverlapping(v as *const T as *const u8, &mut f as *mut Self as *mut u8, size_of::<T>()) };
        f
    }
}

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl Path {
    /// The camera part-way: a spiral around the one point that stands still, or straight on if there is none.
    fn camera(&self, t: f32) -> Move {
        part(&self.camera, t)
    }

    /// Where an actor has got to.
    fn way(&self, k: &Actor, t: f32) -> Move {
        // What moves alone is gone, or not yet here, for part of the way.
        if k.a == NONE || k.b == NONE {
            let e = if k.b == NONE { ease(t / 0.75) } else { ease((t - 0.25) / 0.75) };
            let to = [k.from[0] + e * (k.to[0] - k.from[0]), k.from[1] + e * (k.to[1] - k.from[1])];
            return place(k.from, to, k.grow.powf(e), 0.0);
        }
        // It goes along with the camera. What it does beyond that comes on gently and is spread over the whole way.
        let (cam, whole) = (self.camera(t), self.camera(1.0));
        let (on, own) = (apply(&cam, k.from), apply(&whole, k.from));
        let e = ease(t);
        let to = [on[0] + e * (k.to[0] - own[0]), on[1] + e * (k.to[1] - own[1])];
        place(k.from, to, k.grow.powf(t), k.turn * t)
    }

    pub fn frame(&self, pose: f32, (w, h): (u32, u32)) -> Frame {
        let t = pose.clamp(0.0, 1.0);
        let mut f = Frame { rest: [self.cast.len() as f32, t, w as f32 / h as f32, h as f32], ..Frame::default() };
        if let Some([a, b]) = self.veil {
            f.veil = [0, 1, 2, 2].map(|c: usize| a[c] + (b[c] - a[c]) * t);
        }
        // Out of focus is a length on the screen, in heights.
        f.veil[3] = 0.05 * self.unlike * (ease(t / 0.42) * ease((1.0 - t) / 0.55)).powf(1.5);
        for (i, k) in self.cast.iter().enumerate() {
            let m = self.way(k, t);
            let whole = place(k.from, k.to, k.grow, k.turn);
            f.to_a[i] = back(&m);
            f.to_b[i] = after(&whole, &f.to_a[i]);
            let ch = |c: u32| if c == NONE { -1.0 } else { c as f32 };
            f.what[i] = [ch(k.a), ch(k.b), k.r * k.grow.powf(t), k.round];
            f.gain_a[i] = [k.gain[0].powf(t), k.gain[1].powf(t), k.gain[2].powf(t), 1.0];
            f.gain_b[i] = [k.gain[0].powf(t - 1.0), k.gain[1].powf(t - 1.0), k.gain[2].powf(t - 1.0), 1.0];
            let (now, was) = (apply(&m, k.from), apply(&self.way(k, (t - 0.02).max(0.0)), k.from));
            f.at[i] = [now[0], now[1], now[0] - was[0], now[1] - was[1]];
        }
        f.to_a[ACTORS] = back(&part(&self.far, t));
        f.to_b[ACTORS] = after(&part(&self.far, 1.0), &f.to_a[ACTORS]);
        f
    }
}

fn part(k: &Actor, t: f32) -> Move {
    let whole = place(k.from, k.to, k.grow, k.turn);
    // The point that stays: p = whole(p).
    let (c, s) = (1.0 - whole[0], -whole[1]);
    let d = c * c + s * s;
    if d < 1e-3 {
        let to = [k.from[0] + (k.to[0] - k.from[0]) * t, k.from[1] + (k.to[1] - k.from[1]) * t];
        return place(k.from, to, k.grow.powf(t), k.turn * t);
    }
    let p = [(c * whole[2] + s * whole[3]) / d, (c * whole[3] - s * whole[2]) / d];
    place(p, p, k.grow.powf(t), k.turn * t)
}

/// Cover of a disc on a pixel, soft over about a pixel and a half.
fn cover(d: f32) -> f32 {
    ease(d / 1.6 + 0.5)
}

/// Fill what is marked in `hole` from around it, the nearest colours first (push and pull).
pub fn fill(px: &[[f32; 3]], known: &[f32], w: usize, h: usize) -> Vec<[f32; 3]> {
    let mut levels = vec![(w, h, px.iter().zip(known).map(|(p, k)| [p[0] * k, p[1] * k, p[2] * k, *k]).collect::<Vec<[f32; 4]>>())];
    while levels.last().is_some_and(|l| l.0 > 1 || l.1 > 1) {
        let (lw, lh, v) = &levels[levels.len() - 1];
        let (nw, nh) = (lw.div_ceil(2), lh.div_ceil(2));
        let n = (0..nw * nh).map(|i| {
            let (x, y) = (i % nw * 2, i / nw * 2);
            let mut s = [0.0f32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let q = v[(y + dy).min(lh - 1) * lw + (x + dx).min(lw - 1)];
                (0..4).for_each(|c| s[c] += q[c] / 4.0);
            }
            // Once something is known it counts fully, however few pixels it was.
            let full = (s[3] * 4.0).min(1.0) / s[3].max(1e-6);
            s.map(|c| c * full)
        }).collect();
        levels.push((nw, nh, n));
    }
    let mut out: Vec<[f32; 3]> = vec![[0.0; 3]];
    let (mut ow, mut oh) = (1usize, 1usize);
    for (lw, lh, v) in levels.iter().rev() {
        let next = (0..lw * lh).map(|i| {
            let p = v[i];
            let k = p[3].min(1.0);
            let (x, y) = (((i % lw) as f32 + 0.5) / 2.0 - 0.5, ((i / lw) as f32 + 0.5) / 2.0 - 0.5);
            let get = |x: i32, y: i32| out[y.clamp(0, oh as i32 - 1) as usize * ow + x.clamp(0, ow as i32 - 1) as usize];
            let (x0, y0) = (x.floor(), y.floor());
            let (fx, fy) = (x - x0, y - y0);
            let (q, r, s, t) = (get(x0 as i32, y0 as i32), get(x0 as i32 + 1, y0 as i32), get(x0 as i32, y0 as i32 + 1), get(x0 as i32 + 1, y0 as i32 + 1));
            std::array::from_fn(|c| {
                let low = (q[c] * (1.0 - fx) + r[c] * fx) * (1.0 - fy) + (s[c] * (1.0 - fx) + t[c] * fx) * fy;
                p[c] + low * (1.0 - k)
            })
        }).collect();
        (out, ow, oh) = (next, *lw, *lh);
    }
    out
}

/// A thing on its way to being cut out: what of it can be seen, on the coarse grid.
struct Find {
    at: Thing,
    mask: Map,
}

/// Fewer pixels than this share of the picture are no thing.
const SMALLEST: f32 = 0.003;

/// Things that stand out before a calmer background. `mask`: where the model sees them.
fn ordinary(g: &Grid, high: f32, round: &[Disc], mask: Option<&Map>) -> Vec<Find> {
    let k = g.h as f32 / high;
    let mut hint = mask.map_or_else(|| things::standing_out(g), |m| seen(g, m));
    let on = |n: usize, by: f32| { let (x, y) = ((n % g.w) as f32 + 0.5, (n / g.w) as f32 + 0.5); round.iter().any(|d| (x / k - d.x).hypot(y / k - d.y) < d.r * 1.12 + by) };
    let busy = (0..g.w * g.h).filter(|n| on(*n, 0.0)).count();
    if busy * 3 > g.w * g.h {
        return vec![]; // a planet fills the picture, and anything else is a mark on it
    }
    (0..g.w * g.h).filter(|n| on(*n, 2.0)).for_each(|n| hint.v[n] = 0.0);
    from_mask(g, &if mask.is_some() { hint } else { things::cut_out(g, &hint) })
}

/// What the model sees, on our grid: 1 = a thing, 0 = not.
fn seen(g: &Grid, m: &Map) -> Map {
    let (kx, ky) = (m.w as f32 / g.w as f32, m.h as f32 / g.h as f32);
    Map::new(g.w, g.h, |x, y| {
        // Where the frame cuts a thing off the model is less sure of it.
        let rim = (x.min(g.w - 1 - x).min(y).min(g.h - 1 - y) as f32 / g.h as f32 / 0.12).min(1.0);
        (m.smooth((x as f32 + 0.5) * kx - 0.5, (y as f32 + 0.5) * ky - 0.5) > 0.25 + 0.25 * rim) as i32 as f32
    })
}

/// The things in a mask, the largest first. Each has to be cut out well, or none counts.
fn from_mask(g: &Grid, cut: &Map) -> Vec<Find> {
    let all = (g.w * g.h) as f32;
    // Narrow gaps, such as a gleam along a bottle, are closed.
    let cut = &cut.mean(3).each(|v| (v > 1e-4) as i32 as f32).mean(3).each(|v| (v > 0.9999) as i32 as f32).with(cut, f32::max);
    // What runs from side to side is the ground, not a part of what stands on it.
    let mut flat = Map { w: cut.w, h: cut.h, v: cut.v.clone() };
    for row in flat.v.chunks_mut(g.w) {
        let ends = row[..3].iter().any(|v| *v > 0.5) && row[g.w - 3..].iter().any(|v| *v > 0.5);
        if ends && row.iter().filter(|v| **v > 0.5).count() * 10 > g.w * 7 {
            row.fill(0.0);
        }
    }
    let cut = &flat;
    // Thin bridges, such as a shadow between two things, are cut.
    let core = cut.mean(1).each(|v| (v > 0.75) as i32 as f32);
    let mut out: Vec<Find> = vec![];
    let parts = joined(things::parts(&core), cut);
    let most = parts.first().map_or(0, Vec::len);
    for p in parts.into_iter().take(12) {
        let Some((n, find, ground)) = whole(g, cut, &p) else { continue };
        if n >= SMALLEST * all && n >= 0.06 * most as f32 && n <= 0.6 * all && !ground {
            out.push(find);
        }
    }
    out
}

/// One part of a mask at its full size, with how many pixels it has and whether it is rather the ground.
fn whole(g: &Grid, cut: &Map, p: &[usize]) -> Option<(f32, Find, bool)> {
    let mut m = Map::new(g.w, g.h, |_, _| 0.0);
    p.iter().for_each(|n| m.v[*n] = 1.0);
    // Back to its full size, holes filled.
    let grown = m.mean(2);
    m = Map { v: grown.v.iter().zip(&cut.v).map(|(a, c)| (*a > 0.0 && *c > 0.5) as i32 as f32).collect(), ..m };
    for hole in things::parts(&m.each(|v| 1.0 - v)).into_iter().skip(1) {
        let edge = hole.iter().any(|n| { let (x, y) = (n % g.w, n / g.w); x == 0 || y == 0 || x == g.w - 1 || y == g.h - 1 });
        if !edge && hole.len() * 8 < p.len() {
            hole.iter().for_each(|n| m.v[*n] = 1.0);
        }
    }
    let n: f32 = m.v.iter().sum();
    let (mut x0, mut x1, mut y0, mut y1, mut sx, mut sy) = (g.w, 0, g.h, 0, 0.0f32, 0.0f32);
    for (i, _) in m.v.iter().enumerate().filter(|(_, v)| **v > 0.0) {
        let (x, y) = (i % g.w, i / g.w);
        (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
        (sx, sy) = (sx + x as f32 + 0.5, sy + y as f32 + 0.5);
    }
    let sides = [x0 == 0, x1 == g.w - 1, y0 == 0, y1 == g.h - 1].iter().filter(|e| **e).count();
    let ground = (x0 == 0 && x1 == g.w - 1) || sides > 2;
    let h = g.h as f32;
    (n > 0.0).then(|| (n, Find { at: Thing { x: sx / n / h, y: sy / n / h, r: (n / std::f32::consts::PI).sqrt() / h, round: 0.0 }, mask: m }, ground))
}

/// The thing the user pointed at (in 0..1 of the picture), whatever it is.
fn pointed(g: &Grid, at: [f32; 2]) -> Find {
    let (x, y) = (at[0] * g.w as f32, at[1] * g.h as f32);
    let far = |n: usize| ((n % g.w) as f32 + 0.5 - x).hypot((n / g.w) as f32 + 0.5 - y) / g.w as f32;
    let guess = Map { w: g.w, h: g.h, v: (0..g.w * g.h).map(|n| match far(n) {
        d if d < 0.012 => 2.0,
        d if d > 0.35 => -1.0,
        d => 0.85 * (-(d / 0.13).powi(2) / 2.0).exp(),
    }).collect() };
    let cut = things::cut_out(g, &guess);
    let seed = (y as usize).min(g.h - 1) * g.w + (x as usize).min(g.w - 1);
    let part = things::parts(&cut).into_iter().find(|p| p.contains(&seed));
    part.and_then(|p| whole(g, &cut, &p)).filter(|f| f.0 > 0.001 * (g.w * g.h) as f32).map(|f| f.1).unwrap_or_else(|| {
        // Nothing to go by: a round piece of the picture.
        let mask = Map { w: g.w, h: g.h, v: (0..g.w * g.h).map(|n| (far(n) < 0.05) as i32 as f32).collect() };
        let h = g.h as f32;
        Find { at: Thing { x: x / h, y: y / h, r: 0.05 * g.w as f32 / h, round: 0.0 }, mask }
    })
}

/// Parts that touch along much of their width are one thing, such as a bottle and its label.
fn joined(mut parts: Vec<Vec<usize>>, cut: &Map) -> Vec<Vec<usize>> {
    parts.truncate(12);
    let mut of = vec![0u8; cut.v.len()];
    parts.iter().enumerate().for_each(|(k, p)| p.iter().for_each(|n| of[*n] = k as u8 + 1));
    // Each part grows until it meets another.
    for _ in 0..3 {
        let was = of.clone();
        for n in (0..of.len()).filter(|n| was[*n] == 0 && cut.v[*n] > 0.5) {
            let (x, y) = (n % cut.w, n / cut.w);
            let near = [(x > 0, n.wrapping_sub(1)), (x + 1 < cut.w, n + 1), (y > 0, n.wrapping_sub(cut.w)), (y + 1 < cut.h, n + cut.w)];
            of[n] = near.iter().filter(|(ok, _)| *ok).map(|(_, j)| was[*j]).max().unwrap_or(0);
        }
    }
    let mut touch = [[0.0f32; 13]; 13];
    for n in 0..of.len() {
        for j in [(n % cut.w + 1 < cut.w).then_some(n + 1), (n + cut.w < of.len()).then_some(n + cut.w)].into_iter().flatten() {
            if of[n] != of[j] {
                touch[of[n].min(of[j]) as usize][of[n].max(of[j]) as usize] += 1.0;
            }
        }
    }
    for k in (1..parts.len()).rev() {
        let across = (parts[k].len() as f32).sqrt();
        if let Some(j) = (0..k).find(|j| touch[j + 1][k + 1] > 0.4 * across) {
            let p = std::mem::take(&mut parts[k]);
            parts[j].extend(p);
        }
    }
    parts.retain(|p| !p.is_empty());
    parts.sort_by_key(|p| std::cmp::Reverse(p.len()));
    parts
}

/// How cleanly a thing was cut, 0..1: the share of its outline where the colours really change.
fn clean(g: &Grid, m: &Map) -> f32 {
    let (mut good, mut all) = (0.0, 0.0);
    for y in 3..g.h as i32 - 3 {
        for x in 3..g.w as i32 - 3 {
            if m.at(x, y) < 0.5 {
                continue;
            }
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if m.at(x + dx, y + dy) < 0.5 {
                    let get = |k: i32| &g.lab[((y + dy * k) * g.w as i32 + x + dx * k) as usize];
                    all += 1.0;
                    good += ((things::apart(get(-1), get(2)) - 0.05) / 0.10).clamp(0.0, 1.0);
                }
            }
        }
    }
    if all < 8.0 { 0.0 } else { good / all }
}

/// A coarse mask as fine as the picture. Along the outline every pixel is weighed between the colours on both sides.
fn matte(i: &Img, m: &Map) -> Vec<f32> {
    let (w, h) = (i.w as usize, i.h as usize);
    let k = m.w as f32 / w as f32;
    let soft = m.mean(1);
    let up = Map::new(w, h, |x, y| soft.smooth((x as f32 + 0.5) * k - 0.5, (y as f32 + 0.5) * k - 0.5));
    // Only as much of the picture as the thing takes up.
    let (mut x0, mut x1, mut y0, mut y1) = (w, 0, h, 0);
    for (n, _) in up.v.iter().enumerate().filter(|(_, v)| **v > 0.0) {
        let (x, y) = (n % w, n / w);
        (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
    }
    if x0 > x1 {
        return up.v;
    }
    let r = (2.6 / k).ceil() as usize;
    let (x0, y0, x1, y1) = (x0.saturating_sub(2 * r), y0.saturating_sub(2 * r), (x1 + 2 * r).min(w - 1), (y1 + 2 * r).min(h - 1));
    let (cw, ch) = (x1 - x0 + 1, y1 - y0 + 1);
    let part = Map::new(cw, ch, |x, y| up.v[(y + y0) * w + x + x0]);
    let px = |c: usize| Map::new(cw, ch, |x, y| i.px[((y + y0) * w + x + x0) * 4 + c] as f32 / 255.0);
    let (front, back) = (part.each(|v| (v > 0.97) as i32 as f32), part.each(|v| (v < 0.03) as i32 as f32));
    let (nf, nb) = (front.mean(r).mean(r / 2), back.mean(r).mean(r / 2));
    let rgb = [px(0), px(1), px(2)];
    let of = |s: &Map, n: &Map| -> [Map; 3] { std::array::from_fn(|c| rgb[c].with(s, |a, b| a * b).mean(r).mean(r / 2).with(n, |a, b| a / b.max(1e-5))) };
    let (cf, cb) = (of(&front, &nf), of(&back, &nb));
    let a = Map::new(cw, ch, |x, y| {
        let n = y * cw + x;
        let v = part.v[n];
        if v <= 0.0 || v >= 1.0 || nf.v[n] < 1e-4 || nb.v[n] < 1e-4 {
            return v;
        }
        let (mut up, mut down) = (0.0, 0.0);
        for c in 0..3 {
            let d = cf[c].v[n] - cb[c].v[n];
            up += (rgb[c].v[n] - cb[c].v[n]) * d;
            down += d * d;
        }
        // Colours that are nearly the same on both sides say nothing.
        let sure = (down / 0.03).min(1.0);
        let by_colour = ((up / down.max(1e-6) - 0.15) / 0.7).clamp(0.0, 1.0);
        let by_place = ease((v - 0.2) / 0.6);
        // Far out it has to be very like the thing, far in very unlike it.
        let lean = (by_colour + 1.6 * (v - 0.5)).clamp(0.0, 1.0);
        by_place + (lean - by_place) * sure
    }).mean(1);
    let mut out = vec![0.0; w * h];
    for y in 0..ch {
        out[(y + y0) * w + x0..][..cw].copy_from_slice(&a.v[y * cw..][..cw]);
    }
    out
}

/// Whether what is around a disc is calm, as around a planet. A wheel or a head is round too, but only a part of something.
fn hangs_free(g: &Grid, k: f32, d: &Disc, front: &[Disc]) -> bool {
    let (x, y, r) = (d.x * k, d.y * k, d.r * k);
    let n = (r * 2.0).clamp(96.0, 960.0) as usize / 8 * 8;
    let ring: Vec<Option<[f32; 3]>> = (0..n * 3).map(|i| {
        let (s, c) = ((i % n) as f32 / n as f32 * std::f32::consts::TAU).sin_cos();
        let far = r * 1.05 + 2.0 + (i / n) as f32 * (0.10 * r).clamp(1.5, 8.0);
        let (px, py) = (x + c * far, y + s * far);
        let hid = front.iter().any(|o| o.depth(px / k, py / k) > -3.0 / k);
        (px >= 0.0 && py >= 0.0 && px < g.w as f32 && py < g.h as f32 && !hid).then(|| g.lab[py as usize * g.w + px as usize])
    }).collect();
    let (mut calm, mut seen) = (0, 0);
    for i in 0..n {
        // What is usual in this eighth of the way around.
        let near: Vec<[f32; 3]> = (0..n / 4).flat_map(|j| (0..3).map(move |q| q * n + (i + n * 7 / 8 + j) % n)).filter_map(|j| ring[j]).collect();
        let Some(p) = ring[i] else { continue };
        let mid: [f32; 3] = std::array::from_fn(|c| { let mut v: Vec<f32> = near.iter().map(|l| l[c]).collect(); v.sort_by(f32::total_cmp); v[v.len() / 2] });
        seen += 1;
        calm += (things::apart(&p, &mid) < 0.07) as i32;
    }
    seen > 8 && calm as f32 > 0.85 * seen as f32
}

/// Take a picture apart. `marks`: spots (x, y in 0..1) that the user says are on a thing. Also which thing each of them is on.
fn side(i: &Img, marks: &[[f32; 2]], mask: Option<&Map>) -> (Side, Vec<usize>) {
    let (w, h) = (i.w as usize, i.h as usize);
    let hh = h as f32;
    let gw = 480.min(w);
    let gh = (gw * h / w).max(8);
    let l = discs::bright(i, gw, gh);
    let mut round: Vec<Disc> = vec![];
    for d in discs::find(&l, THINGS) {
        let k = gw as f32 / w as f32;
        let small: Vec<Disc> = round.iter().map(|f| Disc { x: f.x * k, y: f.y * k, r: f.r * k }).collect();
        round.push(discs::refine(i, gw, &d, &small));
    }
    let g = Grid::new(i, 320.min(w));
    // The larger one is taken to be nearer.
    round.sort_by(|a, b| b.r.total_cmp(&a.r));
    let mut free: Vec<Disc> = vec![];
    for d in round {
        if hangs_free(&g, g.w as f32 / w as f32, &d, &free) {
            free.push(d);
        }
    }
    let round = free;
    let mut finds = ordinary(&g, i.h as f32, &round, mask);
    let mut on: Vec<usize> = vec![];
    let mut round = round;
    for (k, m) in marks.iter().enumerate() {
        let (x, y) = (m[0] * w as f32, m[1] * hh);
        let spot = (m[1] * g.h as f32).min(g.h as f32 - 1.0) as usize * g.w + (m[0] * g.w as f32).min(g.w as f32 - 1.0) as usize;
        // Those that were pointed at come first in their list, so none of them is left out.
        let taken = |n: usize| on.contains(&n);
        // A small one in front of a large one is what was meant.
        if let Some(n) = (0..round.len()).rev().find(|n| round[*n].depth(x, y) > 0.0) {
            on.push(n);
        } else if let Some(n) = finds.iter().position(|f| f.mask.v[spot] > 0.5) {
            let to = (0..k).filter(|j| on[*j] >= 1000).count().min(n);
            if taken(1000 + n) {
                on.push(1000 + n);
            } else {
                let f = finds.remove(n);
                finds.insert(to, f);
                on.push(1000 + to);
            }
        } else {
            let f = pointed(&g, *m);
            let to = on.iter().filter(|n| **n >= 1000).max().map_or(0, |n| n - 999);
            let same = |o: &Find| o.mask.v.iter().zip(&f.mask.v).filter(|(a, b)| **a > 0.5 && **b > 0.5).count() as f32 > 0.3 * o.mask.v.iter().filter(|v| **v > 0.5).count() as f32;
            let mut n = 0;
            finds.retain(|o| { n += 1; n <= to || !same(o) });
            finds.insert(to.min(finds.len()), f);
            on.push(1000 + to);
        }
    }
    let marked = on.iter().filter(|n| **n >= 1000).max().map_or(0, |n| n - 999).min(THINGS);
    round.truncate(on.iter().filter(|n| **n < 1000).max().map_or(0, |n| n + 1).max(THINGS - marked));
    finds.truncate(THINGS - round.len());
    let on = on.iter().map(|n| if *n >= 1000 { round.len() + n - 1000 } else { *n }).collect();
    let sure = round.iter().map(|_| 1.0).chain(finds.iter().map(|f| clean(&g, &f.mask))).collect();
    let things: Vec<Thing> = round.iter().map(|d| Thing { x: d.x / hh, y: d.y / hh, r: d.r / hh, round: 1.0 }).chain(finds.iter().map(|f| f.at)).collect();
    let covers: Vec<Vec<f32>> = std::thread::scope(|s| {
        let jobs: Vec<_> = finds.iter().map(|f| s.spawn(|| matte(i, &f.mask))).collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_default()).collect()
    });
    let mut cut = vec![[0u8; 4]; w * h];
    for (n, c) in cut.iter_mut().enumerate() {
        let (px, py) = ((n % w) as f32 + 0.5, (n / w) as f32 + 0.5);
        let mut free = 1.0;
        let all = round.iter().map(|d| cover(d.depth(px, py))).chain(covers.iter().map(|v| v.get(n).copied().unwrap_or(0.0)));
        for (k, v) in all.enumerate() {
            c[k] = (free * v * 255.0).round() as u8;
            free *= 1.0 - v;
        }
    }
    // What lies behind is filled in once it is known which of them move.
    (Side { w: i.w, h: i.h, back: Img { w: 0, h: 0, px: vec![] }, things, sure, cut }, on)
}

/// One picture taken apart by itself.
#[cfg(test)]
pub fn side_of(i: &Img) -> Side {
    let m = crate::model::masks(&[i]);
    side(i, &[], m.as_ref().and_then(|m| m.first())).0
}

/// The picture without its things.
fn behind(i: &Img, cut: &[[u8; 4]], things: &[Thing]) -> Img {
    let (w, h) = (i.w as usize, i.h as usize);
    let (bw, bh) = ((w / 2).max(1), (h / 2).max(1));
    let mut px = vec![[0.0f32; 3]; bw * bh];
    let mut hole = Map::new(bw, bh, |_, _| 0.0);
    for y in 0..bh {
        for x in 0..bw {
            let mut n = 0.0f32;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let at = (y * 2 + dy).min(h - 1) * w + (x * 2 + dx).min(w - 1);
                (0..3).for_each(|c| px[y * bw + x][c] += i.px[at * 4 + c] as f32 / 4.0);
                n = n.max(cut[at].iter().map(|c| *c as f32).sum::<f32>() / 255.0);
            }
            // Planets glow, and the glow has to go with them.
            let p = ((x as f32 + 0.5) / bh as f32, (y as f32 + 0.5) / bh as f32);
            let glow = things.iter().any(|t| t.round > 0.0 && t.r > 0.0 && (p.0 - t.x).hypot(p.1 - t.y) < t.r + (0.22 * t.r).clamp(0.01, 0.05));
            hole.v[y * bw + x] = if glow { 1.0 } else { n.min(1.0) };
        }
    }
    // A little wider than the things, so neither their edge nor their glow stays behind.
    let near = hole.mean(bh / 90 + 1);
    let out = near.each(|v| (v * 40.0).min(1.0));
    let known: Vec<f32> = out.v.iter().map(|v| if *v > 0.0 { 0.0 } else { 1.0 }).collect();
    let filled = fill(&px, &known, bw, bh);
    let soft = out.mean(2);
    Img { w: bw as u32, h: bh as u32, px: filled.iter().zip(&soft.v).zip(&out.v).flat_map(|((p, s), o)| [p[0].round() as u8, p[1].round() as u8, p[2].round() as u8, (s.max(*o) * 255.0) as u8]).collect() }
}

/// How much brighter a thing is in B, colour by colour, measured where both pictures show the same part of it.
fn gain(k: &Actor, (pa, a): (&Img, &Side), (pb, b): (&Img, &Side)) -> [f32; 3] {
    let whole = place(k.from, k.to, k.grow, k.turn);
    let see = |i: &Img, s: &Side, ch: u32, p: [f32; 2]| {
        let (x, y) = (p[0] * i.h as f32, p[1] * i.h as f32);
        if x < 0.0 || y < 0.0 || x >= i.w as f32 || y >= i.h as f32 {
            return None;
        }
        let at = y as usize * i.w as usize + x as usize;
        (s.cut[at][ch as usize] > 200).then(|| [2, 1, 0].map(|c| (i.px[at * 4 + c] as f32 / 255.0).powi(2)))
    };
    let n = 160;
    let (mut both, mut each) = ([[0.0f32; 4]; 2], [[0.0f32; 4]; 2]);
    let add = |s: &mut [f32; 4], v: [f32; 3]| { (0..3).for_each(|c| s[c] += v[c]); s[3] += 1.0 };
    // Go over what B shows of it, or the overlap could be missed when it is much larger there.
    for (from_b, side) in [(false, 0), (true, 1)] {
        let wide = if from_b { pb.w as f32 / pb.h as f32 } else { pa.w as f32 / pa.h as f32 };
        for i in 0..n * n {
            let p = [(i % n) as f32 / n as f32 * wide, (i / n) as f32 / n as f32];
            let (qa, qb) = if from_b { (apply(&back(&whole), p), p) } else { (p, apply(&whole, p)) };
            let (va, vb) = (see(pa, a, k.a, qa), see(pb, b, k.b, qb));
            if let (Some(va), Some(vb), true) = (va, vb, from_b) {
                add(&mut both[0], va);
                add(&mut both[1], vb);
            }
            if let Some(v) = if from_b { vb } else { va } {
                add(&mut each[side], v);
            }
        }
    }
    let s = if both[0][3] > 60.0 { both } else { each };
    if s[0][3] < 1.0 || s[1][3] < 1.0 {
        return [1.0; 3];
    }
    std::array::from_fn(|c| ((s[1][c] / s[1][3] + 1e-4) / (s[0][c] / s[0][3] + 1e-4)).clamp(0.2, 5.0))
}

pub fn little(v: &[f32]) -> impl Iterator<Item = u8> + '_ {
    v.iter().flat_map(|v| v.to_le_bytes())
}

/// Numbers from a file, one after the other.
pub struct Numbers<'a>(pub &'a [u8]);

impl Numbers<'_> {
    pub fn next(&mut self) -> Option<f32> {
        let (v, rest) = self.0.split_first_chunk::<4>()?;
        self.0 = rest;
        // Nothing but plain numbers may get to the shaders.
        Some(f32::from_le_bytes(*v)).filter(|v| v.is_finite())
    }

    pub fn all<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut v = [0.0; N];
        for x in &mut v {
            *x = self.next()?;
        }
        Some(v)
    }

    pub fn count(&mut self, most: usize) -> Option<usize> {
        self.next().filter(|v| *v >= 0.0 && *v <= most as f32 && v.fract() == 0.0).map(|v| v as usize)
    }
}

/// The scene as bytes. Channels of the cut-outs with nothing in them are left out.
impl Scene {
    pub fn write(&self) -> Vec<u8> {
        let ch = |c: u32| if c == NONE { -1.0 } else { c as f32 };
        let actor = |k: &Actor| [ch(k.a), ch(k.b), k.from[0], k.from[1], k.to[0], k.to[1], k.grow, k.turn, k.r, k.round, k.gain[0], k.gain[1], k.gain[2]];
        let thing = |t: &Thing| [t.x, t.y, t.r, t.round];
        let mut n = vec![self.trust, self.marked as i32 as f32, self.path.unlike, self.path.veil.is_some() as i32 as f32];
        n.extend(self.path.veil.unwrap_or_default().concat());
        n.extend(actor(&self.path.camera));
        n.extend(actor(&self.path.far));
        n.push(self.path.cast.len() as f32);
        n.extend(self.path.cast.iter().flat_map(actor));
        n.push(self.ties.len() as f32);
        n.extend(self.ties.iter().flatten().map(|v| *v as f32));
        for (s, f) in [&self.a, &self.b].into_iter().zip(&self.found) {
            n.extend([s.w as f32, s.h as f32, s.back.w as f32, s.back.h as f32, s.things.len() as f32]);
            n.extend(s.things.iter().chain(f).flat_map(thing));
            n.extend(&s.sure);
        }
        let mut out: Vec<u8> = little(&[n.len() as f32]).chain(little(&n)).collect();
        for s in [&self.a, &self.b] {
            out.extend(&s.back.px);
            for (c, _) in s.things.iter().enumerate().filter(|(_, t)| t.r > 0.0) {
                out.extend(s.cut.iter().map(|p| p[c]));
            }
        }
        out
    }

    /// None = it makes no sense.
    pub fn read(all: &[u8]) -> Option<Self> {
        let mut head = Numbers(all);
        let n = head.count(4096)?;
        let (numbers, mut pixels) = head.0.split_at_checked(n * 4)?;
        let mut v = Numbers(numbers);
        let actor = |v: &mut Numbers| -> Option<Actor> {
            let k = v.all::<13>()?;
            let ch = |c: f32| if c < 0.0 { Some(NONE) } else { (c < THINGS as f32).then_some(c as u32) };
            (k[6] > 0.0).then_some(Actor { a: ch(k[0])?, b: ch(k[1])?, from: [k[2], k[3]], to: [k[4], k[5]], grow: k[6], turn: k[7], r: k[8], round: k[9], gain: [k[10], k[11], k[12]] })
        };
        let [trust, marked, unlike, night] = v.all()?;
        let (one, two) = (v.all()?, v.all()?);
        let (camera, far) = (actor(&mut v)?, actor(&mut v)?);
        let cast = (0..v.count(ACTORS)?).map(|_| actor(&mut v)).collect::<Option<Vec<_>>>()?;
        let ties = (0..v.count(THINGS)?).map(|_| Some([v.count(THINGS - 1)? as u32, v.count(THINGS - 1)? as u32])).collect::<Option<Vec<_>>>()?;
        let mut side = || {
            let [w, h, bw, bh] = [v.count(20_000)?, v.count(20_000)?, v.count(10_000)?, v.count(10_000)?];
            let n = v.count(THINGS)?;
            let mut things = || (0..n).map(|_| v.all().map(|[x, y, r, round]| Thing { x, y, r, round })).collect::<Option<Vec<_>>>();
            let (things, found) = (things()?, things()?);
            let sure = (0..n).map(|_| v.next()).collect::<Option<Vec<_>>>()?;
            Some((Side { w: w as u32, h: h as u32, things, sure, cut: vec![], back: Img { w: bw as u32, h: bh as u32, px: vec![] } }, found))
        };
        let ((mut a, fa), (mut b, fb)) = (side()?, side()?);
        for s in [&mut a, &mut b] {
            let (px, rest) = pixels.split_at_checked(s.back.w as usize * s.back.h as usize * 4)?;
            (s.back.px, pixels) = (px.to_vec(), rest);
            let spots = s.w as usize * s.h as usize;
            let used: Vec<usize> = (0..s.things.len()).filter(|n| s.things[*n].r > 0.0).collect();
            if px.is_empty() || spots == 0 || pixels.len() < used.len() * spots {
                return None;
            }
            s.cut = vec![[0; 4]; spots];
            for c in used {
                let (one, rest) = pixels.split_at(spots);
                s.cut.iter_mut().zip(one).for_each(|(p, v)| p[c] = *v);
                pixels = rest;
            }
        }
        pixels.is_empty().then_some(Self { a, b, path: Path { cast, camera, far, veil: (night > 0.0).then_some([one, two]), unlike }, trust, found: [fa, fb], ties, marked: marked > 0.0, main: [None; 2], layers: None, alive: Default::default(), near: vec![] })
    }
}

/// What comparing needs of one picture, on a coarse grid.
struct View<'a> {
    g: Grid,
    side: &'a Side,
    cut: Vec<[f32; 4]>,
    wide: f32,
}

impl<'a> View<'a> {
    fn new(i: &Img, side: &'a Side) -> Self {
        let g = Grid::new(i, 320.min(i.w as usize));
        let mut sum = vec![[0.0f32; 5]; g.w * g.h];
        for (n, c) in side.cut.iter().enumerate() {
            let (x, y) = (n % i.w as usize, n / i.w as usize);
            let s = &mut sum[(y * g.h / i.h as usize) * g.w + x * g.w / i.w as usize];
            (0..4).for_each(|k| s[k] += c[k] as f32 / 255.0);
            s[4] += 1.0;
        }
        Self { cut: sum.iter().map(|s| std::array::from_fn(|k| s[k] / s[4].max(1.0))).collect(), wide: i.w as f32 / i.h as f32, g, side }
    }

    /// How much of thing `n` covers a spot, and the colour there. None = this picture cannot tell.
    fn at(&self, n: usize, p: [f32; 2]) -> Option<(f32, &[f32; 3])> {
        if p[0] < 0.0 || p[1] < 0.0 || p[0] >= self.wide || p[1] >= 1.0 {
            return None;
        }
        let at = ((p[1] * self.g.h as f32) as usize).min(self.g.h - 1) * self.g.w + ((p[0] * self.g.h as f32) as usize).min(self.g.w - 1);
        let c = &self.cut[at];
        (c.iter().take(n).sum::<f32>() < 0.4).then(|| (c[n], &self.g.lab[at]))
    }
}

/// How well thing `n` of A, moved by `m`, lies on thing `k` of B: outline and colours, 0..1.
fn fits(a: &View, n: usize, b: &View, k: usize, m: &Move) -> f32 {
    let t = &a.side.things[n];
    let (mut both, mut any, mut off, mut on, mut hers) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut light = [0.0f32; 5];
    const N: usize = 36;
    for i in 0..N * N {
        let p = [t.x + t.r * 1.9 * ((i % N) as f32 / (N - 1) as f32 * 2.0 - 1.0), t.y + t.r * 1.9 * ((i / N) as f32 / (N - 1) as f32 * 2.0 - 1.0)];
        let (va, vb) = (a.at(n, p), b.at(k, apply(m, p)));
        hers += va.map_or(0.0, |v| v.0);
        let (Some((ca, la)), Some((cb, lb))) = (va, vb) else { continue };
        let c = ca.min(cb);
        both += c;
        any += ca.max(cb);
        // The light may change with the time of day, colour less so.
        let d = ((0.6 * (la[0] - lb[0])).powi(2) + 4.0 * ((la[1] - lb[1]).powi(2) + (la[2] - lb[2]).powi(2))).sqrt();
        off += c * d;
        on += c;
        [la[0], lb[0], la[0] * la[0], lb[0] * lb[0], la[0] * lb[0]].iter().zip(&mut light).for_each(|(v, s)| *s += c * v);
    }
    // Too little of it seen in both to tell.
    if on < 6.0 || both < 0.12 * hers {
        return 0.0;
    }
    // Light and dark in the same places, however bright the whole.
    let l = light.map(|v| v / on);
    let (va, vb) = (l[2] - l[0] * l[0], l[3] - l[1] * l[1]);
    let marks = ((l[4] - l[0] * l[1] + 4e-4) / ((va + 4e-4) * (vb + 4e-4)).max(1e-9).sqrt()).max(0.0);
    0.50 * both / any.max(1e-6) + 0.25 * (1.0 - off / on / 0.30).max(0.0) + 0.25 * marks
}

/// Whether the small marks on two things are in the same places, -1..1: folds, stripes, windows. Two men in dark coats
/// have the same outline and the same colours, but not these. None = too little of it seen in both to tell.
fn marks(a: &View, n: usize, b: &View, k: usize, m: &Move) -> Option<f32> {
    let t = &a.side.things[n];
    const N: i32 = 44;
    let look = |dx: f32, dy: f32| -> Option<f32> {
        let step = t.r * 3.6 / N as f32;
        let all: Vec<Option<([f32; 3], [f32; 3])>> = (0..N * N).map(|i| {
            let p = [t.x + step * ((i % N) as f32 - (N - 1) as f32 / 2.0), t.y + step * ((i / N) as f32 - (N - 1) as f32 / 2.0)];
            let (Some((ca, la)), Some((cb, lb))) = (a.at(n, p), b.at(k, apply(m, [p[0] + dx * step, p[1] + dy * step]))) else { return None };
            // The outline says nothing here: any two things differ from what is behind them.
            (ca > 0.9 && cb > 0.9).then_some((*la, *lb))
        }).collect();
        let (mut ab, mut aa, mut bb, mut on) = (0.0f32, 0.0f32, 0.0f32, 0);
        for i in 0..N * N {
            let Some(p) = all[i as usize] else { continue };
            let (mut s, mut c) = ([[0.0f32; 3]; 2], 0.0f32);
            for (x, y) in (-2..=2).flat_map(|y| (-2..=2).map(move |x| (i % N + x, i / N + y))) {
                if let Some(q) = (x >= 0 && y >= 0 && x < N && y < N).then(|| all[(y * N + x) as usize]).flatten() {
                    (0..3).for_each(|j| { s[0][j] += q.0[j]; s[1][j] += q.1[j] });
                    c += 1.0;
                }
            }
            if c < 9.0 {
                continue;
            }
            on += 1;
            for (j, w) in [1.0, 2.0, 2.0].iter().enumerate() {
                let (u, v) = (w * (p.0[j] - s[0][j] / c), w * (p.1[j] - s[1][j] / c));
                (ab, aa, bb) = (ab + u * v, aa + u * u, bb + v * v);
            }
        }
        // Next to nothing on one of them, such as a silhouette: what is left is noise.
        (on >= 40 && aa.min(bb) > on as f32 * 1e-5).then(|| ab / (aa * bb).sqrt())
    };
    // The place is known to a pixel or two only.
    (-2..=2).flat_map(|y| (-2..=2).map(move |x| (x as f32 * 0.5, y as f32 * 0.5))).filter_map(|(x, y)| look(x, y)).max_by(f32::total_cmp)
}

/// Colours of two things, wherever on them they are, 0..1.
fn colours(a: &View, n: usize, b: &View, k: usize) -> f32 {
    let count = |v: &View, n: usize| {
        let mut h = vec![0.0f32; 6 * 9 * 9];
        for (l, c) in v.g.lab.iter().zip(&v.cut).filter(|(_, c)| c[n] > 0.5) {
            let bin = |x: f32, lo: f32, hi: f32, n: usize| (((x - lo) / (hi - lo) * n as f32) as i32).clamp(0, n as i32 - 1) as usize;
            // Spread over neighbouring bins, so a slight change of tone does not count as another colour.
            for (dl, da, db) in [(0.0, 0.0, 0.0), (0.08, 0.0, 0.0), (-0.08, 0.0, 0.0), (0.0, 0.03, 0.0), (0.0, -0.03, 0.0), (0.0, 0.0, 0.03), (0.0, 0.0, -0.03)] {
                h[bin(l[0] + dl, 0.0, 1.0, 6) * 81 + bin(l[1] + da, -0.27, 0.27, 9) * 9 + bin(l[2] + db, -0.27, 0.27, 9)] += c[n];
            }
        }
        let s: f32 = h.iter().sum();
        h.iter().map(|v| v / s.max(1e-6)).collect::<Vec<_>>()
    };
    count(a, n).iter().zip(&count(b, k)).map(|(x, y)| (x * y).sqrt()).sum()
}

/// Two things that may be the same.
#[derive(Clone, Copy, Debug)]
struct Match {
    score: f32,
    /// Where the middle of A's thing is in B, how much it grew and how far it turned.
    to: [f32; 2],
    grow: f32,
    turn: f32,
}

/// Find out how thing `n` would have to move to become thing `k`.
fn compare(a: &View, n: usize, b: &View, k: usize) -> Match {
    let (p, q) = (a.side.things[n], b.side.things[k]);
    let from = [p.x, p.y];
    let same = colours(a, n, b, k);
    // Large turns are rare for things that stand on the ground, so they have to be worth it.
    let score = |m: &Match| fits(a, n, b, k, &place(from, m.to, m.grow, m.turn)) - 0.0016 * m.turn.to_degrees().abs();
    let mut all: Vec<Match> = vec![];
    for t in (-12..12).map(|t| t as f32 * 15.0f32.to_radians()) {
        for g in [0.64, 0.8, 1.0, 1.25, 1.6] {
            let mut m = Match { score: 0.0, to: [q.x, q.y], grow: q.r / p.r * g, turn: t };
            m.score = score(&m);
            all.push(m);
        }
    }
    all.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut best = all[0];
    for start in all.iter().take(6) {
        let mut m = *start;
        let mut step = 1.0f32;
        while step > 0.06 {
            let mut better = false;
            for (dx, dy, dg, dt) in [(1.0, 0.0, 0.0, 0.0), (-1.0, 0.0, 0.0, 0.0), (0.0, 1.0, 0.0, 0.0), (0.0, -1.0, 0.0, 0.0), (0.0, 0.0, 1.0, 0.0), (0.0, 0.0, -1.0, 0.0), (0.0, 0.0, 0.0, 1.0), (0.0, 0.0, 0.0, -1.0)] {
                let mut t = Match { score: 0.0, to: [m.to[0] + dx * step * 0.2 * q.r, m.to[1] + dy * step * 0.2 * q.r], grow: m.grow * (1.0 + 0.10 * dg * step), turn: m.turn + dt * step * 0.13 };
                t.score = score(&t);
                if t.score > m.score + 1e-4 {
                    (m, better) = (t, true);
                }
            }
            if !better {
                step *= 0.5;
            }
        }
        if m.score > best.score {
            best = m;
        }
    }
    // A leaning of a few degrees is more often a mistake than meant.
    if best.turn.abs() < 0.10 {
        let straight = Match { turn: 0.0, ..best };
        if score(&straight) > best.score - 0.03 {
            best.turn = 0.0;
        }
    }
    best.score = 0.7 * best.score + 0.3 * same;
    best
}

/// How alike two discs are under a turn, from the parts that both pictures show. None = too little of them.
fn alike(a: &View, n: usize, b: &View, k: usize, turn: f32) -> Option<f32> {
    let (p, q) = (&a.side.things[n], &b.side.things[k]);
    let (s, c) = turn.sin_cos();
    const N: i32 = 25;
    let (mut off, mut on) = (0.0, 0.0);
    for i in 0..(2 * N + 1) * (2 * N + 1) {
        let (x, y) = ((i % (2 * N + 1) - N) as f32 / N as f32 * 0.97, (i / (2 * N + 1) - N) as f32 / N as f32 * 0.97);
        if x * x + y * y > 0.94 {
            continue;
        }
        let va = a.at(n, [p.x + p.r * x, p.y + p.r * y]);
        let vb = b.at(k, [q.x + q.r * (c * x - s * y), q.y + q.r * (s * x + c * y)]);
        if let (Some((_, la)), Some((_, lb))) = (va, vb) {
            off += ((0.8 * (la[0] - lb[0])).powi(2) + 4.0 * ((la[1] - lb[1]).powi(2) + (la[2] - lb[2]).powi(2))).sqrt();
            on += 1.0;
        }
    }
    (on > 12.0).then(|| (1.0 - off / on / 0.45).max(0.0))
}

/// Which disc went where, and the turn they all share. A ball looks the same from every side, but where the others are,
/// how large they are to each other and where the light comes from give it away.
fn balls(a: &View, b: &View) -> (Vec<(usize, usize, Match)>, f32) {
    let of = |v: &View| (0..v.side.things.len()).filter(|n| v.side.things[*n].round > 0.0).collect::<Vec<_>>();
    let (na, nb) = (of(a), of(b));
    let mut best = (0.0f32, vec![], 0.0f32);
    if na.is_empty() || nb.is_empty() {
        return (vec![], 0.0);
    }
    let same: Vec<Vec<f32>> = na.iter().map(|n| nb.iter().map(|k| colours(a, *n, b, *k)).collect()).collect();
    let mut sets = vec![vec![]];
    for n in 0..na.len() {
        for s in sets.clone() {
            for k in (0..nb.len()).filter(|k| !s.iter().any(|(_, u)| u == k)) {
                let mut s: Vec<(usize, usize)> = s.clone();
                s.push((n, k));
                sets.push(s);
            }
        }
    }
    let way = |v: &View, i: usize, j: usize| (v.side.things[j].y - v.side.things[i].y).atan2(v.side.things[j].x - v.side.things[i].x);
    let ratio = |n: usize, k: usize| (b.side.things[nb[k]].r / a.side.things[na[n]].r).ln();
    for d in (-90..90).map(|d| d * 2) {
        let turn = (d as f32).to_radians();
        let light: Vec<Vec<f32>> = na.iter().zip(&same).map(|(n, s)| nb.iter().zip(s).map(|(k, s)| 0.55 * alike(a, *n, b, *k, turn).unwrap_or(0.45) + 0.45 * s).collect()).collect();
        for set in &sets {
            // Two that keep their places to each other are worth more than two that look alike.
            let mut shape = 0.0;
            for (i, (n, k)) in set.iter().enumerate() {
                for (n2, k2) in &set[i + 1..] {
                    let off = (way(b, nb[*k], nb[*k2]) - way(a, na[*n], na[*n2]) - turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                    shape += 0.35 * (-(off / 0.10).powi(2) / 2.0).exp() + 0.25 * (-((ratio(*n, *k) - ratio(*n2, *k2)) / 0.35).powi(2) / 2.0).exp();
                }
            }
            let all = set.len().max(1) as f32;
            let each = |n: usize, k: usize| (light[n][k] + shape / all).min(1.0);
            let s = set.iter().map(|(n, k)| light[*n][*k] - 0.45).sum::<f32>() + shape - 0.0005 * (d as f32).abs();
            if s > best.0 {
                let pairs = set.iter().map(|(n, k)| {
                    let q = &b.side.things[nb[*k]];
                    (na[*n], nb[*k], Match { score: each(*n, *k), to: [q.x, q.y], grow: q.r / a.side.things[na[*n]].r, turn })
                }).collect();
                best = (s, pairs, turn);
            }
        }
    }
    best.1.retain(|p: &(usize, usize, Match)| p.2.score > SAME);
    (best.1, best.2)
}

/// Two things count as the same from here on.
const SAME: f32 = 0.62;
/// The most for two things without any marks to compare: enough if the user chose Travel, not enough for Auto.
const UNPROVEN: f32 = 0.65;
/// Below this not even the user's own choice of Travel moves things by a pairing of ours.
pub const USABLE: f32 = 0.6;

/// Which thing went where: the choice with the best total. `sure` = also good enough to show without being asked.
/// `fixed`: pairs the user made.
fn pair_up(a: &View, b: &View, fixed: &[(usize, usize)]) -> Vec<(usize, usize, Match)> {
    let (na, nb) = (a.side.things.len(), b.side.things.len());
    let mut table = vec![None; na * nb];
    std::thread::scope(|s| {
        for (i, t) in table.iter_mut().enumerate() {
            let (n, k) = (i / nb, i % nb);
            // Two discs are left to `balls`. A disc and something else may still be one thing, such as a ball that was
            // too small in one picture to be measured as a disc. Its outline tells.
            if a.side.things[n].round * b.side.things[k].round == 0.0 {
                s.spawn(move || {
                    let m = compare(a, n, b, k);
                    let at = place([a.side.things[n].x, a.side.things[n].y], m.to, m.grow, m.turn);
                    // The same thing: 0.82 and more. Two men, bears, cars or birds: 0.42 at most.
                    let most = if m.score > SAME { marks(a, n, b, k, &at).map_or(UNPROVEN, |v| v + 0.1) } else { 1.0 };
                    *t = Some(Match { score: m.score.min(most), ..m });
                });
            }
        }
    });
    fn go(n: usize, na: usize, nb: usize, t: &[Option<Match>], used: &mut Vec<usize>, now: &mut Vec<(usize, usize, Match)>, best: &mut (f32, Vec<(usize, usize, Match)>)) {
        if n == na {
            let s = now.iter().map(|p| p.2.score - SAME).sum::<f32>();
            if s > best.0 {
                *best = (s, now.clone());
            }
            return;
        }
        go(n + 1, na, nb, t, used, now, best);
        for k in 0..nb {
            if let Some(m) = t[n * nb + k].filter(|m| m.score > SAME && !used.contains(&k)) {
                used.push(k);
                now.push((n, k, m));
                go(n + 1, na, nb, t, used, now, best);
                now.pop();
                used.pop();
            }
        }
    }
    let mut best = (0.0, vec![]);
    go(0, na, nb, &table, &mut vec![], &mut vec![], &mut best);
    let mut all = balls(a, b).0;
    all.extend(best.1);
    // What the user says goes. Only how exactly the thing moved is still ours to find out.
    all.retain(|p| !fixed.iter().any(|f| f.0 == p.0 || f.1 == p.1));
    let turn = all.iter().find(|p| a.side.things[p.0].round > 0.0).map(|p| p.2.turn);
    let first = |i: usize| !fixed[..i].iter().any(|o| o.0 == fixed[i].0 || o.1 == fixed[i].1);
    for (n, k) in (0..fixed.len()).filter(|i| first(*i)).map(|i| &fixed[i]) {
        let (p, q) = (&a.side.things[*n], &b.side.things[*k]);
        let mut m = compare(a, *n, b, *k);
        if m.score < 0.5 || p.round + q.round > 0.0 {
            let lone = || (-90..90).map(|d| (d as f32 * 2.0).to_radians()).max_by(|x, y| { let s = |t: f32| alike(a, *n, b, *k, t).unwrap_or(0.0) - 0.03 * t.abs(); s(*x).total_cmp(&s(*y)) }).unwrap_or(0.0);
            m = Match { score: 1.0, to: [q.x, q.y], grow: q.r / p.r, turn: if p.round * q.round > 0.0 { turn.unwrap_or_else(lone) } else { 0.0 } };
        }
        all.push((*n, *k, Match { score: 1.0, ..m }));
    }
    all
}

/// Take both apart and find out what went where.
/// `marks`: x, y in A and x, y in B, all 0..1, of things the user says are the same.
#[cfg(test)]
pub fn scene(pa: &Img, pb: &Img, marks: &[[f32; 4]]) -> Scene {
    scene_of(pa, pb, marks, [None, None])
}

/// `given`: what is known about the depth of pictures made of layers.
pub fn scene_of(pa: &Img, pb: &Img, marks: &[[f32; 4]], given: [Option<&Given>; 2]) -> Scene {
    let masks = crate::model::masks(&[pa, pb]);
    let mask = |n: usize| masks.as_ref().and_then(|m| m.get(n));
    let (a, b) = std::thread::scope(|s| {
        let spots = |c: usize| marks.iter().map(|m| [m[c], m[c + 1]]).collect::<Vec<_>>();
        let (ma, mb) = (mask(0), mask(1));
        let one = s.spawn(move || side(pa, &spots(0), ma));
        let two = side(pb, &spots(2), mb);
        (one.join().unwrap_or_else(|_| two.clone()), two)
    });
    let ((mut a, on_a), (mut b, on_b)) = (a, b);
    let fixed: Vec<(usize, usize)> = on_a.into_iter().zip(on_b).collect();
    let mut pairs = pair_up(&View::new(pa, &a), &View::new(pb, &b), &fixed);
    let mut trust = trust(&a, &b, &pairs);
    if !fixed.is_empty() {
        trust = 1.0;
        pairs.retain(|p| p.2.score > 0.8);
    }
    let found = [a.things.clone(), b.things.clone()];
    // Small things without a partner stay where they are and go with the background.
    if trust < USABLE {
        pairs.clear();
    }
    let ties = pairs.iter().map(|p| [p.0 as u32, p.1 as u32]).collect();
    let (first, layers) = layers([(pa, &a), (pb, &b)]);
    // What came in layers needs nobody to guess.
    let (near, by_model) = match given {
        [Some(a), Some(b)] => ([a.map(), b.map()], true),
        _ => {
            let (mut near, by_model) = depth::of([(pa, &a), (pb, &b)]);
            near.iter_mut().zip(given).for_each(|(n, g)| if let Some(g) = g { *n = g.map() });
            (near, by_model)
        }
    };
    let deep = given[1].map_or_else(|| Deep::new(pb, &near[1], by_model), |g| Deep::given(pb, g));
    let alive = Box::new(Alive::new(pb, &b, deep, |cut, things| behind(pb, cut, things)));
    let most = if pairs.is_empty() { f32::INFINITY } else { pairs.iter().map(|p| a.things[p.0].r.max(b.things[p.1].r)).fold(0.0, f32::max) };
    let (keep_a, keep_b): (Vec<usize>, Vec<usize>) = pairs.iter().map(|p| (p.0, p.1)).unzip();
    a.settle(&keep_a, most);
    b.settle(&keep_b, most);
    std::thread::scope(|s| {
        let one = s.spawn(|| behind(pa, &a.cut, &a.things));
        b.back = behind(pb, &b.cut, &b.things);
        a.back = one.join().unwrap_or_else(|_| b.back.clone());
    });
    // The largest leads the camera.
    pairs.sort_by(|p, q| (b.things[q.1].r + a.things[q.0].r).total_cmp(&(b.things[p.1].r + a.things[p.0].r)));
    let mut cast: Vec<Actor> = pairs.iter().map(|(n, k, m)| {
        let p = &a.things[*n];
        Actor { a: *n as u32, b: *k as u32, from: [p.x, p.y], to: m.to, grow: m.grow, turn: m.turn, r: p.r, round: p.round * b.things[*k].round, gain: [1.0; 3] }
    }).collect();
    for k in &mut cast {
        k.gain = gain(k, (pa, &a), (pb, &b));
    }
    let wide = pa.w as f32 / pa.h as f32;
    let camera = cast.first().copied().unwrap_or(Actor { a: NONE, b: NONE, from: [wide / 2.0, 0.5], to: [wide / 2.0, 0.5], grow: 1.3, turn: 0.0, r: 1.0, round: 0.0, gain: [1.0; 3] });
    let sky = |i: &Img| {
        let n = i.px.len() as f32 / 4.0;
        let mean: [f32; 3] = [2, 1, 0].map(|c| i.px.iter().skip(c).step_by(4).map(|v| *v as f32).sum::<f32>() / n / 255.0);
        (mean.iter().all(|v| *v < 0.06)).then(|| mean.map(|v| v * v))
    };
    let veil = sky(&a.back).zip(sky(&b.back)).map(|(a, b)| [a, b]);
    // In space the whole sky turns with the camera. On the ground what is far away moves much less than what is near.
    let far = if veil.is_some() { camera } else {
        let grow = camera.grow.powf(0.25).clamp(0.87, 1.15);
        let room = 0.5 * (grow - 1.0).abs();
        let drift = |c: usize, half: f32| (0.12 * (camera.to[c] - camera.from[c])).clamp(-room * half - 0.02, room * half + 0.02);
        Actor { grow, turn: 0.0, from: [wide / 2.0, 0.5], to: [wide / 2.0 + drift(0, wide), 0.5 + drift(1, 1.0)], ..camera }
    };
    // What has no partner passes the camera on its way out, or in.
    let unlike = unlike(&a.back, &b.back, &place(far.from, far.to, far.grow, far.turn));
    let main = Path { cast: vec![], camera, far, veil, unlike };
    let away = |p: [f32; 2], r: f32| {
        let mid = [wide / 2.0, 0.5];
        let (dx, dy) = (p[0] - mid[0], p[1] - mid[1]);
        let d = dx.hypot(dy).max(1e-3);
        let (dx, dy) = if d < 0.05 { (0.0, 1.0) } else { (dx / d, dy / d) };
        // As far as it takes to be off the screen on one side.
        let need = ((wide / 2.0 + 2.6 * r) / dx.abs().max(1e-3)).min((0.5 + 2.6 * r) / dy.abs().max(1e-3));
        [mid[0] + dx * need, mid[1] + dy * need]
    };
    let whole = main.camera(1.0);
    let size = (whole[0].hypot(whole[1])).clamp(0.6, 1.8);
    for (n, t) in a.things.iter().enumerate().filter(|(_, t)| t.r > 0.0).filter(|(n, _)| !pairs.iter().any(|p| p.0 == *n)) {
        cast.push(Actor { a: n as u32, b: NONE, from: [t.x, t.y], to: away([t.x, t.y], t.r * size), grow: size, turn: 0.0, r: t.r, round: t.round, gain: [1.0; 3] });
    }
    for (n, t) in b.things.iter().enumerate().filter(|(_, t)| t.r > 0.0).filter(|(n, _)| !pairs.iter().any(|p| p.1 == *n)) {
        cast.push(Actor { a: NONE, b: n as u32, from: away([t.x, t.y], t.r / size), to: [t.x, t.y], grow: size, turn: 0.0, r: t.r / size, round: t.round, gain: [1.0; 3] });
    }
    // Pairs come first in the list, so those that move alone are the ones left out.
    cast.truncate(ACTORS);
    // The nearest first, as the pictures have it.
    let depth = |k: &Actor| if k.a != NONE { k.a * 2 } else { k.b * 2 + 1 };
    cast.sort_by_key(depth);
    Scene { a, b, path: Path { cast, ..main }, trust, found, ties, marked: !fixed.is_empty(), main: first, layers, alive, near: near.into() }
}

/// The main thing in each picture, and both pictures taken apart there if both have one.
fn layers(all: [(&Img, &Side); 2]) -> ([Option<Found>; 2], Option<Box<[Layer; 2]>>) {
    let main = all.map(|(_, s)| main_thing(&s.things.iter().copied().zip(s.sure.iter().copied()).collect::<Vec<_>>()));
    let found = main.map(|m| m.map(|m| m.1));
    let [Some((na, _)), Some((nb, _))] = main else { return (found, None) };
    let one = |(i, s): (&Img, &Side), n: usize| {
        let cut: Vec<[u8; 4]> = s.cut.iter().map(|c| [c[n], 0, 0, 0]).collect();
        layer(cut.iter().map(|c| c[0]), i.w, behind(i, &cut, &s.things[n..=n]))
    };
    let both = std::thread::scope(|s| {
        let first = s.spawn(|| one(all[0], na));
        let second = one(all[1], nb);
        first.join().ok().map(|f| Box::new([f, second]))
    });
    (found, both)
}

/// How unlike two backgrounds are where both are seen, 0..1.
fn unlike(a: &Img, b: &Img, m: &Move) -> f32 {
    let (ga, gb) = (Grid::new(a, 64.min(a.w as usize)), Grid::new(b, 64.min(b.w as usize)));
    let (mut s, mut n) = (0.0, 0.0f32);
    for i in 0..ga.w * ga.h {
        let q = apply(m, [((i % ga.w) as f32 + 0.5) / ga.h as f32, ((i / ga.w) as f32 + 0.5) / ga.h as f32]);
        let (x, y) = ((q[0] * gb.h as f32) as i32, (q[1] * gb.h as f32) as i32);
        if x >= 0 && y >= 0 && x < gb.w as i32 && y < gb.h as i32 {
            s += things::apart(&ga.lab[i], &gb.lab[y as usize * gb.w + x as usize]);
            n += 1.0;
        }
    }
    if n < 1.0 { 1.0 } else { (s / n / 0.12).min(1.0) }
}

/// Whether it is good enough to be shown without being asked, 0..1.
fn trust(a: &Side, b: &Side, pairs: &[(usize, usize, Match)]) -> f32 {
    let area = |s: &Side, n: usize| s.things[n].r.powi(2);
    let share = |s: &Side, mine: &dyn Fn(&(usize, usize, Match)) -> usize| {
        let all: f32 = (0..s.things.len()).map(|n| area(s, n)).sum();
        pairs.iter().map(|p| area(s, mine(p))).sum::<f32>() / all.max(1e-6)
    };
    if pairs.is_empty() {
        return 0.0;
    }
    // One bad cut or one doubtful pair spoils the whole picture.
    let worst = pairs.iter().map(|p| p.2.score.min(a.sure[p.0]).min(b.sure[p.1])).fold(1.0, f32::min);
    let all = a.sure.iter().chain(&b.sure).copied().fold(1.0, f32::min);
    worst.min(all + 0.15) * share(a, &|p| p.0).min(share(b, &|p| p.1)).sqrt()
}
