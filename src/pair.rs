//! The user's own two pictures: reading them, and working out once, on the processor, what the shaders need to let one
//! turn into the other along the light and shapes in both. No GPU here.
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use crate::alive::Alive;
use crate::blend::{self, Blend, Traits, Why};
use crate::travel::Scene;
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;

/// How A turns into B.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Melt,
    Bleed,
    Silk,
    Rings,
    Depth,
    /// Only for two pictures of the same scene.
    Match,
    /// Only if things in A were found again in B.
    Travel,
    /// The camera flies through A, a haze lit by both, and out into B.
    Flight,
    /// The strongest shape of A becomes that of B.
    Shape,
    /// The light of A sinks to a glow, and that glow lights B.
    Glow,
    /// A breaks into strokes, and each goes where B needs its colour.
    Grains,
}

impl Turn {
    pub const ALL: [Self; 11] = [
        Self::Melt, Self::Bleed, Self::Silk, Self::Rings, Self::Depth, Self::Match, Self::Travel,
        Self::Flight, Self::Shape, Self::Glow, Self::Grains,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Melt => "melt",
            Self::Bleed => "bleed",
            Self::Silk => "silk",
            Self::Rings => "rings",
            Self::Depth => "depth",
            Self::Match => "match",
            Self::Travel => "travel",
            Self::Flight => "flight",
            Self::Shape => "shape",
            Self::Glow => "glow",
            Self::Grains => "grains",
        }
    }
}

/// One of the user's pictures: its file in our own folder, and which part of it shows where it is wider or higher
/// than the screen, in percent from left to right or top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pic {
    pub id: u64,
    pub pos: u32,
}

impl Pic {
    pub fn text(&self) -> String {
        format!("{:016x}.{}", self.id, self.pos)
    }

    fn parse(s: &str) -> Option<Self> {
        let (id, pos) = s.split_once('.')?;
        Some(Self { id: u64::from_str_radix(id, 16).ok()?, pos: pos.parse().ok().filter(|p| *p <= 100)? })
    }
}

/// "This goes to that", said by the user: a spot in A and one in B, x and y in thousandths of our copies.
pub type Mark = [u16; 4];
pub const MARKS: usize = 4;

/// A = lock screen, B = desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pics {
    pub a: Pic,
    pub b: Pic,
    /// None = whichever suits the two.
    pub turn: Option<Turn>,
    /// For `Turn::Travel`. The empty ones come last.
    pub marks: [Option<Mark>; MARKS],
}

impl Pics {
    /// Without marks it reads as it did before there were any.
    pub fn text(&self) -> String {
        let marks = self.marks.iter().flatten().map(|m| m.map(|v| v.to_string()).join(",")).collect::<Vec<_>>().join(";");
        format!("{} {} {}{}{marks}", self.a.text(), self.b.text(), self.turn.map_or("auto", Turn::name), if marks.is_empty() { "" } else { " " })
    }

    /// Whether both need the same things worked out.
    pub fn same_work(&self, o: &Self) -> bool {
        Self { turn: None, ..*self } == Self { turn: None, ..*o }
    }

    fn marks(s: &str) -> Option<[Option<Mark>; MARKS]> {
        let mut out = [None; MARKS];
        for (n, m) in s.split(';').enumerate() {
            let v: Vec<u16> = m.split(',').map(|v| v.parse().ok().filter(|v| *v <= 1000)).collect::<Option<_>>()?;
            *out.get_mut(n)? = Some(v.try_into().ok()?);
        }
        Some(out)
    }

    pub fn parse(s: &str) -> Option<Self> {
        let v: Vec<&str> = s.split_whitespace().collect();
        let ([a, b, turn] | [a, b, turn, _]) = v[..] else { return None };
        // Marks that make no sense are no reason to lose the pictures.
        let marks = v.get(3).and_then(|m| Self::marks(m)).unwrap_or_default();
        Some(Self { a: Pic::parse(a)?, b: Pic::parse(b)?, turn: Turn::ALL.into_iter().find(|t| t.name() == turn), marks })
    }
}

/// BGRA, fully opaque.
#[derive(Clone)]
pub struct Img {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

/// The part of a `w` x `h` picture that fills a screen of the given size, as x, y, width, height.
/// `focus` 0..1: which side is kept where the shapes differ.
pub fn crop((w, h): (u32, u32), screen: (u32, u32), focus: (f32, f32)) -> (u32, u32, u32, u32) {
    let k = (w as f64 / screen.0 as f64).min(h as f64 / screen.1 as f64);
    let cut = |n: u32, s: u32, f: f32| {
        let len = ((s as f64 * k).round() as u32).clamp(1, n);
        (((n - len) as f64 * f.clamp(0.0, 1.0) as f64).round() as u32, len)
    };
    let ((x, cw), (y, ch)) = (cut(w, screen.0, focus.0), cut(h, screen.1, focus.1));
    (x, y, cw, ch)
}

/// The first picture in the file, its size as stored, and how it is turned.
fn open(f: &IWICImagingFactory, path: &Path) -> Result<(IWICBitmapFrameDecode, (u32, u32), u16)> {
    unsafe {
        let frame = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 {
            return Err(E_INVALIDARG.into());
        }
        let turned = orientation(&frame);
        Ok((frame, (w, h), turned))
    }
}

/// Width and height as the picture is meant to be seen.
pub fn size_of(path: &Path) -> Result<(u32, u32)> {
    let f: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let (_, (w, h), turned) = open(&f, path)?;
    Ok(if turned >= 5 { (h, w) } else { (w, h) })
}

/// Phones and cameras store more colours than an ordinary screen has, with a note on how to read them. None = no such note.
fn srgb(f: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Option<IWICBitmapSource> {
    unsafe {
        let mut n = 0;
        frame.GetColorContexts(&mut [], &mut n).ok()?;
        let mut all: Vec<Option<IWICColorContext>> = (0..n.min(8)).map(|_| f.CreateColorContext().ok()).collect();
        frame.GetColorContexts(&mut all, &mut n).ok()?;
        // A full profile says more than the short EXIF note, which often only says "something else".
        let kind = |c: &IWICColorContext| c.GetType().ok();
        let from = all.iter().flatten().find(|c| kind(c) == Some(WICColorContextProfile))?;
        let to = f.CreateColorContext().ok()?;
        to.InitializeFromExifColorSpace(1).ok()?;
        let t = f.CreateColorTransformer().ok()?;
        t.Initialize(frame, from, &to, &GUID_WICPixelFormat32bppBGRA).ok()?;
        t.cast().ok()
    }
}

/// Read a picture, cropped and scaled to the screen.
pub fn load(path: &Path, screen: (u32, u32), focus: (f32, f32)) -> Result<Img> {
    let mut i = layer(path, screen, focus)?;
    ground(&mut i.px);
    Ok(i)
}

/// The same with what is see-through in it. Its colours are multiplied with their alpha.
pub fn layer(path: &Path, screen: (u32, u32), focus: (f32, f32)) -> Result<Img> {
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let (frame, (fw, fh), turned) = open(&f, path)?;
        // Phones store the sensor's picture and a note how to hold it. Everything up to the last step is in stored directions.
        let swap = turned >= 5;
        let (size, stored) = (if swap { (fh, fw) } else { (fw, fh) }, if swap { (screen.1, screen.0) } else { screen });
        let (x, y, cw, ch) = crop(size, screen, focus);
        let (x, y, cw, ch) = match turned {
            2 => (fw - x - cw, y, cw, ch),
            3 => (fw - x - cw, fh - y - ch, cw, ch),
            4 => (x, fh - y - ch, cw, ch),
            5 => (y, x, ch, cw),
            6 => (y, fh - x - cw, ch, cw),
            7 => (fw - y - ch, fh - x - cw, ch, cw),
            8 => (fw - y - ch, x, ch, cw),
            _ => (x, y, cw, ch),
        };
        // Premultiplied, so see-through edges do not pick up the colour hidden under them.
        let bgra = f.CreateFormatConverter()?;
        bgra.Initialize(&srgb(&f, &frame).unwrap_or(frame.cast()?), &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let part = f.CreateBitmapClipper()?;
        part.Initialize(&bgra, &WICRect { X: x as i32, Y: y as i32, Width: cw as i32, Height: ch as i32 })?;
        let small = f.CreateBitmapScaler()?;
        let mode = if cw > stored.0 { WICBitmapInterpolationModeFant } else { WICBitmapInterpolationModeHighQualityCubic };
        small.Initialize(&part, stored.0, stored.1, mode)?;
        let mut px = vec![0u8; stored.0 as usize * stored.1 as usize * 4];
        small.CopyPixels(std::ptr::null(), stored.0 * 4, &mut px)?;
        Ok(upright(Img { w: stored.0, h: stored.1, px }, turned))
    }
}

/// The EXIF note, 1 to 8.
fn orientation(frame: &IWICBitmapFrameDecode) -> u16 {
    unsafe {
        let Ok(q) = frame.GetMetadataQueryReader() else { return 1 };
        for name in [w!("/app1/ifd/{ushort=274}"), w!("/ifd/{ushort=274}")] {
            let mut v = Default::default();
            if q.GetMetadataByName(name, &mut v).is_ok() {
                if let Ok(n) = u16::try_from(&v) {
                    return if (1..=8).contains(&n) { n } else { 1 };
                }
            }
        }
        1
    }
}

fn upright(i: Img, turned: u16) -> Img {
    if turned <= 1 {
        return i;
    }
    let (w, h) = if turned >= 5 { (i.h, i.w) } else { (i.w, i.h) };
    let mut px = Vec::with_capacity(i.px.len());
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = match turned {
                2 => (i.w - 1 - x, y),
                3 => (i.w - 1 - x, i.h - 1 - y),
                4 => (x, i.h - 1 - y),
                5 => (y, x),
                6 => (y, i.h - 1 - x),
                7 => (i.w - 1 - y, i.h - 1 - x),
                _ => (i.w - 1 - y, x),
            };
            let at = (sy as usize * i.w as usize + sx as usize) * 4;
            px.extend_from_slice(&i.px[at..at + 4]);
        }
    }
    Img { w, h, px }
}

/// Put see-through pictures on a plain ground that what is in them stands out from.
pub fn ground(px: &mut [u8]) {
    let px = px.as_chunks_mut::<4>().0;
    let (mut sum, mut n) = ([0.0f64; 3], 0.0f64);
    for p in px.iter() {
        (0..3).for_each(|i| sum[i] += p[i] as f64);
        n += p[3] as f64 / 255.0;
    }
    if n >= px.len() as f64 {
        return;
    }
    let mean = sum.map(|s| s / n.max(1.0));
    let light = (0.07 * mean[0] + 0.72 * mean[1] + 0.21 * mean[2]) / 255.0;
    let back = mean.map(|c| if light > 0.45 { 18.0 + 0.10 * c } else { 222.0 + 0.10 * c });
    for p in px {
        let hole = 1.0 - p[3] as f64 / 255.0;
        (0..3).for_each(|i| p[i] = (p[i] as f64 + hole * back[i]).round().min(255.0) as u8);
        p[3] = 255;
    }
}

/// One value per spot, on a grid much coarser than the screen.
#[derive(Clone)]
pub struct Map {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f32>,
}

impl Map {
    pub fn new(w: usize, h: usize, f: impl Fn(usize, usize) -> f32) -> Self {
        Self { w, h, v: (0..w * h).map(|i| f(i % w, i / w)).collect() }
    }

    pub fn at(&self, x: i32, y: i32) -> f32 {
        self.v[y.clamp(0, self.h as i32 - 1) as usize * self.w + x.clamp(0, self.w as i32 - 1) as usize]
    }

    pub fn smooth(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x.clamp(-1.0, self.w as f32), y.clamp(-1.0, self.h as f32));
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        let top = self.at(x, y) * (1.0 - fx) + self.at(x + 1, y) * fx;
        let low = self.at(x, y + 1) * (1.0 - fx) + self.at(x + 1, y + 1) * fx;
        top * (1.0 - fy) + low * fy
    }

    pub fn each(&self, f: impl Fn(f32) -> f32) -> Self {
        Self { v: self.v.iter().map(|v| f(*v)).collect(), ..*self }
    }

    pub fn with(&self, o: &Self, f: impl Fn(f32, f32) -> f32) -> Self {
        Self { v: self.v.iter().zip(&o.v).map(|(a, b)| f(*a, *b)).collect(), ..*self }
    }

    /// Mean over a square of `r` spots each way, in time that does not depend on `r`.
    pub fn mean(&self, r: usize) -> Self {
        let line = |v: &[f32], n: usize, step: usize, out: &mut [f32]| {
            let get = |i: i64| v[i.clamp(0, n as i64 - 1) as usize * step] as f64;
            let r = r as i64;
            let mut s: f64 = (-r..=r).map(get).sum();
            // The sum drifts by a hair. Unchecked, the mean of nothing but zeros can end up below zero.
            let (lo, hi) = (0..n).map(|i| v[i * step]).fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
            for i in 0..n {
                out[i * step] = ((s / (2 * r + 1) as f64) as f32).max(lo).min(hi);
                s += get(i as i64 + r + 1) - get(i as i64 - r);
            }
        };
        let mut a = self.clone();
        for y in 0..self.h {
            line(&self.v[y * self.w..], self.w, 1, &mut a.v[y * self.w..]);
        }
        let mut b = a.clone();
        for x in 0..self.w {
            line(&a.v[x..], self.h, self.w, &mut b.v[x..]);
        }
        b
    }

    /// Close to a Gaussian.
    pub fn blur(&self, r: usize) -> Self {
        self.mean(r).mean(r).mean(r)
    }

    /// Smooth inside shapes, but keep their outlines, which are taken from `by` (guided filter).
    pub fn within(&self, by: &Self, r: usize, eps: f32) -> Self {
        let (mi, mp) = (by.mean(r), self.mean(r));
        let var = by.with(by, |a, b| a * b).mean(r).with(&mi, |a, m| a - m * m);
        let cov = by.with(self, |a, b| a * b).mean(r).with(&mi.with(&mp, |a, b| a * b), |a, b| a - b);
        let a = cov.with(&var, |c, v| c / (v + eps));
        let b = mp.with(&a.with(&mi, |a, m| a * m), |p, q| p - q);
        a.mean(r).with(by, |a, i| a * i).with(&b.mean(r), |x, b| x + b)
    }

    /// Spread over 0..1 so that every step covers the same area.
    fn even(&self) -> Self {
        let mut order: Vec<u32> = (0..self.v.len() as u32).collect();
        order.sort_by(|a, b| self.v[*a as usize].total_cmp(&self.v[*b as usize]));
        let mut out = self.clone();
        let n = (self.v.len() - 1).max(1) as f32;
        order.iter().enumerate().for_each(|(i, at)| out.v[*at as usize] = i as f32 / n);
        out
    }

    pub fn stretch(&self) -> Self {
        let (lo, hi) = self.v.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        self.each(|v| (v - lo) / (hi - lo).max(1e-6))
    }

    pub fn average(&self) -> f32 {
        self.v.iter().sum::<f32>() / self.v.len() as f32
    }
}

/// Red, green and blue, as the eye steps through them, on a grid of `w` x `h`.
pub fn planes(i: &Img, w: usize, h: usize) -> [Map; 3] {
    let mut sum = vec![[0.0f32; 4]; w * h];
    for (n, p) in i.px.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (n % i.w as usize, n / i.w as usize);
        let s = &mut sum[(y * h / i.h as usize) * w + x * w / i.w as usize];
        (0..3).for_each(|c| s[c] += p[2 - c] as f32 / 255.0);
        s[3] += 1.0;
    }
    [0, 1, 2].map(|c| Map { w, h, v: sum.iter().map(|s| s[c] / s[3].max(1.0)).collect() })
}

pub fn light(p: &[Map; 3]) -> Map {
    p[0].with(&p[1], |r, g| 0.299 * r + 0.587 * g).with(&p[2], |a, b| a + 0.114 * b)
}

/// How strong the outlines are.
fn edges(p: &[Map; 3]) -> Map {
    let one = |m: &Map| {
        Map::new(m.w, m.h, |x, y| {
            let (x, y) = (x as i32, y as i32);
            (m.at(x + 1, y) - m.at(x - 1, y)).hypot(m.at(x, y + 1) - m.at(x, y - 1))
        })
    };
    one(&p[0]).with(&one(&p[1]), f32::max).with(&one(&p[2]), f32::max)
}

/// When a front that starts at `from` (spot, delay) reaches each spot, if crossing one costs `slow` (fast marching).
/// It hurries through calm areas and waits at outlines, so it takes on the shapes in the picture.
fn spread(slow: &Map, from: &[(usize, f32)]) -> Map {
    let (w, h) = (slow.w, slow.h);
    let mut t = Map::new(w, h, |_, _| f32::MAX);
    let mut done = vec![false; w * h];
    let mut heap = BinaryHeap::new();
    for (i, d) in from {
        t.v[*i] = *d;
        heap.push(Reverse((d.to_bits(), *i))); // for numbers from 0 up, bits sort as the numbers do
    }
    while let Some(Reverse((_, i))) = heap.pop() {
        if std::mem::replace(&mut done[i], true) {
            continue;
        }
        let (x, y) = (i % w, i / w);
        for (ok, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (y > 0, i.wrapping_sub(w)), (y + 1 < h, i + w)] {
            if !ok || done[j] {
                continue;
            }
            let (jx, jy) = (j % w, j / w);
            let get = |ok: bool, k: usize| if ok && done[k] { t.v[k] } else { f32::MAX };
            let a = get(jx > 0, j.wrapping_sub(1)).min(get(jx + 1 < w, j + 1));
            let b = get(jy > 0, j.wrapping_sub(w)).min(get(jy + 1 < h, j + w));
            let s = slow.v[j];
            let n = if (a - b).abs() < s { (a + b + (2.0 * s * s - (a - b) * (a - b)).sqrt()) / 2.0 } else { a.min(b) + s };
            if n < t.v[j] {
                t.v[j] = n;
                heap.push(Reverse((n.to_bits(), j)));
            }
        }
    }
    t
}

pub fn hash(n: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9E37_79B1);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    ((h ^ (h >> 13)) >> 8) as f32 / 16_777_216.0
}

/// Soft random values with about `nx` x `ny` bumps.
fn bumps(w: usize, h: usize, nx: f32, ny: f32, seed: u32) -> Map {
    let at = |x: f32, y: f32| hash(seed + x as u32 * 71 + y as u32 * 7919);
    Map::new(w, h, |x, y| {
        let (x, y) = (x as f32 / w as f32 * nx, y as f32 / h as f32 * ny);
        let s = |v: f32| v * v * (3.0 - 2.0 * v);
        let (cx, cy, fx, fy) = (x.floor(), y.floor(), s(x.fract()), s(y.fract()));
        let row = |y: f32| at(cx, y) * (1.0 - fx) + at(cx + 1.0, y) * fx;
        row(cy) * (1.0 - fy) + row(cy + 1.0) * fy
    })
}

/// What the shaders read besides the two pictures.
pub struct Maps {
    pub w: u32,
    pub h: u32,
    /// Ink, liquid, silk: when the change arrives, 0..1. Then the nearness of A without its outlines.
    pub arrive: Vec<[u16; 4]>,
    /// Light of A and B, in which order A opens when we move through it, nearness of B.
    pub relief: Vec<[u16; 4]>,
    /// Movement from A to B as a share of half the picture's size, and how sure it is.
    pub shift: Vec<[i16; 4]>,
    /// 0 = nothing in common .. 1 = the same shapes.
    pub alike: f32,
    /// What suits these two best, and what does if shapes are not to be moved.
    pub turn: Turn,
    pub plain: Turn,
    /// Why it is `turn`.
    pub why: Why,
    /// What the choice went by. Only known while it is made.
    pub traits: Traits,
    pub lines: [blend::Found; 2],
    /// What the transitions from `Turn::Flight` on need.
    pub blend: Box<Blend>,
    /// What B needs to react by itself.
    pub alive: Box<Alive>,
    /// The pictures taken apart. None = not looked at.
    pub scene: Option<Box<Scene>>,
}

impl Maps {
    /// Adds what was found in the pictures, which may change what suits them.
    pub fn with(mut self, mut s: Scene) -> Self {
        let (shapes, fit) = blend::shapes([&self.lines[0], &self.lines[1]], [s.main[0].as_ref(), s.main[1].as_ref()]);
        (self.blend.shapes, self.blend.fit) = (shapes, fit);
        self.blend.layers = s.layers.take();
        self.alive = std::mem::take(&mut s.alive);
        if let Ok([a, b]) = <[Map; 2]>::try_from(std::mem::take(&mut s.near)) {
            self.place(&a, &b);
        }
        let t = &mut self.traits;
        (t.lines, t.fit) = (shapes.map(|s| s.kind == blend::Kind::Line), fit);
        (t.trust, t.marked) = (s.trust, s.marked);
        t.near = s.main[0].map_or(0.0, |f| std::f32::consts::PI * f.shape.size * f.shape.size);
        (self.turn, self.plain, self.why) = suggest(t);
        self.scene = Some(Box::new(s));
        self
    }

    /// How near everything really is in A and B, in place of what `maps` guessed.
    fn place(&mut self, a: &Map, b: &Map) {
        let (w, h) = (self.w as usize, self.h as usize);
        let fit = |m: &Map| Map::new(w, h, |x, y| m.smooth((x as f32 + 0.5) * m.w as f32 / w as f32 - 0.5, (y as f32 + 0.5) * m.h as f32 / h as f32 - 0.5));
        let (a, b) = (fit(a), fit(b));
        let first = opens(&a, &Map { w, h, v: self.relief.iter().map(|r| r[0] as f32 / 65535.0).collect() });
        let (a, b) = (a.blur(w / 24), b.blur(w / 24));
        let to = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
        for n in 0..w * h {
            self.arrive[n][3] = to(a.v[n]);
            (self.relief[n][2], self.relief[n][3]) = (to(first.v[n]), to(b.v[n]));
        }
    }

    /// The one to play for what the user chose.
    pub fn play(&self, chosen: Option<Turn>) -> Turn {
        match chosen {
            None => self.turn,
            Some(Turn::Match) if self.alike <= MATCHED || self.plain == Turn::Rings => self.plain,
            Some(Turn::Travel) if self.scene.as_ref().is_none_or(|s| s.ties.is_empty()) || self.plain == Turn::Rings => self.plain,
            Some(t) => t,
        }
    }

    /// For the log: what plays, and why if we chose it.
    pub fn told(&self, chosen: Option<Turn>) -> String {
        let name = self.play(chosen).name();
        if chosen.is_none() { format!("{name}: {}", self.why.text()) } else { name.into() }
    }
}

fn pack(m: [&Map; 4]) -> Vec<[u16; 4]> {
    (0..m[0].v.len()).map(|i| m.map(|m| (m.v[i].clamp(0.0, 1.0) * 65535.0).round() as u16)).collect()
}

/// A guess, good enough to drift by: low in the picture and rich in detail is near, high and plain is far.
fn nearness(l: &Map, e: &Map) -> Map {
    let detail = e.blur(l.w / 40).each(|v| v.sqrt()).stretch();
    let raw = Map::new(l.w, l.h, |x, y| 0.22 * y as f32 / l.h as f32 + 0.78 * detail.at(x as i32, y as i32));
    raw.within(l, l.w / 16, 0.002).stretch()
}

/// In which order a picture opens when we move through it: the near parts last, as they stand before the rest.
fn opens(near: &Map, light: &Map) -> Map {
    near.with(light, |n, l| 0.8 * n + 0.2 * (1.0 - l)).blur(1).even()
}

pub fn maps(a: &Img, b: &Img) -> Maps {
    let w = (a.w as usize / 4).clamp(64, 480);
    let h = (w * a.h as usize / a.w as usize).max(36);
    let (pa, pb) = (planes(a, w, h), planes(b, w, h));
    let (la, lb) = (light(&pa), light(&pb));
    let (ea, eb) = (edges(&pa), edges(&pb));
    let both = ea.with(&eb, |a, b| a + 0.8 * b).mean(1);

    // Ink starts where B is brightest and most colourful, at spots well apart, not all at once.
    let vivid = Map { w, h, v: (0..w * h).map(|i| {
        let c = [pb[0].v[i], pb[1].v[i], pb[2].v[i]];
        let (lo, hi) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
        0.6 * hi + (hi - lo)
    }).collect() }.blur(w / 30);
    let mut seeds: Vec<(usize, f32)> = vec![];
    while seeds.len() < 5 {
        let far = |i: usize| seeds.iter().map(|(s, _)| ((i % w) as f32 - (s % w) as f32).hypot((i / w) as f32 - (s / w) as f32)).fold(w as f32 * 0.45, f32::min) / w as f32;
        let inside = |i: usize| { let (x, y) = (i % w, i / w); x > w / 10 && x < w * 9 / 10 && y > h / 8 && y < h * 7 / 8 };
        let best = (0..w * h).filter(|i| inside(*i)).max_by(|i, j| ((vivid.v[*i] + 0.15) * far(*i)).total_cmp(&((vivid.v[*j] + 0.15) * far(*j)))).unwrap_or(0);
        let late = seeds.len() as f32 * 0.05;
        seeds.push((best, late));
    }
    let step = 1.0 / w as f32;
    let paper = bumps(w, h, 26.0, 15.0, 3).with(&bumps(w, h, 60.0, 34.0, 9), |a, b| 0.6 * a + 0.4 * b);
    let ink = spread(&both.with(&paper, |e, p| step * (0.35 + 1.1 * p + 9.0 * e.min(0.5))), &seeds).blur(1).even();

    // Liquid runs down in streaks, sooner where A is bright, and hangs on outlines.
    let streaks = bumps(w, h, 13.0, 1.6, 21).with(&bumps(w, h, 34.0, 2.5, 5), |a, b| 0.7 * a + 0.3 * b);
    let slow = Map { w, h, v: (0..w * h).map(|i| step * (0.25 + 2.2 * streaks.v[i] * streaks.v[i] + 0.6 * (1.0 - la.v[i]) + 4.0 * both.v[i].min(0.5))).collect() };
    let top: Vec<(usize, f32)> = (0..w).map(|x| (x, 0.35 * streaks.v[x])).collect();
    let melt = spread(&slow, &top).blur(2).even().each(|v| 0.5 * (v + v.sqrt())); // a gentle start

    // Silk is drawn from the lower left to the upper right. Light and shapes only bend the hem a little.
    let (ra, rb) = (la.within(&la, w / 24, 0.01).blur(2), lb.within(&lb, w / 24, 0.01).blur(2));
    let bend = ra.with(&rb, |a, b| 0.5 * a + 0.5 * b).blur(w / 60);
    let wide = w as f32 / h as f32;
    let silk = Map::new(w, h, |x, y| 0.86 * x as f32 / h as f32 + 0.50 * (1.0 - y as f32 / h as f32) + 0.22 * bend.at(x as i32, y as i32)).each(|v| v / (0.86 * wide + 0.72));

    let (na, nb) = (nearness(&la, &ea), nearness(&lb, &eb));
    let first = opens(&na, &ra);
    let ((shift, alike), lines, blend) = std::thread::scope(|s| {
        let way = s.spawn(|| follow(a, b, w, h));
        let lines = [blend::line(a), blend::line(b)];
        let blend = blend::blend(a, b, [&lines[0], &lines[1]]);
        (way.join().unwrap_or_else(|_| (vec![[0; 4]; w * h], 0.0)), lines, Box::new(blend))
    });
    let alike = if alike.is_finite() { alike.clamp(0.0, 1.0) } else { 0.0 };
    let traits = Traits {
        alike,
        apart: (0..3).map(|c| pa[c].with(&pb[c], |x, y| (x - y).abs()).average()).sum::<f32>() / 3.0,
        light: [la.average(), lb.average()],
        busy: [ea.average(), eb.average()],
        lines: [true; 2],
        fit: blend.fit,
        ..Default::default()
    };
    let (turn, plain, why) = suggest(&traits);
    Maps { w: w as u32, h: h as u32, arrive: pack([&ink, &melt, &silk, &na.blur(w / 24)]), relief: pack([&ra, &rb, &first, &nb.blur(w / 24)]), shift, alike, turn, plain, why, traits, lines, blend, alive: Default::default(), scene: None }
}

/// How far the two pictures move against each other, spot by spot, from coarse to fine. Compares the direction of outlines,
/// not brightness: a sky that turns from bright to dark keeps its outline.
fn follow(a: &Img, b: &Img, w: usize, h: usize) -> (Vec<[i16; 4]>, f32) {
    type Trait = [Map; 2];
    let traits = |i: &Img, w: usize, h: usize| -> Trait {
        let l = light(&planes(i, w, h)).mean(1);
        let g = |x: usize, y: usize| {
            let (x, y) = (x as i32, y as i32);
            (l.at(x + 1, y) - l.at(x - 1, y), l.at(x, y + 1) - l.at(x, y - 1))
        };
        let size = Map::new(w, h, |x, y| { let (x, y) = g(x, y); x * x + y * y });
        let near = size.mean((w / 16).max(3));
        let floor = near.average() * 0.05 + 1e-6;
        // Twice the angle, so light on dark and dark on light are the same outline.
        let one = |f: &dyn Fn(f32, f32) -> f32| Map::new(w, h, |x, y| {
            let (gx, gy) = g(x, y);
            let m = gx.hypot(gy).max(1e-6);
            f(gx, gy) / m / (near.v[y * w + x] + floor).sqrt()
        });
        [one(&|x, y| x * x - y * y), one(&|x, y| 2.0 * x * y)]
    };
    let level = |n: usize| ((w >> n).max(16), (h >> n).max(9));
    // Cost of a square around x, y in A against the same square moved by u, v in B.
    let cost = |ta: &Trait, tb: &Trait, x: i32, y: i32, u: f32, v: f32, r: i32| {
        let mut s = 0.0f32;
        for j in (-r..=r).step_by(1 + (r > 3) as usize) {
            for i in (-r..=r).step_by(1 + (r > 3) as usize) {
                let (px, py) = (x + i, y + j);
                for c in 0..2 {
                    s += (ta[c].at(px, py) - tb[c].smooth(px as f32 + u, py as f32 + v)).abs().min(2.5);
                }
            }
        }
        s
    };

    // First the whole picture at once: another crop or zoom of the same view.
    let (cw, ch) = level(3);
    let (ta, tb) = (traits(a, cw, ch), traits(b, cw, ch));
    let mid = (cw as f32 / 2.0, ch as f32 / 2.0);
    let whole = |z: f32, u: f32, v: f32| {
        let (mut s, mut n) = (0.0f32, 0.0f32);
        for y in (0..ch).step_by(1) {
            for x in (0..cw).step_by(1) {
                let (bx, by) = ((x as f32 - mid.0) * z + mid.0 + u, (y as f32 - mid.1) * z + mid.1 + v);
                if bx >= 0.0 && by >= 0.0 && bx <= cw as f32 - 1.0 && by <= ch as f32 - 1.0 {
                    let i = y * cw + x;
                    s += ta[0].v[i] * tb[0].smooth(bx, by) + ta[1].v[i] * tb[1].smooth(bx, by);
                    n += 1.0;
                }
            }
        }
        if n < 0.45 * (cw * ch) as f32 { f32::MIN } else { s / n * (0.6 + 0.4 * n / (cw * ch) as f32) }
    };
    let mut best = (whole(1.0, 0.0, 0.0) * 1.05, 1.0f32, 0.0f32, 0.0f32);
    for z in [0.71f32, 0.76, 0.82, 0.88, 0.94, 1.0, 1.06, 1.13, 1.21, 1.3, 1.4] {
        for v in -(ch as i32) / 4..=ch as i32 / 4 {
            for u in -(cw as i32) / 4..=cw as i32 / 4 {
                let s = whole(z, u as f32, v as f32);
                if s > best.0 {
                    best = (s, z, u as f32, v as f32);
                }
            }
        }
    }
    let (_, z, u0, v0) = best;
    let mut fu = Map::new(cw, ch, |x, _| (x as f32 - mid.0) * (z - 1.0) + u0);
    let mut fv = Map::new(cw, ch, |_, y| (y as f32 - mid.1) * (z - 1.0) + v0);

    // Then every spot on its own, taking good answers over from its neighbours.
    let mut sure = Map::new(cw, ch, |_, _| 0.0);
    let mut score = 0.0;
    for n in [3, 2, 1] {
        let (lw, lh) = level(n);
        let (ta, tb) = (traits(a, lw, lh), traits(b, lw, lh));
        let (kx, ky) = (lw as f32 / fu.w as f32, lh as f32 / fu.h as f32);
        let grow = |m: &Map, k: f32| Map::new(lw, lh, |x, y| m.smooth((x as f32 + 0.5) / kx - 0.5, (y as f32 + 0.5) / ky - 0.5) * k);
        (fu, fv) = (grow(&fu, kx), grow(&fv, ky));
        let r = if n == 3 { 3 } else { 4 };
        for turn in 0..2 {
            for i in 0..lw * lh {
                let i = if turn == 0 { i } else { lw * lh - 1 - i };
                let (x, y) = ((i % lw) as i32, (i / lw) as i32);
                let side = if turn == 0 { -1 } else { 1 };
                let mut best = (cost(&ta, &tb, x, y, fu.v[i], fv.v[i], r) * 0.98, fu.v[i], fv.v[i]);
                let near = [(side, 0), (0, side)].map(|(dx, dy)| (fu.at(x + dx, y + dy), fv.at(x + dx, y + dy)));
                let step = if turn == 0 { 1.0 } else { 0.5 };
                let (u, v) = (fu.v[i], fv.v[i]);
                for (u, v) in near.into_iter().chain([(u + step, v), (u - step, v), (u, v + step), (u, v - step)]) {
                    let c = cost(&ta, &tb, x, y, u, v, r);
                    if c < best.0 {
                        best = (c, u, v);
                    }
                }
                (fu.v[i], fv.v[i]) = (best.1, best.2);
            }
        }
        // Sure where there is something to hold on to and it fits. Plain areas follow their surroundings.
        let hit = Map::new(lw, lh, |x, y| {
            let i = y * lw + x;
            let (bx, by) = (x as f32 + fu.v[i], y as f32 + fv.v[i]);
            ta[0].v[i] * tb[0].smooth(bx, by) + ta[1].v[i] * tb[1].smooth(bx, by)
        }).mean(4);
        let own = |t: &Trait| t[0].with(&t[1], |a, b| a * a + b * b);
        let (sa, sb) = (own(&ta).mean(4), {
            let s = own(&tb);
            Map::new(lw, lh, |x, y| s.smooth(x as f32 + fu.v[y * lw + x], y as f32 + fv.v[y * lw + x])).mean(4)
        });
        let fit = hit.with(&sa.with(&sb, |a, b| (a * b).sqrt()), |h, s| h / (s + 0.05));
        score = {
            let (s, n) = fit.v.iter().zip(&sa.v).fold((0.0, 0.0), |(s, n), (f, w)| (s + f * w.min(2.0), n + w.min(2.0)));
            s / n.max(1e-6)
        };
        let weight = fit.with(&sa, |f, s| (f.max(0.0).powi(2) * s.min(1.5)) + 1e-4);
        let r = (lw / 40).max(2);
        let all = weight.blur(r);
        let even = |m: &Map| m.with(&weight, |a, b| a * b).blur(r).with(&all, |a, b| a / b);
        (fu, fv) = (even(&fu), even(&fv));
        sure = fit;
    }
    let (lw, lh) = (fu.w, fu.h);
    let out = (0..w * h)
        .map(|i| {
            let (x, y) = (((i % w) as f32 + 0.5) * lw as f32 / w as f32 - 0.5, ((i / w) as f32 + 0.5) * lh as f32 / h as f32 - 0.5);
            [2.0 * fu.smooth(x, y) / lw as f32, 2.0 * fv.smooth(x, y) / lh as f32, sure.smooth(x, y), 0.0].map(|v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16)
        })
        .collect();
    (out, score)
}

/// Above this, shapes can be moved into place without anyone wondering where they went.
pub const MATCHED: f32 = 0.62;
/// Below this, a picture has so little detail that folds in it show well.
const CALM: f32 = 0.025;

/// What suits two pictures best, what does if nothing in them is to be moved, and why.
pub fn suggest(t: &Traits) -> (Turn, Turn, Why) {
    let [la, lb] = t.light;
    let (plain, why) = match () {
        _ if t.apart < 0.012 => return (Turn::Rings, Turn::Rings, Why::Same), // the same picture has nowhere to move
        _ if la - lb > 0.15 => (Turn::Glow, Why::Dusk),
        _ if lb - la > 0.15 => (Turn::Glow, Why::Dawn),
        _ if t.busy[0].min(t.busy[1]) > 0.05 => (Turn::Grains, Why::Busy),
        _ if t.near > 0.02 => (Turn::Flight, Why::Near),
        _ if t.busy[0].max(t.busy[1]) < CALM => (Turn::Silk, Why::Calm),
        _ => (Turn::Flight, Why::Unlike),
    };
    match () {
        _ if t.marked => (Turn::Travel, plain, Why::Marked),
        _ if t.alike > MATCHED => (Turn::Match, plain, Why::Scene),
        _ if t.trust >= crate::travel::TRUSTED => (Turn::Travel, plain, Why::Things),
        _ if t.fit > 0.6 => (Turn::Shape, plain, if t.lines == [true; 2] { Why::Horizons } else { Why::Shapes }),
        _ => (plain, plain, why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bright, uneven discs on pure black.
    fn night(w: u32, h: u32, discs: &[(f32, f32, f32)]) -> Img {
        let px = (0..w * h).flat_map(|i| {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            // Fading towards the edge, as a lit ball does, so faint and strong outlines are close together.
            let v = discs.iter().map(|d| (1.0 - (x - d.0).hypot(y - d.1) / d.2).max(0.0)).fold(0.0, f32::max);
            let v = (v.sqrt() * (90.0 + 150.0 * hash(i / 3 + i / w / 3 * 977))) as u8;
            [v, v, v, 255]
        }).collect();
        Img { w, h, px }
    }

    #[test]
    fn marks_are_kept_and_old_lines_still_read() {
        let old = "0000000000000001.50 0000000000000002.20 silk";
        let p = Pics::parse(old).unwrap();
        assert!(p.marks == [None; MARKS] && p.text() == old, "{}", p.text());
        let q = Pics { marks: [Some([0, 10, 999, 1000]), Some([1, 2, 3, 4]), None, None], ..p };
        assert_eq!(Pics::parse(&q.text()), Some(q));
        assert!(!p.same_work(&q) && p.same_work(&Pics { turn: None, ..p }));
        for bad in ["1,2,3", "1,2,3,1001", "x", "1,2,3,4;1,2,3,4;1,2,3,4;1,2,3,4;1,2,3,4", "nan,1,1,1"] {
            assert_eq!(Pics::parse(&format!("{old} {bad}")), Some(p), "{bad}: the pictures stay");
        }
    }

    /// Running sums drift by a hair, and a mean just below zero under a square root made `alike` not a number, so
    /// Match never played for pictures with large black areas.
    #[test]
    fn black_areas_are_only_black() {
        let m = Map::new(200, 40, |x, y| if x < 60 { (-40.0 * hash((y * 200 + x) as u32)).exp() } else { 0.0 });
        for r in [1, 4, 12] {
            assert!(m.mean(r).v.iter().all(|v| *v >= 0.0), "a mean is never below the smallest value, radius {r}");
        }
        let (a, b) = (night(640, 360, &[(320.0, 380.0, 300.0), (180.0, 100.0, 24.0)]), night(640, 360, &[(60.0, 300.0, 200.0), (430.0, 180.0, 60.0)]));
        for (a, b) in [(&a, &b), (&b, &a), (&a, &a), (&night(640, 360, &[]), &b), (&b, &night(640, 360, &[]))] {
            let m = maps(a, b);
            assert!((0.0..=1.0).contains(&m.alike), "{}", m.alike);
        }
    }
}
