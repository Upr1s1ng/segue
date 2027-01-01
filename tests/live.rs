//! Drives the real app on the real screen, without locking the PC and without taking focus.
//! `cargo test --profile quick --test live -- --ignored --nocapture` (about a minute and a half; do not touch the PC).
use std::path::PathBuf;
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_CMD: u32 = WM_APP + 1;
const WM_TEST: u32 = WM_APP + 2;
const PREVIEW: usize = 1;
const PAUSE: usize = 2;
const QUIT: usize = 3;
const HANG: usize = 1;
const LOSE_GPU: usize = 2;
const SPLIT: usize = 3;
const CRASH: usize = 4;
const UNCOVER: usize = 5;
const STATS: usize = 6;
const PLUG: usize = 7;
const MUSIC: usize = 10;
const NO_LAYER: usize = 12;
const IDLE_LOSS: usize = 13;
const NO_OVERLAY: usize = 14;
const CAPTURE: usize = 15;
const HEAVY: usize = 16;
const SETTINGS: usize = 4;

const WM_WTSSESSION_CHANGE: u32 = 0x02B1;

fn ms(n: u64) {
    sleep(Duration::from_millis(n));
}

fn log_dir() -> PathBuf {
    // One each, so tests off-screen can run side by side.
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("live-{}", std::thread::current().name().unwrap_or("log")))
}

fn log() -> String {
    std::fs::read_to_string(log_dir().join("segue.log")).unwrap_or_default()
}

fn main_window() -> Option<HWND> {
    unsafe { FindWindowW(w!("SegueMain"), None) }.ok()
}

fn post(m: u32, w: usize) {
    unsafe { PostMessageW(Some(main_window().expect("Segue is running")), m, WPARAM(w), LPARAM(0)) }.unwrap();
}

fn lock() {
    post(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize);
}

fn unlock() {
    post(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize);
}

/// Wait for a new log line containing `what`, looking after byte `from`.
fn expect(from: usize, what: &str, within: u64) -> String {
    let t = Instant::now();
    loop {
        let l = log();
        if let Some(x) = l[from..].lines().find(|x| x.contains(what)) {
            return x.to_string();
        }
        assert!(t.elapsed() < Duration::from_millis(within), "no '{what}' within {within} ms; log since:\n{}", &l[from..]);
        ms(10);
    }
}

/// Number right after `key` in a log line.
fn num(line: &str, key: &str) -> f64 {
    let s = line.split_once(key).unwrap_or_else(|| panic!("'{key}' in '{line}'")).1;
    s.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<String>().parse().unwrap()
}

fn overlay_visible() -> bool {
    let mut h = unsafe { FindWindowExW(None, None, w!("SegueOverlay"), None) };
    while let Ok(x) = h {
        if unsafe { IsWindowVisible(x) }.as_bool() {
            return true;
        }
        h = unsafe { FindWindowExW(None, Some(x), w!("SegueOverlay"), None) };
    }
    false
}

fn pid() -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(main_window().unwrap(), Some(&mut p)) };
    p
}

fn cpu_ms(p: u32) -> f64 {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, p).unwrap();
        let mut t = [FILETIME::default(); 4];
        let [a, b, k, u] = &mut t;
        GetProcessTimes(h, a, b, k, u).unwrap();
        CloseHandle(h).unwrap();
        [t[2], t[3]].iter().map(|f| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e4).sum()
    }
}

/// CPU use in percent of one core.
fn cpu_over(p: u32, secs: u64) -> f64 {
    let a = cpu_ms(p);
    sleep(Duration::from_secs(secs));
    (cpu_ms(p) - a) / (secs as f64 * 10.0)
}

fn memory_mb(p: u32) -> (f64, f64) {
    let out = Command::new("powershell")
        .args(["-NoProfile", "-c", &format!("$p=Get-Process -Id {p}; \"$($p.WorkingSet64) $($p.PrivateMemorySize64)\"")])
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&out.stdout).into_owned();
    let v: Vec<f64> = s.split_whitespace().map(|x| x.parse::<f64>().unwrap() / 1048576.0).collect();
    (v[0], v[1])
}

fn send(i: INPUT) {
    unsafe { SendInput(&[i], size_of::<INPUT>() as i32) };
}

/// F24: a key no app uses.
fn press_key() {
    for f in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
        send(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_F24, dwFlags: f, ..Default::default() } } });
    }
}

/// One wheel unit out of 120: goes through the mouse path without visibly scrolling anything.
fn nudge_wheel() {
    for d in [1i32, -1] {
        send(INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { mouseData: d as u32, dwFlags: MOUSEEVENTF_WHEEL, ..Default::default() } } });
    }
}

/// Count frames that really reached the screen during `span`.
fn frames_on_screen(span: Duration) -> Result<u32> {
    unsafe {
        let mut dev = None;
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), Default::default(), None, D3D11_SDK_VERSION, Some(&mut dev), None, None)?;
        let dev = dev.unwrap();
        let out: IDXGIOutput1 = dev.cast::<IDXGIDevice>()?.GetAdapter()?.EnumOutputs(0)?.cast()?;
        let dup = out.DuplicateOutput(&dev)?;
        let (t, mut n) = (Instant::now(), 0);
        while t.elapsed() < span {
            let (mut i, mut r) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match dup.AcquireNextFrame(50, &mut i, &mut r) {
                Ok(()) => {
                    n += i.AccumulatedFrames;
                    dup.ReleaseFrame()?;
                }
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {}
                Err(e) => return Err(e),
            }
        }
        Ok(n)
    }
}

/// A borderless window filling the screen, like a borderless game. Shown without taking focus.
struct FakeGame(HWND);

impl FakeGame {
    fn open() -> Self {
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        unsafe {
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("SegueFakeGame"), hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), ..Default::default() };
            RegisterClassW(&wc);
            let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let h = CreateWindowExW(WS_EX_TOPMOST, w!("SegueFakeGame"), w!("game"), WS_POPUP, 0, 0, w, h, None, None, None, None).unwrap();
            let _ = ShowWindow(h, SW_SHOWNA);
            Self(h)
        }
    }
}

impl Drop for FakeGame {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(h) = main_window() {
            // After a crash this is not our child but the one the watchdog started.
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(h, Some(&mut pid));
                let p = OpenProcess(PROCESS_SYNCHRONIZE, false, pid);
                let _ = PostMessageW(Some(h), WM_CMD, WPARAM(QUIT), LPARAM(0));
                if let Ok(p) = p {
                    WaitForSingleObject(p, 5000);
                    let _ = CloseHandle(p);
                }
            }
        }
        let _ = self.0.wait();
    }
}

fn start() -> Child {
    Command::new(std::env::var_os("SEGUE_EXE").unwrap_or(env!("CARGO_BIN_EXE_segue").into())).env("SEGUE_LOG_DIR", log_dir()).env("SEGUE_TEST", "1").spawn().unwrap()
}

/// Empty data folder with these settings.
fn fresh(settings: &str) {
    let _ = std::fs::remove_dir_all(log_dir());
    std::fs::create_dir_all(log_dir()).unwrap();
    std::fs::write(log_dir().join("settings.txt"), settings).unwrap();
}

/// Several made-up GPU losses in one test are not one bad day.
fn forgive() {
    let _ = std::fs::remove_file(log_dir().join("safety.txt"));
}

fn wallpaper() -> String {
    let mut b = [0u16; 260];
    unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, 260, Some(b.as_mut_ptr() as _), Default::default()) }.unwrap();
    String::from_utf16_lossy(&b).trim_end_matches('\0').to_string()
}

/// Changes the real wallpaper for a few seconds and puts it back.
#[test]
#[ignore = "changes the wallpaper"]
fn still_wallpaper_when_the_layer_fails() {
    fresh("lock=false");
    still_wallpaper();
    println!("the same with the user's own pictures");
    fresh(&format!("lock=false\nmine=true\npair={}", pair(1, 2, "auto")));
    put();
    still_wallpaper();
}

fn still_wallpaper() {
    let own = wallpaper();
    let app = Running(start());
    expect(0, "built", 5000);
    let at = log().len();
    post(WM_TEST, NO_LAYER);
    println!("{}", expect(at, "still wallpaper instead: Ok", 9000));
    ms(500);
    assert!(wallpaper().contains("segue-still-"), "{}", wallpaper());
    post(WM_TEST, NO_LAYER);
    expect(at, "the user's own is back", 5000);
    ms(500);
    assert_eq!(wallpaper(), own);
    println!("safe mode, and out of it again");
    let at = log().len();
    std::fs::write(log_dir().join("safety.txt"), "safe=lost\n").unwrap();
    post(WM_CMD, SETTINGS);
    println!("{}", expect(at, "safe mode, still wallpaper instead: Ok", 9000));
    ms(500);
    assert!(wallpaper().contains("segue-still-"), "{}", wallpaper());
    forgive();
    post(WM_CMD, SETTINGS);
    expect(at, "the user's own is back", 5000);
    ms(500);
    assert_eq!(wallpaper(), own);
    println!("quitting in safe mode puts it back too");
    let at = log().len();
    std::fs::write(log_dir().join("safety.txt"), "safe=lost\n").unwrap();
    post(WM_CMD, SETTINGS);
    expect(at, "still wallpaper instead: Ok", 9000);
    drop(app);
    ms(500);
    assert_eq!(wallpaper(), own);
}

#[test]
#[ignore = "draws on the real screen"]
fn live() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }; // fails if already set
    assert!(main_window().is_none(), "quit the running Segue first");
    fresh("lock=false\ngentle=off\nover_apps=true"); // whatever is open on this PC
    let focus = unsafe { GetForegroundWindow() };
    let mut app = Running(start());
    expect(0, "built", 5000);
    ms(300);

    println!("single instance");
    assert!(start().wait().unwrap().success());
    expect(0, "already running", 100);
    assert!(matches!(app.0.try_wait(), Ok(None)));

    println!("lock, unlock");
    let at = log().len();
    lock();
    ms(400);
    assert!(!overlay_visible(), "nothing topmost while locked");
    unlock();
    let shown = num(&expect(at, "overlay shown", 500), "at +");
    let gone = expect(at, "overlay gone", 3200);
    println!("  shown +{shown} ms; {gone}");
    assert!(shown < 50.0);
    assert!((1840.0..1930.0).contains(&num(&gone, "at +")));
    assert!(!overlay_visible());

    println!("preview, counting frames that reach the screen");
    let at = log().len();
    post(WM_CMD, PREVIEW);
    ms(100);
    let n = frames_on_screen(Duration::from_millis(1400)).unwrap();
    let gone = expect(at, "overlay gone", 3200);
    println!("  {n} frames in 1.4 s; {gone}");
    assert!((2240.0..2340.0).contains(&num(&gone, "at +")));
    // The picture stands still for 500 ms of it and is not drawn again then: 54 of 84 refreshes, 105 of 135 in all.
    assert!(n >= 50 && num(&gone, "ms, ") >= 98.0, "60 fps while it moves");

    println!("dismiss by key and by mouse");
    for f in [press_key as fn(), nudge_wheel] {
        let at = log().len();
        lock();
        unlock();
        expect(at, "overlay shown", 500);
        ms(500);
        f();
        let hit = num(&expect(at, "dismissed", 300), "at +");
        let gone = num(&expect(at, "overlay gone", 500), "at +");
        println!("  input at +{hit}, gone at +{gone}");
        assert!(gone - hit < 160.0);
    }

    println!("rapid lock and unlock");
    let at = log().len();
    for i in 0..25u64 {
        lock();
        ms(i * 7 % 40);
        unlock();
        ms(i * 53 % 170);
    }
    lock();
    ms(100);
    assert!(!overlay_visible());
    unlock();
    ms(2200);
    assert!(!overlay_visible());
    assert!(!log()[at..].contains("failed") && !log()[at..].contains("lost"));

    println!("fullscreen app");
    let at = log().len();
    let game = FakeGame::open();
    lock();
    unlock();
    expect(at, "skipped, a fullscreen app", 500);
    post(WM_CMD, PREVIEW);
    ms(200);
    assert!(!overlay_visible());
    drop(game);
    post(WM_TEST, UNCOVER); // also rescans
    ms(200);
    post(WM_TEST, UNCOVER);

    println!("two monitors (simulated), screen change mid-transition");
    let at = log().len();
    post(WM_TEST, SPLIT);
    expect(at, "built 640x1080 + 1280x1080", 2000);
    post(WM_CMD, PREVIEW);
    println!("  {}", expect(at, "overlay gone", 3200));
    post(WM_TEST, SPLIT);
    ms(250);
    post(WM_CMD, PREVIEW); // the rebuild lands inside this one
    expect(at, "built 1920x1080", 2000);
    ms(2500);
    assert!(!overlay_visible());

    println!("GPU loss, idle and mid-transition");
    for wait in [0, 700] {
        forgive();
        let at = log().len();
        if wait > 0 {
            post(WM_CMD, PREVIEW);
            ms(wait);
        }
        post(WM_TEST, LOSE_GPU);
        println!("  {}", expect(at, "built", 2000));
        ms(2300);
        assert!(!overlay_visible());
        assert!(!log()[at..].contains("failed"));
    }

    println!("Explorer's restart broadcast, display off and on, sleep and wake");
    let at = log().len();
    post(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }, 0);
    post(WM_POWERBROADCAST, PBT_APMSUSPEND as usize);
    lock();
    post(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize);
    unlock();
    expect(at, "overlay gone", 3200);

    println!("live layer: at rest it must cost nothing, with music it flows");
    post(WM_TEST, UNCOVER);
    ms(6000); // glide out
    post(WM_TEST, STATS);
    ms(50);
    let at = log().len();
    let cpu = cpu_over(pid(), 5);
    post(WM_TEST, STATS);
    let l = expect(at, "live:", 500);
    println!("  at rest: {cpu:.2} % of one core; {l}");
    assert!(num(&l, "live: ") == 0.0 && l.contains("moving: false") && cpu < 0.6);
    post(WM_TEST, PLUG);
    post(WM_TEST, MUSIC);
    ms(3000);
    post(WM_TEST, STATS);
    ms(50);
    let at = log().len();
    let cpu = cpu_over(pid(), 8);
    post(WM_TEST, STATS);
    let l = expect(at, "live:", 500);
    println!("  {cpu:.1} % of one core; {l}");
    assert!(num(&l, "live: ") >= 230.0, "30 fps for 8 s means 240 frames");
    post(WM_TEST, UNCOVER);

    println!("idle: paused, then covered");
    post(WM_CMD, PAUSE);
    ms(2500);
    let cpu = cpu_over(pid(), 6);
    let (ws, private) = memory_mb(pid());
    println!("  {cpu:.2} % of one core, {ws:.1} MB working set, {private:.1} MB private");
    assert!(cpu < 0.6 && ws < 40.0);
    post(WM_CMD, PAUSE);

    println!("focus");
    let now = unsafe { GetForegroundWindow() };
    assert!(now == focus, "foreground window changed (or someone clicked)");

    forgive();
    println!("hang: the watchdog must clear the screen and restart Segue");
    let at = log().len();
    let old = pid();
    post(WM_CMD, PREVIEW);
    expect(at, "overlay shown", 500);
    let t = Instant::now();
    ms(300);
    post(WM_TEST, HANG);
    expect(at, "overlay stuck", 5500);
    println!("  cleared after {} ms", t.elapsed().as_millis());
    assert!(!overlay_visible());
    expect(at, "built", 5000);
    assert_ne!(pid(), old);

    forgive();
    println!("hang while only the live wallpaper is drawing");
    ms(5500);
    let at = log().len();
    post(WM_TEST, UNCOVER);
    post(WM_TEST, MUSIC);
    ms(300);
    post(WM_TEST, HANG);
    expect(at, "not responding", 9000);
    expect(at, "built", 5000);

    forgive();
    println!("crash: restarted too");
    ms(5500);
    let at = log().len();
    post(WM_TEST, CRASH);
    // Windows keeps a crashed program until its error report is written: 4.3 s the first time a build crashes.
    expect(at, "restarting", 10000);
    expect(at, "built", 5000);
}

/// Megabytes of GPU memory Windows counts for this process.
fn gpu_mb(p: u32) -> f64 {
    let c = format!("(Get-Counter '\\GPU Process Memory(pid_{p}_*)\\Total Committed').CounterSamples | measure CookedValue -Sum | % Sum");
    let ask = || String::from_utf8_lossy(&Command::new("powershell").args(["-NoProfile", "-c", &c]).output().unwrap().stdout).trim().replace(',', ".").parse::<f64>().ok();
    // Now and then Windows has no answer. NaN fails every check that needs one.
    ask().or_else(ask).unwrap_or(f64::NAN) / 1048576.0
}

fn count(from: usize, what: &str) -> usize {
    log()[from..].lines().filter(|l| l.contains(what)).count()
}

/// Prints every result before failing, so one run shows them all.
fn verdict(bad: &mut Vec<String>, name: &str, ok: bool, what: String) {
    println!("{} {name}: {what}", if ok { "ok  " } else { "FAIL" });
    if !ok {
        bad.push(name.into());
    }
}

/// Things that go wrong while nobody is looking. About 45 s; only a few short previews are visible.
#[test]
#[ignore = "draws on the real screen"]
fn faults() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    assert!(main_window().is_none(), "quit the running Segue first");
    let mut bad = vec![];

    fresh("lock=false\nmusic=false");
    let mut hung = 0;
    for _ in 0..12 {
        let mut c = start();
        let t = Instant::now();
        while main_window().is_none() && t.elapsed() < Duration::from_secs(3) {
            std::hint::spin_loop();
        }
        post(WM_CMD, QUIT);
        let t = Instant::now();
        while c.try_wait().unwrap().is_none() {
            if t.elapsed() > Duration::from_secs(3) {
                hung += 1;
                c.kill().unwrap();
                c.wait().unwrap();
                break;
            }
            ms(5);
        }
    }
    verdict(&mut bad, "quit right after the start", hung == 0, format!("{hung} of 12 hung"));

    fresh("lock=false\nmusic=false\nspeed=60\ngentle=off");
    let _app = Running(start());
    expect(0, "built", 5000);
    ms(1500);

    let at = log().len();
    post(WM_TEST, IDLE_LOSS);
    ms(1500);
    verdict(&mut bad, "GPU lost while idle", count(at, "GPU device lost") == 1, format!("noticed {} times", count(at, "GPU device lost")));

    let p = pid();
    ms(2500);
    let base = gpu_mb(p);
    post(WM_TEST, CAPTURE);
    ms(1500);
    let after = gpu_mb(p);
    verdict(&mut bad, "GPU memory after an export", after < base + 2.0, format!("{base:.1} -> {after:.1} MB"));
    lock();
    ms(500);
    let locked = gpu_mb(p);
    post(WM_WTSSESSION_CHANGE, WTS_CONSOLE_CONNECT as usize);
    ms(2500);
    let after = gpu_mb(p);
    verdict(&mut bad, "GPU memory after a lock without unlock", after < base + 2.0, format!("{base:.1} -> {locked:.1} locked -> {after:.1} MB"));

    let at = log().len();
    post(WM_TEST, NO_OVERLAY);
    lock();
    ms(6000);
    let n = count(at, "drawing failed");
    verdict(&mut bad, "overlay refused while locked", n == 4 && count(at, "safe mode: Some(Failed)") == 1, format!("{n} tries, then safe mode"));
    post(WM_TEST, NO_OVERLAY);
    forgive();
    post(WM_CMD, SETTINGS);
    post(WM_WTSSESSION_CHANGE, WTS_CONSOLE_CONNECT as usize);
    ms(4000);

    // The slowest preview, then a lock and unlock so quick that the overlay never leaves the screen.
    let at = log().len();
    post(WM_CMD, PREVIEW);
    ms(2900);
    lock();
    unlock();
    ms(3600);
    verdict(&mut bad, "healthy but long overlay", count(at, "overlay stuck") == 0, format!("killed {} times", count(at, "overlay stuck")));


    // Something keeps ending the watchdog, a virus scanner for one.
    let at = log().len();
    let exe = std::env::var("SEGUE_EXE").unwrap_or("segue.exe".into());
    let exe = exe.rsplit('\\').next().unwrap();
    let (t, me) = (Instant::now(), format!("PID ne {}", pid()));
    while t.elapsed() < Duration::from_secs(6) {
        Command::new("taskkill").args(["/F", "/IM", exe, "/FI", &me]).output().unwrap();
        ms(200);
    }
    let n = count(at, "watchdog is gone");
    verdict(&mut bad, "watchdog that cannot live", (1..=2).contains(&n), format!("{n} new ones in 6 s"));

    assert!(bad.is_empty(), "{bad:?}");
}

/// Frame to frame change of the whole screen, 0 to 255, while `f` runs. Pixels are compared and forgotten.
fn changes(span: Duration, f: impl FnOnce()) -> Result<Vec<f64>> {
    unsafe {
        let (mut dev, mut ctx) = (None, None);
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), Default::default(), None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
        let (dev, ctx) = (dev.unwrap(), ctx.unwrap());
        let out: IDXGIOutput1 = dev.cast::<IDXGIDevice>()?.GetAdapter()?.EnumOutputs(0)?.cast()?;
        let dup = out.DuplicateOutput(&dev)?;
        let (mut cpu, mut last, mut v): (Option<ID3D11Texture2D>, Vec<u8>, Vec<f64>) = (None, vec![], vec![]);
        let mut f = Some(f);
        let mut t = Instant::now();
        while t.elapsed() < span {
            let (mut i, mut r) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match dup.AcquireNextFrame(30, &mut i, &mut r) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
                Err(e) => return Err(e),
            }
            let tex: ID3D11Texture2D = r.unwrap().cast()?;
            if cpu.is_none() {
                let mut d = D3D11_TEXTURE2D_DESC::default();
                tex.GetDesc(&mut d);
                d = D3D11_TEXTURE2D_DESC { Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0, ..d };
                dev.CreateTexture2D(&d, None, Some(&mut cpu))?;
            }
            let c = cpu.as_ref().unwrap();
            ctx.CopyResource(c, &tex);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(c, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let px: Vec<u8> = (0..1080usize).step_by(24).flat_map(|y| (0..1920usize).step_by(24).map(move |x| (x, y))).map(|(x, y)| *(m.pData as *const u8).add(y * m.RowPitch as usize + x * 4 + 1)).collect();
            ctx.Unmap(c, 0);
            dup.ReleaseFrame()?;
            if v.is_empty() && px.iter().all(|p| *p == 0) {
                continue; // the first frame after `DuplicateOutput` can be empty
            }
            if !last.is_empty() {
                v.push(last.iter().zip(&px).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / px.len() as f64);
            }
            last = px;
            if let Some(f) = f.take() {
                f();
                t = Instant::now();
            }
        }
        Ok(v)
    }
}

/// A preview cut off while solid, then another one: the old picture must not show for a frame. About 25 s.
#[test]
#[ignore = "draws on the real screen"]
fn no_old_picture_flashes() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    assert!(main_window().is_none(), "quit the running Segue first");
    fresh("lock=false\nmusic=false");
    let _app = Running(start());
    expect(0, "built", 5000);
    ms(1500);
    let mut worst: f64 = 0.0;
    for _ in 0..8 {
        post(WM_CMD, PREVIEW);
        ms(1100);
        lock();
        ms(250);
        post(WM_WTSSESSION_CHANGE, WTS_CONSOLE_CONNECT as usize);
        ms(100);
        // The preview fades in over 250 ms, so its first frames are all but invisible.
        let v = changes(Duration::from_millis(90), || post(WM_CMD, PREVIEW)).unwrap();
        println!("{v:.1?}");
        worst = worst.max(v.iter().cloned().fold(0.0, f64::max));
        ms(500);
        press_key();
        ms(700);
    }
    assert!(worst < 12.0, "a frame differs by {worst:.1}");
}

// ---- The unlock rule, on made-up monitors far outside the real ones. Runs beside a Segue in use.

const SCREENS: [(i32, i32); 2] = [(-9000, -9000), (-8300, -9000)];
const SCREEN: (i32, i32) = (640, 480);

/// A window of our own on made-up monitor `n`. Segue is told to look at nothing but these.
struct Dummy(HWND);

impl Dummy {
    fn open(n: usize, inset: i32, style: WINDOW_STYLE, ex: WINDOW_EX_STYLE) -> Self {
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        unsafe {
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("SegueDummy"), ..Default::default() };
            RegisterClassW(&wc);
            let ((x, y), (w, h)) = (SCREENS[n], SCREEN);
            let h = CreateWindowExW(ex, w!("SegueDummy"), w!("Segue test"), style, x + inset, y + inset, w - 2 * inset, h - 2 * inset, None, None, None, None).unwrap();
            let _ = ShowWindow(h, SW_SHOWNA);
            let d = Self(h);
            d.pump();
            d
        }
    }
    fn app(n: usize) -> Self {
        Self::open(n, 60, WS_OVERLAPPEDWINDOW, Default::default())
    }
    /// Fills the monitor without a frame, like a borderless game.
    fn game(n: usize) -> Self {
        Self::open(n, 0, WS_POPUP, Default::default())
    }
    fn popup(n: usize) -> Self {
        Self::open(n, 100, WS_POPUP, WS_EX_TOPMOST)
    }
    fn tool(n: usize) -> Self {
        Self::open(n, 100, WS_OVERLAPPEDWINDOW, WS_EX_TOOLWINDOW)
    }
    fn minimize(&self) {
        let _ = unsafe { ShowWindow(self.0, SW_SHOWMINNOACTIVE) };
        self.pump();
    }
    fn minimized(&self) -> bool {
        self.pump();
        unsafe { IsIconic(self.0) }.as_bool()
    }
    /// Our windows belong to this thread, so it has to answer for them.
    fn pump(&self) {
        let mut m = MSG::default();
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
    }
}

impl Drop for Dummy {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

fn windows_of(pid: u32, class: PCWSTR) -> Vec<HWND> {
    let (mut v, mut h) = (vec![], unsafe { FindWindowExW(None, None, class, None) });
    while let Ok(x) = h {
        let mut p = 0;
        unsafe { GetWindowThreadProcessId(x, Some(&mut p)) };
        if p == pid {
            v.push(x);
        }
        h = unsafe { FindWindowExW(None, Some(x), class, None) };
    }
    v
}

/// Segue on the made-up monitors. The user's own copy is neither asked nor stopped.
struct Aside(Child);

impl Aside {
    fn start(settings: &str) -> Self {
        Self::clean(settings);
        let a = Self::go(&[]);
        expect(0, "built 640x480 + 640x480", 5000);
        ms(300);
        a
    }
    fn clean(settings: &str) {
        fresh(&format!("lock=false\nmusic=false\ntime=false\nspeed=160\n{settings}"));
    }
    /// Start it on what is in the data folder.
    fn go(env: &[(&str, &str)]) -> Self {
        Self::with(&[], env)
    }
    fn with(args: &[&str], env: &[(&str, &str)]) -> Self {
        let s: Vec<String> = SCREENS.iter().map(|(x, y)| format!("{x},{y},{},{}", x + SCREEN.0, y + SCREEN.1)).collect();
        let exe = std::env::var("SEGUE_EXE").unwrap_or(env!("CARGO_BIN_EXE_segue").into());
        let c = Command::new(exe).args(args).env("SEGUE_LOG_DIR", log_dir()).env("SEGUE_TEST", "1").env("SEGUE_ONLY", "SegueDummy").env("SEGUE_SCREENS", s.join(";")).envs(env.iter().copied()).spawn().unwrap();
        Self(c)
    }
    fn windows(&self, class: PCWSTR) -> Vec<HWND> {
        windows_of(self.0.id(), class)
    }
    fn send(&self, m: u32, w: usize) {
        unsafe { PostMessageW(Some(self.windows(w!("SegueMain"))[0]), m, WPARAM(w), LPARAM(0)) }.unwrap();
    }
    /// Which made-up monitors have an overlay up.
    fn overlays(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self
            .windows(w!("SegueOverlay"))
            .into_iter()
            .filter(|h| unsafe { IsWindowVisible(*h) }.as_bool())
            .map(|h| {
                let mut r = RECT::default();
                unsafe { GetWindowRect(h, &mut r) }.unwrap();
                SCREENS.iter().position(|s| *s == (r.left, r.top)).expect("an overlay outside the made-up monitors")
            })
            .collect();
        v.sort();
        v
    }
    /// Lock, do something, unlock. Returns where overlays were seen and what the log says about it.
    fn round(&self, meanwhile: impl FnOnce(), dummies: &[&Dummy]) -> (Vec<usize>, String) {
        let at = log().len();
        self.send(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize);
        ms(150);
        meanwhile();
        ms(150);
        assert!(self.overlays().is_empty(), "nothing topmost while locked");
        self.send(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize);
        expect(at, "at -8300,-9000:", 1000);
        let (t, mut seen) = (Instant::now(), vec![]);
        while t.elapsed() < Duration::from_millis(1700) {
            dummies.iter().for_each(|d| d.pump());
            for n in self.overlays() {
                if !seen.contains(&n) {
                    seen.push(n);
                }
            }
            ms(5);
        }
        seen.sort();
        assert!(self.overlays().is_empty(), "gone in time");
        let l = log()[at..].to_string();
        assert!(!l.contains("failed") && !l.contains("lost"), "{l}");
        l.lines().filter(|l| ["unlock:", "minimized", "overlay"].iter().any(|k| l.contains(k))).for_each(|l| println!("    {}", &l[24..]));
        (seen, l)
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        for h in self.windows(w!("SegueMain")) {
            let _ = unsafe { PostMessageW(Some(h), WM_CMD, WPARAM(QUIT), LPARAM(0)) };
        }
        let _ = self.0.wait();
    }
}

/// About 40 s. Everything happens off-screen, takes no focus and touches only windows made here.
#[test]
#[ignore = "starts Segue on made-up monitors"]
fn unlock_rules() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    const APP: &str = "skipped, an app window is open";
    const GAME: &str = "skipped, a fullscreen app is running";
    const NOTHING: Vec<usize> = vec![];

    {
        let s = Aside::start("");
        println!("only the desktop");
        assert_eq!(s.round(|| (), &[]).0, [0, 1]);

        println!("popup, tool window and a minimized app");
        let (p, t, m) = (Dummy::popup(0), Dummy::tool(1), Dummy::app(0));
        m.minimize();
        assert_eq!(s.round(|| (), &[&p, &t, &m]).0, [0, 1]);
        assert!(m.minimized() && !p.minimized() && !t.minimized());
        drop((p, t, m));

        println!("an app on one monitor");
        let a = Dummy::app(0);
        let (seen, l) = s.round(|| (), &[&a]);
        assert_eq!(seen, [1]);
        assert!(l.contains(APP) && l.contains("plays, only the desktop is showing"));

        println!("an app on both");
        let b = Dummy::app(1);
        let (seen, l) = s.round(|| (), &[&a, &b]);
        assert_eq!(seen, NOTHING);
        assert!(!l.contains("overlay"), "no trace of one: {l}");
        s.send(WM_TEST, STATS);
        ms(100);
        let at = log().len();
        ms(1000);
        s.send(WM_TEST, STATS);
        let l = expect(at, "live:", 500);
        assert!(l.contains("live: 0 frames") && l.contains("moving: false"), "the desktop is finished: {l}");
        assert!(!a.minimized() && !b.minimized());
        drop((a, b));

        println!("a game that minimizes itself when the PC locks");
        let g = Dummy::game(0);
        s.send(WM_TEST, UNCOVER); // look again
        s.send(WM_TEST, UNCOVER);
        ms(100);
        let (seen, l) = s.round(|| g.minimize(), &[&g]);
        assert_eq!(seen, NOTHING);
        assert!(l.contains(GAME));
    }
    {
        let s = Aside::start("over_apps=true");
        println!("over open apps");
        let a = Dummy::app(0);
        let (seen, l) = s.round(|| (), &[&a]);
        assert_eq!(seen, [0, 1]);
        assert!(l.contains("plays over open apps") && !a.minimized());
        println!("but not over a game");
        let g = Dummy::game(1);
        let (seen, l) = s.round(|| (), &[&a, &g]);
        assert_eq!(seen, NOTHING);
        assert!(l.contains(GAME));
    }
    {
        let s = Aside::start("to_desktop=true");
        println!("always to the desktop");
        let (a, b, mine, t) = (Dummy::app(0), Dummy::app(1), Dummy::app(1), Dummy::tool(0));
        mine.minimize();
        let (seen, l) = s.round(|| (), &[&a, &b, &mine, &t]);
        assert_eq!(seen, [0, 1]);
        assert!(l.contains("minimized 2 of 2 open windows"), "{l}");
        assert!(l.find("overlay shown").unwrap() < l.find("minimized 2").unwrap(), "behind the overlay");
        assert!(a.minimized() && b.minimized() && mine.minimized() && !t.minimized());
        println!("again: nothing comes back");
        assert_eq!(s.round(|| (), &[&a, &b, &mine, &t]).0, [0, 1]);
        assert!(a.minimized() && b.minimized() && mine.minimized());
        println!("a game: hands off everything");
        let (g, c) = (Dummy::game(0), Dummy::app(1));
        let (seen, l) = s.round(|| (), &[&g, &c]);
        assert_eq!(seen, NOTHING);
        assert!(l.contains(GAME) && !g.minimized() && !c.minimized());
        println!("a game that minimized itself stays as it is");
        s.send(WM_TEST, UNCOVER);
        s.send(WM_TEST, UNCOVER);
        ms(100);
        let (seen, _) = s.round(|| g.minimize(), &[&g, &c]);
        assert_eq!(seen, NOTHING);
        assert!(g.minimized() && !c.minimized());
    }
}

fn data(name: &str) -> String {
    std::fs::read_to_string(log_dir().join(name)).unwrap_or_default()
}

/// Wait until `f` holds.
fn until(what: &str, within: u64, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_millis(within), "{what}; log:\n{}", log());
        ms(5);
    }
}

/// GPU trouble, all of it pretended. Off-screen like `unlock_rules`, about 40 s. The user's own wallpaper is never touched.
#[test]
#[ignore = "starts Segue on made-up monitors"]
fn safety() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let own = wallpaper();
    let marker = || log_dir().join("drawing.txt").exists();

    {
        println!("the marker is there while something is drawn and only then; nothing is drawn while locked");
        let s = Aside::start("gentle=off");
        until("no marker at rest", 1500, || !marker());
        let at = log().len();
        s.send(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize);
        ms(400);
        s.send(WM_TEST, 11); // another time of day behind the lock screen
        s.send(WM_TEST, STATS);
        ms(50);
        s.send(WM_TEST, SPLIT); // and other monitors
        ms(900);
        s.send(WM_TEST, SPLIT);
        ms(900);
        assert!(!marker(), "nothing to draw behind the lock screen");
        s.send(WM_TEST, STATS);
        let l = expect(at, "live: 0 frames", 500);
        println!("  {l}");
        assert!(log()[at..].matches("built").count() >= 2, "but it is ready for the unlock");
        let cpu = cpu_ms(s.0.id());
        s.send(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize);
        expect(at, "overlay shown", 500);
        assert!(marker(), "on disk before the first frame can be seen");
        let gone = expect(at, "overlay gone", 3000);
        println!("  {gone}");
        until("the marker goes with the last frame", 9000, || !marker());
        let cpu = cpu_ms(s.0.id()) - cpu;
        println!("  {cpu:.0} ms of processor time");
        assert!(cpu < 1000.0, "never waits by spinning, also while the real display is off");

        println!("the display goes off in the middle");
        let at = log().len();
        s.send(WM_CMD, PREVIEW);
        expect(at, "overlay shown", 500);
        s.send(WM_POWERBROADCAST, PBT_APMSUSPEND as usize);
        until("the overlay goes", 300, || s.overlays().is_empty());
        until("the marker goes", 300, || !marker());
        s.send(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize);
        ms(300);

        println!("frames that take too long: smaller, slower, then Gentle, even with Gentle off smaller and slower");
        s.send(WM_TEST, HEAVY);
        // Whoever uses the PC meanwhile dismisses it with any key or click, as they should. Then once more.
        let (at, n) = (0..8)
            .find_map(|_| {
                let at = log().len();
                s.send(WM_CMD, PREVIEW);
                let n = num(&expect(at, "overlay gone", 3000), "ms, ");
                let cut = log()[at..].contains("dismissed by input");
                ms(if cut { 1500 } else { 0 });
                (!cut).then_some((at, n))
            })
            .expect("one preview without input");
        println!("  {n} frames");
        assert!((25.0..75.0).contains(&n), "drops to 30 fps: {n}");
        assert!(!log()[at..].contains("gentle: true"), "off is off");
        s.send(WM_TEST, HEAVY);
    }
    {
        println!("Gentle by itself: a GPU timeout in Windows' log");
        Aside::clean("gentle=auto");
        let day = today();
        let s = Aside::go(&[("SEGUE_FAULT", &day)]);
        expect(0, "gentle: true, because of Some(Faults)", 4000);
        ms(300);
        let at = log().len();
        s.send(WM_CMD, PREVIEW);
        let n = num(&expect(at, "overlay gone", 3000), "ms, ");
        println!("  {n} frames");
        assert!((25.0..60.0).contains(&n), "30 fps: {n}");
        drop(s);

        println!("an old one does not matter");
        let s = Aside::start("gentle=auto");
        expect(0, "gentle: false", 4000);
        s.send(WM_TEST, HEAVY);
        let at = log().len();
        s.send(WM_CMD, PREVIEW);
        println!("  {}", expect(at, "gentle: true, because of Some(Budget)", 3000));
    }
    {
        println!("the GPU goes away twice, five seconds apart");
        let s = Aside::start("gentle=auto");
        for n in 1..=2 {
            let at = log().len();
            s.send(WM_CMD, PREVIEW);
            expect(at, "overlay shown", 500);
            ms(200);
            s.send(WM_TEST, LOSE_GPU);
            until("the overlay goes at once", 300, || s.overlays().is_empty());
            until("and the marker", 300, || !marker());
            if n == 1 {
                let l = expect(at, "built", 3000);
                println!("  first: {l}");
                assert_eq!(log()[at..].matches("built").count(), 1);
                ms(5200);
            } else {
                println!("  second: {}", expect(at, "safe mode: Some(Lost)", 500));
                println!("  {}", expect(at, "would tell the user", 500));
                expect(at, "still wallpaper instead: Ok", 4000);
            }
        }
        println!("safe mode: no preview, no unlock, no charger, and no way out by itself");
        let at = log().len();
        s.send(WM_TEST, STATS); // counts from here on
        expect(at, "live: ", 500);
        let at = log().len();
        s.send(WM_CMD, PREVIEW);
        expect(at, "no preview", 500);
        s.send(WM_TEST, PLUG);
        let (seen, l) = s.round(|| (), &[]);
        assert!(seen.is_empty() && l.contains("skipped, Segue is in safe mode"), "{l}");
        ms(1500);
        s.send(WM_TEST, STATS);
        expect(at, "live: 0 frames", 500);
        assert!(!log()[at..].contains("built") && !marker());
        println!("  {:.1} MB private at rest", memory_mb(s.0.id()).1);
        assert_eq!(log().matches("would tell the user").count(), 1, "said once");
        drop(s);

        println!("still safe after a restart, and not said again");
        let from = log().len();
        let s = Aside::go(&[]);
        expect(from, "safe mode: Some(Lost)", 3000);
        expect(from, "still wallpaper instead: Ok", 4000);
        ms(500);
        assert!(!log()[from..].contains("would tell the user") && !log()[from..].contains("built"));
        println!("  {:.1} MB private at rest", memory_mb(s.0.id()).1);

        println!("turned back on in Settings");
        let at = log().len();
        // What its button writes; that it does so is tested in panel.rs.
        let text: String = data("safety.txt").lines().map(|l| if l.starts_with("safe=") { "safe=\n".into() } else if l.starts_with("losses=") { "losses=\n".into() } else { format!("{l}\n") }).collect();
        std::fs::write(log_dir().join("safety.txt"), text).unwrap();
        s.send(WM_CMD, SETTINGS);
        expect(at, "built 640x480 + 640x480", 3000);
        s.send(WM_CMD, PREVIEW);
        expect(at, "overlay gone", 4000);
        assert!(data("safety.txt").contains("fault=2"), "but it stays gentle");
        assert!(log()[at..].contains("gentle: true") || log()[from..].contains("gentle: true, because of Some(Faults)"));
    }
    {
        println!("killed in the middle: a marker, but the PC did not go down");
        let s = Aside::start("gentle=off");
        let at = log().len();
        s.send(WM_CMD, PREVIEW);
        expect(at, "overlay shown", 500);
        Command::new("taskkill").args(["/F", "/PID", &s.0.id().to_string()]).output().unwrap();
        drop(s);
        assert!(marker());
        let from = log().len();
        let s = Aside::go(&[]);
        println!("  {}", expect(from, "drawing.txt was left behind, the PC went down since: false", 3000));
        expect(from, "built", 4000);
        assert!(!log()[from..].contains("safe mode"));

        println!("and once more, but this time it did");
        let at = log().len();
        s.send(WM_CMD, PREVIEW);
        expect(at, "overlay shown", 500);
        Command::new("taskkill").args(["/F", "/PID", &s.0.id().to_string()]).output().unwrap();
        drop(s);
        let from = log().len();
        let _s = Aside::go(&[("SEGUE_DIED", "1")]);
        println!("  {}", expect(from, "safe mode: Some(Died)", 3000));
        println!("  {}", expect(from, "would tell the user", 500));
        ms(500);
        assert!(!log()[from..].contains("built") && !marker());
    }
    {
        println!("drawing keeps failing");
        let s = Aside::start("gentle=off");
        let at = log().len();
        s.send(WM_TEST, NO_OVERLAY);
        s.send(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize);
        println!("  {}", expect(at, "safe mode: Some(Failed)", 9000));
        ms(2000);
        let n = log()[at..].matches("drawing failed").count();
        assert_eq!(n, 4, "and then it stops trying");
    }
    assert_eq!(wallpaper(), own);
    assert!(!log_dir().join("wallpaper-original.txt").exists(), "never went near it");
}

/// Pictures 1 and 2 as Segue keeps them. Any name of the right form will do.
fn put() {
    let to = log_dir().join("pictures");
    std::fs::create_dir_all(&to).unwrap();
    for (n, f) in [(1, "plain.webp"), (2, "wide-colours.png")] {
        std::fs::copy(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/pictures").join(f), to.join(format!("{n:016x}.png"))).unwrap();
    }
}

fn pair(a: u32, b: u32, turn: &str) -> String {
    format!("{a:016x}.50 {b:016x}.50 {turn}")
}

/// The real lock picture, with pictures and with a style: ours while Segue runs, the user's own after quitting.
/// About 20 s, from an ordinary terminal (see `lock_screen_there_and_back`).
#[test]
#[ignore = "changes the lock screen"]
fn lock_picture_comes_back() {
    use windows::Storage::Streams::DataReader;
    use windows::System::UserProfile::LockScreen;
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let source = || LockScreen::OriginalImageFile().and_then(|u| u.AbsoluteUri()).map(|s| s.to_string()).unwrap_or_default();
    let shown = || {
        let s = LockScreen::GetImageStream().unwrap();
        let r = DataReader::CreateDataReader(&s.GetInputStreamAt(0).unwrap()).unwrap();
        let mut b = vec![0u8; s.Size().unwrap() as usize];
        r.LoadAsync(b.len() as u32).unwrap().join().unwrap();
        r.ReadBytes(&mut b).unwrap();
        b
    };
    let own = (source(), shown());
    assert!(!own.0.is_empty() && !own.0.ends_with("segue-lock.png"), "needs an ordinary terminal and a picture of the user's own");
    for mine in ["mine=false".to_string(), format!("mine=true\npair={}", pair(1, 2, "silk"))] {
        fresh(&format!("lock=true\nmusic=false\ntime=false\n{mine}"));
        put();
        for again in [false, true] {
            let at = log().len();
            let s = Aside::go(&[]);
            expect(at, "LockScreen(Set)", 15000);
            ms(300);
            assert!(source().ends_with("segue-lock.png") && shown() != own.1, "ours is up");
            drop(s);
            println!("{mine:?}, again: {again}: {}", expect(at, "own picture back: Ok", 100));
            assert!(own == (source(), shown()), "the user's own is back");
        }
    }
}

/// Opening Settings is enough to have Segue running, and it stays one. About 5 s.
#[test]
#[ignore = "starts Segue on made-up monitors"]
fn settings_starts_segue() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    Aside::clean("");
    let open = || Aside::with(&["--settings"], &[]);
    let first = open();
    let pid: u32 = expect(0, "started, pid ", 5000).split("started, pid ").nth(1).unwrap().split(',').next().unwrap().parse().unwrap();
    expect(0, "built 640x480 + 640x480", 5000);
    let at = log().len();
    let second = open();
    expect(at, "already running, leaving", 5000);
    let main = windows_of(pid, w!("SegueMain"))[0];
    for mut s in [first, second] {
        s.0.kill().unwrap();
        s.0.wait().unwrap();
    }
    ms(500);
    assert!(unsafe { IsWindow(Some(main)) }.as_bool(), "Segue stays when Settings closes");
    unsafe { PostMessageW(Some(main), WM_CMD, WPARAM(QUIT), LPARAM(0)) }.unwrap();
    expect(at, "quit", 3000);
}

/// The user's own pictures, on made-up monitors. About 30 s.
#[test]
#[ignore = "starts Segue on made-up monitors"]
fn pictures() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let own = wallpaper();
    let ready = || std::fs::read_dir(log_dir().join("pictures")).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("ready-")).count();
    {
        println!("a first start: a helper gets them ready, then everything as with a style");
        Aside::clean(&format!("mine=true\npair={}\nmusic=true\ntime=true", pair(1, 2, "silk")));
        put();
        let s = Aside::go(&[]);
        println!("  {}", expect(0, "pictures: ready for 640x480", 5000));
        expect(0, "built 640x480 + 640x480", 5000);
        ms(1500);
        assert_eq!((ready(), log().contains("time of day")), (1, false), "one size, and no time of day");
        assert_eq!(s.round(|| (), &[]).0, [0, 1]);
        let at = log().len();
        s.send(WM_TEST, LOSE_GPU);
        expect(at, "built 640x480 + 640x480", 4000);
        ms(300);
        assert_eq!(s.round(|| (), &[]).0, [0, 1], "also after the GPU was gone");

        println!("at rest nothing is drawn and nothing is kept");
        ms(8000);
        s.send(WM_TEST, STATS);
        let at = log().len();
        let cpu = cpu_ms(s.0.id());
        ms(2000);
        s.send(WM_TEST, STATS);
        println!("  {}", expect(at, "live: 0 frames", 500));
        println!("  {:.0} ms of processor time in 2 s, {:.1} MB private", cpu_ms(s.0.id()) - cpu, memory_mb(s.0.id()).1);
        println!("  {:.1} MB of GPU memory", gpu_mb(s.0.id()));

        println!("new settings: another transition and other pictures");
        let at = log().len();
        std::fs::write(log_dir().join("settings.txt"), format!("lock=false\nmine=true\nspeed=160\npair={}\n", pair(2, 1, "travel"))).unwrap();
        s.send(WM_CMD, SETTINGS);
        expect(at, "pictures: ready for 640x480", 5000);
        expect(at, "style: ", 500);
        ms(1500);
        assert_eq!(s.round(|| (), &[]).0, [0, 1]);

        println!("somebody empties our folder before the PC is locked");
        ms(2500); // until the textures are gone
        let at = log().len();
        std::fs::remove_dir_all(log_dir().join("pictures")).unwrap();
        put();
        let (seen, _) = s.round(|| ms(1200), &[]);
        println!("  played on {seen:?}; {}", log()[at..].lines().filter(|l| l.contains("pictures")).collect::<Vec<_>>().join("\n  "));
        assert!(!log()[at..].contains("safe mode"));
    }
    assert_eq!(wallpaper(), own);
}

/// The helper that gets pictures ready asks the model in one more process. Also with a model that is missing or broken.
/// With `DEPTH_MODEL` (the file) the depth model as well. Nothing is shown and no GPU is used. About 15 s.
#[test]
#[ignore = "runs Segue's helper processes"]
fn model() {
    let at = log_dir().join("model");
    let exe = at.join("segue.exe");
    for (what, says) in [("good", "pictures: the model took"), ("missing", "there is no model"), ("broken", "going without the model: it ended with")] {
        fresh("");
        put();
        std::fs::create_dir_all(&at).unwrap();
        std::fs::copy(std::env::var("SEGUE_EXE").unwrap_or(env!("CARGO_BIN_EXE_segue").into()), &exe).unwrap();
        match what {
            "good" => drop(std::fs::copy(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/model/u2netp.onnx"), at.join("u2netp.onnx")).unwrap()),
            "broken" => std::fs::write(at.join("u2netp.onnx"), b"this is no model").unwrap(),
            _ => {}
        }
        let t = Instant::now();
        let r = Command::new(&exe).arg("--pictures").arg(pair(1, 2, "travel")).arg("640x480").env("SEGUE_LOG_DIR", log_dir()).status().unwrap();
        println!("{what}: {} ms\n{}", t.elapsed().as_millis(), log());
        assert!(r.success() && log().contains(says) && log().contains("pictures: ready for 640x480"));
    }
    let Some(deep) = std::env::var_os("DEPTH_MODEL") else { return };
    // Kept under the same name either way, so a model that does not run here is not asked at every lock.
    for (what, says) in [("good", "the depth model took"), ("broken", "going without the depth model")] {
        fresh("");
        put();
        std::fs::create_dir_all(&at).unwrap();
        std::fs::copy(std::env::var("SEGUE_EXE").unwrap_or(env!("CARGO_BIN_EXE_segue").into()), &exe).unwrap();
        let to = log_dir().join("depth.onnx");
        std::fs::copy(&deep, &to).unwrap();
        if what == "broken" {
            std::fs::write(&to, vec![0; 27_258_801]).unwrap();
        }
        let r = Command::new(&exe).arg("--pictures").arg(pair(1, 2, "travel")).arg("640x480").env("SEGUE_LOG_DIR", log_dir()).status().unwrap();
        println!("depth, {what}\n{}", log());
        let there = std::fs::read_dir(log_dir().join("pictures")).unwrap().flatten().any(|f| f.file_name().to_string_lossy().starts_with("ready-6-m-"));
        let _ = std::fs::remove_file(to);
        assert!(r.success() && log().contains(says) && there, "{what}");
    }
}

/// One unlock with every style that came with the library, on made-up monitors. About 45 s.
#[test]
#[ignore = "starts Segue on made-up monitors"]
fn library_styles() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let own = wallpaper();
    {
        let s = Aside::start("style=ribbons");
        for style in ["aurora", "paper", "chrome", "glass", "dunes", "threads", "contours", "stars", "dots", "planet", "valley", "crystal", "island", "city", "diorama"] {
            let at = log().len();
            std::fs::write(log_dir().join("settings.txt"), format!("lock=false\nmusic=false\ntime=false\nspeed=160\nstyle={style}\n")).unwrap();
            s.send(WM_CMD, SETTINGS);
            expect(at, &format!("style: {style}"), 1000);
            ms(1200);
            assert_eq!(s.round(|| (), &[]).0, [0, 1], "{style}");
            assert!(!log()[at..].contains("failed") && !log()[at..].contains("safe mode"), "{style}: {}", &log()[at..]);
        }
        ms(9000);
        s.send(WM_TEST, STATS);
        let at = log().len();
        let cpu = cpu_ms(s.0.id());
        ms(2000);
        s.send(WM_TEST, STATS);
        println!("  {}", expect(at, "live: 0 frames", 500));
        println!("  {:.0} ms of processor time in 2 s, {:.1} MB private, {:.1} MB of GPU memory", cpu_ms(s.0.id()) - cpu, memory_mb(s.0.id()).1, gpu_mb(s.0.id()));
    }
    assert_eq!(wallpaper(), own);
}

/// Music keeps every style moving, on a made-up monitor of full size. About 60 s.
#[test]
#[ignore = "starts Segue on made-up monitors"]
fn music() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let set = |style: &str| std::fs::write(log_dir().join("settings.txt"), format!("lock=false\nmusic=true\ntime=false\nstyle={style}\n")).unwrap();
    Aside::clean("");
    set("ribbons");
    let s = Aside::go(&[("SEGUE_SCREENS", "-9000,-9000,-7080,-7920")]);
    expect(0, "built 1920x1080", 5000);
    s.send(WM_TEST, MUSIC);
    let mut dull = vec![];
    let only = std::env::var("STYLES").unwrap_or_default();
    for style in ["ribbons", "blobs", "ink", "aurora", "paper", "chrome", "glass", "dunes", "threads", "contours", "stars", "dots", "planet", "valley", "crystal", "island", "city", "diorama"].into_iter().filter(|s| only.is_empty() || only.split(',').any(|n| n == *s)) {
        set(style);
        s.send(WM_CMD, SETTINGS);
        ms(1500);
        s.send(WM_TEST, STATS);
        ms(50);
        let at = log().len();
        ms(3000);
        s.send(WM_TEST, STATS);
        let line = expect(at, "live: ", 500);
        println!("  {style}: {}", line.split("live: ").last().unwrap());
        if num(&line, "live: ") < 40.0 || log().contains("gentle: true, because of Some(Budget)") {
            dull.push(style);
        }
    }
    assert!(dull.is_empty(), "standing still while music plays: {dull:?}");
}

/// The user's own picture and everything it reacts to, on a made-up monitor of full size. About 75 s.
#[test]
#[ignore = "starts Segue on made-up monitors"]
fn reactions() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let own = wallpaper();
    {
        Aside::clean("");
        let set = |more: &str| std::fs::write(log_dir().join("settings.txt"), format!("lock=false\nmine=true\nmusic=true\npair={}\n{more}", pair(1, 2, "silk"))).unwrap();
        set("time_own=true");
        put();
        let s = Aside::go(&[("SEGUE_SCREENS", "-9000,-9000,-7080,-7920")]);
        expect(0, "built 1920x1080", 9000);
        ms(9000);
        let frames = |wait: u64| {
            s.send(WM_TEST, STATS);
            ms(50);
            let at = log().len();
            ms(wait);
            s.send(WM_TEST, STATS);
            let line = expect(at, "live: ", 500);
            (num(&line, "live: "), line.split("live: ").last().unwrap().to_string())
        };
        assert_eq!(frames(2000).0, 0.0, "nothing is drawn at rest");
        for (n, what) in [(7, "plugged in"), (8, "unplugged"), (17, "next song"), (18, "device"), (19, "back"), (9, "low battery"), (9, "charged again"), (11, "another time of day")] {
            s.send(WM_TEST, n);
            ms(100);
            let (n, line) = frames(3000);
            println!("  {what}: {line}");
            assert!(n > 15.0, "{what}");
        }
        ms(11_000);
        assert_eq!(frames(2000).0, 0.0, "and nothing once it is over");
        s.send(WM_TEST, MUSIC);
        ms(1500);
        let (n, line) = frames(4000);
        println!("  music: {line}");
        assert!((90.0..135.0).contains(&n), "30 fps: {n}");
        s.send(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize);
        ms(500);
        assert_eq!(frames(1500).0, 0.0, "locked");
        let at = log().len();
        s.send(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize);
        println!("  unlocked with music: {}", expect(at, "overlay gone", 6000));
        ms(500);
        assert!(frames(2000).0 > 40.0, "music goes on after the unlock");
        set("gentle=on");
        s.send(WM_CMD, SETTINGS);
        ms(1000);
        let (n, line) = frames(4000);
        println!("  music, gentle: {line}");
        assert!((50.0..90.0).contains(&n), "20 fps: {n}");
        s.send(WM_TEST, MUSIC);
        ms(9000);
        let cpu = cpu_ms(s.0.id());
        assert_eq!(frames(2000).0, 0.0, "the music is over");
        println!("  at rest: {:.0} ms of processor time in 2 s, {:.1} MB private, {:.1} MB of GPU memory", cpu_ms(s.0.id()) - cpu, memory_mb(s.0.id()).1, gpu_mb(s.0.id()));
        assert!(!log().contains("failed") && !log().contains("safe mode"), "{}", log());
    }
    assert_eq!(wallpaper(), own);
}

/// Segue on made-up screens, for what the mouse does.
struct Deep(Aside);

const ONE: (&str, &str) = ("-9000,-9000,-7080,-7920", "built 1920x1080");
const TWO: (&str, &str) = ("-9000,-9000,-7080,-7920;-12000,-9000,-9440,-7560", "built 1920x1080 + 2560x1440");

impl Deep {
    fn go(settings: &str, (screens, built): (&str, &str)) -> Self {
        Aside::clean("");
        Self::set(settings);
        put();
        let s = Aside::go(&[("SEGUE_SCREENS", screens)]);
        expect(0, built, 12_000);
        ms(9000);
        Self(s)
    }

    fn set(more: &str) {
        std::fs::write(log_dir().join("settings.txt"), format!("lock=false\npair={}\n{more}", pair(1, 2, "silk"))).unwrap();
    }

    fn frames(&self, wait: u64) -> (f64, String) {
        self.0.send(WM_TEST, STATS);
        ms(50);
        let at = log().len();
        ms(wait);
        self.0.send(WM_TEST, STATS);
        let line = expect(at, "live: ", 500);
        (num(&line, "live: "), line.split("live: ").last().unwrap().to_string())
    }

    /// Still, then some seconds of the mouse over the desktop, then still again.
    fn leans(&self, seconds: usize) {
        assert_eq!(self.used("depth on, mouse still", 2000).1, 0.0);
        for n in 0..seconds {
            self.0.send(WM_TEST, OVER);
            let line = self.frames(1000);
            println!("  mouse over the desktop, {n}: {}", line.1);
            assert!(line.0 > 20.0, "{n}: {}", line.0);
        }
        ms(5000);
        assert_eq!(self.frames(1000).0, 0.0, "it comes to rest");
        assert!(!log().contains("failed") && !log().contains("safe mode") && !log().contains("Some(Budget)"), "{}", log());
    }

    /// Processor time in ms, and frames.
    fn used(&self, what: &str, wait: u64) -> (f64, f64) {
        let p = self.0.0.id();
        let (cpu, (n, _)) = (cpu_ms(p), self.frames(wait));
        let cpu = cpu_ms(p) - cpu;
        println!("  {what}: {cpu:.0} ms of processor time in {wait} ms, {n} frames, {:.1} MB private, {:.1} MB of GPU memory", memory_mb(p).1, gpu_mb(p));
        (cpu, n)
    }
}

const OVER: usize = 20;
const REAL: usize = 21;
const AWAY: usize = 22;
const SAVER: usize = 23;

/// Near and far with the mouse, for long enough to see that the budget copes with two big screens. About 40 s.
#[test]
#[ignore = "starts Segue on made-up monitors"]
fn depth() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let d = Deep::go("mine=true\ndepth=0", TWO);
    d.used("depth off", 2000);
    d.0.send(WM_TEST, OVER);
    assert_eq!(d.frames(1500).0, 0.0, "off is off");
    Deep::set("mine=true\ndepth=60");
    d.0.send(WM_CMD, SETTINGS);
    ms(3000);
    d.leans(6);
}

/// The same with a style, on one screen. About 25 s.
#[test]
#[ignore = "starts Segue on made-up monitors"]
fn depth_style() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    Deep::go("mine=false\ndepth=60", ONE).leans(3);
}

/// Where the mouse must not do anything. About a minute.
#[test]
#[ignore = "starts Segue on made-up monitors"]
fn depth_waits() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let d = Deep::go("mine=true\ndepth=100", TWO);
    d.used("depth on, mouse still", 2000);
    d.0.send(WM_TEST, AWAY);
    ms(200);
    let (cpu, n) = d.used("mouse moves over other windows", 4000);
    assert!(n == 0.0 && cpu < 40.0, "{cpu} ms");
    d.0.send(WM_TEST, REAL);
    ms(1000);
    d.used("listening to the real mouse", 2000);
    d.0.send(WM_TEST, REAL);
    for (what, more) in [("gentle", "gentle=on"), ("battery saver", "gentle=off")] {
        Deep::set(&format!("mine=true\ndepth=100\n{more}"));
        d.0.send(WM_CMD, SETTINGS);
        if what != "gentle" {
            d.0.send(WM_TEST, SAVER);
        }
        ms(6000);
        d.0.send(WM_TEST, OVER);
        assert_eq!(d.frames(1500).0, 0.0, "{what}: off");
    }
    d.0.send(WM_TEST, SAVER);
    ms(1000);
    d.0.send(WM_TEST, OVER);
    assert!(d.frames(1500).0 > 30.0, "and on again");
    ms(20_000);
    let (cpu, n) = d.used("in the end", 2000);
    assert!(n == 0.0 && cpu < 16.0, "{cpu}");
    assert!(!log().contains("failed") && !log().contains("mouse: ") && !log().contains("safe mode"), "{}", log());
}

/// The same when something is missing, over the days, and with a GPU in trouble. About 40 s.
#[test]
#[ignore = "starts Segue on made-up monitors"]
fn pictures_in_trouble() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let own = wallpaper();
    {
        println!("a picture that is not there: the style plays");
        Aside::clean(&format!("mine=true\npair={}", pair(1, 3, "auto")));
        put();
        let s = Aside::go(&[]);
        println!("  {}", expect(0, "could not get them ready", 5000));
        expect(0, "built 640x480 + 640x480", 5000);
        ms(500);
        assert_eq!(s.round(|| (), &[]).0, [0, 1]);
        assert!(!log().contains("safe mode"));
    }
    {
        println!("the pair of the day, a while after the unlock");
        Aside::clean(&format!("mine=true\ndaily=true\npair_day=20200101\npair={}", pair(1, 2, "silk")));
        put();
        let line = |a, b, t, n: &str| format!("pictures\t{}\t100\t100\t{n}\n", pair(a, b, t));
        // The one after the first cannot be read, so it is passed over.
        std::fs::write(log_dir().join("presets.txt"), format!("{}{}{}", line(1, 2, "silk", "One"), line(3, 3, "auto", "Gone"), line(2, 2, "melt", "Two"))).unwrap();
        let s = Aside::go(&[]);
        expect(0, "built 640x480 + 640x480", 5000);
        ms(300);
        assert_eq!(s.round(|| (), &[]).0, [0, 1]);
        assert!(!log().contains("pair of the day"), "not right after it");
        println!("  {}", expect(0, "pair of the day: 0000000000000002.50 0000000000000002.50 melt", 14_000));
        assert!(data("settings.txt").contains(&format!("pair={}\n", pair(2, 2, "melt"))) && data("settings.txt").contains(&format!("pair_day={}", today())));
        let at = log().len();
        assert_eq!(s.round(|| (), &[]).0, [0, 1]);
        ms(9000);
        assert!(!log()[at..].contains("pair of the day"), "once a day");
    }
    {
        println!("safe mode and Gentle");
        Aside::clean(&format!("gentle=on\nmine=true\npair={}", pair(1, 2, "rings")));
        put();
        let s = Aside::go(&[]);
        expect(0, "built 640x480 + 640x480", 5000);
        ms(300);
        let at = log().len();
        s.send(WM_CMD, PREVIEW);
        let n = num(&expect(at, "overlay gone", 4000), "ms, ");
        println!("  gentle: {n} frames");
        assert!((25.0..75.0).contains(&n), "30 fps: {n}");
        ms(2000); // until the overlays are gone, so it has to make new ones
        s.send(WM_TEST, NO_OVERLAY);
        s.send(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize);
        println!("  {}", expect(at, "safe mode: Some(Failed)", 9000));
        s.send(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize);
        println!("  {}", expect(at, "still wallpaper instead: Ok", 4000));
    }
    assert_eq!(wallpaper(), own);
}

fn today() -> String {
    let o = Command::new("powershell").args(["-NoProfile", "-c", "Get-Date -Format yyyyMMdd"]).output().unwrap();
    String::from_utf8_lossy(&o.stdout).trim().into()
}

/// Hung twice in the middle of a transition: the watchdog clears the screen and starts Segue again, the second time
/// in safe mode. Off-screen, about 20 s.
#[test]
#[ignore = "starts Segue on made-up monitors"]
fn hangs() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let newest = || log().rsplit_once("started, pid ").map(|(_, l)| l.split(',').next().unwrap().parse::<u32>().unwrap()).unwrap();
    let s = Aside::start("gentle=off");
    let mut pid = s.0.id();
    for n in 1..=2 {
        ms(1000);
        let at = log().len();
        let main = windows_of(pid, w!("SegueMain"))[0];
        let send = |m: u32, w: usize| unsafe { PostMessageW(Some(main), m, WPARAM(w), LPARAM(0)) }.unwrap();
        send(WM_CMD, PREVIEW);
        expect(at, "overlay shown", 1000);
        ms(150);
        send(WM_TEST, HANG);
        println!("  {}", expect(at, "overlay stuck on screen", 6000));
        assert!(windows_of(pid, w!("SegueOverlay")).is_empty(), "nothing left on the screen");
        println!("  {}", expect(at, "restarting Segue", 1000));
        expect(at, "started, pid", 3000);
        pid = newest();
        if n == 1 {
            expect(at, "the PC went down since: false", 100);
            expect(at, "built", 3000);
        } else {
            println!("  {}", expect(at, "safe mode: Some(Lost)", 3000));
        }
    }
    ms(1000);
    let at = log().len();
    unsafe { PostMessageW(Some(windows_of(pid, w!("SegueMain"))[0]), WM_CMD, WPARAM(QUIT), LPARAM(0)) }.unwrap();
    expect(at, "quit", 1000);
    until("it is gone", 3000, || windows_of(pid, w!("SegueMain")).is_empty());
}
