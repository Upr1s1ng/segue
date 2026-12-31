//! What the installer and the uninstaller ask of Segue. Both wait until it is really done.
use crate::win::{self, Cmd};
use crate::{lockscreen, log, panel, settings, wallpaper};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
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
