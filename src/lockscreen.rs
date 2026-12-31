//! Puts our frozen frame on the lock screen, and the user's own picture back when asked.
//! Windows' calls here can take a while, so all of this runs on a short-lived thread.
use crate::palette::save_png;
use crate::{log, win};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread::JoinHandle;
use windows::core::*;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::Foundation::Uri;
use windows::Storage::StorageFile;
use windows::Storage::Streams::DataReader;
use windows::System::UserProfile::LockScreen;

const NAME: &str = "segue-lock.png";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Set,
    /// Windows refused. The picture is in the user's Pictures folder and Settings is open.
    Manual,
    /// The user has chosen another picture since; that wins.
    Foreign,
    Failed,
}

fn ours() -> PathBuf {
    log::dir().join(NAME)
}

fn saved() -> PathBuf {
    log::dir().join("lock-original.img")
}

/// Whether the user's own picture can come back from here. True if it was never replaced.
pub fn can_restore(s: &crate::settings::Settings) -> bool {
    s.lock_key.is_empty() || (!s.lock_manual && saved().exists())
}

fn source() -> String {
    LockScreen::OriginalImageFile().and_then(|u| u.AbsoluteUri()).map(|s| s.to_string()).unwrap_or_default()
}

fn is_ours() -> bool {
    source().ends_with(NAME)
}

fn bytes() -> Result<Vec<u8>> {
    let s = LockScreen::GetImageStream()?;
    let n = s.Size()? as u32;
    let r = DataReader::CreateDataReader(&s.GetInputStreamAt(0)?)?;
    r.LoadAsync(n)?.join()?;
    let mut b = vec![0u8; n as usize];
    r.ReadBytes(&mut b)?;
    Ok(b)
}

/// Windows keeps its own copy, re-encoded as PNG, so the bytes differ from the file while the pixels do not.
fn set(p: &Path) -> Result<()> {
    if std::env::var_os("SEGUE_TEST").is_some() && std::env::var_os("SEGUE_LOCK_FAIL").is_some() {
        return Err(Error::new(windows::Win32::Foundation::E_ACCESSDENIED, "refused by test"));
    }
    let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(p))?.join()?;
    LockScreen::SetImageFileAsync(&f)?.join()?;
    let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let now = Uri::UnescapeComponent(&HSTRING::from(source()))?.to_string();
    if !now.ends_with(&name) {
        return Err(Error::new(windows::Win32::Foundation::E_FAIL, format!("Windows kept another picture: {now}")));
    }
    Ok(())
}

/// `replaces_ours`: we set the current picture, so finding a different one means the user changed it.
fn apply(px: &[u8], size: (u32, u32), replaces_ours: bool, manual: bool) -> Result<Outcome> {
    std::fs::create_dir_all(log::dir())?;
    let file = ours();
    save_png(&file, size.0, size.1, px)?;
    let mine = is_ours();
    if replaces_ours && !mine && !manual {
        return Ok(Outcome::Foreign);
    }
    if !mine && !manual {
        match bytes() {
            Ok(b) if !b.is_empty() => {
                std::fs::write(saved(), b)?;
                std::fs::write(saved().with_extension("txt"), source())?;
            }
            // Nothing readable to put back later (Spotlight, for one), so nothing is lost either.
            r => log!("lock screen: no picture to keep: {:?}", r.map(|b| b.len())),
        }
    }
    match set(&file) {
        Ok(()) => Ok(Outcome::Set),
        Err(e) => {
            log!("lock screen: cannot set it ({e}), leaving it to the user");
            let to = pictures()?.join("Segue lock screen.png");
            std::fs::copy(&file, &to)?;
            unsafe { ShellExecuteW(None, w!("open"), w!("ms-settings:lockscreen"), None, None, SW_SHOWNORMAL) };
            Ok(Outcome::Manual)
        }
    }
}

fn pictures() -> Result<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, Some(HANDLE::default()))?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        Ok(s.into())
    }
}

/// One after the other, so quitting right after an export still ends with the user's own picture.
fn on_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> JoinHandle<T> {
    static TURN: Mutex<()> = Mutex::new(());
    std::thread::spawn(move || unsafe {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let r = f();
        CoUninitialize();
        r
    })
}

/// The outcome comes back as `Msg::LockScreen`.
pub fn start(main: HWND, px: Vec<u8>, size: (u32, u32), replaces_ours: bool, manual: bool) {
    let main = main.0 as usize;
    on_thread(move || {
        let r = apply(&px, size, replaces_ours, manual).unwrap_or_else(|e| {
            log!("lock screen: {e}");
            Outcome::Failed
        });
        win::post(HWND(main as _), win::WM_LOCKSCREEN, r as usize);
    });
}

/// Put the user's own picture back, unless they already changed it themselves. True if it was put back.
pub fn restore() -> JoinHandle<bool> {
    on_thread(|| {
        if !is_ours() || !saved().exists() {
            return false;
        }
        let r = put_back();
        log!("lock screen: own picture back: {r:?}");
        r.is_ok()
    })
}

/// The same, but waits, and clears away what we kept. False if there is no picture to put back.
pub fn give_back() -> Result<bool> {
    if is_ours() {
        if !saved().exists() {
            return Ok(false);
        }
        put_back()?;
    }
    let dir = log::dir();
    let mut old = vec![ours(), saved(), saved().with_extension("txt")];
    // Windows may now point at our copy of the picture. Then it stays.
    if !source().contains("lock-original") {
        old.extend(["png", "jpg", "bmp"].map(|e| saved().with_extension(e)));
    }
    old.iter().filter(|p| p.starts_with(&dir)).for_each(|p| drop(std::fs::remove_file(p)));
    Ok(true)
}

fn put_back() -> Result<()> {
    let want = std::fs::read(saved())?;
    // Prefer the file the user picked, so Settings keeps pointing at it.
    let uri = std::fs::read_to_string(saved().with_extension("txt")).unwrap_or_default();
    let picked = Uri::CreateUri(&HSTRING::from(&uri))
        .and_then(|u| Uri::UnescapeComponent(&u.Path()?))
        .map(|p| PathBuf::from(p.to_string().trim_start_matches('/').replace('/', "\\")));
    if let Ok(p) = picked {
        if p.exists() && set(&p).is_ok() && bytes()? == want {
            return Ok(());
        }
    }
    let ext = match want[..] {
        [0x89, b'P', ..] => "png",
        [b'B', b'M', ..] => "bmp",
        _ => "jpg",
    };
    let p = saved().with_extension(ext);
    std::fs::write(&p, &want)?;
    set(&p)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Changes the real lock screen for a moment. Run alone, with SEGUE_LOG_DIR set to an empty folder, from an
    /// ordinary terminal: inside a packaged app Windows keeps separate records of where the picture came from.
    #[test]
    #[ignore = "changes the lock screen"]
    fn lock_screen_there_and_back() {
        assert!(std::env::var_os("SEGUE_LOG_DIR").is_some());
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let (before, from) = (bytes().unwrap(), source());
        assert!(!from.is_empty() && !is_ours(), "needs an ordinary terminal and a picture of the user's own, not {from:?}");
        std::fs::create_dir_all(log::dir()).unwrap();
        std::fs::write(log::dir().join("before.img"), &before).unwrap();
        let px: Vec<u8> = (0..1920 * 1080u32).flat_map(|i| [(i % 251) as u8, (i / 1920 % 253) as u8, (i % 7 * 30) as u8, 255]).collect();
        let first = apply(&px, (1920, 1080), false, false);
        let shown = bytes();
        let again = apply(&px, (1920, 1080), true, false);
        let back = put_back();
        println!("set: {first:?}, again: {again:?}, back: {back:?}, source {from} -> {}", source());
        std::fs::write(log::dir().join("shown.img"), shown.unwrap()).unwrap();
        assert!(first == Ok(Outcome::Set) && again == Ok(Outcome::Set));
        assert_eq!((bytes().unwrap(), source()), (before, from));
        assert_eq!(apply(&px, (1920, 1080), true, false), Ok(Outcome::Foreign), "the user's choice wins");
    }
}
