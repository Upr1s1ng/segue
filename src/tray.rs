//! Tray icon on its own thread, so an open menu never stalls the animation.
use crate::log;
use crate::win::{self, Cmd};
use std::cell::Cell;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("SegueTray");
const WM_ICON: u32 = WM_APP + 20;
const WM_SAY: u32 = WM_APP + 21;

/// Shown as a check mark in the menu. Set by the main thread.
pub static PAUSED: AtomicBool = AtomicBool::new(false);
/// The user has their own wallpapers back.
pub static OFF: AtomicBool = AtomicBool::new(false);
/// Still pictures only.
pub static SAFE: AtomicBool = AtomicBool::new(false);
static TEXT: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

/// Where a click on a notification leads.
#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Settings,
    About,
}
static ABOUT: AtomicBool = AtomicBool::new(false);

thread_local! {
    static MAIN: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

pub struct Tray(Option<std::thread::JoinHandle<()>>);

impl Tray {
    pub fn start(main: HWND) -> Self {
        let main = main.0 as usize;
        let (ready, wait) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || {
            if let Err(e) = run(HWND(main as _), ready) {
                log!("tray: {e}");
            }
        });
        let _ = wait.recv(); // `drop` closes the window, so it has to exist by then
        Self(Some(t))
    }
}

/// Tell the user something in a Windows notification. Clicking it opens `page`.
pub fn say(page: Page, title: &str, text: &str) {
    if let Ok(mut t) = TEXT.lock() {
        *t = (title.into(), text.into());
    }
    ABOUT.store(page == Page::About, Relaxed);
    for h in win::windows_of_class(CLASS) {
        if win::pid_of(h) == std::process::id() {
            win::post(h, WM_SAY, 0);
        }
    }
}

fn balloon(h: HWND) {
    let mut d = data(h);
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
    let put = |to: &mut [u16], s: &str| {
        let room = to.len() - 1; // ends in a zero
        to[..room].iter_mut().zip(s.encode_utf16()).for_each(|(a, b)| *a = b);
    };
    if let Ok(t) = TEXT.lock() {
        put(&mut d.szInfoTitle, &t.0);
        put(&mut d.szInfo, &t.1);
    }
    log!("tray: told the user: {}", unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) }.as_bool());
}

impl Drop for Tray {
    fn drop(&mut self) {
        for h in win::windows_of_class(CLASS) {
            if win::pid_of(h) == std::process::id() {
                unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) }.ok();
            }
        }
        if let Some(t) = self.0.take() {
            let _ = t.join();
        }
    }
}

fn run(main: HWND, ready: std::sync::mpsc::Sender<()>) -> Result<()> {
    MAIN.set(main);
    unsafe {
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let hi: HINSTANCE = GetModuleHandleW(None)?.into();
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&wc);
        let h = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!("Segue"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hi), None)?;
        drop(ready);
        add(h);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    Ok(())
}

fn data(h: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, ..Default::default() }
}

fn add(h: HWND) {
    unsafe {
        let mut d = data(h);
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        d.uCallbackMessage = WM_ICON;
        if let Ok(hi) = GetModuleHandleW(None) {
            let (w, h) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
            d.hIcon = LoadImageW(Some(hi.into()), PCWSTR(1 as _), IMAGE_ICON, w, h, LR_DEFAULTCOLOR).map(|i| HICON(i.0)).unwrap_or_default();
        }
        for (a, b) in d.szTip.iter_mut().zip("Segue".encode_utf16()) {
            *a = b;
        }
        // After an Explorer restart the old entry may or may not still be there.
        let ok = Shell_NotifyIconW(NIM_ADD, &d).as_bool() || Shell_NotifyIconW(NIM_MODIFY, &d).as_bool();
        let _ = DestroyIcon(d.hIcon);
        log!("tray: icon added: {ok}");
    }
}

const SETTINGS: usize = 10;

fn menu(h: HWND) -> Result<()> {
    let off = OFF.load(Relaxed);
    unsafe {
        let m = CreatePopupMenu()?;
        let item = |id: usize, text: PCWSTR, on: bool| AppendMenuW(m, if on { MF_CHECKED } else { MF_UNCHECKED }, id, text);
        item(SETTINGS, w!("Settings"), false)?;
        SetMenuDefaultItem(m, SETTINGS as u32, 0)?;
        if off {
            AppendMenuW(m, MF_GRAYED, 0, w!("Preview (Segue is off)"))?;
        } else if SAFE.load(Relaxed) {
            AppendMenuW(m, MF_GRAYED, 0, w!("Preview (safe mode, see Settings)"))?;
        } else if win::animations_on() {
            item(Cmd::Preview as usize, w!("Preview"), false)?;
        } else {
            AppendMenuW(m, MF_GRAYED, 0, w!("Preview (animation effects are off in Windows)"))?;
        }
        item(Cmd::Pause as usize, w!("Pause"), PAUSED.load(Relaxed))?;
        AppendMenuW(m, MF_SEPARATOR, 0, None)?;
        item(Cmd::Quit as usize, w!("Quit"), false)?;

        let mut p = POINT::default();
        GetCursorPos(&mut p)?;
        // Windows needs this so the menu closes when clicking elsewhere. Only ever after a click on our icon.
        let _ = SetForegroundWindow(h);
        let pick = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN, p.x, p.y, None, h, None).0 as usize;
        DestroyMenu(m)?;
        match pick {
            0 => {}
            // The window loads a lot of Windows into its process, so it gets one of its own.
            SETTINGS => helper(&["--settings"]),
            _ => win::post(MAIN.get(), win::WM_CMD, pick),
        }
    }
    Ok(())
}

fn helper(args: &[&str]) {
    if let Err(e) = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(args).spawn()) {
        log!("tray: {e}");
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_ICON if matches!(l.0 as u32, WM_LBUTTONUP | WM_RBUTTONUP) => {
            if let Err(e) = menu(h) {
                log!("tray: menu: {e}");
            }
            LRESULT(0)
        }
        WM_ICON if l.0 as u32 == NIN_BALLOONUSERCLICK => {
            helper(if ABOUT.load(Relaxed) { &["--settings", "about"] } else { &["--settings"] });
            LRESULT(0)
        }
        WM_SAY => {
            balloon(h);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data(h));
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ if m == TASKBAR_CREATED.get() => {
            add(h);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}
