//! Alive: what lets the desktop picture react by itself. Its things, cut out softly, and what lies behind them, worked
//! out once for picture B, whatever A shows. Then, for every frame, where each thing is. No GPU here.
use crate::depth::Deep;
use crate::engine::Look;
use crate::pair::{Img, Map};
use crate::travel::{little, Numbers, Side, Thing, THINGS};

/// A thing cut out worse than this stays part of the background.
const CLEAN: f32 = 0.6;

#[derive(Clone, Default)]
pub struct Alive {
    pub things: Vec<Thing>,
    /// How far each may move, 0..1. One that is cut out less cleanly moves less, so its edge stays unseen.
    pub loose: Vec<f32>,
    /// How much of each thing covers a pixel, one channel per thing. Half as big as the picture, like `back`.
    pub cut: Vec<[u8; 4]>,
    /// The picture without its things.
    pub back: Option<Img>,
    /// How near each thing is, 0..1.
    pub close: Vec<f32>,
    /// How near everything is, and what lies behind.
    pub deep: Option<Deep>,
    /// The colour its own light has, brightest channel 1.
    pub light: [f32; 3],
    /// How bright it is on average, 0..1, as light.
    pub mean: f32,
}

/// What the shader gets for one frame. Lengths are in heights of the picture.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    /// Screen to picture for each thing: middle on the screen, how much smaller than its size now, radius (0 = none).
    pub at: [[f32; 4]; THINGS],
    /// How far each one has moved: x, y. Then whether it is a disc, and how much its edge glows.
    pub way: [[f32; 4]; THINGS],
    /// The background: shift x and y, size, how far bright places swell.
    pub back: [f32; 4],
    /// Colour of the light, and how much room there is for more of it.
    pub light: [f32; 4],
    /// Width of the picture, its height in pixels, how many things there are, how bright it is.
    pub size: [f32; 4],
}

impl Alive {
    /// `side`: B taken apart, before anything was put back. `behind` fills in what the things cover.
    pub fn new(i: &Img, side: &Side, deep: Deep, behind: impl Fn(&[[u8; 4]], &[Thing]) -> Img) -> Self {
        let keep: Vec<usize> = (0..side.things.len()).filter(|n| {
            let t = &side.things[*n];
            let seen = side.cut.iter().step_by(7).filter(|c| c[*n] > 127).count() * 7;
            // One that fills the picture is the picture, and a tiny one may well be none.
            side.sure[*n] >= CLEAN && t.r > 0.05 && (t.round == 0.0 || stands_out(i, t)) && seen * 10 < side.cut.len() * 8
        }).collect();
        let (light, mean) = light_of(i);
        if keep.is_empty() {
            return Self { light, mean, deep: Some(deep), ..Self::default() };
        }
        let cut: Vec<[u8; 4]> = side.cut.iter().map(|c| std::array::from_fn(|k| keep.get(k).map_or(0, |n| c[*n]))).collect();
        let things: Vec<Thing> = keep.iter().map(|n| side.things[*n]).collect();
        let loose = keep.iter().map(|n| ((side.sure[*n] - 0.5) * 2.0).clamp(0.3, 1.0)).collect();
        let back = behind(&cut, &things);
        let (w, h, bw, bh) = (i.w as usize, i.h as usize, back.w as usize, back.h as usize);
        let half: Vec<[u8; 4]> = (0..bw * bh).map(|n| {
            let (x, y) = (n % bw * 2, n / bw * 2);
            std::array::from_fn(|c| {
                let get = |dx: usize, dy: usize| cut[(y + dy).min(h - 1) * w + (x + dx).min(w - 1)][c] as u32;
                ((get(0, 0) + get(1, 0) + get(0, 1) + get(1, 1) + 2) / 4) as u8
            })
        }).collect();
        Self { close: close(&half, things.len(), Some(&deep)), things, loose, cut: half, back: Some(back), deep: Some(deep), light, mean }
    }

    pub fn write(&self) -> Vec<u8> {
        let (w, h) = self.back.as_ref().map_or((0, 0), |b| (b.w, b.h));
        let deep = self.deep.as_ref().map(Deep::write).unwrap_or_default();
        let mut n = vec![w as f32, h as f32, self.mean, self.things.len() as f32, (!deep.is_empty()) as i32 as f32];
        n.extend(self.light);
        n.extend(self.things.iter().zip(&self.loose).flat_map(|(t, l)| [t.x, t.y, t.r, t.round, *l]));
        let mut out: Vec<u8> = little(&n).collect();
        out.extend(self.cut.iter().flatten());
        out.extend(self.back.iter().flat_map(|b| &b.px));
        out.extend(deep);
        out
    }

    /// None = it makes no sense.
    pub fn read(all: &[u8]) -> Option<Self> {
        let mut v = Numbers(all);
        let (w, h, mean, n, more) = (v.count(10_000)?, v.count(10_000)?, v.next()?, v.count(THINGS)?, v.next()?);
        let light = v.all()?;
        let (things, loose): (Vec<Thing>, Vec<f32>) = (0..n).map(|_| v.all().map(|[x, y, r, round, l]| (Thing { x, y, r, round }, l))).collect::<Option<Vec<_>>>()?.into_iter().unzip();
        if v.0.len() < w * h * 8 || (w * h == 0) != things.is_empty() || things.iter().any(|t| t.r <= 0.0) {
            return None;
        }
        let (own, rest) = v.0.split_at(w * h * 8);
        let deep = if more > 0.0 { Some(Deep::read(rest)?) } else if rest.is_empty() { None } else { return None };
        let (cut, px) = own.split_at(w * h * 4);
        let cut = cut.as_chunks::<4>().0.to_vec();
        let back = (w * h > 0).then(|| Img { w: w as u32, h: h as u32, px: px.to_vec() });
        Some(Self { close: close(&cut, n, deep.as_ref()), things, loose, cut, back, deep, light, mean })
    }

    /// Where everything is now. All of it grows out of `Look`, so with nothing going on nothing has moved.
    pub fn frame(&self, l: &Look, (w, h): (u32, u32)) -> Frame {
        let wide = w as f32 / h as f32;
        let mut f = Frame {
            light: [self.light[0], self.light[1], self.light[2], (1.15 - self.mean).clamp(0.45, 1.0)],
            size: [wide, h as f32, self.things.len() as f32, self.mean],
            ..Default::default()
        };
        // The middle everything moves away from: that of the things, by their size. One alone moves from the picture's middle.
        let all: f32 = self.things.iter().map(|t| t.r).sum();
        let sum = self.things.iter().fold([0.0, 0.0], |s, t| [s[0] + t.x * t.r, s[1] + t.y * t.r]);
        let mid = if self.things.len() > 1 { [sum[0] / all, sum[1] / all] } else { [wide / 2.0, 0.5] };
        let t = l.clock;
        // In and out push the other way round: with power coming in things rise and swell, without it they sink back.
        let (plug, lift) = (l.wave.1, l.wake);
        for (k, p) in self.things.iter().enumerate() {
            let (dx, dy) = (p.x - mid[0], p.y - mid[1]);
            let d = dx.hypot(dy).max(1e-3);
            let out = [dx / d, dy / d].map(|v| v * (d / 0.15).min(1.0));
            // Big things are heavy.
            let quick = (0.16 / p.r).clamp(0.30, 1.0) * self.loose[k];
            // What is near moves more than what is far. The shader does the same with the background.
            let near = 0.6 + 0.8 * self.close.get(k).copied().unwrap_or(0.5);
            let side = if k % 2 == 0 { 1.0 } else { -1.0 };
            let ph = k as f32 * 2.1;
            let apart = (l.stir * 0.005 + lift * 0.012) * self.loose[k] + l.beat * 0.011 * quick;
            let sway = l.stir * (0.0035 + 0.0055 * l.mid) * quick.max(0.5 * self.loose[k]);
            let way = [
                out[0] * apart + side * sway * (t * 1.10 + ph).sin() + l.glide * 0.014 * (0.6 * self.loose[k] + 0.4 * quick),
                out[1] * apart + side * sway * 0.7 * (t * 0.83 + ph).cos() - plug * 0.007 * quick,
            ].map(|v| v * near);
            let grow = 1.0 + (l.beat * 0.030 * quick + l.stir * 0.006 * (1.0 + (t * 0.9 + ph).sin()) * self.loose[k] + plug * 0.014 * quick - lift * 0.030 * quick) * near;
            f.at[k] = [p.x + way[0], p.y + way[1], 1.0 / grow, p.r * grow];
            f.way[k] = [way[0], way[1], p.round, l.glow];
        }
        let drift = l.stir * (0.004 + 0.003 * l.mid);
        // Larger by as much as it may move where it is near, so no edge ever comes into view.
        let most = (l.stir * 0.011 + l.glide.abs() * 0.014) * 1.4 + lift * 0.016;
        f.back = [drift * (t * 0.61).sin() - l.glide * 0.012, drift * (t * 0.47).cos(), 1.0 / (1.0 + 2.0 * most), l.beat * 0.010];
        f
    }
}

/// How near each thing is, by the middle of it: its edge may belong to what is behind.
fn close(cut: &[[u8; 4]], n: usize, deep: Option<&Deep>) -> Vec<f32> {
    (0..n).map(|k| {
        let Some(d) = deep.filter(|d| d.near.len() == cut.len()) else { return 0.5 };
        let (s, all) = cut.iter().zip(&d.near).filter(|(c, _)| c[k] > 200).fold((0.0, 0.0), |(s, n), (_, z)| (s + *z as f32 / 255.0, n + 1.0f32));
        if all > 0.0 { s / all } else { 0.5 }
    }).collect()
}

/// Whether a disc differs from what is around it along a good part of its edge. A dark one before a dark background
/// does no harm while it flies with everything else, but nobody would see why light runs around it.
fn stands_out(i: &Img, t: &Thing) -> bool {
    let light = |r: f32, a: f32| {
        let (x, y) = ((t.x + r * a.cos()) * i.h as f32, (t.y + r * a.sin()) * i.h as f32);
        (x >= 0.0 && y >= 0.0 && x < i.w as f32 && y < i.h as f32).then(|| {
            let n = (y as usize * i.w as usize + x as usize) * 4;
            (i.px[n] as f32 * 0.07 + i.px[n + 1] as f32 * 0.72 + i.px[n + 2] as f32 * 0.21) / 255.0
        })
    };
    let (mut seen, mut clear) = (0, 0);
    for a in (0..720).map(|n| n as f32 / 720.0 * std::f32::consts::TAU) {
        let side = |way: f32| [0.012f32, 0.018, 0.024].iter().map(|d| light(t.r + way * d, a)).sum::<Option<f32>>();
        if let Some((inside, out)) = side(-1.0).zip(side(1.0)) {
            seen += 1;
            clear += ((inside - out).abs() > 3.0 * 0.08) as i32;
        }
    }
    clear * 10 > seen * 3
}

/// The colour of what shines in a picture, and how bright it is on average.
fn light_of(i: &Img) -> ([f32; 3], f32) {
    let p = crate::pair::planes(i, 96, (96 * i.h as usize / i.w as usize).max(8));
    let l: Map = crate::pair::light(&p);
    let mut by: Vec<usize> = (0..l.v.len()).collect();
    by.sort_by(|a, b| l.v[*b].total_cmp(&l.v[*a]));
    let mut c = [0.0f32; 3];
    for n in by.iter().take((l.v.len() / 12).max(1)) {
        let px = [p[0].v[*n], p[1].v[*n], p[2].v[*n]];
        let (hi, lo) = (px.iter().fold(0.0f32, |a, b| a.max(*b)), px.iter().fold(1.0f32, |a, b| a.min(*b)));
        // Colourful light says more about a picture than white.
        (0..3).for_each(|k| c[k] += px[k] * px[k] * (0.15 + hi - lo));
    }
    let top = c.iter().fold(1e-6f32, |a, b| a.max(*b));
    let mean = l.v.iter().map(|v| v * v).sum::<f32>() / l.v.len() as f32;
    (c.map(|v| 0.30 + 0.70 * v / top), mean)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Daytime;

    fn two() -> Alive {
        let t = |x, y, r| Thing { x, y, r, round: 1.0 };
        Alive { things: vec![t(1.2, 0.5, 0.3), t(0.4, 0.4, 0.1)], loose: vec![1.0; 2], cut: vec![[9, 8, 0, 0]; 6], back: Some(Img { w: 3, h: 2, px: vec![7; 24] }), close: vec![0.5; 2], deep: Some(Deep { w: 3, h: 2, near: vec![1, 2, 3, 4, 5, 6], fill: vec![[5; 4]; 6], room: 0.5 }), light: [1.0, 0.5, 0.3], mean: 0.2 }
    }

    #[test]
    fn survives_being_written_and_refuses_rubbish() {
        let b = two().write();
        let r = Alive::read(&b).unwrap();
        assert!(r.things == two().things && r.cut == two().cut && r.back.unwrap().px == vec![7; 24] && r.deep == two().deep && r.light == two().light);
        let none = Alive { light: [1.0; 3], mean: 0.5, ..Default::default() };
        assert!(Alive::read(&none.write()).is_some_and(|r| r.things.is_empty() && r.back.is_none()));
        for n in [0, 5, 20, b.len() - 1, b.len() - 50] {
            assert!(Alive::read(&b[..n]).is_none(), "{n}");
        }
    }

    #[test]
    fn nothing_moves_by_itself_and_two_things_move_apart() {
        let (a, still) = (two(), Look::still(77.0, 1.0, Daytime::Any));
        let f = a.frame(&still, (1920, 1080));
        for (k, t) in a.things.iter().enumerate() {
            assert!(f.at[k] == [t.x, t.y, 1.0, t.r] && f.way[k][..2] == [0.0, 0.0]);
        }
        assert_eq!(f.back, [0.0, 0.0, 1.0, 0.0]);
        let b = a.frame(&Look { beat: 1.0, ..still }, (1920, 1080));
        assert!(b.way[0][0] > 0.002 && b.way[1][0] < -0.002, "{:?}", b.way);
        assert!(b.at[1][3] / 0.1 > b.at[0][3] / 0.3, "the small one breathes more");
    }
}
