//! Small log file. Only events are written, never what is on screen or typed.
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use windows::Win32::System::SystemInformation::GetLocalTime;

const MAX_BYTES: u64 = 512 * 1024;

/// Log, settings and exported pictures live here.
pub fn dir() -> PathBuf {
    if cfg!(test) && std::env::var_os("SEGUE_LOG_DIR").is_none() {
        return PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/target/tmp/unit")); // never the user's own
    }
    std::env::var_os("SEGUE_LOG_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Segue")))
        .unwrap_or_else(std::env::temp_dir)
}

/// All unit tests share one data folder, so those that write settings or pictures go one at a time.
#[cfg(test)]
pub static ONE: Mutex<()> = Mutex::new(());

fn open() -> Option<std::fs::File> {
    let d = dir();
    std::fs::create_dir_all(&d).ok()?;
    let f = d.join("segue.log");
    if f.metadata().is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = std::fs::rename(&f, d.join("segue.old.log"));
    }
    std::fs::OpenOptions::new().create(true).append(true).open(f).ok()
}

pub fn write(s: &str) {
    static FILE: OnceLock<Mutex<Option<std::fs::File>>> = OnceLock::new();
    let t = unsafe { GetLocalTime() };
    // One write per line, because the watchdog process appends to the same file.
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {s}\n",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    );
    if let Ok(mut f) = FILE.get_or_init(|| Mutex::new(open())).lock() {
        if let Some(f) = f.as_mut() {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log::write(&format!($($t)*)) };
}
