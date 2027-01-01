//! Windows, monitors and system messages.
use crate::layout::{Rect, Win};
use crate::lockscreen::Outcome;
use std::cell::{Cell, RefCell};
use std::mem::size_of;
use std::sync::OnceLock;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::DCompositionWaitForCompositorClock;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::SystemServices::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const MAIN_CLASS: PCWSTR = w!("SegueMain");
pub const OVERLAY_CLASS: PCWSTR = w!("SegueOverlay");
const DESKTOP_CLASS: PCWSTR = w!("SegueDesktop");

/// Posted by the tray and by `segue --preview` and friends.
pub const WM_CMD: u32 = WM_APP + 1;
/// Fault injection for tests, ignored unless SEGUE_TEST is set.
pub const WM_TEST: u32 = WM_APP + 2;
/// Posted by our own helper threads.
pub const WM_MUSIC: u32 = WM_APP + 3;
pub const WM_LOCKSCREEN: u32 = WM_APP + 4;
pub const WM_LOOKED: u32 = WM_APP + 5;
pub const WM_UPDATE: u32 = WM_APP + 7;
pub const WM_PICTURES: u32 = WM_APP + 6;
pub const WM_SONG: u32 = WM_APP + 8;
pub const WM_DEVICE: u32 = WM_APP + 9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Preview = 1,
    Pause = 2,
    Quit = 3,
    /// The settings file has changed.
    Settings = 4,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Msg {
    Cmd(Cmd),
    Lock,
    Unlock,
    Connect,
    Suspend,
    Resume,
    Display(bool),
    /// Running on the charger?
    Mains(bool),
    /// Battery percent.
    Battery(u32),
    /// Windows is saving energy.
    Saver(bool),
    /// Windows' log has been read.
    Looked,
    /// A newer version has been looked for.
    Update,
    /// The helper that works on the user's pictures is through.
    Pictures { ok: bool },
    Music(bool),
    /// The player went on to another song.
    Song,
    /// A USB device or headphones were connected.
    Device,
    LockScreen(Outcome),
    /// The clock was set or the time zone changed.
    Clock,
    /// Some Windows preference changed.
    Preferences,
    Input,
    /// The mouse moved. Only after `follow`, and only once.
    Moved,
    /// Monitors, resolution or scaling changed.
    Screens,
    /// Explorer started again.
    Shell,
    /// The user signs out or Windows shuts down.
    End,
    /// Explorer took our desktop window down with it.
    DesktopGone,
    /// Some window moved, opened or came to the front.
    Windows,
    Test(usize),
}

thread_local! {
    static QUEUE: RefCell<Vec<Msg>> = const { RefCell::new(Vec::new()) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    /// Waiting for the mouse to move.
    static FOLLOWS: Cell<bool> = const { Cell::new(false) };
    /// Windows hiding the desktop right now.
    static COVERS: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
}

fn push(m: Msg) {
    QUEUE.with(|q| {
        let mut q = q.borrow_mut();
        if !matches!(m, Msg::Windows | Msg::Preferences) || !q.contains(&m) {
            q.push(m);
        }
    });
}

pub fn take() -> Vec<Msg> {
    QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

/// Wait for the next screen refresh or one of these. With the display off Windows answers at once, and a loop on it
/// would keep a processor core busy for nothing.
pub fn next_refresh(or: &[HANDLE]) {
    thread_local!(static LAST: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) });
    let r = unsafe { DCompositionWaitForCompositorClock(Some(or), 100) };
    let signalled = r < WAIT_OBJECT_0.0 + or.len() as u32;
    if !signalled && now_ms() - LAST.get() < 3.0 {
        unsafe { Sleep(8) };
    }
    LAST.set(now_ms());
}

pub fn now_ms() -> f64 {
    thread_local!(static F: f64 = {
        let mut f = 0;
        let _ = unsafe { QueryPerformanceFrequency(&mut f) };
        f as f64 / 1000.0
    });
    let mut q = 0;
    let _ = unsafe { QueryPerformanceCounter(&mut q) };
    F.with(|f| q as f64 / f)
}

pub fn post(to: HWND, m: u32, w: usize) {
    let _ = unsafe { PostMessageW(Some(to), m, WPARAM(w), LPARAM(0)) };
}

/// Open a web page or a folder the way the user has set it up. Tests must not.
pub fn open(what: &str) {
    if !cfg!(test) && std::env::var_os("SEGUE_TEST").is_none() {
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(what), None, None, SW_SHOWNORMAL) };
    }
}

/// A function of a system DLL that only some of our processes need.
pub fn system_fn<F: Copy>(dll: PCWSTR, name: PCSTR) -> Result<F> {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    unsafe {
        let m = LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let f = GetProcAddress(m, name).ok_or_else(Error::from_thread)?;
        Ok(std::mem::transmute_copy(&f))
    }
}

/// Charger connected?, battery percent. A PC without a battery is always on mains.
pub fn power() -> (bool, u32) {
    let mut s = SYSTEM_POWER_STATUS::default();
    let _ = unsafe { GetSystemPowerStatus(&mut s) };
    (s.ACLineStatus != 0, if s.BatteryLifePercent > 100 { 100 } else { s.BatteryLifePercent as u32 })
}

/// Battery saver, or energy saver on newer Windows.
pub fn saver() -> bool {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.is_ok() && s.SystemStatusFlag == 1
}

/// Settings > Accessibility > Visual effects > Animation effects.
pub fn animations_on() -> bool {
    let mut on = BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), Default::default()) };
    on.as_bool()
}

/// Windows blurs the picture behind the sign-in box only while transparency effects are on.
pub fn transparency_on() -> bool {
    let (mut v, mut n) = (1u32, 4u32);
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let _ = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, w!("EnableTransparency"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)) };
    v != 0
}

/// Minutes since midnight, and the seconds on top.
pub fn time_of_day() -> (u32, u32) {
    let t = unsafe { GetLocalTime() };
    (t.wHour as u32 * 60 + t.wMinute as u32, t.wSecond as u32)
}

/// None when Windows won't say.
pub fn session_locked() -> Option<bool> {
    if test_screens().is_some() {
        return Some(false); // whatever the real PC does
    }
    unsafe {
        let (mut p, mut n) = (PWSTR::null(), 0);
        WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut p, &mut n).ok()?;
        let flags = (*(p.0 as *const WTSINFOEXW)).Data.WTSInfoExLevel1.SessionFlags;
        WTSFreeMemory(p.0 as _);
        match flags {
            0 => Some(true),
            1 => Some(false),
            _ => None,
        }
    }
}

unsafe extern "system" fn main_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_WTSSESSION_CHANGE => match w.0 as u32 {
            WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => push(Msg::Lock),
            WTS_SESSION_UNLOCK => push(Msg::Unlock),
            WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => push(Msg::Connect),
            _ => {}
        },
        WM_POWERBROADCAST => {
            match w.0 as u32 {
                PBT_APMSUSPEND => push(Msg::Suspend),
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => push(Msg::Resume),
                PBT_POWERSETTINGCHANGE if l.0 != 0 => {
                    let s = &*(l.0 as *const POWERBROADCAST_SETTING);
                    if s.PowerSetting == CONSOLE_DISPLAY_STATE {
                        push(Msg::Display(s.Data[0] != 0)); // 0 off, 1 on, 2 dimmed
                    } else if s.PowerSetting == GUID_ACDC_POWER_SOURCE {
                        push(Msg::Mains(s.Data[0] == 0));
                    } else if s.PowerSetting == GUID_BATTERY_PERCENTAGE_REMAINING {
                        push(Msg::Battery(s.Data[0] as u32));
                    } else if s.PowerSetting == GUID_POWER_SAVING_STATUS {
                        push(Msg::Saver(s.Data[0] != 0));
                    }
                }
                _ => {}
            }
            return LRESULT(1);
        }
        WM_DISPLAYCHANGE => push(Msg::Screens),
        WM_SETTINGCHANGE => push(Msg::Preferences),
        WM_TIMECHANGE => push(Msg::Clock),
        WM_MUSIC => push(Msg::Music(w.0 != 0)),
        WM_SONG => push(Msg::Song),
        WM_DEVICE => push(Msg::Device),
        WM_DEVICECHANGE if w.0 as u32 == DBT_DEVICEARRIVAL => push(Msg::Device),
        WM_LOOKED => push(Msg::Looked),
        WM_UPDATE => push(Msg::Update),
        WM_PICTURES => push(Msg::Pictures { ok: w.0 != 0 }),
        WM_LOCKSCREEN => push(Msg::LockScreen(match w.0 {
            0 => Outcome::Set,
            1 => Outcome::Manual,
            2 => Outcome::Foreign,
            _ => Outcome::Failed,
        })),
        // Only registered while the overlay is up, or for the mouse alone until it moves. Which key it was is never looked at.
        WM_INPUT => {
            if FOLLOWS.replace(false) {
                push(Msg::Moved);
            }
            let mut raw = RAWINPUT::default();
            let mut n = size_of::<RAWINPUT>() as u32;
            let got = GetRawInputData(HRAWINPUT(l.0 as _), RID_INPUT, Some(&mut raw as *mut _ as _), &mut n, size_of::<RAWINPUTHEADER>() as u32);
            // A touch report is longer than RAWINPUT, so it is refused and `raw` stays empty, which reads as "mouse".
            let hit = got == u32::MAX || match RID_DEVICE_INFO_TYPE(raw.header.dwType) {
                RIM_TYPEKEYBOARD => raw.data.keyboard.Flags as u32 & RI_KEY_BREAK == 0,
                // left, right, middle, side button down, wheel, sideways wheel
                RIM_TYPEMOUSE => raw.data.mouse.Anonymous.Anonymous.usButtonFlags & (0x1 | 0x4 | 0x10 | 0x40 | 0x400 | 0x800) != 0,
                _ => true, // touch screen
            };
            if hit {
                push(Msg::Input);
            }
            return DefWindowProcW(h, m, w, l);
        }
        WM_CMD => match w.0 {
            1 => push(Msg::Cmd(Cmd::Preview)),
            2 => push(Msg::Cmd(Cmd::Pause)),
            3 => push(Msg::Cmd(Cmd::Quit)),
            4 => push(Msg::Cmd(Cmd::Settings)),
            _ => {}
        },
        WM_TEST => push(Msg::Test(w.0)),
        WM_CLOSE => push(Msg::Cmd(Cmd::Quit)),
        WM_ENDSESSION if w.0 != 0 => push(Msg::End),
        _ if m == TASKBAR_CREATED.get() => push(Msg::Shell),
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

/// Overlay and desktop layer: never take clicks, focus or activation.
unsafe extern "system" fn surface_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCDESTROY => {
            if GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_CHILD.0 != 0 {
                push(Msg::DesktopGone); // the app ignores this for windows it closed itself
            }
            DefWindowProcW(h, m, w, l)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

pub const CONSOLE_DISPLAY_STATE: GUID = GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);

fn instance() -> Result<HINSTANCE> {
    Ok(unsafe { GetModuleHandleW(None)? }.into())
}

/// Hidden window that receives every system message. Not message-only, because those miss broadcasts.
pub fn main_window() -> Result<HWND> {
    unsafe {
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let hi = instance()?;
        for (c, p) in [(MAIN_CLASS, main_proc as unsafe extern "system" fn(_, _, _, _) -> _), (OVERLAY_CLASS, surface_proc), (DESKTOP_CLASS, surface_proc)] {
            let wc = WNDCLASSW { lpfnWndProc: Some(p), hInstance: hi, lpszClassName: c, ..Default::default() };
            if RegisterClassW(&wc) == 0 {
                return Err(Error::from_thread());
            }
        }
        let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, MAIN_CLASS, w!("Segue"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hi), None)?;
        if test_screens().is_some() {
            return Ok(h); // made-up monitors do not go dark with the real ones
        }
        WTSRegisterSessionNotification(h, NOTIFY_FOR_THIS_SESSION)?;
        RegisterSuspendResumeNotification(HANDLE(h.0), DEVICE_NOTIFY_WINDOW_HANDLE)?;
        for what in [&CONSOLE_DISPLAY_STATE, &GUID_ACDC_POWER_SOURCE, &GUID_BATTERY_PERCENTAGE_REMAINING, &GUID_POWER_SAVING_STATUS] {
            RegisterPowerSettingNotification(HANDLE(h.0), what, DEVICE_NOTIFY_WINDOW_HANDLE)?;
        }
        Ok(h)
    }
}

/// Tell `h` when a USB device is plugged in, until this is dropped. Which one it is is never looked at.
pub struct UsbWatch(HDEVNOTIFY);

impl UsbWatch {
    pub fn new(h: HWND) -> Result<Self> {
        let f = DEV_BROADCAST_DEVICEINTERFACE_W {
            dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
            dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
            dbcc_classguid: GUID::from_u128(0xa5dcbf10_6530_11d2_901f_00c04fb951ed), // GUID_DEVINTERFACE_USB_DEVICE
            ..Default::default()
        };
        Ok(Self(unsafe { RegisterDeviceNotificationW(HANDLE(h.0), &f as *const _ as _, DEVICE_NOTIFY_WINDOW_HANDLE)? }))
    }
}

impl Drop for UsbWatch {
    fn drop(&mut self) {
        let _ = unsafe { UnregisterDeviceNotification(self.0) };
    }
}

/// Tell `h` when the PC locks and when the display goes off.
pub fn watch_screen(h: HWND) -> Result<()> {
    unsafe {
        WTSRegisterSessionNotification(h, NOTIFY_FOR_THIS_SESSION)?;
        RegisterPowerSettingNotification(HANDLE(h.0), &CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE)?;
    }
    Ok(())
}

/// Whether other apps' windows hide all of `h`.
pub fn hidden(h: HWND) -> bool {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(h, &mut r) };
    let mut above = vec![];
    let mut cur = unsafe { GetWindow(h, GW_HWNDPREV) };
    while let Ok(x) = cur {
        above.extend(inspect(x));
        cur = unsafe { GetWindow(x, GW_HWNDPREV) };
    }
    crate::layout::visible_fraction(rect(r), &above) < 0.01
}

/// A window that is destroyed when dropped.
pub struct Owned(pub HWND);

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) }.ok();
    }
}

pub fn overlay_window(r: Rect) -> Result<Owned> {
    unsafe {
        let ex = WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP;
        let h = Owned(CreateWindowExW(ex, OVERLAY_CLASS, w!("Segue overlay"), WS_POPUP, r.l, r.t, r.w(), r.h(), None, None, Some(instance()?), None)?);
        SetLayeredWindowAttributes(h.0, COLORREF(0), 255, LWA_ALPHA)?;
        Ok(h)
    }
}

pub fn show_overlay(h: HWND, on: bool) {
    let f = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | if on { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW | SWP_NOZORDER };
    unsafe { SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, f) }.ok();
}

/// Child of the shell's desktop, directly below the icons. Hidden until `show_desktop`.
pub fn desktop_window(r: Rect) -> Result<Owned> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), None)?;
        SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_ABORTIFHUNG, 1000, None);
        let (host, icons) = match FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None) {
            // 24H2 and later: the icon view is a child of Progman.
            Ok(icons) => (progman, Some(icons)),
            // Older: a WorkerW right after the one holding the icons.
            Err(_) => {
                let holder = windows_of_class(w!("WorkerW"))
                    .into_iter()
                    .find(|h| FindWindowExW(Some(*h), None, w!("SHELLDLL_DefView"), None).is_ok())
                    .ok_or_else(|| Error::new(E_FAIL, "no icon view"))?;
                (FindWindowExW(None, Some(holder), w!("WorkerW"), None)?, None)
            }
        };
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
        let mut p = [POINT { x: r.l, y: r.t }];
        MapWindowPoints(None, Some(host), &mut p);
        let h = Owned(CreateWindowExW(ex, DESKTOP_CLASS, w!("Segue desktop"), WS_CHILD, p[0].x, p[0].y, r.w(), r.h(), Some(host), None, Some(instance()?), None)?);
        SetLayeredWindowAttributes(h.0, COLORREF(0), 255, LWA_ALPHA)?;
        SetWindowPos(h.0, icons, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE)?;
        Ok(h)
    }
}

pub fn show_desktop(h: HWND) {
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNA);
    }
}

pub fn exists(h: HWND) -> bool {
    unsafe { IsWindow(Some(h)) }.as_bool()
}

/// Start or stop hearing about key presses, clicks and touches, whichever app they go to.
pub fn listen(target: HWND, on: bool) {
    let flags = if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE };
    let target = if on { target } else { HWND::default() };
    // keyboard, mouse, touch screen
    let d = [(1u16, 6u16), (1, 2), (0x0D, 4)].map(|(p, u)| RAWINPUTDEVICE { usUsagePage: p, usUsage: u, dwFlags: flags, hwndTarget: target });
    if let Err(e) = unsafe { RegisterRawInputDevices(&d, size_of::<RAWINPUTDEVICE>() as u32) } {
        crate::log!("input: {e}");
    }
}

/// Hear once when the mouse moves, or no longer. Never while `listen` is on.
pub fn follow(target: HWND, on: bool) {
    FOLLOWS.set(on);
    let (flags, target) = if on { (RIDEV_INPUTSINK, target) } else { (RIDEV_REMOVE, HWND::default()) };
    let d = [RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: flags, hwndTarget: target }];
    if let Err(e) = unsafe { RegisterRawInputDevices(&d, size_of::<RAWINPUTDEVICE>() as u32) } {
        crate::log!("mouse: {e}");
    }
}

fn class_of(h: HWND) -> String {
    let mut b = [0u16; 32];
    let n = unsafe { GetClassNameW(h, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n])
}

/// As Explorer sorts names: 2 comes before 10.
pub fn by_name(a: &str, b: &str) -> std::cmp::Ordering {
    unsafe { windows::Win32::UI::Shell::StrCmpLogicalW(&HSTRING::from(a), &HSTRING::from(b)) }.cmp(&0)
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) }; // fails while Windows asks for a password
    (p.x, p.y)
}

/// The height of the screen there, if nothing lies over the desktop.
pub fn desktop_at((x, y): (i32, i32)) -> Option<f64> {
    let p = POINT { x, y };
    unsafe {
        let top = GetAncestor(WindowFromPoint(p), GA_ROOT);
        if !["Progman", "WorkerW"].contains(&class_of(top).as_str()) {
            return None;
        }
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut i).as_bool().then(|| (i.rcMonitor.bottom - i.rcMonitor.top) as f64)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub rect: Rect,
    pub work: Rect,
}

fn rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(m, &mut i).as_bool() {
            (*(out.0 as *mut Vec<Monitor>)).push(Monitor { rect: rect(i.rcMonitor), work: rect(i.rcWork) });
        }
        true.into()
    }
    if let Some(v) = test_screens() {
        return v;
    }
    let mut v: Vec<Monitor> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v.retain(|m| m.rect.w() > 0 && m.rect.h() > 0);
    v
}

pub fn windows_of_class(class: PCWSTR) -> Vec<HWND> {
    let mut v = vec![];
    let mut cur = unsafe { FindWindowExW(None, None, class, None) };
    while let Ok(h) = cur {
        v.push(h);
        cur = unsafe { FindWindowExW(None, Some(h), class, None) };
    }
    v
}

pub fn pid_of(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// Desktop, taskbar, Start, search, lock screen, task view. Real UWP apps sit in an ApplicationFrameWindow.
const SHELL_CLASSES: [&str; 7] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "XamlExplorerHostIslandWindow",
    "ForegroundStaging",
];
const SHELL_APPS: [&str; 7] = [
    "lockapp.exe",
    "logonui.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "textinputhost.exe",
    "shellhost.exe",
];

fn exe_of(h: HWND) -> String {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid_of(h)) else { return String::new() };
        let (mut b, mut n) = ([0u16; 512], 512);
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        let path = String::from_utf16_lossy(&b[..if ok { n as usize } else { 0 }]);
        path.rsplit('\\').next().unwrap_or_default().to_lowercase()
    }
}

/// Tests on a PC in use: only windows whose class starts with this exist, and nothing else is ever touched.
/// Needs `SEGUE_TEST`.
fn only() -> Option<&'static str> {
    static ONLY: OnceLock<Option<String>> = OnceLock::new();
    ONLY.get_or_init(|| test_var("SEGUE_ONLY")).as_deref()
}

/// Tests on a PC in use: made-up monitors outside the real ones, as `l,t,r,b;l,t,r,b`.
pub fn test_screens() -> Option<Vec<Monitor>> {
    let s = test_var("SEGUE_SCREENS")?;
    let one = |m: &str| {
        let v: Vec<i32> = m.split(',').filter_map(|n| n.parse().ok()).collect();
        let [l, t, r, b] = v[..] else { return None };
        let rect = Rect::new(l, t, r, b);
        Some(Monitor { rect, work: Rect { b: b - 48, ..rect } })
    };
    s.split(';').map(one).collect()
}

fn test_var(name: &str) -> Option<String> {
    std::env::var_os("SEGUE_TEST").and_then(|_| std::env::var(name).ok())
}

/// Visible top-level windows and minimized ones, front to back.
pub fn top_windows() -> Vec<(HWND, Win)> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        if let Some(w) = inspect(h) {
            (*(out.0 as *mut Vec<(HWND, Win)>)).push((h, w));
        }
        true.into()
    }
    let mut v: Vec<(HWND, Win)> = vec![];
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

fn inspect(h: HWND) -> Option<Win> {
    unsafe {
        if !IsWindowVisible(h).as_bool() || pid_of(h) == std::process::id() {
            return None;
        }
        let class = class_of(h);
        if only().is_some_and(|o| !class.starts_with(o)) {
            return None;
        }
        if IsIconic(h).as_bool() {
            return Some(Win { minimized: true, ..Default::default() });
        }
        let (mut cloaked, mut r) = (0u32, RECT::default());
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
        if cloaked != 0 {
            return None;
        }
        DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).ok()?;
        if r.right - r.left < 32 || r.bottom - r.top < 32 {
            return None;
        }
        if SHELL_CLASSES.contains(&class.as_str()) {
            return None;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        let style = WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32);
        let mut solid = !ex.contains(WS_EX_TRANSPARENT);
        if ex.contains(WS_EX_LAYERED) {
            let (mut a, mut f) = (0u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
            let known = GetLayeredWindowAttributes(h, None, Some(&mut a), Some(&mut f)).is_ok();
            solid &= known && !f.contains(LWA_COLORKEY) && (!f.contains(LWA_ALPHA) || a == 255);
        }
        let helper = ex.0 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0 != 0;
        // With an auto-hiding taskbar an ordinary maximized window also fills the monitor.
        let maximized = IsZoomed(h).as_bool() && style.contains(WS_CAPTION);
        let big = r.right - r.left >= 640 && r.bottom - r.top >= 480;
        let can_fullscreen = big && !helper && !maximized;
        // Popups of the tray and widgets have no frame and no minimize button. Apps that draw their own title bar do.
        let framed = style.contains(WS_CAPTION) || style.0 & (WS_THICKFRAME | WS_MINIMIZEBOX).0 != 0 || ex.contains(WS_EX_APPWINDOW);
        let app = framed && ex.0 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0 == 0;
        // The lock app is still fading out when an unlock is handled. It is neither a cover, a game nor an app.
        if (can_fullscreen || app) && SHELL_APPS.contains(&exe_of(h).as_str()) {
            return None;
        }
        Some(Win { rect: rect(r), opaque: solid, can_fullscreen, app, minimized: false })
    }
}

/// Windows' own opinion: an exclusive Direct3D game is running.
pub fn exclusive_game() -> bool {
    only().is_none() && unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
}

fn owner(h: HWND) -> HWND {
    let root = unsafe { GetAncestor(h, GA_ROOTOWNER) };
    if !root.is_invalid() && unsafe { IsWindowVisible(root) }.as_bool() { root } else { h }
}

/// Minimize, never restore: a window that is minimized already stays as it is. Does not wait for the apps,
/// so one that hangs cannot hold us up. Returns how many Windows let us ask.
pub fn minimize(v: &[HWND]) -> usize {
    let mut todo: Vec<HWND> = vec![];
    for h in v {
        // A dialog goes with the window it belongs to. Some apps have an invisible owner; then it is the window itself.
        let h = owner(*h);
        if !todo.contains(&h) && !unsafe { IsIconic(h) }.as_bool() {
            todo.push(h);
        }
    }
    let front = owner(unsafe { GetForegroundWindow() });
    // Back to front, so the focus is not handed from window to window. The one that has it lets go of it.
    todo.iter().rev().filter(|h| unsafe { ShowWindowAsync(**h, if **h == front { SW_MINIMIZE } else { SW_SHOWMINNOACTIVE }) }.as_bool()).count()
}

unsafe extern "system" fn on_window_event(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
    // Moves are only interesting for the windows that hide the desktop.
    if event != EVENT_OBJECT_LOCATIONCHANGE || (object == OBJID_WINDOW.0 && COVERS.with(|c| c.borrow().contains(&(h.0 as isize)))) {
        push(Msg::Windows);
    }
}

pub struct Hook(HWINEVENTHOOK);

impl Drop for Hook {
    fn drop(&mut self) {
        unsafe {
            let _ = UnhookWinEvent(self.0);
        }
    }
}

fn hook(from: u32, to: u32, pid: u32, tid: u32) -> Hook {
    Hook(unsafe { SetWinEventHook(from, to, None, Some(on_window_event), pid, tid, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) })
}

/// Rare, system-wide: focus changes, end of a drag, minimize and restore.
pub fn global_hooks() -> [Hook; 3] {
    [
        hook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0, 0),
        hook(EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND, 0, 0),
        hook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND, 0, 0),
    ]
}

/// Hear when any of these windows moves, resizes, hides or closes. Limited to their own threads, because
/// a system-wide hook would wake us on every mouse move.
pub fn watch_covers(covers: &[HWND]) -> Vec<Hook> {
    COVERS.with(|c| *c.borrow_mut() = covers.iter().map(|h| h.0 as isize).collect());
    let mut seen = vec![];
    let mut v = vec![];
    for h in covers {
        let mut pid = 0;
        let tid = unsafe { GetWindowThreadProcessId(*h, Some(&mut pid)) };
        if tid != 0 && !seen.contains(&tid) {
            seen.push(tid);
            v.push(hook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, pid, tid));
        }
    }
    v
}
