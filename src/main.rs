#![windows_subsystem = "windows"]
//! Segue: the lock screen comes alive and settles into the desktop.
mod about;
mod album;
mod alive;
mod app;
mod blend;
mod budget;
mod canvas;
mod controls;
mod depth;
mod discs;
mod engine;
mod faults;
mod gfx;
mod layout;
mod library;
mod lockscreen;
mod log;
mod model;
mod mouse;
mod music;
mod pair;
mod palette;
mod panel;
mod safety;
mod settings;
mod setup;
mod shelf;
mod startup;
mod studio;
mod travel;
mod things;
mod tray;
mod uia;
mod unlock;
mod update;
mod wallpaper;
mod watchdog;
mod win;

use win::Cmd;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Hand a command to the copy that is already running.
fn tell(c: Cmd) -> Result<()> {
    unsafe { PostMessageW(Some(FindWindowW(win::MAIN_CLASS, None)?), win::WM_CMD, WPARAM(c as usize), LPARAM(0)) }
}

fn run() -> Result<()> {
    unsafe {
        // A test on made-up monitors may run beside the user's own Segue, and beside others with another data folder.
        let aside = win::test_screens().map(|_| log::dir().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let name = aside.map_or("Local\\SegueSingleInstance".into(), |n| format!("Local\\SegueOffscreenTest-{n}"));
        let _one = CreateMutexW(None, true, &HSTRING::from(name))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            log!("already running, leaving");
            return Ok(());
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        app::App::new()?.run()
    }
}

fn main() {
    std::panic::set_hook(Box::new(|p| log!("crash: {p}")));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        None => run(),
        Some("--watchdog") => watchdog::run(&args[1..]),
        Some("--preview") => tell(Cmd::Preview),
        Some("--pause") => tell(Cmd::Pause),
        Some("--quit") => tell(Cmd::Quit),
        Some("--settings") => panel::run(args.get(1).is_some_and(|a| a == "about")),
        Some("--look") => safety::look(),
        Some("--update-look") => update::look(),
        Some("--cut") => model::work(None),
        Some("--deep") => match [1, 2].map(|n| args.get(n).and_then(|v| v.parse().ok()).filter(|v| (14..=2000).contains(v))) {
            [Some(w), Some(h)] => model::work(Some((w, h))),
            _ => Err(E_INVALIDARG.into()),
        },
        Some("--pictures") => album::work(&args[1..]),
        Some("--stop") => setup::stop(),
        Some("--give-back") => match setup::give_back() {
            Ok(true) => Ok(()),
            Ok(false) => std::process::exit(2),
            Err(e) => Err(e),
        },
        Some(_) => Err(E_INVALIDARG.into()),
    };
    if let Err(e) = r {
        log!("stopped: {e}");
        std::process::exit(1);
    }
}
