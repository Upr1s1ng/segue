//! Plan B when Windows will not let us draw behind the icons: a still frame as the ordinary wallpaper.
//! The user's own wallpaper is written down first and put back as soon as it is no longer needed.
use crate::layout::Rect;
use crate::log;
use crate::palette::save_png;
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

const PREFIX: &str = "segue-still-";

fn saved() -> PathBuf {
    log::dir().join("wallpaper-original.txt")
}

fn shell() -> Result<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

unsafe fn text(p: PWSTR) -> String {
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as _));
    s
}

/// Connected monitors: id, position, picture.
fn monitors(dw: &IDesktopWallpaper) -> Result<Vec<(String, Rect, String)>> {
    let mut v = vec![];
    unsafe {
        for i in 0..dw.GetMonitorDevicePathCount()? {
            let id = text(dw.GetMonitorDevicePathAt(i)?);
            let h = HSTRING::from(&id);
            // Detached monitors stay listed but have no rectangle.
            if let (Ok(r), Ok(p)) = (dw.GetMonitorRECT(&h), dw.GetWallpaper(&h)) {
                v.push((id, Rect::new(r.left, r.top, r.right, r.bottom), text(p)));
            }
        }
    }
    Ok(v)
}

/// Same picture everywhere is a different setting from the same picture on each monitor, so keep it that way.
fn show(dw: &IDesktopWallpaper, pictures: &[(String, String)]) -> Result<()> {
    unsafe {
        match pictures {
            [(_, first), rest @ ..] if rest.iter().all(|p| p.1 == *first) => dw.SetWallpaper(None, &HSTRING::from(first)),
            _ => pictures.iter().try_for_each(|(id, p)| dw.SetWallpaper(&HSTRING::from(id), &HSTRING::from(p))),
        }?
    }
    settle(dw, pictures);
    Ok(())
}

/// Explorer changes the wallpaper a little later and names the old one until then. Whoever asks too early takes
/// our still for the user's own picture or the other way round, and quitting too early can stop the change.
fn settle(dw: &IDesktopWallpaper, pictures: &[(String, String)]) {
    let t = std::time::Instant::now();
    let done = |now: Vec<(String, Rect, String)>| pictures.iter().all(|(id, p)| now.iter().all(|(i, _, q)| i != id || q.eq_ignore_ascii_case(p)));
    while !monitors(dw).is_ok_and(done) {
        if t.elapsed().as_millis() > 3000 {
            log!("wallpaper: Windows has not taken it over after 3 s");
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    log!("wallpaper: taken over after {} ms", t.elapsed().as_millis());
}

/// `frames`: monitor position and its BGRA pixels.
pub fn set_still(frames: &[(Rect, Vec<u8>)]) -> Result<()> {
    let dw = shell()?;
    let mons = monitors(&dw)?;
    if !frames.iter().any(|(r, _)| mons.iter().any(|m| m.1 == *r)) {
        log!("wallpaper: none of these monitors is there, leaving it alone");
        return Ok(());
    }
    let dir = log::dir();
    std::fs::create_dir_all(&dir)?;
    if !saved().exists() {
        let fit = unsafe { dw.GetPosition()? }.0;
        let list: String = mons.iter().map(|(id, _, p)| format!("{id}\t{p}\n")).collect();
        std::fs::write(saved(), format!("{fit}\n{list}"))?;
    }
    // A new name each time: Explorer ignores a path it already shows.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let mut new = vec![];
    for (i, (r, px)) in frames.iter().enumerate() {
        let Some((id, ..)) = mons.iter().find(|m| m.1 == *r) else { continue };
        let file = dir.join(format!("{PREFIX}{stamp}-{i}.png"));
        save_png(&file, r.w() as u32, r.h() as u32, px)?;
        new.push((id.clone(), file.to_string_lossy().into_owned()));
    }
    show(&dw, &new)?;
    unsafe { dw.SetPosition(DWPOS_FILL)? };
    clean(&format!("{PREFIX}{stamp}"));
    Ok(())
}

/// Delete our old stills, except those starting with `keep`.
fn clean(keep: &str) {
    for f in std::fs::read_dir(log::dir()).into_iter().flatten().flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        if n.starts_with(PREFIX) && (keep.is_empty() || !n.starts_with(keep)) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// Put the user's wallpaper back, if a still of ours is up.
pub fn restore() -> Result<()> {
    let Ok(s) = std::fs::read_to_string(saved()) else { return Ok(()) };
    let dw = shell()?;
    let now = monitors(&dw)?;
    let mut lines = s.lines();
    let fit = lines.next().and_then(|l| l.parse().ok()).unwrap_or(DWPOS_FILL.0);
    // Only where our picture still is. Anything else was chosen by the user since.
    let back: Vec<_> = lines
        .filter_map(|l| l.split_once('\t'))
        .filter(|(id, _)| now.iter().any(|(i, _, p)| i == id && p.contains(PREFIX)))
        .map(|(id, was)| (id.to_string(), was.to_string()))
        .collect();
    if !back.is_empty() {
        if back.len() == now.len() {
            show(&dw, &back)?;
        } else {
            for (id, was) in &back {
                unsafe { dw.SetWallpaper(&HSTRING::from(id), &HSTRING::from(was))? };
            }
            settle(&dw, &back);
        }
        unsafe { dw.SetPosition(DESKTOP_WALLPAPER_POSITION(fit))? };
        log!("wallpaper: the user's own is back");
    }
    std::fs::remove_file(saved())?;
    clean("");
    Ok(())
}
