//! The user's own pictures on this PC: copies in our own folder, no bigger than the screens need, and what was worked
//! out for the pair in use, ready to go to the GPU without decoding or thinking. No GPU here.
use crate::alive::Alive;
use crate::blend::{Blend, Why};
use crate::depth::{end, Given};
use crate::pair::{self, Img, Map, Maps, Pic, Pics, Turn};
use crate::palette::save_png;
use crate::travel::{self, Scene};
use crate::{log, settings, win};
use std::hash::Hasher;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;

/// More would not fit into memory on a small PC. The biggest phone cameras have 200 million.
const MOST_PIXELS: u64 = 210_000_000;
/// How far a picture may stick out over the screens on its long side, in screens.
const LONGEST: u32 = 3;
/// Goes up when anything in the file changes, and `name` with it.
const MAGIC: &[u8; 8] = b"SeguePr6";

pub fn dir() -> PathBuf {
    log::dir().join("pictures")
}

pub fn file(id: u64) -> PathBuf {
    dir().join(format!("{id:016x}.png"))
}

/// Every size a picture is needed in, the main screen first.
pub fn sizes() -> Vec<(u32, u32)> {
    let mut all = win::monitors();
    all.sort_by_key(|m| (m.rect.l, m.rect.t) != (0, 0));
    distinct(all.iter().map(|m| (m.rect.w() as u32, m.rect.h() as u32)))
}

pub fn distinct(all: impl Iterator<Item = (u32, u32)>) -> Vec<(u32, u32)> {
    let mut v = vec![];
    all.for_each(|s| if !v.contains(&s) { v.push(s) });
    v
}

/// How much a picture has to grow to cover all `screens`.
fn growth((w, h): (u32, u32), screens: &[(u32, u32)]) -> f64 {
    screens.iter().map(|s| (s.0 as f64 / w as f64).max(s.1 as f64 / h as f64)).fold(0.0, f64::max)
}

/// The size that covers all `screens`, whichever part is chosen later.
pub fn cover((w, h): (u32, u32), screens: &[(u32, u32)]) -> (u32, u32) {
    let k = growth((w, h), screens);
    let most = |f: fn(&(u32, u32)) -> u32| screens.iter().map(f).max().unwrap_or(1) * LONGEST;
    let fit = |n: u32, most: u32| ((n as f64 * k - 0.01).ceil() as u32).clamp(1, most);
    (fit(w, most(|s| s.0)), fit(h, most(|s| s.1)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Copied {
    pub id: u64,
    /// Too few pixels to look sharp.
    pub small: bool,
    pub layers: usize,
}

/// Take a copy of a picture. The original is not needed after this.
pub fn import(path: &Path, screens: &[(u32, u32)]) -> Result<Copied> {
    let size = pair::size_of(path)?;
    if size.0 as u64 * size.1 as u64 > MOST_PIXELS {
        return Err(Error::new(E_OUTOFMEMORY, "too many pixels"));
    }
    let out = cover(size, screens);
    let i = pair::load(path, out, (0.5, 0.5))?;
    Ok(Copied { id: keep(&[("", &i)])?, small: growth(size, screens) > 2.0, layers: 1 })
}

/// Save these under a name made of what is in them. The first one is the picture itself and comes last, so that it is
/// never there without the others.
fn keep(all: &[(&str, &Img)]) -> Result<u64> {
    let mut h = std::hash::DefaultHasher::new();
    all.iter().for_each(|(_, i)| {
        h.write_u32(i.w);
        h.write(&i.px);
    });
    let id = h.finish();
    if !file(id).exists() {
        std::fs::create_dir_all(dir())?;
        for (what, i) in all.iter().rev() {
            let to = dir().join(format!("{id:016x}{what}.png"));
            let tmp = to.with_extension(format!("{}.tmp", std::process::id()));
            save_png(&tmp, i.w, i.h, &i.px)?;
            std::fs::rename(&tmp, &to)?;
        }
    }
    Ok(id)
}

/// What belongs to a picture made of layers: how near everything is, and the picture without the layer in front.
const NEAR: &str = "-near";
const BEHIND: &str = "-behind";
/// More layers than anybody draws, and each of them takes time.
const MOST_LAYERS: usize = 16;

/// Several files that lie on top of each other: all but one of them can be seen through.
pub fn are_layers(files: &[PathBuf]) -> bool {
    let clear = |f: &PathBuf| pair::layer(f, (96, 96), (0.5, 0.5)).is_ok_and(|i| i.px.as_chunks::<4>().0.iter().any(|p| p[3] < 250));
    (2..=MOST_LAYERS).contains(&files.len()) && files.iter().filter(|f| !clear(f)).count() <= 1
}

/// Take a copy of a picture made of layers, from back to front. They are put together once, and where each of them was
/// is kept beside it.
pub fn import_layers(files: &[PathBuf], screens: &[(u32, u32)]) -> Result<Copied> {
    let size = pair::size_of(files.first().ok_or(E_INVALIDARG)?)?;
    for f in files {
        if pair::size_of(f)? != size {
            return Err(Error::new(ERROR_BAD_LENGTH.to_hresult(), "layers of different sizes"));
        }
    }
    if size.0 as u64 * size.1 as u64 > MOST_PIXELS {
        return Err(Error::new(E_OUTOFMEMORY, "too many pixels"));
    }
    let out = cover(size, screens);
    let mut all = pair::load(&files[0], out, (0.5, 0.5))?;
    let mut behind = all.clone();
    let mut near = Img { px: [0, 0, 0, 255].repeat(all.w as usize * all.h as usize), ..all };
    for (k, f) in files.iter().enumerate().skip(1) {
        let l = pair::layer(f, out, (0.5, 0.5))?;
        let n = (k * 255 / (files.len() - 1)) as u8;
        // The soft edge of something solid belongs to it. Haze does not hide what it lies over.
        let w = l.w as usize;
        let solid = end(&Map::new(w, l.h as usize, |x, y| (l.px[(y * w + x) * 4 + 3] > 127) as i32 as f32), (l.h as usize / 180).max(2), f32::max);
        let spots = all.px.as_chunks_mut::<4>().0.iter_mut().zip(behind.px.as_chunks_mut::<4>().0).zip(near.px.as_chunks_mut::<4>().0);
        for ((((a, b), d), c), s) in spots.zip(l.px.as_chunks::<4>().0).zip(&solid.v) {
            let over = |under: [u8; 4]| [0, 1, 2, 3].map(|i| if i == 3 { 255 } else { (c[i] as u32 + (under[i] as u32 * (255 - c[3] as u32) + 127) / 255).min(255) as u8 });
            if c[3] > 127 || c[3] > 4 && *s > 0.0 {
                // From here on this is what can be seen, and what was there lies behind it.
                (*b, d[1], d[0]) = (*a, d[0], n);
            } else if c[3] > 0 {
                *b = over(*b);
            }
            *a = over(*a);
        }
    }
    Ok(Copied { id: keep(&[("", &all), (NEAR, &near), (BEHIND, &behind)])?, small: growth(size, screens) > 2.0, layers: files.len() })
}

/// What is known about the depth of this picture, if it came in layers.
fn given(p: Pic, size: (u32, u32)) -> Option<Given> {
    let at = p.pos as f32 / 100.0;
    let read = |what: &str| {
        let f = dir().join(format!("{:016x}{what}.png", p.id));
        f.exists().then(|| pair::load(&f, size, (at, at)).ok()).flatten()
    };
    Some(Given { near: read(NEAR)?, behind: read(BEHIND)? })
}

/// A copy of ours, cut for a screen.
pub fn cut(p: Pic, size: (u32, u32)) -> Result<Img> {
    let at = p.pos as f32 / 100.0;
    pair::load(&file(p.id), size, (at, at))
}

/// Everything about one pair for one size of screen.
pub struct Ready {
    pub a: Img,
    pub b: Img,
    pub maps: Maps,
}

/// `m` = the depth model was there, `g` = we guessed. So everything is worked out again once the model arrives.
/// The turn is not in the name: it changes nothing in here. Files of Segue 0.1.2 and before have no number, those of
/// 0.1.3 a `2`, those of 0.1.4 a `3`, those up to 0.1.6 a `4`, those of 0.1.7 a `5`. They are never taken for ready, and `tidy` removes them.
fn name(p: &Pics) -> String {
    named(p, crate::depth::have())
}

fn named(p: &Pics, model: bool) -> String {
    let marks: Vec<String> = p.marks.iter().flatten().map(|m| m.map(|v| v.to_string()).join("_")).collect();
    let by = if model { 'm' } else { 'g' };
    format!("ready-6-{by}-{}-{}-{}-", marks.join("+"), p.a.text(), p.b.text())
}

/// The user's marks as x and y in A and in B, 0..1 of what a screen of this size shows. Those outside it are left out.
fn spots(p: &Pics, size: (u32, u32)) -> Vec<[f32; 4]> {
    let part = |c: Pic| pair::size_of(&file(c.id)).ok().map(|own| (own, pair::crop(own, size, (c.pos as f32 / 100.0, c.pos as f32 / 100.0))));
    let (true, Some(a), Some(b)) = (p.marks[0].is_some(), part(p.a), part(p.b)) else { return vec![] };
    let on = |v: u16, own: u32, at: u32, len: u32| (v as f32 / 1000.0 * own as f32 - at as f32) / len as f32;
    p.marks.iter().flatten().map(|m| {
        let ((ow, oh), (x, y, w, h)) = a;
        let ((pw, ph), (u, v, k, l)) = b;
        [on(m[0], ow, x, w), on(m[1], oh, y, h), on(m[2], pw, u, k), on(m[3], ph, v, l)]
    }).filter(|m| m.iter().all(|v| (0.0..=1.0).contains(v))).collect()
}

/// Everything the shaders need for two pictures of this size.
pub fn work_out(p: &Pics, a: &Img, b: &Img) -> Maps {
    let (maps, scene) = std::thread::scope(|s| {
        let scene = s.spawn(|| {
            let (ga, gb) = (given(p.a, (a.w, a.h)), given(p.b, (b.w, b.h)));
            travel::scene_of(a, b, &spots(p, (a.w, a.h)), [ga.as_ref(), gb.as_ref()])
        });
        (pair::maps(a, b), scene.join())
    });
    match scene {
        Ok(s) => maps.with(s),
        Err(_) => maps,
    }
}

fn ready_file(p: &Pics, size: (u32, u32)) -> PathBuf {
    dir().join(format!("{}{}x{}.bin", name(p), size.0, size.1))
}

/// The best there is. Until the model has had a look, what we guessed will do.
fn found(p: &Pics, size: (u32, u32)) -> PathBuf {
    let all = [true, false].map(|m| dir().join(format!("{}{}x{}.bin", named(p, m), size.0, size.1)));
    all.iter().find(|f| f.exists()).unwrap_or(&all[0]).clone()
}

pub fn is_ready(p: &Pics, sizes: &[(u32, u32)]) -> bool {
    sizes.iter().all(|s| found(p, *s).exists())
}

/// And nothing could be worked out better by now.
pub fn is_best(p: &Pics, sizes: &[(u32, u32)]) -> bool {
    sizes.iter().all(|s| found(p, *s).exists() && (!crate::depth::have() || ready_file(p, *s).exists()))
}

fn raw<T: Copy>(v: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as _, size_of_val(v)) }
}

fn raw_mut<T: Copy>(v: &mut [T]) -> &mut [u8] {
    unsafe { std::slice::from_raw_parts_mut(v.as_mut_ptr() as _, size_of_val(v)) }
}

fn write(to: &Path, r: &Ready) -> std::io::Result<()> {
    let tmp = to.with_extension(format!("{}.tmp", std::process::id()));
    let m = &r.maps;
    let (alive, blend) = (m.alive.write(), m.blend.write());
    let head = [r.a.w, r.a.h, m.w, m.h, m.alike.to_bits(), m.turn as u32, m.plain as u32, m.scene.is_some() as u32, m.why as u32, blend.len() as u32, alive.len() as u32];
    let write = || {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(MAGIC)?;
        let scene = m.scene.as_ref().map(|s| s.write()).unwrap_or_default();
        [raw(&head), &r.b.px, &alive, &r.a.px, raw(&m.arrive), raw(&m.relief), raw(&m.shift), &blend, &scene].iter().try_for_each(|b| f.write_all(b))
    };
    let done = write().and_then(|_| std::fs::rename(&tmp, to));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

fn bad() -> std::io::Error {
    std::io::ErrorKind::InvalidData.into()
}

/// The first part of the file, which is all that the desktop needs to react: picture B, taken apart.
fn desk(f: &mut std::fs::File, size: (u32, u32)) -> std::io::Result<([u32; 11], Img, Alive)> {
    let (mut magic, mut head) = ([0u8; 8], [0u32; 11]);
    f.read_exact(&mut magic)?;
    f.read_exact(raw_mut(&mut head))?;
    let (w, h, own) = (head[0], head[1], head[10] as u64);
    let px = w as u64 * h as u64 * 4;
    // Checked against the file before anything is set aside for it. Half as big: the cut-outs, the background, how near
    // everything is and what lies behind.
    if &magic != MAGIC || (w, h) != size || f.metadata()?.len() < 52 + 2 * px + own || own > px * 13 / 16 + 256 {
        return Err(bad());
    }
    let mut b = Img { w, h, px: vec![0u8; px as usize] };
    f.read_exact(&mut b.px)?;
    let mut v = vec![0u8; own as usize];
    f.read_exact(&mut v)?;
    Ok((head, b, Alive::read(&v).ok_or_else(bad)?))
}

/// `want`: also read what Travel needs, for a pair with this turn. It is big, and nothing else uses it.
fn parse(f: &mut std::fs::File, size: (u32, u32), want: Option<Option<Turn>>) -> std::io::Result<Ready> {
    let (head, b, alive) = desk(f, size)?;
    let [w, h, mw, mh, alike, best, plain, more, why, extra, own] = head;
    let turn = |n: u32| Turn::ALL.get(n as usize).copied().ok_or_else(bad);
    let (px, spots) = (w as u64 * h as u64 * 4, mw as u64 * mh as u64);
    // Checked against the file before anything is set aside for it.
    if spots == 0 || spots > 1 << 20 || !f32::from_bits(alike).is_finite() {
        return Err(bad());
    }
    let (all, plain_part) = (f.metadata()?.len(), 52 + 2 * px + 24 * spots + extra as u64 + own as u64);
    // The cut-outs are at most four channels of both, the backgrounds a quarter of both.
    if extra as u64 > 3 * px + (1 << 20) || all < plain_part || (more == 0) != (all == plain_part) || all > plain_part + 3 * px + (1 << 16) {
        return Err(bad());
    }
    let mut a = Img { w, h, px: vec![0u8; px as usize] };
    f.read_exact(&mut a.px)?;
    let (mut arrive, mut relief, mut shift) = (vec![[0u16; 4]; spots as usize], vec![[0u16; 4]; spots as usize], vec![[0i16; 4]; spots as usize]);
    f.read_exact(raw_mut(&mut arrive))?;
    f.read_exact(raw_mut(&mut relief))?;
    f.read_exact(raw_mut(&mut shift))?;
    let mut v = vec![0u8; extra as usize];
    f.read_exact(&mut v)?;
    let blend = Blend::read(&v).filter(|(_, rest)| rest.is_empty()).ok_or_else(bad)?.0;
    let wanted = want.is_none_or(|t| t == Some(Turn::Travel) || t.is_none() && best == Turn::Travel as u32);
    let scene = if more > 0 && wanted {
        let mut v = vec![];
        f.read_to_end(&mut v)?;
        Some(Box::new(Scene::read(&v).ok_or_else(bad)?))
    } else {
        None
    };
    Ok(Ready { a, b, maps: Maps { w: mw, h: mh, arrive, relief, shift, alike: f32::from_bits(alike), turn: turn(best)?, plain: turn(plain)?, why: Why::ALL.get(why as usize).copied().ok_or_else(bad)?, traits: Default::default(), lines: Default::default(), blend: Box::new(blend), alive: Box::new(alive), scene } })
}

/// What was worked out before. A file that makes no sense is thrown away, so it gets worked out again.
pub fn read(p: &Pics, size: (u32, u32)) -> Result<Ready> {
    take(p, size, None)
}

/// The same with only what playing it takes.
pub fn read_to_play(p: &Pics, size: (u32, u32)) -> Result<Ready> {
    take(p, size, Some(p.turn))
}

/// Only what the desktop needs to react by itself.
pub fn read_alive(p: &Pics, size: (u32, u32)) -> Result<(Img, Alive)> {
    open(p, size, |f| desk(f, size).map(|(_, b, a)| (b, a)))
}

fn take(p: &Pics, size: (u32, u32), want: Option<Option<Turn>>) -> Result<Ready> {
    open(p, size, |f| parse(f, size, want))
}

fn open<T>(p: &Pics, size: (u32, u32), read: impl FnOnce(&mut std::fs::File) -> std::io::Result<T>) -> Result<T> {
    let path = found(p, size);
    let r = std::fs::File::open(&path).and_then(|mut f| read(&mut f));
    if r.as_ref().is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound) {
        log!("pictures: {} is damaged", path.display());
        let _ = std::fs::remove_file(&path);
    }
    Ok(r?)
}

/// The same, worked out now if need be.
pub fn prepare(p: &Pics, size: (u32, u32)) -> Result<Ready> {
    if is_best(p, &[size]) {
        if let Ok(r) = read(p, size) {
            return Ok(r);
        }
    }
    let a = cut(p.a, size)?;
    let b = if p.a == p.b { a.clone() } else { cut(p.b, size)? };
    let maps = work_out(p, &a, &b);
    let r = Ready { a, b, maps };
    write(&ready_file(p, size), &r)?;
    clear_ready(p);
    Ok(r)
}

/// Only the pair in use is kept ready, and `but`, which is about to be.
fn clear_ready(but: &Pics) {
    let mut keep = vec![name(but)];
    // The one in use may still have to do with what we guessed.
    keep.extend(settings::get().pair.filter(|p| !p.same_work(but)).into_iter().flat_map(|p| [true, false].map(|m| named(&p, m))));
    each(|n| n.starts_with("ready-") && n.ends_with(".bin") && !keep.iter().any(|k| n.starts_with(k)));
}

fn each(unwanted: impl Fn(&str) -> bool) {
    for f in std::fs::read_dir(dir()).into_iter().flatten().flatten() {
        // Somebody may still be writing it.
        let old = || f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|d| d.as_secs() > 3600));
        let name = f.file_name().to_string_lossy().into_owned();
        if unwanted(&name) && (!name.ends_with(".tmp") || old()) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// Throw away copies that neither the settings nor a preset use any more, and whatever a crash left behind.
pub fn tidy() {
    let used: Vec<Pics> = settings::presets().iter().filter_map(|p| p.pair).chain(settings::get().pair).collect();
    let pictures: Vec<String> = used.iter().flat_map(|p| [p.a.id, p.b.id]).flat_map(|id| ["", NEAR, BEHIND].map(|what| format!("{id:016x}{what}.png"))).collect();
    let ready: Vec<String> = settings::get().pair.iter().flat_map(|p| [true, false].map(|m| named(p, m))).collect();
    each(|n| {
        let ours = n.starts_with("ready-") || n.ends_with(".tmp") || n.strip_suffix(".png").is_some_and(|n| n.trim_end_matches(NEAR).trim_end_matches(BEHIND).len() == 16);
        ours && !pictures.iter().any(|p| p == n) && !(n.ends_with(".bin") && ready.iter().any(|r| n.starts_with(r)))
    });
}

/// `segue --pictures <pair> <w>x<h> ...`: the work is done in a process of its own, so its memory goes with it.
pub fn work(args: &[String]) -> Result<()> {
    let p = args.first().and_then(|a| Pics::parse(a)).ok_or(E_INVALIDARG)?;
    unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED).ok()? };
    for s in &args[1..] {
        let size = s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).filter(|s: &(u32, u32)| s.0 > 0 && s.1 > 0).ok_or(E_INVALIDARG)?;
        let t = win::now_ms();
        let r = prepare(&p, size)?;
        log!("pictures: ready for {s} in {:.0} ms, alike {:.2}, trust {:.2}, {}", win::now_ms() - t, r.maps.alike, r.maps.scene.as_ref().map_or(0.0, |s| s.trust), r.maps.told(p.turn));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;
    use windows::Win32::System::Com::*;

    const SCREEN: (u32, u32) = (320, 180);

    fn alone() -> MutexGuard<'static, ()> {
        let one = log::ONE.lock().unwrap_or_else(|e| e.into_inner());
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        for f in ["settings.txt", "presets.txt"] {
            let _ = std::fs::remove_file(log::dir().join(f));
        }
        let _ = std::fs::remove_dir_all(dir());
        one
    }

    fn sample(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pictures").join(name)
    }

    /// A picture of this size whose colour tells where it is: red grows to the right, green downwards.
    fn made((w, h): (u32, u32), name: &str) -> PathBuf {
        let px: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |x| [90, (y * 255 / h) as u8, (x * 255 / w) as u8, 255])).collect();
        let _ = std::fs::create_dir_all(log::dir());
        let p = log::dir().join(name);
        save_png(&p, w, h, &px).unwrap();
        p
    }

    fn pic(id: u64, pos: u32) -> Pic {
        Pic { id, pos }
    }

    fn at(i: &Img, x: f32, y: f32) -> [u8; 3] {
        let n = ((y * i.h as f32) as usize * i.w as usize + (x * i.w as f32) as usize) * 4;
        [i.px[n + 2], i.px[n + 1], i.px[n]]
    }

    fn near(a: [u8; 3], b: [u8; 3], by: u8) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= by)
    }

    #[test]
    fn every_kind_of_file() {
        let _one = alone();
        let (red, blue) = ([200, 30, 30], [30, 60, 200]);
        let get = |n: &str| cut(pic(import(&sample(n), &[SCREEN]).unwrap_or_else(|e| panic!("{n}: {e}")).id, 50), SCREEN).unwrap();
        // Windows reads WebP through an extension. On Windows Server it is missing or does not start.
        if import(&sample("plain.webp"), &[SCREEN]).is_err_and(|e| [0x8898_2F50, 0x8898_2F8B].contains(&(e.code().0 as u32))) {
            println!("SKIPPED: this Windows cannot read WebP");
        } else {
            let i = get("plain.webp");
            assert!(near(at(&i, 0.2, 0.5), red, 2) && near(at(&i, 0.8, 0.5), blue, 2), "WebP");
        }
        let i = get("turned.jpg");
        assert!(near(at(&i, 0.5, 0.1), red, 12) && near(at(&i, 0.5, 0.9), blue, 12), "a photo taken with the phone upright: {:?} {:?}", at(&i, 0.5, 0.1), at(&i, 0.5, 0.9));
        let i = get("clear.png");
        assert!(near(at(&i, 0.5, 0.5), [250, 200, 40], 3), "transparent");
        assert!(i.px.as_chunks::<4>().0.iter().all(|p| p[3] == 255), "no hole is left");
        let i = get("wide-colours.png");
        assert!(near(at(&i, 0.5, 0.5), [215, 43, 52], 8), "read with its own colours: {:?}", at(&i, 0.5, 0.5));
        assert!(near(at(&get("grey.gif"), 0.5, 0.5), [90; 3], 2));
        for bad in ["cut.jpg", "text.png", "is not there.jpg"] {
            assert!(import(&sample(bad), &[SCREEN]).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_shape_and_size() {
        let _one = alone();
        let ok = |p: &Path| import(p, &[SCREEN]).unwrap();
        for (size, small) in [((1, 1), true), ((3, 2000), true), ((2000, 3), true), ((100, 60), true), ((320, 180), false), ((900, 1600), false), ((3440, 1440), false)] {
            let c = ok(&made(size, "shape.png"));
            assert_eq!(c.small, small, "{size:?}");
            let (w, h) = pair::size_of(&file(c.id)).unwrap();
            assert!(w >= SCREEN.0 && h >= SCREEN.1 && w <= SCREEN.0 * LONGEST && h <= SCREEN.1 * LONGEST, "{size:?} is kept as {w}x{h}");
            for pos in [0, 50, 100] {
                let i = cut(pic(c.id, pos), SCREEN).unwrap();
                assert_eq!((i.w, i.h, i.px.len()), (SCREEN.0, SCREEN.1, 320 * 180 * 4));
            }
        }
        // The position chooses the part, and nothing is stretched.
        let tall = ok(&made((900, 1600), "tall.png")).id;
        let green = |pos| at(&cut(pic(tall, pos), SCREEN).unwrap(), 0.5, 0.5)[1];
        assert!(green(0) < 60 && green(50).abs_diff(127) < 6 && green(100) > 195);
        // The same picture twice is one file, whatever it was called.
        assert_eq!(ok(&made((900, 1600), "again.png")).id, tall);
        let same = ok(&made(SCREEN, "same.png")).id;
        let (i, own) = (cut(pic(same, 50), SCREEN).unwrap(), made(SCREEN, "same.png"));
        assert!(i.px == pair::load(&own, SCREEN, (0.5, 0.5)).unwrap().px, "a picture that fits is not touched");
    }

    #[test]
    fn a_huge_picture() {
        let _one = alone();
        let c = import(&made((12_000, 9_000), "huge.png"), &[(1920, 1080)]).unwrap();
        assert_eq!(pair::size_of(&file(c.id)).unwrap(), (1920, 1440));
        let _ = std::fs::remove_file(log::dir().join("huge.png"));
        // A header that promises 60000 x 60000 pixels.
        let mut png = std::fs::read(sample("clear.png")).unwrap();
        png[16..24].copy_from_slice(&[0, 0, 0xEA, 0x60, 0, 0, 0xEA, 0x60]);
        let crc = png[12..29].iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
        png[29..33].copy_from_slice(&(!crc).to_be_bytes());
        let p = log::dir().join("bomb.png");
        std::fs::write(&p, png).unwrap();
        assert_eq!(import(&p, &[SCREEN]).unwrap_err().code(), E_OUTOFMEMORY);
    }

    /// Three layers, given in the wrong order on purpose where the studio sorts them.
    #[test]
    fn layers_become_one_picture_that_knows_its_depth() {
        let _one = alone();
        let files = ["layer 1.png", "layer 2.png", "layer 10.png"].map(sample);
        let mut mixed = [&files[2], &files[0], &files[1]].map(Clone::clone).to_vec();
        mixed.sort_by(|a, b| win::by_name(&a.to_string_lossy(), &b.to_string_lossy()));
        assert_eq!(mixed, files);
        assert!(are_layers(&files) && !are_layers(&files[..1]) && !are_layers(&[sample("turned.jpg"), sample("wide-colours.png")]));
        let size = (480, 270);
        let c = import_layers(&files, &[size]).unwrap();
        assert_eq!((c.layers, import_layers(&files, &[size]).unwrap().id), (3, c.id));
        let (all, g) = (cut(pic(c.id, 50), size).unwrap(), given(pic(c.id, 50), size).unwrap());
        let at = |i: &Img, x: u32, y: u32| -> [u8; 3] { i.px[((y * i.w + x) * 4) as usize..][..3].try_into().unwrap() };
        let is = |a: [u8; 3], b: [u8; 3]| (0..3).all(|n| a[n].abs_diff(b[n]) < 14);
        let (tree, trunk, hill) = ([48, 70, 36], [26, 28, 40], [130, 80, 90]);
        assert!(is(at(&all, 124, 70), tree) && is(at(&all, 124, 215), trunk) && is(at(&all, 15, 196), hill), "{:?} {:?} {:?}", at(&all, 124, 70), at(&all, 124, 215), at(&all, 15, 196));
        assert_eq!([(124, 70), (15, 196), (400, 20)].map(|(x, y)| at(&g.near, x, y)[0]), [255, 128, 0].map(|v: u8| if v == 128 { 127 } else { v }));
        assert!(is(at(&g.behind, 124, 196), hill) && at(&g.near, 124, 196)[1] == 127, "the hill goes on behind the trunk");
        assert!(!is(at(&g.behind, 124, 70), tree) && at(&g.near, 124, 70)[1] == 0, "and the sky behind the leaves");
        // All the way to what the shader gets, where nothing is a guess.
        let p = Pics { a: pic(c.id, 50), b: pic(c.id, 50), turn: None, marks: Default::default() };
        let r = prepare(&p, size).unwrap();
        let d = r.maps.alive.deep.as_ref().unwrap();
        let n = |x: usize, y: usize| y / 2 * d.w as usize + x / 2;
        assert!((d.room, d.near[n(124, 70)], d.near[n(400, 20)], d.fill[n(124, 196)][3]) == (1.0, 255, 0, 127));
        // Clearing up knows what belongs together.
        settings::change(|s| s.pair = Some(p));
        tidy();
        assert_eq!(std::fs::read_dir(dir()).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with(&format!("{:016x}", c.id))).count(), 3);
        settings::change(|s| s.pair = None);
        tidy();
        assert!(!file(c.id).exists() && given(pic(c.id, 50), size).is_none());
        let odd = import_layers(&[files[0].clone(), sample("clear.png")], &[size]).unwrap_err();
        assert_eq!(odd.code(), ERROR_BAD_LENGTH.to_hresult());
    }

    #[test]
    fn what_was_worked_out_is_kept_and_checked() {
        let _one = alone();
        let a = import(&made((640, 360), "a.png"), &[SCREEN]).unwrap().id;
        let b = import(&sample("wide-colours.png"), &[SCREEN]).unwrap().id;
        let p = Pics { a: pic(a, 50), b: pic(b, 0), turn: Some(Turn::Silk), marks: Default::default() };
        assert!(!is_ready(&p, &[SCREEN]));
        let new = prepare(&p, SCREEN).unwrap();
        assert!(is_ready(&p, &[SCREEN]) && !is_ready(&p, &[SCREEN, (300, 200)]));
        let old = read(&p, SCREEN).unwrap();
        assert!(old.a.px == new.a.px && old.b.px == new.b.px && old.maps.shift == new.maps.shift && old.maps.relief == new.maps.relief && old.maps.arrive == new.maps.arrive);
        assert_eq!((old.maps.turn, old.maps.plain, old.maps.alike), (new.maps.turn, new.maps.plain, new.maps.alike));
        assert!(is_ready(&Pics { turn: None, ..p }, &[SCREEN]), "another transition needs no work");
        // Cut short, as after a full disk.
        let f = ready_file(&p, SCREEN);
        let all = std::fs::read(&f).unwrap();
        std::fs::write(&f, &all[..all.len() - 1]).unwrap();
        assert!(read(&p, SCREEN).is_err() && !f.exists());
        assert!(prepare(&p, SCREEN).is_ok() && f.exists());
        // The pictures taken apart come back as they were, but only for who needs them.
        let (one, two) = (new.maps.scene.as_ref().unwrap().write(), read(&p, SCREEN).unwrap().maps.scene.unwrap().write());
        assert!(one == two);
        assert!(read_to_play(&p, SCREEN).unwrap().maps.scene.is_none() && read_to_play(&Pics { turn: Some(Turn::Travel), ..p }, SCREEN).unwrap().maps.scene.is_some());
        let mut bad = one.clone();
        bad[8..12].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Scene::read(&one).is_some() && Scene::read(&bad).is_none() && Scene::read(&one[..one.len() - 1]).is_none());
        // A number that is none must not get to the choice of a transition.
        let mut all = std::fs::read(&f).unwrap();
        all[24..28].copy_from_slice(&f32::NAN.to_le_bytes());
        std::fs::write(&f, &all).unwrap();
        assert!(read(&p, SCREEN).is_err() && !f.exists());
        // Files of 0.1.2 do not count as ready. They are made again, and the old ones go.
        let old = dir().join(format!("ready-{}-{}-320x180.bin", p.a.text(), p.b.text()));
        std::fs::write(&old, b"SeguePr1 and so on").unwrap();
        assert!(!is_ready(&p, &[SCREEN]));
        settings::change(|s| s.pair = Some(p));
        assert!(prepare(&p, SCREEN).is_ok() && is_ready(&p, &[SCREEN]));
        tidy();
        assert!(!old.exists() && f.exists());
        // What the user says about the things in them is other work.
        assert!(!is_ready(&Pics { marks: [Some([500, 500, 400, 400]), None, None, None], ..p }, &[SCREEN]));
        // Another pair takes its place unless this one is in use.
        let q = Pics { a: p.b, b: p.a, turn: None, marks: Default::default() };
        settings::change(|s| s.pair = Some(p));
        prepare(&q, SCREEN).unwrap();
        assert!(is_ready(&p, &[SCREEN]) && is_ready(&q, &[SCREEN]));
        settings::change(|s| s.pair = Some(q));
        prepare(&q, SCREEN).unwrap();
        tidy();
        assert!(!is_ready(&p, &[SCREEN]) && is_ready(&q, &[SCREEN]));
        // Copies stay as long as anything uses them.
        settings::change(|s| s.pair = Some(Pics { a: p.a, b: p.a, turn: None, marks: Default::default() }));
        tidy();
        assert!(file(a).exists() && !file(b).exists() && !is_ready(&q, &[SCREEN]));
        std::fs::write(dir().join("mine.png"), "x").unwrap();
        settings::change(|s| s.pair = None);
        tidy();
        assert!(!file(a).exists() && dir().join("mine.png").exists(), "only our own files go");
    }

    /// Any two pictures go through without a crash, and the ends are the pictures themselves.
    #[test]
    fn odd_pairs() {
        let _one = alone();
        let ids: Vec<u64> = [made((3, 2000), "o1.png"), made((1, 1), "o2.png"), sample("clear.png"), sample("grey.gif"), sample("turned.jpg")].iter().map(|p| import(p, &[SCREEN]).unwrap().id).collect();
        for a in &ids {
            for b in &ids {
                let r = prepare(&Pics { a: pic(*a, 50), b: pic(*b, 50), turn: None, marks: Default::default() }, SCREEN).unwrap();
                assert!((0.0..=1.0).contains(&r.maps.alike), "{}", r.maps.alike);
                if a == b {
                    assert_eq!((r.maps.turn, r.maps.play(Some(Turn::Match))), (Turn::Rings, Turn::Rings));
                }
                assert_ne!(r.maps.plain, Turn::Match);
            }
        }
    }

    /// What Windows shows on the lock screen, the first frame over it, the last frame and the picture left on the
    /// desktop are the same pixels.
    #[test]
    fn both_ends_are_exact() {
        use crate::engine::{Daytime, Engine, Look};
        let _one = alone();
        let ids = [import(&sample("turned.jpg"), &[SCREEN]).unwrap().id, import(&made((500, 500), "e.png"), &[SCREEN]).unwrap().id];
        for soft in [false, true] {
            let g = crate::gfx::Gfx::new(unsafe { windows::Win32::System::Threading::CreateEventW(None, false, false, None) }.unwrap(), soft).unwrap();
            for turn in Turn::ALL.map(Some).into_iter().chain([None]) {
                let p = Pics { a: pic(ids[0], 20), b: pic(ids[1], 70), turn, marks: Default::default() };
                let r = prepare(&p, SCREEN).unwrap();
                g.load(&p, &r.a, &r.b, &r.maps).unwrap();
                let paint = settings::Paint::pictures(p);
                let png = log::dir().join("lock-test.png");
                save_png(&png, SCREEN.0, SCREEN.1, &r.a.px).unwrap();
                let lock = pair::load(&png, SCREEN, (0.5, 0.5)).unwrap();
                assert!(g.capture(SCREEN, &paint, &Look::lock(Daytime::Any)).unwrap() == lock.px, "{turn:?} starts with the lock picture");
                assert!(g.capture(SCREEN, &paint, &Engine::new(0.0, false, Daytime::Any).still()).unwrap() == r.b.px, "{turn:?} ends with the desktop picture");
            }
            g.keep(&[]);
            assert!(!g.has(&Pics { a: pic(ids[0], 20), b: pic(ids[1], 70), turn: None, marks: Default::default() }, SCREEN));
        }
    }

    /// HEIC works where Windows has what it takes; there is no other way to find out.
    #[test]
    #[ignore = "depends on the PC"]
    fn heic() {
        use windows::Win32::Graphics::Imaging::*;
        let _one = alone();
        let p = log::dir().join("test.heic");
        let make = || unsafe {
            let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let s = f.CreateStream()?;
            s.InitializeFromFilename(&HSTRING::from(p.as_path()), GENERIC_WRITE.0)?;
            let e = f.CreateEncoder(&GUID_ContainerFormatHeif, std::ptr::null())?;
            e.Initialize(&s, WICBitmapEncoderNoCache)?;
            let mut fr = None;
            e.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
            let fr = fr.ok_or(E_POINTER)?;
            fr.Initialize(None)?;
            let d = f.CreateDecoderFromFilename(&HSTRING::from(made((640, 360), "h.png").as_path()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
            fr.WriteSource(&d, std::ptr::null())?;
            fr.Commit()?;
            e.Commit()
        };
        match make() {
            Err(e) => println!("this PC cannot write HEIC, so not tested: {e}"),
            Ok(()) => println!("HEIC: {:?}", import(&p, &[SCREEN])),
        }
    }
}
