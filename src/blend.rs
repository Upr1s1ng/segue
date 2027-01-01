//! What lets any two pictures become one another, worked out once on the processor: the strongest shape in each, where
//! their light comes from, which piece of the first goes where in the second, and what is near. No GPU here.
use crate::pair::{hash, planes, Img, Map};
use crate::things::Grid;
use crate::travel::{little, Numbers, Thing};

/// A line, or a thing. Lengths are in heights of the picture, from its upper left corner.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Shape {
    pub at: [f32; 2],
    pub angle: f32,
    /// Radius of the circle with the same area. 1 for a line.
    pub size: f32,
    /// How much a line is bent: 1 / radius.
    pub bend: f32,
    pub kind: Kind,
}

/// What the strongest shape is, for the sentence that says why.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Line,
    Thing,
    /// A thing whose outline is a circle, also where it cannot be seen.
    Disc,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Found {
    pub shape: Shape,
    /// 0..1: how much it catches the eye.
    pub strong: f32,
}

/// The main thing in a picture, and the picture without it, both half as big as the picture.
#[derive(Clone)]
pub struct Layer {
    /// How much of it covers each pixel.
    pub near: Vec<u8>,
    /// Alpha: 255 where something was taken out.
    pub back: Img,
}

#[derive(Clone)]
pub struct Blend {
    pub shapes: [Shape; 2],
    /// How well the two shapes carry a change on their own, 0..1.
    pub fit: f32,
    /// Where most of the light is, 0..1 across and down.
    pub lamps: [[f32; 2]; 2],
    /// The first picture in pieces: how many across and down, and for each where it goes (x, y in 0..1) and which way
    /// the picture runs where it leaves and where it lands (0..1 of half a turn).
    pub grid: [u32; 2],
    pub moves: Vec<[u16; 4]>,
    /// None = one of them has no such thing.
    pub layers: Option<Box<[Layer; 2]>>,
    /// Whether the shader has the layers.
    pub near: bool,
}

/// What `Turn::Flight` to `Turn::Grains` get for one frame.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    /// The shape now, in A and in B: place, cosine and sine; size, bend, 0 line 1 thing 2 disc.
    pub now: [[f32; 4]; 2],
    pub a: [[f32; 4]; 2],
    pub b: [[f32; 4]; 2],
    /// Where the light is in A and in B.
    pub lamps: [f32; 4],
    /// Pieces across and down, whether there are layers, shape of the pictures.
    pub many: [f32; 4],
}

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl Shape {
    fn numbers(&self) -> [[f32; 4]; 2] {
        [[self.at[0], self.at[1], self.angle.cos(), self.angle.sin()], [self.size, self.bend, self.kind as u32 as f32, 0.0]]
    }

    fn towards(&self, o: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            at: [mix(self.at[0], o.at[0]), mix(self.at[1], o.at[1])],
            angle: mix(self.angle, o.angle),
            size: self.size * (o.size / self.size).powf(t),
            bend: mix(self.bend, o.bend),
            kind: self.kind,
        }
    }
}

impl Blend {
    pub fn frame(&self, pose: f32, (w, h): (u32, u32)) -> Frame {
        let now = self.shapes[0].towards(&self.shapes[1], ease(pose));
        let [[ax, ay], [bx, by]] = self.lamps;
        Frame {
            now: now.numbers(),
            a: self.shapes[0].numbers(),
            b: self.shapes[1].numbers(),
            lamps: [ax, ay, bx, by],
            many: [self.grid[0] as f32, self.grid[1] as f32, self.near as i32 as f32, w as f32 / h as f32],
        }
    }

    pub fn write(&self) -> Vec<u8> {
        let mut n: Vec<f32> = self.shapes.iter().flat_map(|s| [s.at[0], s.at[1], s.angle, s.size, s.bend, s.kind as u32 as f32]).collect();
        n.push(self.fit);
        n.extend(self.lamps.concat());
        n.extend(self.grid.map(|v| v as f32));
        let back = self.layers.as_ref().map_or((0, 0), |l| (l[0].back.w, l[0].back.h));
        n.extend([back.0 as f32, back.1 as f32]);
        let mut out: Vec<u8> = little(&n).collect();
        out.extend(self.moves.iter().flatten().flat_map(|v| v.to_le_bytes()));
        for l in self.layers.iter().flat_map(|l| l.iter()) {
            out.extend(&l.near);
            out.extend(&l.back.px);
        }
        out
    }

    /// None = it makes no sense. Also gives back what comes after it.
    pub fn read(all: &[u8]) -> Option<(Self, &[u8])> {
        let mut v = Numbers(all);
        let mut shape = || {
            let [x, y, angle, size, bend, kind] = v.all()?;
            let kind = *[Kind::Line, Kind::Thing, Kind::Disc].get(kind as usize)?;
            (size > 0.0).then_some(Shape { at: [x, y], angle, size, bend, kind })
        };
        let shapes = [shape()?, shape()?];
        let [fit, ax, ay, bx, by] = v.all()?;
        let grid = [v.count(1024)? as u32, v.count(1024)? as u32];
        let (w, h) = (v.count(10_000)?, v.count(10_000)?);
        let (moves, mut rest) = v.0.split_at_checked(grid[0] as usize * grid[1] as usize * 8)?;
        let moves: Vec<[u16; 4]> = moves.as_chunks::<8>().0.iter().map(|m| std::array::from_fn(|i| u16::from_le_bytes([m[i * 2], m[i * 2 + 1]]))).collect();
        if moves.is_empty() {
            return None;
        }
        let mut layer = || {
            let (near, more) = rest.split_at_checked(w * h)?;
            let (px, more) = more.split_at_checked(w * h * 4)?;
            rest = more;
            Some(Layer { near: near.to_vec(), back: Img { w: w as u32, h: h as u32, px: px.to_vec() } })
        };
        let layers = if w * h > 0 { Some(Box::new([layer()?, layer()?])) } else { None };
        Some((Self { shapes, fit, lamps: [[ax, ay], [bx, by]], grid, moves, layers, near: false }, rest))
    }
}

/// The straightest, strongest border that runs across the picture: a horizon, a shore, a ridge.
pub fn line(i: &Img) -> Found {
    let g = Grid::new(i, 240.min(i.w as usize));
    let (h, wide) = (g.h as f32, g.w as f32 / g.h as f32);
    let get = |x: f32, y: f32| &g.lab[((y * h) as i32).clamp(0, g.h as i32 - 1) as usize * g.w + ((x * h) as i32).clamp(0, g.w as i32 - 1) as usize];
    const N: usize = 48;
    let score = |y0: f32, angle: f32, bend: f32| {
        let mut step = [[0.0f32; 3]; N];
        let mut seen = 0;
        for (k, s) in step.iter_mut().enumerate() {
            let x = ((k as f32 + 0.5) / N as f32 - 0.5) * wide;
            let y = y0 + x * angle.tan() + bend * x * x / 2.0;
            if !(0.05..0.95).contains(&y) {
                continue;
            }
            seen += 1;
            // Close to the line and a little further away, so neither a thin stripe nor a slow change counts.
            for (d, w) in [(0.012, 0.6), (0.045, 0.4)] {
                let (up, low) = (get(x + wide / 2.0, y - d), get(x + wide / 2.0, y + d));
                (0..3).for_each(|c| s[c] += w * if c == 0 { 1.0 } else { 2.0 } * (low[c] - up[c]));
            }
        }
        if seen * 10 < N * 8 {
            return 0.0;
        }
        let mean: [f32; 3] = std::array::from_fn(|c| step.iter().map(|s| s[c]).sum::<f32>() / N as f32);
        let size = mean.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
        let same = step.iter().filter(|s| (0..3).map(|c| s[c] * mean[c]).sum::<f32>() / size > 0.35 * size).count() as f32 / N as f32;
        size * same * same
    };
    let mut best = (0.0f32, 0.5f32, 0.0f32, 0.0f32);
    for a in -9..=9 {
        for y in 8..=52 {
            let (y, a) = (y as f32 / 60.0, (a as f32 * 4.0).to_radians());
            // What is level and in the middle third is what the eye takes for the horizon.
            let s = score(y, a, 0.0) * (1.0 - 0.35 * a.abs());
            if s > best.0 {
                best = (s, y, a, 0.0);
            }
        }
    }
    for (dy, da, db) in [(0.012, 0.035, 0.3), (0.006, 0.017, 0.15), (0.003, 0.008, 0.08)] {
        for _ in 0..4 {
            let (_, y, a, b) = best;
            for (y, a, b) in [(y + dy, a, b), (y - dy, a, b), (y, a + da, b), (y, a - da, b), (y, a, b + db), (y, a, b - db)] {
                let s = score(y, a, b) * (1.0 - 0.35 * a.abs());
                if s > best.0 * 1.01 && b.abs() < 0.7 {
                    best = (s, y, a, b);
                }
            }
        }
    }
    let (s, y, angle, bend) = best;
    Found { shape: Shape { at: [wide / 2.0, y], angle, size: 1.0, bend, kind: Kind::Line }, strong: (s / 0.30).min(1.0) }
}

/// The thing that catches the eye first, and how much it does. `things`: with how cleanly each was cut out.
pub fn main_thing(things: &[(Thing, f32)]) -> Option<(usize, Found)> {
    let all = things.iter().enumerate().filter(|(_, (t, sure))| t.r > 0.10 && *sure >= 0.5).map(|(n, (t, sure))| (n, Found {
        shape: Shape { at: [t.x, t.y], angle: 0.0, size: t.r, bend: 0.0, kind: if t.round > 0.0 { Kind::Disc } else { Kind::Thing } },
        strong: sure * ease(0.25 + t.r * 3.0),
    }));
    all.max_by(|a, b| a.1.strong.total_cmp(&b.1.strong))
}

/// Which shape of A turns into which of B, and how well that carries the change. Like only becomes like.
pub fn shapes(lines: [&Found; 2], things: [Option<&Found>; 2]) -> ([Shape; 2], f32) {
    let (p, q) = (lines[0].shape.at[1], lines[1].shape.at[1]);
    // Two lines far apart would drag most of both pictures off the screen.
    let level = (lines[0].strong * lines[1].strong).sqrt() * (1.0 - ease(((p - q).abs() - 0.18) / 0.30));
    let both = [lines[0].shape, lines[1].shape];
    let [Some(a), Some(b)] = things else { return (both, level) };
    let fit = (a.strong * b.strong).sqrt();
    if level > fit { (both, level) } else { ([a.shape, b.shape], fit) }
}

/// Where most of the light in a picture is.
fn lamp(i: &Img) -> [f32; 2] {
    let (w, h) = (64, (64 * i.h as usize / i.w as usize).max(8));
    let l = crate::pair::light(&planes(i, w, h)).each(|v| v * v).blur(4);
    let top = l.v.iter().fold(1e-4f32, |a, b| a.max(*b));
    let mut s = [0.0f32; 3];
    for (n, v) in l.v.iter().enumerate() {
        let k = (v / top).powi(10);
        [(n % w) as f32 + 0.5, (n / w) as f32 + 0.5, 1.0].iter().zip(&mut s).for_each(|(v, s)| *s += k * v);
    }
    [s[0] / s[2] / w as f32, s[1] / s[2] / h as f32]
}

/// About this many pieces.
const PIECES: f32 = 14_400.0;

/// Cut A into pieces and find a place in B for each: where its colour is needed, and not further than it has to go.
fn pieces(a: &Img, b: &Img) -> ([u32; 2], Vec<[u16; 4]>) {
    let cell = (a.w as f32 * a.h as f32 / PIECES).sqrt();
    let (w, h) = (((a.w as f32 / cell).round() as usize).max(2), ((a.h as f32 / cell).round() as usize).max(2));
    let one = |i: &Img| {
        let p = planes(i, w, h);
        let mut all = Grid::new(i, w).lab;
        all.resize(w * h, [0.0; 3]);
        let l = crate::pair::light(&p);
        // Which way outlines run, from the slopes around. Twice the angle, so both directions along a line agree.
        let g = |x: usize, y: usize| { let (x, y) = (x as i32, y as i32); (l.at(x + 1, y) - l.at(x - 1, y), l.at(x, y + 1) - l.at(x, y - 1)) };
        let c = Map::new(w, h, |x, y| { let (u, v) = g(x, y); u * u - v * v }).blur(1);
        let s = Map::new(w, h, |x, y| { let (u, v) = g(x, y); 2.0 * u * v }).blur(1);
        let way: Vec<f32> = c.v.iter().zip(&s.v).map(|(c, s)| (s.atan2(*c) / 2.0 / std::f32::consts::PI + 0.5).rem_euclid(1.0)).collect();
        (all, way)
    };
    let ((ca, wa), (cb, wb)) = (one(a), one(b));
    let order = |c: &[[f32; 3]]| {
        let mut v: Vec<u32> = (0..c.len() as u32).collect();
        v.sort_by(|i, j| c[*i as usize][0].total_cmp(&c[*j as usize][0]));
        v
    };
    // Dark to dark and light to light to begin with, then any two swap places if that is better for both together.
    let mut to = vec![0u32; w * h];
    order(&ca).iter().zip(order(&cb)).for_each(|(i, j)| to[*i as usize] = j);
    let cost = |i: usize, j: u32| {
        let j = j as usize;
        let (dx, dy) = ((i % w) as f32 - (j % w) as f32, (i / w) as f32 - (j / w) as f32);
        crate::things::apart(&ca[i], &cb[j]).powi(2) * 5.0 + (dx * dx + dy * dy) / (h * h) as f32
    };
    let n = to.len();
    let mut now: Vec<f32> = (0..n).map(|i| cost(i, to[i])).collect();
    for k in 0..(n as u32 * 260) {
        let i = ((hash(k * 2) * n as f32) as usize).min(n - 1);
        // Half of the time somebody nearby, who may go to a similar place.
        let j = if k % 2 == 0 { ((hash(k * 2 + 1) * n as f32) as usize).min(n - 1) } else {
            let r = hash(k * 2 + 1) * 81.0;
            let (x, y) = ((i % w) as i32 + r as i32 % 9 - 4, (i / w) as i32 + r as i32 / 9 - 4);
            y.clamp(0, h as i32 - 1) as usize * w + x.clamp(0, w as i32 - 1) as usize
        };
        let (p, q) = (cost(i, to[j]), cost(j, to[i]));
        if p + q < now[i] + now[j] {
            to.swap(i, j);
            (now[i], now[j]) = (p, q);
        }
    }
    let pack = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
    let moves = to.iter().enumerate().map(|(i, j)| {
        let j = *j as usize;
        [pack(((j % w) as f32 + 0.5) / w as f32), pack(((j / w) as f32 + 0.5) / h as f32), pack(wa[i]), pack(wb[j])]
    }).collect();
    ([w as u32, h as u32], moves)
}

/// Everything but the shapes and the layers, which need to know what is in the pictures.
pub fn blend(a: &Img, b: &Img, lines: [&Found; 2]) -> Blend {
    let (grid, moves) = pieces(a, b);
    let (shapes, fit) = shapes(lines, [None, None]);
    Blend { shapes, fit, lamps: [lamp(a), lamp(b)], grid, moves, layers: None, near: false }
}

/// What a choice goes by.
#[derive(Clone, Copy, Debug, Default)]
pub struct Traits {
    pub alike: f32,
    /// How far the colours are from each other, spot by spot.
    pub apart: f32,
    pub light: [f32; 2],
    /// How much detail there is.
    pub busy: [f32; 2],
    /// Whether the two strongest shapes are lines, and how well they go together.
    pub lines: [bool; 2],
    pub fit: f32,
    /// How much of A is in front of the rest.
    pub near: f32,
    /// How sure it is that things in A were found again in B.
    pub trust: f32,
    pub marked: bool,
}

/// Why a transition was chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Same,
    Scene,
    Things,
    Marked,
    Horizons,
    Shapes,
    Dawn,
    Dusk,
    Busy,
    Calm,
    Near,
    Unlike,
}

impl Why {
    pub const ALL: [Self; 12] = [Self::Same, Self::Scene, Self::Things, Self::Marked, Self::Horizons, Self::Shapes, Self::Dawn, Self::Dusk, Self::Busy, Self::Calm, Self::Near, Self::Unlike];

    /// One plain sentence, for the settings window and the log.
    pub fn text(self) -> &'static str {
        match self {
            Self::Same => "Both pictures are the same, so only a ripple runs through.",
            Self::Scene => "Both pictures show the same view, so its shapes move into place.",
            Self::Things => "The same thing is in both pictures, so it moves from one place to the other.",
            Self::Marked => "You linked things in both pictures, so they move from one place to the other.",
            Self::Horizons => "Both pictures have a clear line across, so one becomes the other.",
            Self::Shapes => "Each picture has one strong shape, so one becomes the other.",
            Self::Dawn => "The first picture is dark and the second is light, so the glow of the first lights up the second.",
            Self::Dusk => "The first picture is light and the second is dark, so the light sinks and only its glow goes on.",
            Self::Busy => "Both pictures are full of detail, so the first breaks into strokes that settle as the second.",
            Self::Calm => "Neither picture has much detail, so the second is drawn over the first like silk.",
            Self::Near => "Something stands in front in the first picture, so we fly past it into the second.",
            Self::Unlike => "The pictures have little in common, so we fly from one to the other.",
        }
    }
}

pub fn layer(near: impl Iterator<Item = u8>, w: u32, back: Img) -> Layer {
    // Half as big, like the background.
    let all: Vec<u8> = near.collect();
    let (w, h) = (w as usize, all.len() / w as usize);
    let (bw, bh) = (back.w as usize, back.h as usize);
    let near = (0..bw * bh).map(|n| {
        let (x, y) = (n % bw * 2, n / bw * 2);
        let get = |dx: usize, dy: usize| all[(y + dy).min(h - 1) * w + (x + dx).min(w - 1)] as u32;
        ((get(0, 0) + get(1, 0) + get(0, 1) + get(1, 1) + 2) / 4) as u8
    }).collect();
    Layer { near, back }
}

/// How deep inside the thing each spot is, in heights of the picture, negative outside. On a coarse grid, which is enough
/// for an outline that moves.
pub fn depth(l: &Layer) -> Map {
    let w = 320.min(l.back.w as usize);
    let h = (w * l.back.h as usize / l.back.w as usize).max(8);
    let (kx, ky) = (l.back.w as f32 / w as f32, l.back.h as f32 / h as f32);
    let on = Map::new(w, h, |x, y| l.near[(((y as f32 + 0.5) * ky) as usize).min(l.back.h as usize - 1) * l.back.w as usize + (((x as f32 + 0.5) * kx) as usize).min(l.back.w as usize - 1)] as f32 / 255.0);
    let far = |inside: bool| {
        // From the pixels on the other side, whose own share says where in them the outline runs.
        let mut d = on.each(|v| { let v = if inside { v } else { 1.0 - v }; if v <= 0.5 { v - 0.5 } else { 1e6 } });
        let near = [(-1i32, 0i32, 1.0f32), (0, -1, 1.0), (-1, -1, std::f32::consts::SQRT_2), (1, -1, std::f32::consts::SQRT_2), (-2, -1, 2.2361), (2, -1, 2.2361), (-1, -2, 2.2361), (1, -2, 2.2361)];
        for back in [false, true] {
            for n in 0..w * h {
                let n = if back { w * h - 1 - n } else { n };
                let (x, y) = ((n % w) as i32, (n / w) as i32);
                for (dx, dy, len) in near {
                    let (px, py) = if back { (x - dx, y - dy) } else { (x + dx, y + dy) };
                    if px >= 0 && py >= 0 && px < w as i32 && py < h as i32 {
                        d.v[n] = d.v[n].min(d.at(px, py) + len);
                    }
                }
            }
        }
        d
    };
    far(true).with(&far(false), |i, o| (if i > 0.0 { i } else { -o }).clamp(-(h as f32), h as f32) / h as f32).blur(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pair::{suggest, Turn};

    fn picture(hill: f32, sun: [f32; 2]) -> Img {
        let (w, h) = (320, 180);
        let px = (0..w * h).flat_map(|i| {
            let (x, y) = ((i % w) as f32 / h as f32, (i / w) as f32 / h as f32);
            let c = if (x - sun[0]).hypot(y - sun[1]) < 0.12 { [240, 250, 255] } else if y > hill { [40, 60, 30] } else { [200, 150, 90] };
            [c[0], c[1], c[2], 255]
        }).collect();
        Img { w, h, px }
    }

    #[test]
    fn it_finds_the_horizon_and_the_light() {
        for (hill, sun) in [(0.45, [0.4, 0.2]), (0.62, [1.3, 0.3])] {
            let i = picture(hill, sun);
            let l = line(&i);
            assert!((l.shape.at[1] - hill).abs() < 0.02 && l.shape.angle.abs() < 0.03 && l.strong > 0.5, "{l:?}");
            let at = lamp(&i);
            assert!((at[0] * 16.0 / 9.0 - sun[0]).abs() < 0.12 && (at[1] - sun[1]).abs() < 0.12, "{at:?} for {sun:?}");
        }
    }

    #[test]
    fn every_piece_goes_somewhere_else_and_it_all_comes_back_from_a_file() {
        let (a, b) = (picture(0.45, [0.4, 0.2]), picture(0.62, [1.3, 0.3]));
        let lines = [line(&a), line(&b)];
        let mut all = blend(&a, &b, [&lines[0], &lines[1]]);
        let places: std::collections::HashSet<_> = all.moves.iter().map(|m| (m[0], m[1])).collect();
        assert_eq!(places.len(), all.moves.len(), "no two in one place");
        let half = |v| Layer { near: vec![v; 160 * 90], back: Img { w: 160, h: 90, px: vec![v; 160 * 90 * 4] } };
        for layers in [None, Some(Box::new([half(7), half(9)]))] {
            all.layers = layers;
            let mut file = all.write();
            file.extend([1, 2, 3]);
            let (back, rest) = Blend::read(&file).unwrap();
            assert_eq!(rest, [1, 2, 3]);
            assert_eq!((back.shapes, back.fit, back.lamps, back.grid, &back.moves), (all.shapes, all.fit, all.lamps, all.grid, &all.moves));
            assert!(back.layers.as_ref().map(|l| (&l[1].near, &l[1].back.px)) == all.layers.as_ref().map(|l| (&l[1].near, &l[1].back.px)));
            assert!((0..all.write().len()).step_by(997).all(|n| Blend::read(&file[..n]).is_none()), "cut short");
        }
    }

    #[test]
    fn the_choice_follows_from_the_pictures() {
        let t = Traits { apart: 0.4, light: [0.4, 0.4], busy: [0.03, 0.03], ..Default::default() };
        let all = [
            (Traits { apart: 0.0, ..t }, Turn::Rings, Why::Same),
            (Traits { marked: true, alike: 0.9, ..t }, Turn::Travel, Why::Marked),
            (Traits { alike: 0.9, trust: 1.0, ..t }, Turn::Match, Why::Scene),
            (Traits { trust: 1.0, fit: 1.0, ..t }, Turn::Travel, Why::Things),
            (Traits { fit: 0.8, lines: [true; 2], ..t }, Turn::Shape, Why::Horizons),
            (Traits { fit: 0.8, ..t }, Turn::Shape, Why::Shapes),
            (Traits { light: [0.2, 0.7], ..t }, Turn::Glow, Why::Dawn),
            (Traits { light: [0.7, 0.2], ..t }, Turn::Glow, Why::Dusk),
            (Traits { busy: [0.1, 0.2], ..t }, Turn::Grains, Why::Busy),
            (Traits { near: 0.2, ..t }, Turn::Flight, Why::Near),
            (Traits { busy: [0.01, 0.02], ..t }, Turn::Silk, Why::Calm),
            (t, Turn::Flight, Why::Unlike),
        ];
        assert!(Why::ALL.iter().all(|w| all.iter().any(|a| a.2 == *w)), "each can happen");
        for (t, turn, why) in all {
            let (best, plain, w) = suggest(&t);
            assert_eq!((best, w), (turn, why), "{t:?}");
            assert!(!matches!(plain, Turn::Match | Turn::Travel), "what plays if nothing can be moved");
        }
    }
}
