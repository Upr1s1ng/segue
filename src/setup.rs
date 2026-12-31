//! What the installer and the uninstaller ask of Segue. Both wait until it is really done.
use crate::win::{self, Cmd};
use crate::{lockscreen, log, panel, settings, wallpaper};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PATIENCE_MS: u32 = 10_000;

/// Close the settings window and quit Segue, so its file can be replaced. A normal quit also puts back a
/// desktop wallpaper we had to replace.
pub fn stop() -> Result<()> {
    for (class, m, w) in [(panel::CLASS, WM_CLOSE, 0), (win::MAIN_CLASS, win::WM_CMD, Cmd::Quit as usize)] {
        for h in win::windows_of_class(class) {
            unsafe {
                let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, win::pid_of(h)) else { continue };
                win::post(h, m, w);
                let r = if WaitForSingleObject(p, PATIENCE_MS) == WAIT_OBJECT_0 {
                    Ok(())
                } else {
                    log!("setup: did not quit in time, ending it");
                    TerminateProcess(p, 1) // the watchdog restarts only after crashes and hangs of its own finding
                };
                let _ = CloseHandle(p);
                r?;
            }
        }
    }
    Ok(())
}

/// The uninstaller that belongs to this very program. None for a copy that was never installed.
fn uninstaller() -> Option<std::path::PathBuf> {
    let (mut b, mut n) = ([0u16; 1024], 2048u32);
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Segue");
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, w!("InstallLocation"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)) }.ok().ok()?;
    let dir = std::path::PathBuf::from(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]));
    let same = |a: &std::path::Path, b: &std::path::Path| a.canonicalize().ok().is_some_and(|a| b.canonicalize().is_ok_and(|b| a == b));
    let to = dir.join("uninstall.exe");
    (same(&dir, std::env::current_exe().ok()?.parent()?) && to.exists()).then_some(to)
}

pub fn installed() -> bool {
    uninstaller().is_some()
}

/// Starts the uninstaller, which closes us. The user has already been asked.
pub fn uninstall(purge: bool) -> std::io::Result<()> {
    let u = uninstaller().ok_or(std::io::ErrorKind::NotFound)?;
    log!("setup: uninstalling, settings too: {purge}");
    std::process::Command::new(u).args(["/INAPP", if purge { "/PURGE" } else { "/KEEP" }]).current_dir(std::env::temp_dir()).spawn().map(|_| ())
}

/// Before Segue is removed: the user's own pictures back everywhere. False if Windows never gave us a copy
/// of the old lock picture, so only the user can choose it again.
pub fn give_back() -> Result<bool> {
    stop()?;
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    // One failing must not keep the other from coming back.
    let desktop = wallpaper::restore();
    let lock = lockscreen::give_back();
    log!("setup: gave back the wallpaper: {desktop:?}, the lock screen: {lock:?}");
    let lock = lock?;
    desktop?;
    if lock {
        settings::change(|s| {
            s.lock_key.clear();
            s.lock_manual = false;
        });
    }
    Ok(lock)
}
