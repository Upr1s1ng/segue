//! A second, tiny process that kills Segue if it hangs with something on screen, then restarts it.
//! It sleeps on handles; nothing is polled while Segue is idle.
use crate::{log, safety};
use crate::win::{self, MAIN_CLASS, OVERLAY_CLASS};
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// An overlay may be up this long before Segue counts as hung.
/// The slowest preview takes 3250 ms.
pub const OVERLAY_LIMIT_MS: u32 = 4500;
/// How often to check on Segue while it is drawing, and how long it may take to answer.
/// A hung child window would also freeze the desktop icons, so the live layer is covered too.
const CHECK_MS: u32 = 2000;
const ANSWER_MS: u32 = 5000;
/// If Segue dies sooner than this after starting, restarting would only loop.
const MIN_LIFE: Duration = Duration::from_secs(60);
const KILLED: u32 = 99;

/// Segue's side.
pub struct Guard {
    dog: Option<Child>,
    up: HANDLE,
    down: HANDLE,
    busy: HANDLE,
}

impl Guard {
    pub fn new() -> Result<Self> {
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, bInheritHandle: true.into(), ..Default::default() };
        let ev = || unsafe { CreateEventW(Some(&sa), true, false, None) };
        let mut g = Self { dog: None, up: ev()?, down: ev()?, busy: ev()? };
        g.start();
        Ok(g)
    }

    pub fn start(&mut self) -> bool {
        let r = std::env::current_exe().and_then(|exe| {
            Command::new(exe)
                .arg("--watchdog")
                .args([std::process::id() as usize, self.up.0 as usize, self.down.0 as usize, self.busy.0 as usize].map(|n| n.to_string()))
                .spawn()
        });
        if let Err(e) = &r {
            log!("watchdog: could not start: {e}");
        }
        self.dog = r.ok();
        self.dog.is_some()
    }

    pub fn alive(&mut self) -> bool {
        self.dog.as_mut().is_some_and(|d| matches!(d.try_wait(), Ok(None)))
    }

    pub fn handle(&self) -> Option<HANDLE> {
        self.dog.as_ref().map(|d| HANDLE(d.as_raw_handle()))
    }

    pub fn overlay(&self, up: bool) {
        unsafe {
            let (set, reset) = if up { (self.up, self.down) } else { (self.down, self.up) };
            let _ = ResetEvent(reset);
            let _ = SetEvent(set);
        }
    }

    pub fn busy(&self, on: bool) {
        unsafe {
            let _ = if on { SetEvent(self.busy) } else { ResetEvent(self.busy) };
        }
    }
}

/// Entry point of the watchdog process.
pub fn run(args: &[String]) -> Result<()> {
    let n: Vec<usize> = args.iter().filter_map(|a| a.parse().ok()).collect();
    let [pid, up, down, busy] = n[..] else { return Err(E_INVALIDARG.into()) };
    let ev = |v: usize| HANDLE(v as *mut _);
    let born = Instant::now();
    let was_safe = safety::get().safe.is_some();
    unsafe {
        let app = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid as u32)?;
        let dead = || WaitForSingleObject(app, 0) == WAIT_OBJECT_0;
        let why = loop {
            WaitForMultipleObjects(&[app, ev(up), ev(busy)], false, INFINITE);
            if dead() {
                break None;
            }
            if WaitForSingleObject(ev(up), 0) == WAIT_OBJECT_0 {
                let r = WaitForMultipleObjects(&[app, ev(down)], false, OVERLAY_LIMIT_MS);
                if r == WAIT_TIMEOUT && overlay_visible(pid as u32) {
                    break Some("overlay stuck on screen");
                }
                continue;
            }
            // Drawing the live wallpaper. An overlay appearing ends this wait early.
            if WaitForMultipleObjects(&[app, ev(up)], false, CHECK_MS) == WAIT_TIMEOUT && !answers() && !dead() {
                break Some("not responding");
            }
        };
        let hung = why.is_some();
        if let Some(w) = why {
            let r = TerminateProcess(app, KILLED);
            WaitForSingleObject(app, 5000);
            log!("watchdog: {w}, ended Segue: {r:?}");
        }
        let mut code = 0;
        GetExitCodeProcess(app, &mut code)?;
        // Crash codes are 0xC.......; quitting or being ended from Task Manager is respected.
        if hung || code >= 0xC000_0000 {
            let min_life = if std::env::var_os("SEGUE_TEST").is_some() { Duration::from_secs(5) } else { MIN_LIFE };
            // A hang or crash while drawing may be the GPU's doing. If that was one too many, the next start is safe.
            let safe = (hung || safety::drawing(safety::TRAY)) && safety::lose() && !was_safe;
            if born.elapsed() < min_life && !safe {
                log!("watchdog: Segue stopped (code {code:#x}) soon after starting, not restarting");
            } else {
                log!("watchdog: restarting Segue (code {code:#x})");
                let _ = std::env::current_exe().and_then(|e| Command::new(e).spawn());
            }
        }
    }
    Ok(())
}

fn overlay_visible(pid: u32) -> bool {
    win::windows_of_class(OVERLAY_CLASS).into_iter().any(|h| win::pid_of(h) == pid && unsafe { IsWindowVisible(h) }.as_bool())
}

fn answers() -> bool {
    unsafe {
        match FindWindowW(MAIN_CLASS, None) {
            Ok(h) => SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_BLOCK, ANSWER_MS, None).0 != 0,
            Err(_) => true, // starting up or shutting down
        }
    }
}
