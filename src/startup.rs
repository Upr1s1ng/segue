//! "Start with Windows": one value in the user's own Run key.
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Where Task Manager notes that the user switched an entry off.
const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
/// Tests use a name of their own, so they never touch the user's entry.
fn name() -> PCWSTR {
    if cfg!(test) || std::env::var_os("SEGUE_TEST").is_some() { w!("SegueTest") } else { w!("Segue") }
}

fn command() -> HSTRING {
    HSTRING::from(format!("\"{}\"", std::env::current_exe().unwrap_or_default().display()))
}

pub fn is_on() -> bool {
    let (mut b, mut n) = ([0u16; 1024], 2048u32);
    let (mut flags, mut m) = ([0u8; 12], 12u32);
    unsafe {
        let set = RegGetValueW(HKEY_CURRENT_USER, RUN, name(), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)).is_ok();
        let known = RegGetValueW(HKEY_CURRENT_USER, APPROVED, name(), RRF_RT_REG_BINARY, None, Some(flags.as_mut_ptr() as _), Some(&mut m)).is_ok();
        let text = String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1).min(1024)]);
        // An odd first byte means switched off.
        set && text.eq_ignore_ascii_case(&command().to_string()) && !(known && flags[0] & 1 == 1)
    }
}

pub fn set(on: bool) -> Result<()> {
    unsafe {
        // Our own switch is a fresh decision, so an old "off" from Task Manager goes too.
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, name());
        if on {
            let c = command();
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN, name(), REG_SZ.0, Some(c.as_ptr() as *const c_void), (c.len() as u32 + 1) * 2).ok()
        } else {
            match RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, name()) {
                ERROR_FILE_NOT_FOUND => Ok(()),
                e => e.ok(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn on_and_off_again() {
        super::set(true).unwrap();
        assert!(super::is_on());
        super::set(false).unwrap();
        assert!(!super::is_on());
        super::set(false).unwrap();
    }
}
