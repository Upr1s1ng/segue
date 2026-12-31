//! Finding round things in a picture: planets, moons, balls, plates. A ball that is half in the dark, half hidden behind
//! something or half off the screen still counts, because an arc of its rim is enough to know all of it.
use crate::pair::{hash, Img, Map};

/// In pixels of the grid it was found on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Disc {
    pub x: f32,
    pub y: f32,
    pub r: f32,
}

impl Disc {
    pub fn depth(&self, x: f32, y: f32) -> f32 {
        self.r - (x - self.x).hypot(y - self.y)
    }

    fn times(&self, k: f32) -> Self {
        Self { x: self.x * k, y: self.y * k, r: self.r * k }
    }
}

/// Brightness difference that counts as a rim.
const RIM: f32 = 0.05;
/// Both sides darker than this and alike: the night side of a planet.
const NIGHT: f32 = 0.09;

struct Rim {
    /// Pixels of rim that can be seen, and the share of what should be seen.
    long: f32,
    share: f32,
    degrees: f32,
}

/// How well a circle fits what is there. `front`: discs already found, which may hide a part of it.
fn judge(l: &Map, d: &Disc, front: &[Disc]) -> Option<Rim> {
    let around = std::f32::consts::TAU * d.r;
    let n = around.clamp(48.0, 720.0) as usize;
    let (mut on, mut off, mut night) = (0, 0, 0);
    let mut signs = 0i32;
    for i in 0..n {
        let (s, c) = (i as f32 / n as f32 * std::f32::consts::TAU).sin_cos();
        let at = |r: f32| (d.x + c * r, d.y + s * r);
        let (ox, oy) = at(d.r + 3.0);
        let (x, y) = at(d.r);
        let seen = |x: f32, y: f32| x >= 1.0 && y >= 1.0 && x < l.w as f32 - 2.0 && y < l.h as f32 - 2.0;
        if !seen(ox, oy) || !seen(x, y) {
            continue;
        }
        if front.iter().any(|f| f.depth(x, y) > -3.0) {
            continue;
        }
        let get = |r: f32| { let p = at(r); l.smooth(p.0, p.1) };
        // The step must be right here, not somewhere near.
        let (i2, i1, o1, o2) = (get(d.r - 2.5), get(d.r - 1.2), get(d.r + 1.2), get(d.r + 2.5));
        let step = i1 - o1;
        let (inn, out) = ((i1 + i2) / 2.0, (o1 + o2) / 2.0);
        if step.abs() > RIM && step.abs() > 0.45 * (i2 - o2).abs() && (inn - out).abs() > RIM {
            on += 1;
            signs += step.signum() as i32;
        } else if inn < NIGHT && out < NIGHT {
            night += 1;
        } else {
            off += 1;
        }
    }
    // Brighter inside all along, or darker all along.
    let steady = (signs.unsigned_abs() as f32) > 0.9 * on as f32;
    let all = on + off + night;
    if on < 12 || !steady || all == 0 {
        return None;
    }
    let share = on as f32 / (on + off) as f32;
    Some(Rim { long: on as f32 * around / n as f32, share, degrees: 360.0 * on as f32 / n as f32 })
}

/// The circle through some points, by least squares: a quick guess, then the true distance.
fn fit(p: &[(f32, f32)]) -> Option<Disc> {
    let n = p.len() as f64;
    let (mx, my) = p.iter().fold((0.0, 0.0), |(x, y), q| (x + q.0 as f64 / n, y + q.1 as f64 / n));
    let (mut a, mut b) = ([[0.0f64; 3]; 3], [0.0f64; 3]);
    for q in p {
        let (x, y) = (q.0 as f64 - mx, q.1 as f64 - my);
        let (row, z) = ([x, y, 1.0], x * x + y * y);
        for i in 0..3 {
            (0..3).for_each(|j| a[i][j] += row[i] * row[j]);
            b[i] += row[i] * z;
        }
    }
    let s = solve(a, b)?;
    let (mut x, mut y) = (s[0] / 2.0, s[1] / 2.0);
    let mut r = (s[2] + x * x + y * y).max(0.0).sqrt();
    for _ in 0..6 {
        let (mut a, mut b) = ([[0.0f64; 3]; 3], [0.0f64; 3]);
        for q in p {
            let (dx, dy) = (q.0 as f64 - mx - x, q.1 as f64 - my - y);
            let d = dx.hypot(dy).max(1e-9);
            let row = [-dx / d, -dy / d, -1.0];
            for i in 0..3 {
                (0..3).for_each(|j| a[i][j] += row[i] * row[j]);
                b[i] -= row[i] * (d - r);
            }
        }
        let s = solve(a, b)?;
        (x, y, r) = (x + s[0], y + s[1], r + s[2]);
    }
    let d = Disc { x: (x + mx) as f32, y: (y + my) as f32, r: r as f32 };
    (d.x.is_finite() && d.y.is_finite() && d.r.is_finite() && d.r > 0.0).then_some(d)
}

pub fn solve<const N: usize>(mut a: [[f64; N]; N], mut b: [f64; N]) -> Option<[f64; N]> {
    for i in 0..N {
        let top = (i..N).max_by(|j, k| a[*j][i].abs().total_cmp(&a[*k][i].abs()))?;
        a.swap(i, top);
        b.swap(i, top);
        if a[i][i].abs() < 1e-12 {
            return None;
        }
        for j in 0..N {
            if j != i {
                let k = a[j][i] / a[i][i];
                (i..N).for_each(|c| a[j][c] -= k * a[i][c]);
                b[j] -= k * b[i];
            }
        }
    }
    Some(std::array::from_fn(|i| b[i] / a[i][i]))
}

/// Brightest channel, so a blue planet stands out from black as well as a white one.
pub fn bright(i: &Img, w: usize, h: usize) -> Map {
    let p = crate::pair::planes(i, w, h);
    p[0].with(&p[1], f32::max).with(&p[2], f32::max)
}

/// Round things, the most obvious first, on a grid of the size of `l`.
pub fn find(l: &Map, most: usize) -> Vec<Disc> {
    let l = &l.mean(1);
    let (w, h) = (l.w, l.h);
    let slope = |x: i32, y: i32| (l.at(x + 1, y) - l.at(x - 1, y), l.at(x, y + 1) - l.at(x, y - 1));
    let size = Map::new(w, h, |x, y| { let (a, b) = slope(x as i32, y as i32); a.hypot(b) });
    // Only the crest of each outline.
    let crest = |x: i32, y: i32| {
        let s = size.at(x, y);
        let (gx, gy) = slope(x, y);
        let (dx, dy) = (gx / s.max(1e-6), gy / s.max(1e-6));
        s > RIM && s >= size.smooth(x as f32 + dx, y as f32 + dy) && s >= size.smooth(x as f32 - dx, y as f32 - dy)
    };
    let on = Map::new(w, h, |x, y| crest(x as i32, y as i32) as u8 as f32);
    // Where between the pixels the crest really is.
    let fine = |x: i32, y: i32| {
        let (gx, gy) = slope(x, y);
        let s = size.at(x, y).max(1e-6);
        let (dx, dy) = (gx / s, gy / s);
        let (a, b) = (size.smooth(x as f32 - dx, y as f32 - dy), size.smooth(x as f32 + dx, y as f32 + dy));
        let k = ((a - b) / (2.0 * (a + b - 2.0 * s)).min(-1e-6)).clamp(-0.5, 0.5);
        (x as f32 + dx * k, y as f32 + dy * k)
    };
    // Follow an outline from a point, straight on or bending gently.
    let walk = |x: i32, y: i32, side: f32, steps: usize| {
        let (mut x, mut y, mut out) = (x, y, vec![]);
        let (gx, gy) = slope(x, y);
        let s = gx.hypot(gy).max(1e-6);
        let mut dir = (-gy / s * side, gx / s * side);
        for _ in 0..steps {
            let mut best = (0.0, 0, 0);
            for (dx, dy) in [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)] {
                let long = ((dx * dx + dy * dy) as f32).sqrt();
                let ahead = (dx as f32 * dir.0 + dy as f32 * dir.1) / long;
                let (nx, ny) = (x + dx, y + dy);
                if ahead < 0.5 || nx < 1 || ny < 1 || nx >= w as i32 - 1 || ny >= h as i32 - 1 || on.at(nx, ny) == 0.0 {
                    continue;
                }
                let v = size.at(nx, ny) * ahead * ahead;
                if v > best.0 {
                    best = (v, nx, ny);
                }
            }
            if best.0 == 0.0 {
                break;
            }
            (x, y) = (best.1, best.2);
            out.push((x, y));
            let (gx, gy) = slope(x, y);
            let s = gx.hypot(gy).max(1e-6);
            let now = (-gy / s * side, gx / s * side);
            dir = (0.5 * dir.0 + 0.5 * now.0, 0.5 * dir.1 + 0.5 * now.1);
        }
        out
    };
    let mut maybe: Vec<Disc> = vec![];
    for y in 2..h as i32 - 2 {
        for x in 2..w as i32 - 2 {
            // Every fourth crest pixel is a start.
            if on.at(x, y) == 0.0 || hash((y * w as i32 + x) as u32) > 0.25 {
                continue;
            }
            let (left, right) = (walk(x, y, -1.0, 160), walk(x, y, 1.0, 160));
            for reach in [12, 30, 70, 160] {
                let p: Vec<(f32, f32)> = left.iter().take(reach).chain(right.iter().take(reach)).chain([&(x, y)]).map(|p| fine(p.0, p.1)).collect();
                if p.len() > reach + reach / 3 {
                    maybe.extend(fit(&p).filter(|d| d.r > 0.012 * w as f32 && d.r < 4.0 * w as f32));
                }
            }
        }
    }
    let mut found: Vec<Disc> = vec![];
    while found.len() < most {
        let worth = |d: &Disc| {
            // Marks on a disc are not things of their own.
            if found.iter().any(|f| f.depth(d.x, d.y) > -0.5 * d.r && f.depth(d.x, d.y) > d.r * 0.3) || found.iter().any(|f| (f.x - d.x).hypot(f.y - d.y) < 0.2 * f.r && (f.r / d.r).ln().abs() < 0.7) {
                return 0.0;
            }
            judge(l, d, &found).filter(|r| r.share > 0.8 && r.degrees > 25.0 && r.long > 22.0).map_or(0.0, |r| r.long.min(400.0) * r.share.powi(3) * (r.degrees / 90.0).min(1.0))
        };
        let Some((v, best)) = maybe.iter().map(|d| (worth(d), *d)).max_by(|a, b| a.0.total_cmp(&b.0)) else { break };
        if v <= 0.0 {
            break;
        }
        found.push(best);
    }
    found
}

/// The same disc to a fraction of a pixel, measured on the whole picture.
pub fn refine(i: &Img, grid: usize, d: &Disc, front: &[Disc]) -> Disc {
    let k = i.w as f32 / grid as f32;
    let at = |x: f32, y: f32| {
        let (x, y) = (x.clamp(0.0, i.w as f32 - 1.0) as usize, y.clamp(0.0, i.h as f32 - 1.0) as usize);
        let p = &i.px[(y * i.w as usize + x) * 4..][..3];
        p[0].max(p[1]).max(p[2]) as f32 / 255.0
    };
    let front: Vec<Disc> = front.iter().map(|f| f.times(k)).collect();
    let mut d = d.times(k);
    for reach in [2.5 * k, 1.5 * k, 1.0 * k] {
        let reach = reach.max(2.0);
        let n = (d.r * std::f32::consts::TAU / 2.0).clamp(90.0, 4000.0) as usize;
        let mut p = vec![];
        for j in 0..n {
            let (s, c) = (j as f32 / n as f32 * std::f32::consts::TAU).sin_cos();
            let (x, y) = (d.x + c * d.r, d.y + s * d.r);
            if x < reach || y < reach || x > i.w as f32 - reach || y > i.h as f32 - reach || front.iter().any(|f| f.depth(x, y) > -2.0 * reach) {
                continue;
            }
            // Where the brightness is half-way between inside and outside.
            let mean = |a: f32, b: f32| { let m = 6; (0..m).map(|q| { let r = d.r + a + (b - a) * q as f32 / (m - 1) as f32; at(d.x + c * r + 0.5, d.y + s * r + 0.5) }).sum::<f32>() / m as f32 };
            let (inn, out) = (mean(-reach, -0.5 * reach), mean(0.5 * reach, reach));
            if (inn - out).abs() < RIM {
                continue;
            }
            let half = (inn + out) / 2.0;
            let mut last = None;
            let mut r = -reach;
            while r <= reach {
                let v = at(d.x + c * (d.r + r) + 0.5, d.y + s * (d.r + r) + 0.5);
                if (v - half) * (inn - out) > 0.0 {
                    last = Some(r);
                }
                r += 0.5;
            }
            if let Some(r) = last {
                p.push((d.x + c * (d.r + r + 0.25), d.y + s * (d.r + r + 0.25)));
            }
        }
        for _ in 0..3 {
            if p.len() < 20 {
                return d;
            }
            let Some(f) = fit(&p) else { return d };
            let off = |q: &(f32, f32)| f.depth(q.0, q.1).abs();
            let mut all: Vec<f32> = p.iter().map(off).collect();
            all.sort_by(f32::total_cmp);
            let most = (all[all.len() / 2] * 3.0).max(0.4);
            p.retain(|q| off(q) <= most);
            d = f;
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "looks at the user's example"]
    fn example() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        for n in ["lock.jpg", "desktop.jpg"] {
            let i = crate::pair::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("design/moon-earth").join(n), (2000, 1125), (0.5, 0.5)).unwrap();
            let t = std::time::Instant::now();
            let l = bright(&i, 480, 270);
            let all = find(&l, 4);
            println!("{n}: {} ms", t.elapsed().as_millis());
            for (k, d) in all.iter().enumerate() {
                let r = judge(&l.mean(1), d, &all[..k]).unwrap();
                println!("  {:?} rim {:.0} px {:.0} deg share {:.2} -> {:?}", d.times(2000.0 / 480.0), r.long, r.degrees, r.share, refine(&i, 480, d, &all[..k]));
            }
        }
    }
}
