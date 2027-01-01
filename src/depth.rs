//! Depth: how near every part of a picture is. Guessed from what was found in it, or worked out by a small model if the
//! user has it. Then a second picture, with what lies behind the near parts, so that both can move apart. No GPU here.
use crate::pair::{light, planes, Img, Map};
use crate::travel::Side;

/// Width of the grid that depth is thought about on.
const WIDE: usize = 480;

/// Which part of the picture is sky, or any other calm ground that hangs in from the top, 0 or 1.
fn sky(p: &[Map; 3], on: &Map) -> Map {
    let (w, h) = (p[0].w, p[0].h);
    let soft = [0, 1, 2].map(|c| p[c].mean(1));
    let step = |a: usize, b: usize| (0..3).map(|c| (soft[c].v[a] - soft[c].v[b]).abs()).fold(0.0, f32::max);
    let mut seen = vec![false; w * h];
    let mut next: Vec<usize> = (0..w).filter(|x| on.v[*x] < 0.5).collect();
    next.iter().for_each(|n| seen[*n] = true);
    while let Some(n) = next.pop() {
        let (x, y) = (n % w, n / w);
        for m in [(x > 0).then(|| n - 1), (x + 1 < w).then(|| n + 1), (y > 0).then(|| n - w), (y + 1 < h).then(|| n + w)].into_iter().flatten() {
            if !seen[m] && on.v[m] < 0.5 && step(n, m) < 0.022 {
                seen[m] = true;
                next.push(m);
            }
        }
    }
    Map { w, h, v: seen.iter().map(|s| *s as i32 as f32).collect() }
}

/// Without a model: sky is far, the ground comes nearer towards the lower edge, what is rich in detail is nearer than
/// what is not, and a thing is as near as the ground it stands on, or nearer than what is around it. 0 = far, 1 = near.
pub fn guess(i: &Img, s: &Side) -> Map {
    let w = WIDE.min(i.w as usize);
    let h = (w * i.h as usize / i.w as usize).max(8);
    let p = planes(i, w, h);
    let l = light(&p);
    let cover = |k: usize| Map::new(w, h, |x, y| {
        let at = ((y * 2 + 1) * s.h as usize / (2 * h)) * s.w as usize + (x * 2 + 1) * s.w as usize / (2 * w);
        s.cut[at][k] as f32 / 255.0
    });
    let cuts: Vec<Map> = (0..s.things.len()).map(cover).collect();
    let on = cuts.iter().fold(Map::new(w, h, |_, _| 0.0), |a, c| a.with(c, |a, c| a + c));
    let sky = sky(&p, &on);
    // Only what fills a good part of the upper edge is sky. Where there is none we look down on something.
    let free = (0..w).filter(|x| on.v[*x] < 0.5).count().max(1);
    let deep = |x: usize| (0..h).find(|y| sky.v[y * w + x] < 0.5).unwrap_or(h);
    let is_sky = (0..w).filter(|x| deep(*x) > h / 10).count() * 10 > free * 6;
    let mut ends: Vec<usize> = (0..w).map(deep).collect();
    ends.sort();
    let horizon = if is_sky { (ends[w / 2] as f32 / h as f32).min(0.8) } else { -0.5 };
    let ramp = |y: f32| ((y - horizon) / (1.0 - horizon)).clamp(0.0, 1.0);
    let edge = Map::new(w, h, |x, y| {
        let (x, y) = (x as i32, y as i32);
        (l.at(x + 1, y) - l.at(x - 1, y)).hypot(l.at(x, y + 1) - l.at(x, y - 1))
    });
    let rich = edge.blur(w / 24).each(|v| v.sqrt()).stretch();
    let ground = Map::new(w, h, |x, y| {
        let n = y * w + x;
        let v = 0.12 + 0.50 * ramp(y as f32 / h as f32) + 0.22 * rich.v[n];
        if is_sky && sky.v[n] > 0.5 { 0.0 } else { v }
    });
    let mut out = ground.within(&l, w / 30, 0.0015);
    // The furthest first, so the nearest ends up on top.
    for (k, c) in cuts.iter().enumerate().rev() {
        let t = &s.things[k];
        let all: f32 = c.v.iter().sum();
        if all < 1.0 {
            continue;
        }
        let foot = (0..h).rev().find(|y| c.v[y * w..(y + 1) * w].iter().sum::<f32>() > 2.0).unwrap_or(h - 1) as f32 / h as f32;
        let around = c.mean(w / 20).with(c, |a, c| a * (1.0 - c));
        let back = around.with(&out, |a, o| a * o).v.iter().sum::<f32>() / around.v.iter().sum::<f32>().max(1e-3);
        let near = if t.round > 0.0 { 0.45 + 0.55 * (t.r / 0.6).min(1.0) } else { (0.20 + 0.62 * ramp(foot)).max(back + 0.25) };
        out = out.with(c, |o, c| o + (near.min(1.0) - o) * c);
    }
    out
}

/// Bigger than this, between near and far, is an edge that something lies behind.
const JUMP: f32 = 0.10;
/// How far near and far may ever move against each other, in heights of the picture, with everything at its strongest.
pub const MOST: f32 = 0.026;
/// As far behind an edge it is known what lies there. Things may have moved by themselves as well.
const BEHIND: f32 = MOST + 0.014;
/// What stays where it is when near and far move against each other.
pub const PIVOT: f32 = 0.45;

/// A picture that can be seen from another place. Both parts are half as big as it is.
#[derive(Clone, Default, PartialEq)]
pub struct Deep {
    pub w: u32,
    pub h: u32,
    /// 0 = far, 255 = near. Edges are sharp, and lie just outside what is near.
    pub near: Vec<u8>,
    /// The picture with what lies behind near things filled in around their edges. Alpha = how near that is.
    pub fill: Vec<[u8; 4]>,
    /// How much of `MOST` this picture can take, 0..1.
    pub room: f32,
}

/// The lowest or highest within `r` spots each way.
pub fn end(m: &Map, r: usize, pick: fn(f32, f32) -> f32) -> Map {
    let line = |v: &[f32], n: usize, step: usize, out: &mut [f32]| {
        // Blocks as long as the window: one pass from each side, and every window is made of two pieces.
        let k = 2 * r + 1;
        let get = |i: i64| v[i.clamp(0, n as i64 - 1) as usize * step];
        let long = n + 2 * r;
        let (mut left, mut right) = (vec![0.0f32; long], vec![0.0f32; long]);
        for i in 0..long {
            let x = get(i as i64 - r as i64);
            left[i] = if i % k == 0 { x } else { pick(left[i - 1], x) };
        }
        for i in (0..long).rev() {
            let x = get(i as i64 - r as i64);
            right[i] = if i % k == k - 1 || i == long - 1 { x } else { pick(right[i + 1], x) };
        }
        (0..n).for_each(|i| out[i * step] = pick(right[i], left[i + 2 * r]));
    };
    let mut a = m.clone();
    (0..m.h).for_each(|y| line(&m.v[y * m.w..], m.w, 1, &mut a.v[y * m.w..]));
    let mut b = a.clone();
    (0..m.w).for_each(|x| line(&a.v[x..], m.h, m.w, &mut b.v[x..]));
    b
}

/// Every spot close to an edge goes to the side whose colours it has. What was thought about on a coarse grid follows
/// the outlines of the picture then.
fn sharp(d: &Map, p: &[Map; 3]) -> Map {
    let (w, h) = (d.w, d.h);
    let r = (w / 190).max(2);
    let (hi, lo) = (end(d, r, f32::max), end(d, r, f32::min));
    let edge = hi.with(&lo, |a, b| a - b);
    // 1 = certainly near, 0 = certainly far, by how the two ends lie here.
    let share = Map::new(w, h, |x, y| { let n = y * w + x; if edge.v[n] > JUMP { (d.v[n] - lo.v[n]) / edge.v[n] } else { 0.5 } });
    let side = |f: &dyn Fn(usize) -> bool| -> ([Map; 3], Map) {
        let m = Map::new(w, h, |x, y| f(y * w + x) as i32 as f32);
        let n = m.mean(r + 1);
        ([0, 1, 2].map(|c| p[c].with(&m, |v, m| v * m).mean(r + 1)), n)
    };
    let (near, nn) = side(&|n| edge.v[n] > JUMP && share.v[n] > 0.85);
    let (far, nf) = side(&|n| edge.v[n] > JUMP && share.v[n] < 0.15);
    let pick = Map::new(w, h, |x, y| {
        let n = y * w + x;
        if edge.v[n] <= JUMP {
            return 0.5;
        }
        let off = |m: &[Map; 3], k: f32| (0..3).map(|c| (p[c].v[n] - m[c].v[n] / k.max(1e-4)).powi(2)).sum::<f32>().sqrt();
        let colour = if nn.v[n] > 0.02 && nf.v[n] > 0.02 {
            let (a, b) = (off(&near, nn.v[n]), off(&far, nf.v[n]));
            // Only as far as the colours tell the two apart.
            0.5 * (b - a) / (a + b + 0.05)
        } else { 0.0 };
        // And only where it is in doubt: a spot of the same colour a little further off belongs to something else.
        let doubt = (0.2 + 4.0 * share.v[n] * (1.0 - share.v[n])).min(1.0);
        (share.v[n] - 0.42) + 1.1 * colour * doubt
    });
    // Single spots that disagree with all around them are noise.
    let calm = pick.each(|v| v.clamp(-0.5, 0.5)).mean(1);
    let crisp = Map::new(w, h, |x, y| {
        let n = y * w + x;
        if edge.v[n] <= JUMP { d.v[n] } else if calm.v[n] > 0.0 { hi.v[n] } else { lo.v[n] }
    });
    strip(&crisp)
}

/// Where a thing meets what is behind, a pixel shows both. It goes with the thing, and so does a narrow strip around
/// it, in which the edge is smoothed: there is nothing in it that could be seen to stretch.
fn strip(crisp: &Map) -> Map {
    let (w, h) = (crisp.w, crisp.h);
    let wide = end(crisp, 2, f32::max).with(crisp, |a, b| if a - b > JUMP { a } else { b });
    let range = end(&wide, 1, f32::max).with(&end(&wide, 1, f32::min), |a, b| a - b);
    let soft = wide.mean(1);
    Map::new(w, h, |x, y| { let n = y * w + x; if range.v[n] > JUMP { soft.v[n] } else { wide.v[n] } })
}

/// What is known about a picture that came in layers.
pub struct Given {
    /// How near everything is, 0..255, and how near what lies behind that is.
    pub near: Img,
    /// The picture without the layer in front.
    pub behind: Img,
}

impl Given {
    /// How near everything is, on the grid `Deep` has.
    pub fn map(&self) -> Map {
        let (w, h) = (self.near.w as usize, self.near.h as usize);
        let at = |x: usize, y: usize| self.near.px[(y.min(h - 1) * w + x.min(w - 1)) * 4] as f32 / 255.0;
        Map::new((w / 2).max(1), (h / 2).max(1), |x, y| [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|(i, j)| at(2 * x + i, 2 * y + j)).fold(0.0, f32::max))
    }
}

impl Deep {
    /// Nothing to guess: what lies behind each layer is known.
    pub fn given(i: &Img, g: &Given) -> Self {
        let own = g.map();
        let near = strip(&own);
        let (w, h) = (near.w, near.h);
        let byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
        let fill = (0..w * h).map(|n| {
            let (x, y) = (n % w, n / w);
            let mut sum = [0u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let at = ((2 * y + dy).min(i.h as usize - 1) * i.w as usize + (2 * x + dx).min(i.w as usize - 1)) * 4;
                let here = g.near.px[at] as f32 / 255.0;
                // Beside a thing the picture itself is what lies behind it.
                let (c, back) = if near.v[n] - here > JUMP { (&i.px[at..], g.near.px[at]) } else { (&g.behind.px[at..], g.near.px[at + 1]) };
                (0..3).for_each(|k| sum[k] += c[k] as u32);
                sum[3] += back as u32;
            }
            sum.map(|v| ((v + 2) / 4) as u8)
        }).collect();
        Self { w: w as u32, h: h as u32, near: near.v.iter().map(|v| byte(*v)).collect(), fill, room: 1.0 }
    }

    /// `m`: how near everything is, on any grid. `by_model`: it can be relied on.
    pub fn new(i: &Img, m: &Map, by_model: bool) -> Self {
        let (w, h) = ((i.w as usize / 2).max(1), (i.h as usize / 2).max(1));
        let p = planes(i, w, h);
        let (kx, ky) = (m.w as f32 / w as f32, m.h as f32 / h as f32);
        let big = Map::new(w, h, |x, y| m.smooth((x as f32 + 0.5) * kx - 0.5, (y as f32 + 0.5) * ky - 0.5).clamp(0.0, 1.0));
        let near = sharp(&big, &p);
        let reach = ((BEHIND * h as f32).ceil() as usize).max(2);
        let low = end(&near, reach, f32::min);
        let covers = near.with(&low, |a, b| (a - b > JUMP) as i32 as f32);
        // What is close to an edge has a little of the other side in it.
        let hole = end(&covers, 1, f32::max);
        let edges = covers.average();
        // From the far side of every edge inwards, step by step. Each spot remembers where it came from.
        const NONE: u32 = u32::MAX;
        let mut from = vec![NONE; w * h];
        let mut now: Vec<u32> = vec![];
        for n in (0..w * h).filter(|n| hole.v[*n] == 0.0) {
            from[n] = n as u32;
            let (x, y) = (n % w, n / w);
            if (x > 0 && hole.v[n - 1] > 0.0) || (x + 1 < w && hole.v[n + 1] > 0.0) || (y > 0 && hole.v[n - w] > 0.0) || (y + 1 < h && hole.v[n + w] > 0.0) {
                now.push(n as u32);
            }
        }
        for _ in 0..2 * reach + 4 {
            let mut next: Vec<u32> = vec![];
            for n in now {
                let (x, y, q) = (n as usize % w, n as usize / w, from[n as usize]);
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (u, v) = (x as i32 + dx, y as i32 + dy);
                        if u < 0 || v < 0 || u >= w as i32 || v >= h as i32 {
                            continue;
                        }
                        let k = v as usize * w + u as usize;
                        // Only what is far enough away lies behind. The nearest such place is the one to go by.
                        if hole.v[k] == 0.0 || near.v[q as usize] > low.v[k] + JUMP {
                            continue;
                        }
                        let off = |q: u32| (q as usize % w).abs_diff(u as usize).pow(2) + (q as usize / w).abs_diff(v as usize).pow(2);
                        if from[k] == NONE || off(q) < off(from[k]) {
                            from[k] = q;
                            next.push(k as u32);
                        }
                    }
                }
            }
            next.sort_unstable();
            next.dedup();
            now = next;
        }
        let px = |n: usize| [p[2].v[n], p[1].v[n], p[0].v[n]];
        // Seen in a mirror at the edge, what is beside a thing goes on behind it with all its grain.
        let raw: Vec<[f32; 4]> = (0..w * h).map(|n| {
            let q = from[n] as usize;
            if from[n] == NONE || q == n {
                let c = px(n);
                return [c[0], c[1], c[2], near.v[n]];
            }
            let (qx, qy) = ((q % w) as i32, (q / w) as i32);
            let (x, y) = (2 * qx - (n % w) as i32, 2 * qy - (n / w) as i32);
            let inside = x >= 0 && y >= 0 && x < w as i32 && y < h as i32;
            let m = if inside { y as usize * w + x as usize } else { q };
            let m = if hole.v[m] == 0.0 && near.v[m] <= near.v[q] + JUMP { m } else { q };
            let c = px(m);
            [c[0], c[1], c[2], near.v[q]]
        }).collect();
        // The further in, the softer: two neighbours may come from different places.
        let layer = |c: usize| Map { w, h, v: raw.iter().map(|v| v[c]).collect() };
        let soft = [0, 1, 2, 3].map(|c| layer(c).mean(1).mean(1));
        let fill = (0..w * h).map(|n| std::array::from_fn(|c| {
            let v = if from[n] as usize == n || from[n] == NONE { raw[n][c] } else { soft[c].v[n] };
            (v * 255.0).round().clamp(0.0, 255.0) as u8
        })).collect();
        // Much to fill in, or nothing but a guess: less movement.
        let room = (1.25 - 1.4 * edges).clamp(0.35, 1.0) * if by_model { 1.0 } else { 0.6 };
        Self { w: w as u32, h: h as u32, near: near.v.iter().map(|v| (v * 255.0).round() as u8).collect(), fill, room }
    }

    pub fn write(&self) -> Vec<u8> {
        let mut out: Vec<u8> = crate::travel::little(&[self.w as f32, self.h as f32, self.room]).collect();
        out.extend(&self.near);
        out.extend(self.fill.iter().flatten());
        out
    }

    /// None = it makes no sense.
    pub fn read(all: &[u8]) -> Option<Self> {
        let mut v = crate::travel::Numbers(all);
        let (w, h, room) = (v.count(10_000)?, v.count(10_000)?, v.next()?);
        if w * h == 0 || v.0.len() != w * h * 5 || !(0.0..=1.0).contains(&room) {
            return None;
        }
        let (near, fill) = v.0.split_at(w * h);
        Some(Self { w: w as u32, h: h as u32, near: near.to_vec(), fill: fill.as_chunks::<4>().0.to_vec(), room })
    }
}

/// The model, which the user may have fetched or not.
pub fn file() -> std::path::PathBuf {
    #[cfg(test)]
    if let Some(f) = std::env::var_os("DEPTH_MODEL") {
        return f.into();
    }
    crate::log::dir().join("depth.onnx")
}

pub const MODEL_SIZE: u64 = 27_258_801;
/// One fixed version of the file, so nobody can change it behind our back.
const FROM: &str = "https://huggingface.co/onnx-community/depth-anything-v2-small/resolve/4472b7362082ad9968fee890ca0f1e5aca36b93d/onnx/model_quantized.onnx";
const SUM: &str = "fcf51f1b230362b28690bb9d1809bf0431f29cad20534e3f589bd7285547f20d";

/// How far the download of the model is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// Percent.
    Loading(u32),
    Ready,
    Failed,
}

/// Get the model on a thread of its own. Every step goes to `say`, the last one too. It is used only if it is exactly the
/// file we know.
pub fn fetch(say: impl Fn(Step) + Send + 'static) {
    std::thread::spawn(move || {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        // Tests bring a server of their own on this PC.
        let from = std::env::var("SEGUE_DEPTH_URL").ok().filter(|u| cfg!(test) && u.starts_with("http://127.0.0.1:"));
        let r = bring(from.as_deref().unwrap_or(FROM), SUM, &file(), |n| say(Step::Loading(n)));
        if let Err(e) = &r {
            crate::log!("depth model: {e}");
        }
        say(if r.is_ok() { Step::Ready } else { Step::Failed });
    });
}

fn bring(from: &str, sum: &str, to: &std::path::Path, mut far: impl FnMut(u32)) -> windows::core::Result<()> {
    use windows::core::Error;
    use windows::Win32::Foundation::E_FAIL;
    let mut last = 0;
    let bytes = crate::update::get(from, &Default::default(), |n| {
        if n != std::mem::replace(&mut last, n) {
            far(n);
        }
    })?.ok_or_else(|| Error::new(E_FAIL, "the file is gone"))?;
    let is = crate::update::sum(&bytes)?;
    if is != sum {
        return Err(Error::new(E_FAIL, format!("checksum {is} instead of {sum}")));
    }
    let tmp = to.with_extension("tmp");
    std::fs::create_dir_all(crate::log::dir()).and_then(|_| std::fs::write(&tmp, bytes)).and_then(|_| std::fs::rename(&tmp, to))?;
    crate::log!("depth model: fetched");
    Ok(())
}

/// Whether the model is there. A file that is not all there does not count.
pub fn have() -> bool {
    std::fs::metadata(file()).is_ok_and(|m| m.len() == MODEL_SIZE)
}

/// How near everything is in both pictures, and whether the model said so.
pub fn of(all: [(&Img, &Side); 2]) -> ([Map; 2], bool) {
    if let Some(Ok(v)) = crate::model::nearness(&all.map(|a| a.0)).map(<[Map; 2]>::try_from) {
        return (v, true);
    }
    let both = std::thread::scope(|s| {
        let one = s.spawn(|| guess(all[0].0, all[0].1));
        let two = guess(all[1].0, all[1].1);
        [one.join().unwrap_or_else(|_| two.clone()), two]
    });
    (both, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only exactly the file we know is taken, and whatever else comes leaves nothing behind.
    #[test]
    fn a_download_counts_only_if_it_is_the_right_one() {
        use std::io::{Read, Write};
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let home = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut b = [0; 2048];
                let n = s.read(&mut b).unwrap_or(0);
                let ask = String::from_utf8_lossy(&b[..n]).into_owned();
                let (code, len, body) = match ask.split_whitespace().nth(1) {
                    Some("/right") => ("200 OK", 5, "depth"),
                    Some("/short") => ("200 OK", 9, "depth"),
                    _ => ("404 Not Found", 0, ""),
                };
                let _ = write!(s, "HTTP/1.1 {code}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}");
            }
        });
        let _ = std::fs::create_dir_all(crate::log::dir());
        let to = crate::log::dir().join("depth-test.onnx");
        let sum = crate::update::sum(b"depth").unwrap();
        for (page, sum) in [("right", "00".repeat(32)), ("short", sum.clone()), ("none", sum.clone())] {
            assert!(bring(&format!("{home}/{page}"), &sum, &to, |_| ()).is_err(), "{page}");
            assert!(!to.exists() && !to.with_extension("tmp").exists(), "{page}");
        }
        assert!(bring("http://127.0.0.1:9/", &sum, &to, |_| ()).is_err(), "no net");
        let mut far = vec![];
        bring(&format!("{home}/right"), &sum, &to, |n| far.push(n)).unwrap();
        assert_eq!((std::fs::read(&to).unwrap().as_slice(), far.last()), (&b"depth"[..], Some(&100)));
        let _ = std::fs::remove_file(to);
    }

    /// The real file from the real place.
    #[test]
    #[ignore = "goes online, 27 MB"]
    fn online() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let to = crate::log::dir().join("depth-online.onnx");
        bring(FROM, SUM, &to, |_| ()).unwrap();
        assert_eq!(std::fs::metadata(&to).unwrap().len(), MODEL_SIZE);
        let _ = std::fs::remove_file(to);
    }
    use crate::travel;

    /// What we guess for `PICS=a;b;..`, as grey pictures in `OUT`.
    #[test]
    #[ignore]
    fn depth_guesses() {
        let (pics, out) = (std::env::var("PICS").unwrap(), std::env::var("OUT").unwrap());
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        for f in pics.split(';') {
            let path = std::path::Path::new(f);
            let i = crate::pair::load(path, (1920, 1080), (0.5, 0.5)).unwrap();
            let s = travel::side_of(&i);
            let t = std::time::Instant::now();
            let m = guess(&i, &s);
            println!("{f}: {} ms, {} things, sure {:.2?}", t.elapsed().as_millis(), s.things.len(), s.sure);
            let px: Vec<u8> = m.v.iter().flat_map(|v| { let v = (v.clamp(0.0, 1.0) * 255.0).round() as u8; [v, v, v, 255] }).collect();
            crate::palette::save_png(&std::path::Path::new(&out).join(format!("{}-guess.png", path.file_stem().unwrap().to_str().unwrap())), m.w as u32, m.h as u32, &px).unwrap();
        }
    }
}
