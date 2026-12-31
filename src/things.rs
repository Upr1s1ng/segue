//! Finding what stands out in a photo, without a trained model: whatever is unlike its surroundings and hardly touches
//! the edge of the picture, cut out along the strongest outlines. Good where a thing stands before a calm background.
use crate::pair::{planes, Img, Map};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

type Lab = [f32; 3];

fn lab(p: [f32; 3]) -> Lab {
    let c = p.map(|v| v.max(0.0).powf(2.2));
    let m = [
        0.4122 * c[0] + 0.5363 * c[1] + 0.0514 * c[2],
        0.2119 * c[0] + 0.6807 * c[1] + 0.1074 * c[2],
        0.0883 * c[0] + 0.2817 * c[1] + 0.6300 * c[2],
    ].map(|v: f32| v.cbrt());
    [
        0.2105 * m[0] + 0.7936 * m[1] - 0.0041 * m[2],
        1.9780 * m[0] - 2.4286 * m[1] + 0.4506 * m[2],
        0.0259 * m[0] + 0.7828 * m[1] - 0.8087 * m[2],
    ]
}

pub fn apart(a: &Lab, b: &Lab) -> f32 {
    // Colour counts double: a shadow changes the light, not so much the colour.
    ((a[0] - b[0]).powi(2) + 4.0 * ((a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2))).sqrt()
}

pub struct Grid {
    pub w: usize,
    pub h: usize,
    pub lab: Vec<Lab>,
}

impl Grid {
    pub fn new(i: &Img, w: usize) -> Self {
        let h = (w * i.h as usize / i.w as usize).max(8);
        let p = planes(i, w, h);
        Self { w, h, lab: (0..w * h).map(|n| lab([p[0].v[n], p[1].v[n], p[2].v[n]])).collect() }
    }
}

/// Small patches of one colour each. Which patch every pixel is in, and how many there are.
fn patches(g: &Grid, about: usize) -> (Vec<u32>, usize) {
    let step = ((g.w * g.h) as f32 / about as f32).sqrt();
    let (nx, ny) = (((g.w as f32 / step).round() as usize).max(2), ((g.h as f32 / step).round() as usize).max(2));
    let mut mid: Vec<([f32; 2], Lab)> = (0..nx * ny).map(|i| {
        let (x, y) = (((i % nx) as f32 + 0.5) * g.w as f32 / nx as f32, ((i / nx) as f32 + 0.5) * g.h as f32 / ny as f32);
        ([x, y], g.lab[y as usize * g.w + x as usize])
    }).collect();
    let mut of = vec![0u32; g.w * g.h];
    for _ in 0..7 {
        for y in 0..g.h {
            for x in 0..g.w {
                let (cx, cy) = ((x * nx / g.w) as i32, (y * ny / g.h) as i32);
                let p = &g.lab[y * g.w + x];
                let mut best = (f32::MAX, 0);
                for (dx, dy) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))) {
                    let (mx, my) = (cx + dx, cy + dy);
                    if mx < 0 || my < 0 || mx >= nx as i32 || my >= ny as i32 {
                        continue;
                    }
                    let k = my as usize * nx + mx as usize;
                    let (at, c) = &mid[k];
                    let d = apart(p, c).powi(2) + 0.006 * ((x as f32 - at[0]).powi(2) + (y as f32 - at[1]).powi(2)) / (step * step);
                    if d < best.0 {
                        best = (d, k);
                    }
                }
                of[y * g.w + x] = best.1 as u32;
            }
        }
        let mut sum = vec![[0.0f32; 6]; mid.len()];
        for (i, k) in of.iter().enumerate() {
            let s = &mut sum[*k as usize];
            let l = &g.lab[i];
            [l[0], l[1], l[2], (i % g.w) as f32, (i / g.w) as f32, 1.0].iter().enumerate().for_each(|(c, v)| s[c] += v);
        }
        for (m, s) in mid.iter_mut().zip(&sum).filter(|(_, s)| s[5] > 0.0) {
            *m = ([s[3] / s[5], s[4] / s[5]], [s[0] / s[5], s[1] / s[5], s[2] / s[5]]);
        }
    }
    (of, mid.len())
}

/// How much each spot stands out, 0..1. After "Saliency Optimization from Robust Background Detection" (Zhu et al., 2014):
/// background is what is joined to the edge of the picture along most of its outline.
pub fn standing_out(g: &Grid) -> Map {
    let (of, n) = patches(g, 360);
    let mut mean = vec![[0.0f32; 6]; n];
    let mut rim = vec![0.0f32; n];
    let mut near = vec![false; n * n];
    for (i, k) in of.iter().enumerate() {
        let (x, y, k) = (i % g.w, i / g.w, *k as usize);
        let l = &g.lab[i];
        [l[0], l[1], l[2], x as f32, y as f32, 1.0].iter().enumerate().for_each(|(c, v)| mean[k][c] += v);
        rim[k] += (x == 0 || y == 0 || x == g.w - 1 || y == g.h - 1) as i32 as f32;
        for j in [(x + 1 < g.w).then(|| i + 1), (y + 1 < g.h).then(|| i + g.w)].into_iter().flatten() {
            let o = of[j] as usize;
            (near[k * n + o], near[o * n + k]) = (true, true);
        }
    }
    let size: Vec<f32> = mean.iter().map(|m| m[5]).collect();
    let mid: Vec<(Lab, [f32; 2])> = mean.iter().map(|m| { let k = m[5].max(1.0); ([m[0] / k, m[1] / k, m[2] / k], [m[3] / k / g.w as f32, m[4] / k / g.w as f32]) }).collect();
    let next: Vec<Vec<usize>> = (0..n).map(|a| (0..n).filter(|b| *b != a && (near[a * n + b] || (rim[a] > 0.0 && rim[*b] > 0.0))).collect()).collect();
    let far = |a: usize, b: usize| apart(&mid[a].0, &mid[b].0);
    // Steps smaller than this are the grain of the picture.
    let grain = {
        let mut v: Vec<f32> = (0..n).filter(|a| size[*a] > 0.0).map(|a| next[a].iter().filter(|b| near[a * n + **b]).map(|b| far(a, *b)).fold(f32::MAX, f32::min)).filter(|v| *v < f32::MAX).collect();
        v.sort_by(f32::total_cmp);
        v.iter().sum::<f32>() / v.len().max(1) as f32
    };
    let mut joined = vec![0.0f32; n];
    for a in (0..n).filter(|a| size[*a] > 0.0) {
        let mut d = vec![f32::MAX; n];
        let mut heap = BinaryHeap::from([Reverse((0u32, a))]);
        d[a] = 0.0;
        while let Some(Reverse((v, i))) = heap.pop() {
            if f32::from_bits(v) > d[i] {
                continue;
            }
            for j in &next[i] {
                let e = d[i] + (far(i, *j) - grain).max(0.0);
                if e < d[*j] && size[*j] > 0.0 {
                    d[*j] = e;
                    heap.push(Reverse((e.to_bits(), *j)));
                }
            }
        }
        let (mut area, mut len) = (0.0, 0.0);
        for j in 0..n {
            let s = (-(d[j] / 0.09).powi(2) / 2.0).exp();
            area += s * size[j];
            len += s * rim[j];
        }
        joined[a] = len / area.max(1.0).sqrt();
    }
    let back: Vec<f32> = joined.iter().map(|b| 1.0 - (-b * b / 2.0).exp()).collect();
    let mut front: Vec<f32> = (0..n).map(|a| (0..n).map(|b| {
        let s = (mid[a].1[0] - mid[b].1[0]).hypot(mid[a].1[1] - mid[b].1[1]);
        far(a, b) * (-(s / 0.35).powi(2) / 2.0).exp() * back[b] * size[b]
    }).sum::<f32>()).collect();
    let most = front.iter().copied().fold(1e-6, f32::max);
    front.iter_mut().for_each(|v| *v /= most);
    // Neighbours of one colour belong together.
    let mut s = front.clone();
    for _ in 0..60 {
        for a in (0..n).filter(|a| size[*a] > 0.0) {
            let (mut up, mut down) = (front[a], front[a] + back[a] + 1e-4);
            for b in next[a].iter().filter(|b| near[a * n + **b]) {
                let w = (-(far(a, *b) / 0.09).powi(2) / 2.0).exp() + 0.1;
                up += w * s[*b];
                down += w;
            }
            s[a] = up / down;
        }
    }
    let (lo, hi) = (0..n).filter(|a| size[*a] > 0.0).fold((f32::MAX, f32::MIN), |(l, h), a| (l.min(s[a]), h.max(s[a])));
    Map { w: g.w, h: g.h, v: of.iter().map(|k| (s[*k as usize] - lo) / (hi - lo).max(1e-6)).collect() }
}

/// A few typical colours with their spread.
struct Colours(Vec<(f32, Lab, Lab)>);

impl Colours {
    fn learn(px: &[(Lab, f32)], k: usize) -> Self {
        let total: f32 = px.iter().map(|p| p.1).sum();
        if px.is_empty() || total <= 0.0 {
            return Self(vec![]);
        }
        // Spread the starting points out, each far from those before it.
        let mut mid = vec![px[px.len() / 2].0];
        while mid.len() < k {
            let Some(p) = px.iter().step_by((px.len() / 3000).max(1)).max_by(|a, b| {
                let d = |p: &Lab| mid.iter().map(|m| apart(p, m)).fold(f32::MAX, f32::min);
                (d(&a.0) * a.1.min(1.0)).total_cmp(&(d(&b.0) * b.1.min(1.0)))
            }) else { break };
            mid.push(p.0);
        }
        let mut out = vec![];
        for turn in 0..8 {
            let mut s = vec![([0.0f64; 3], [0.0f64; 3], 0.0f64); mid.len()];
            for (p, w) in px {
                let (i, _) = mid.iter().map(|m| apart(p, m)).enumerate().fold((0, f32::MAX), |b, (i, d)| if d < b.1 { (i, d) } else { b });
                for c in 0..3 {
                    s[i].0[c] += (p[c] * w) as f64;
                    s[i].1[c] += (p[c] * p[c] * w) as f64;
                }
                s[i].2 += *w as f64;
            }
            for (m, s) in mid.iter_mut().zip(&s).filter(|(_, s)| s.2 > 0.0) {
                *m = std::array::from_fn(|c| (s.0[c] / s.2) as f32);
            }
            if turn == 7 {
                out = mid.iter().zip(&s).filter(|(_, s)| s.2 > 0.0).map(|(m, s)| {
                    let var = std::array::from_fn(|c| (s.1[c] / s.2 - (s.0[c] / s.2).powi(2)).max(0.0) as f32 + [4e-4, 5e-5, 5e-5][c]);
                    ((s.2 / total as f64) as f32, *m, var)
                }).collect();
            }
        }
        Self(out)
    }

    /// Minus the logarithm of how likely a colour is.
    fn cost(&self, p: &Lab) -> f32 {
        let s: f32 = self.0.iter().map(|(w, m, v)| w * (0..3).map(|c| (-(p[c] - m[c]).powi(2) / (2.0 * v[c])).exp() / v[c].sqrt()).product::<f32>()).sum();
        -(s + 1e-6).ln()
    }
}

/// The cheapest border between two sides (minimum cut on the pixel grid, Dinic's method).
struct Cut {
    w: usize,
    h: usize,
    /// Room left from each pixel to its right, lower, lower right and lower left neighbour, and back.
    room: Vec<[f32; 8]>,
    /// More than 0: from the source, less: to the sink.
    end: Vec<f32>,
}

const WAYS: [(i32, i32); 8] = [(1, 0), (0, 1), (1, 1), (-1, 1), (-1, 0), (0, -1), (-1, -1), (1, -1)];

impl Cut {
    fn to(&self, i: usize, d: usize) -> Option<usize> {
        let (x, y) = ((i % self.w) as i32 + WAYS[d].0, (i / self.w) as i32 + WAYS[d].1);
        (x >= 0 && y >= 0 && x < self.w as i32 && y < self.h as i32).then(|| y as usize * self.w + x as usize)
    }

    /// Which pixels end up on the side of the source. None = it takes too long, as in pictures without any outlines.
    fn run(&mut self) -> Option<Vec<bool>> {
        let mut steps = 0;
        let n = self.w * self.h;
        let mut level = vec![0u32; n];
        for _ in 0..400 {
            // How far every pixel is from the sink.
            level.fill(u32::MAX);
            let mut q: std::collections::VecDeque<usize> = (0..n).filter(|i| self.end[*i] < 0.0).collect();
            q.iter().for_each(|i| level[*i] = 1);
            while let Some(i) = q.pop_front() {
                for d in 0..8 {
                    if let Some(j) = self.to(i, d) {
                        if level[j] == u32::MAX && self.room[j][(d + 4) % 8] > 1e-6 {
                            level[j] = level[i] + 1;
                            q.push_back(j);
                        }
                    }
                }
            }
            let mut next = vec![0u8; n];
            let mut moved = false;
            for s in 0..n {
                while self.end[s] > 1e-6 && level[s] != u32::MAX {
                    // Walk downhill to a pixel that drains.
                    let (mut path, mut at): (Vec<(usize, usize)>, usize) = (vec![], s);
                    let got = loop {
                        if at != s && self.end[at] < -1e-6 {
                            break true;
                        }
                        let mut went = false;
                        while next[at] < 8 {
                            let d = next[at] as usize;
                            if let Some(j) = self.to(at, d).filter(|j| self.room[at][d] > 1e-6 && level[*j] != u32::MAX && level[*j] + 1 == level[at]) {
                                path.push((at, d));
                                at = j;
                                went = true;
                                break;
                            }
                            next[at] += 1;
                        }
                        if !went {
                            let Some((p, _)) = path.pop() else { break false };
                            next[p] += 1;
                            at = p;
                        }
                    };
                    if !got {
                        break;
                    }
                    let most = path.iter().map(|(i, d)| self.room[*i][*d]).fold(self.end[s].min(-self.end[at]), f32::min);
                    for (i, d) in &path {
                        self.room[*i][*d] -= most;
                        if let Some(j) = self.to(*i, *d) {
                            self.room[j][(d + 4) % 8] += most;
                        }
                    }
                    // Pictures with something to cut out take up to 1.4 million, half a second.
                    steps += path.len();
                    if steps > 3_000_000 {
                        return None;
                    }
                    self.end[s] -= most;
                    self.end[at] += most;
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        let mut side = vec![false; n];
        let mut q: Vec<usize> = (0..n).filter(|i| self.end[*i] > 1e-6).collect();
        q.iter().for_each(|i| side[*i] = true);
        while let Some(i) = q.pop() {
            for d in 0..8 {
                if let Some(j) = self.to(i, d).filter(|j| !side[*j] && self.room[i][d] > 1e-6) {
                    side[j] = true;
                    q.push(j);
                }
            }
        }
        Some(side)
    }
}

/// Cut out along strong outlines what `guess` (0..1) only hints at. Below 0 or above 1 = certain.
pub fn cut_out(g: &Grid, guess: &Map) -> Map {
    let n = g.w * g.h;
    // What a difference between neighbours usually is here.
    let usual = {
        let s: f64 = (0..n - g.w - 1).map(|i| (apart(&g.lab[i], &g.lab[i + 1]).powi(2) + apart(&g.lab[i], &g.lab[i + g.w]).powi(2)) as f64).sum();
        (s / (2 * n) as f64) as f32 + 1e-6
    };
    let mut is: Vec<f32> = guess.v.clone();
    let mut out = guess.each(|v| (v > 0.5) as i32 as f32);
    for _ in 0..3 {
        let front: Vec<(Lab, f32)> = (0..n).filter(|i| is[*i] > 0.5).map(|i| (g.lab[i], is[i].min(1.0))).collect();
        let back: Vec<(Lab, f32)> = (0..n).filter(|i| is[*i] <= 0.5).map(|i| (g.lab[i], 1.0 - is[i].max(0.0))).collect();
        if front.len() < 20 || back.len() < 20 {
            break;
        }
        let (front, back) = (Colours::learn(&front, 6), Colours::learn(&back, 8));
        let end = (0..n).map(|i| {
            let hint = guess.v[i];
            if hint > 1.0 {
                return 1e3;
            }
            if hint < 0.0 {
                return -1e3;
            }
            let colour = (back.cost(&g.lab[i]) - front.cost(&g.lab[i])).clamp(-6.0, 6.0);
            0.5 * colour + 5.0 * (hint - 0.45)
        }).collect();
        let mut c = Cut { w: g.w, h: g.h, room: vec![[0.0; 8]; n], end };
        for i in 0..n {
            for d in 0..8 {
                if let Some(j) = c.to(i, d) {
                    let long = if d % 4 > 1 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
                    c.room[i][d] = 14.0 * long * (-apart(&g.lab[i], &g.lab[j]).powi(2) / (2.0 * usual)).exp() + 0.4;
                }
            }
        }
        let Some(side) = c.run() else { break };
        out = Map { w: g.w, h: g.h, v: side.iter().map(|s| *s as i32 as f32).collect() };
        is = out.v.clone();
    }
    out
}

/// Joined-up parts of a mask, the largest first, as lists of pixels.
pub fn parts(m: &Map) -> Vec<Vec<usize>> {
    let mut seen: Vec<bool> = m.v.iter().map(|v| *v <= 0.5).collect();
    let mut all = vec![];
    for s in 0..m.v.len() {
        if std::mem::replace(&mut seen[s], true) {
            continue;
        }
        let (mut q, mut part) = (vec![s], vec![]);
        while let Some(i) = q.pop() {
            part.push(i);
            let (x, y) = (i % m.w, i / m.w);
            for (ok, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < m.w, i + 1), (y > 0, i.wrapping_sub(m.w)), (y + 1 < m.h, i + m.w)] {
                if ok && !std::mem::replace(&mut seen[j], true) {
                    q.push(j);
                }
            }
        }
        all.push(part);
    }
    all.sort_by_key(|p| Reverse(p.len()));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `PICS=a.jpg;b.jpg` -> one sheet: picture, what stands out, what was cut.
    #[test]
    #[ignore = "writes pictures"]
    fn look() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let all: Vec<String> = std::env::var("PICS").unwrap().split(';').map(String::from).collect();
        let (w, h) = (320usize, 180usize);
        let rows: Vec<Vec<u8>> = std::thread::scope(|s| {
            let jobs: Vec<_> = all.iter().map(|p| s.spawn(move || {
                let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
                let i = crate::pair::load(std::path::Path::new(p), (1920, 1080), (0.5, 0.5)).unwrap();
                let t = std::time::Instant::now();
                let g = Grid::new(&i, w);
                let s = standing_out(&g);
                let t1 = t.elapsed().as_millis();
                let c = cut_out(&g, &s);
                println!("{p}: {t1} + {} ms", t.elapsed().as_millis() - t1);
                let small = planes(&i, w, h);
                let mut row = vec![0u8; w * 3 * h * 4];
                for y in 0..h {
                    for x in 0..w {
                        let n = y * w + x;
                        let rgb = [small[2].v[n], small[1].v[n], small[0].v[n]];
                        for (k, v) in [rgb, [s.v[n]; 3], rgb.map(|v| if c.v[n] > 0.5 { v } else { 0.6 })].iter().enumerate() {
                            let at = (y * w * 3 + k * w + x) * 4;
                            (0..3).for_each(|q| row[at + q] = (v[q] * 255.0) as u8);
                            row[at + 3] = 255;
                        }
                    }
                }
                row
            })).collect();
            jobs.into_iter().map(|j| j.join().unwrap()).collect()
        });
        // Two pictures side by side.
        let mut sheet = vec![0u8; w * 6 * h * rows.len().div_ceil(2) * 4];
        for (n, r) in rows.iter().enumerate() {
            for y in 0..h {
                let to = ((n / 2 * h + y) * w * 6 + n % 2 * w * 3) * 4;
                sheet[to..to + w * 12].copy_from_slice(&r[y * w * 12..][..w * 12]);
            }
        }
        crate::palette::save_png(std::path::Path::new("out/travel/things.png"), (w * 6) as u32, (h * rows.len().div_ceil(2)) as u32, &sheet).unwrap();
    }
}
