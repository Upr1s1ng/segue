//! Drives the real settings window the way a screen reader and a mouse would, off-screen and without taking focus.
//! `cargo test --profile quick --test window -- --ignored --nocapture` (about 15 seconds; the PC can be used meanwhile).
use std::path::PathBuf;
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct App(Child);

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("window")
}

fn file(name: &str) -> String {
    std::fs::read_to_string(dir().join(name)).unwrap_or_default()
}

fn wait_for(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "{what}; log:\n{}", file("segue.log"));
        sleep(Duration::from_millis(20));
    }
}

/// The window of our own copy; the user may have one open too.
fn window(pid: u32) -> Result<HWND> {
    let mut h = unsafe { FindWindowExW(None, None, w!("SegueSettings"), None) };
    while let Ok(x) = h {
        let mut p = 0;
        unsafe { GetWindowThreadProcessId(x, Some(&mut p)) };
        if p == pid {
            break;
        }
        h = unsafe { FindWindowExW(None, Some(x), w!("SegueSettings"), None) };
    }
    h
}

/// Private memory in MB and processor time in ms.
fn cost(a: &App) -> (f64, f64) {
    use std::os::windows::io::AsRawHandle;
    let h = HANDLE(a.0.as_raw_handle());
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    let mut t = [FILETIME::default(); 4];
    let [a, b, c, d] = &mut t;
    unsafe {
        GetProcessMemoryInfo(h, &mut m as *mut _ as _, size_of_val(&m) as u32).unwrap();
        GetProcessTimes(h, a, b, c, d).unwrap();
    }
    let ms = |t: &FILETIME| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64 / 1e4;
    (m.PrivateUsage as f64 / 1048576.0, ms(&t[2]) + ms(&t[3]))
}

/// What Explorer sends along with files. Windows hands it over to the other process.
fn files(list: &[PathBuf]) -> usize {
    use windows::Win32::System::Memory::*;
    let mut b: Vec<u8> = [20u32, 100, 100, 0, 1].iter().flat_map(|n| n.to_le_bytes()).collect(); // DROPFILES
    list.iter().for_each(|p| p.to_str().unwrap().encode_utf16().chain([0]).for_each(|c| b.extend(c.to_le_bytes())));
    b.extend([0, 0]);
    unsafe {
        let m = GlobalAlloc(GHND, b.len()).unwrap();
        std::ptr::copy_nonoverlapping(b.as_ptr(), GlobalLock(m) as *mut u8, b.len());
        let _ = GlobalUnlock(m);
        m.0 as usize
    }
}

#[test]
#[ignore = "opens a window, off-screen"]
fn settings_window() {
    let _ = std::fs::remove_dir_all(dir());
    std::fs::create_dir_all(dir()).unwrap();
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
        let started = Instant::now();
        let mut app = App(Command::new(env!("CARGO_BIN_EXE_segue")).arg("--settings").env("SEGUE_TEST", "1").env("SEGUE_LOG_DIR", dir()).spawn().unwrap());
        let pid = app.0.id();
        wait_for("the window opens", || window(pid).is_ok_and(|h| IsWindowVisible(h).as_bool()));
        println!("open after {} ms", started.elapsed().as_millis());
        let h = window(pid).unwrap();
        let calm = |app: &App| {
            let mut pid = 0;
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
            assert_ne!(pid, app.0.id(), "tests do not take the focus");
        };
        calm(&app);

        // At rest: nothing drawn, no processor time.
        sleep(Duration::from_millis(1500));
        let a = cost(&app);
        sleep(Duration::from_secs(3));
        let b = cost(&app);
        println!("open and still: {:.1} MB private, {:.0} ms processor time in 3 s", b.0, b.1 - a.1);
        assert!(b.1 - a.1 < 40.0);

        // As a screen reader sees it.
        let uia: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
        // Otherwise every action first brings the window to the front.
        uia.SetAutoSetFocus(false).unwrap();
        let root = uia.ElementFromHandle(h).unwrap();
        let find = |id: &str| {
            let c = uia.CreatePropertyCondition(UIA_AutomationIdPropertyId, &id.into()).unwrap();
            root.FindFirst(TreeScope_Descendants, &c)
        };
        let all = root.FindAll(TreeScope_Children, &uia.CreateTrueCondition().unwrap()).unwrap();
        for i in 0..all.Length().unwrap() {
            let e = all.GetElement(i).unwrap();
            println!("  {:>12} {}", e.CurrentLocalizedControlType().unwrap().to_string(), e.CurrentName().unwrap());
        }
        assert!(all.Length().unwrap() >= 25);
        let r = find("Play").unwrap().CurrentBoundingRectangle().unwrap();
        let mut w = RECT::default();
        GetWindowRect(h, &mut w).unwrap();
        assert!(r.left > w.left && r.right < w.right && r.top > w.top && r.bottom < w.bottom, "{r:?} {w:?}");

        let speed: IUIAutomationRangeValuePattern = find("Speed").unwrap().GetCurrentPatternAs(UIA_RangeValuePatternId).unwrap();
        speed.SetValue(140.0).unwrap();
        calm(&app);
        wait_for("speed is saved", || file("settings.txt").contains("speed=140"));
        assert_eq!(speed.CurrentValue().unwrap(), 140.0);
        let music: IUIAutomationTogglePattern = find("Music").unwrap().GetCurrentPatternAs(UIA_TogglePatternId).unwrap();
        assert_eq!(music.CurrentToggleState().unwrap(), ToggleState_On);
        music.Toggle().unwrap();
        calm(&app);
        wait_for("music is off", || music.CurrentToggleState() == Ok(ToggleState_Off));
        for (id, key) in [("OverApps", "over_apps"), ("ToDesktop", "to_desktop")] {
            let e = find(id).unwrap();
            println!("  {}: {}", e.CurrentName().unwrap(), e.CurrentHelpText().unwrap());
            assert!(!e.CurrentHelpText().unwrap().is_empty());
            let t: IUIAutomationTogglePattern = e.GetCurrentPatternAs(UIA_TogglePatternId).unwrap();
            assert_eq!(t.CurrentToggleState().unwrap(), ToggleState_Off);
            t.Toggle().unwrap();
            wait_for(key, || file("settings.txt").contains(&format!("{key}=true")));
        }
        let on: IUIAutomationSelectionItemPattern = find("Gentle(1)").unwrap().GetCurrentPatternAs(UIA_SelectionItemPatternId).unwrap();
        println!("  {}: {}", find("Gentle(1)").unwrap().CurrentName().unwrap(), find("Gentle(1)").unwrap().CurrentHelpText().unwrap());
        assert!(!on.CurrentIsSelected().unwrap().as_bool());
        on.Select().unwrap();
        wait_for("gentle is saved", || file("settings.txt").contains("gentle=on"));
        assert!(on.CurrentIsSelected().unwrap().as_bool());
        calm(&app);
        let press = |id: &str| find(id).unwrap().GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).unwrap().Invoke().unwrap();
        press("Color(1)");
        wait_for("the colour picker opens", || find("Hex").is_ok());
        let hex: IUIAutomationValuePattern = find("Hex").unwrap().GetCurrentPatternAs(UIA_ValuePatternId).unwrap();
        hex.SetValue(&"#12ab34".into()).unwrap();
        calm(&app);
        wait_for("the colour is saved", || file("settings.txt").to_lowercase().contains("12ab34"));
        press("Done");
        press("Save");
        wait_for("the name can be typed", || find("Name").is_ok());
        calm(&app);
        for c in "Mine\r".encode_utf16() {
            // A key press as Windows sends it, straight to the window.
            let vk = if c == 13 { 13 } else { 0xE7 };
            PostMessageW(Some(h), WM_KEYDOWN, WPARAM(vk), LPARAM(1)).unwrap();
            if c != 13 {
                PostMessageW(Some(h), WM_CHAR, WPARAM(c as usize), LPARAM(1)).unwrap();
            }
        }
        wait_for("the preset has its name", || file("presets.txt").contains("\tMine\n"));

        // Behind the lock screen nothing is drawn, whatever is going on.
        let marker = || dir().join("drawing-settings.txt").exists();
        wait_for("the marker goes at rest", || !marker());
        PostMessageW(Some(h), WM_WTSSESSION_CHANGE, WPARAM(WTS_SESSION_LOCK as usize), LPARAM(0)).unwrap();
        press("Play");
        for _ in 0..20 {
            assert!(!marker(), "locked");
            sleep(Duration::from_millis(20));
        }
        PostMessageW(Some(h), WM_WTSSESSION_CHANGE, WPARAM(WTS_SESSION_UNLOCK as usize), LPARAM(0)).unwrap();
        wait_for("it goes on after the unlock", marker);
        sleep(Duration::from_secs(4));

        // The transition, at full speed.
        press("Play");
        let a = cost(&app);
        sleep(Duration::from_secs(3));
        let b = cost(&app);
        println!("playing: {:.1} MB private, {:.0} ms processor time in 3 s", b.0, b.1 - a.1);
        // The Library page: opened, searched, and a look chosen with a real click.
        let marked = |id: &str| find(id).unwrap().GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).unwrap();
        press("Library");
        wait_for("the library opens", || find("Shelf(0)").is_ok());
        println!("  {}: {}", find("Shelf(8)").unwrap().CurrentName().unwrap(), find("Shelf(8)").unwrap().CurrentHelpText().unwrap());
        assert!(!find("Shelf(0)").unwrap().CurrentIsOffscreen().unwrap().as_bool() && find("Shelf(100)").unwrap().CurrentIsOffscreen().unwrap().as_bool());
        let r = find("Shelf(8)").unwrap().CurrentBoundingRectangle().unwrap();
        let mut p = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut p);
        let at = LPARAM((p.y << 16 | p.x & 0xFFFF) as isize);
        PostMessageW(Some(h), WM_LBUTTONDOWN, WPARAM(1), at).unwrap();
        PostMessageW(Some(h), WM_LBUTTONUP, WPARAM(0), at).unwrap();
        wait_for("the style is saved", || file("settings.txt").contains("style=blobs"));
        assert!(marked("Shelf(8)").CurrentIsSelected().unwrap().as_bool());
        let heart: IUIAutomationTogglePattern = find("Heart(8)").unwrap().GetCurrentPatternAs(UIA_TogglePatternId).unwrap();
        heart.Toggle().unwrap();
        wait_for("it is a favourite", || file("favourites.txt") == "Tangerine\n" && heart.CurrentToggleState() == Ok(ToggleState_On));
        let bar: IUIAutomationRangeValuePattern = find("Scroll").unwrap().GetCurrentPatternAs(UIA_RangeValuePatternId).unwrap();
        bar.SetValue(100.0).unwrap();
        wait_for("scrolled to the end", || !find("Shelf(104)").unwrap().CurrentIsOffscreen().unwrap().as_bool());
        let search: IUIAutomationValuePattern = find("Find").unwrap().GetCurrentPatternAs(UIA_ValuePatternId).unwrap();
        search.SetValue(&"moss".into()).unwrap();
        wait_for("only one is left", || find("Shelf(0)").is_err() && find("Shelf(19)").is_ok());
        assert_eq!(search.CurrentValue().unwrap().to_string(), "moss");
        sleep(Duration::from_millis(1500));
        let a = cost(&app);
        sleep(Duration::from_secs(2));
        let b = cost(&app);
        println!("library: {:.1} MB private, {:.0} ms processor time in 2 s at rest", b.0, b.1 - a.1);
        assert!(b.1 - a.1 < 40.0);
        calm(&app);
        press("Back");
        wait_for("back in the settings", || find("Play").is_ok());

        // Depth with a style, so nothing is fetched.
        let press = |id: &str| find(id).unwrap().GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).unwrap().Invoke().unwrap();
        press("React");
        wait_for("the reactions open", || find("Depth").is_ok());
        let depth: IUIAutomationRangeValuePattern = find("Depth").unwrap().GetCurrentPatternAs(UIA_RangeValuePatternId).unwrap();
        println!("  {}: {}", find("Depth").unwrap().CurrentName().unwrap(), find("Depth").unwrap().CurrentHelpText().unwrap());
        assert_eq!(depth.CurrentValue().unwrap(), 0.0);
        depth.SetValue(40.0).unwrap();
        wait_for("depth is saved", || file("settings.txt").contains("depth=40"));
        depth.SetValue(0.0).unwrap();
        wait_for("and off again", || file("settings.txt").contains("depth=0"));
        press("Back");
        wait_for("back from the reactions", || find("Play").is_ok());

        // The user's own pictures: two files let go over the window, as from Explorer.
        marked("Mine").Select().unwrap();
        wait_for("pictures are chosen", || file("settings.txt").contains("mine=true"));
        assert!(find("Color(1)").is_err() && !find("Swap").unwrap().CurrentIsEnabled().unwrap().as_bool());
        println!("  {}: {}", find("Slot(0)").unwrap().CurrentName().unwrap(), find("Slot(0)").unwrap().CurrentHelpText().unwrap());
        let sample = |n: &str| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("pictures").join(n);
        PostMessageW(Some(h), WM_DROPFILES, WPARAM(files(&[sample("turned.jpg"), sample("plain.webp")])), LPARAM(0)).unwrap();
        wait_for("both are saved", || file("settings.txt").lines().any(|l| l.starts_with("pair=") && l.ends_with("auto")));
        let pair = || file("settings.txt").lines().find(|l| l.starts_with("pair=")).unwrap().to_string();
        let first = pair();
        println!("  {first}");
        press("Swap");
        wait_for("swapped", || pair() != first);
        let pos: IUIAutomationRangeValuePattern = find("Pos(1)").unwrap().GetCurrentPatternAs(UIA_RangeValuePatternId).unwrap();
        println!("  {}", find("Pos(1)").unwrap().CurrentName().unwrap());
        pos.SetValue(80.0).unwrap();
        wait_for("moved", || pair().contains(".80 auto"));
        println!("  {}", find("Turn(3)").unwrap().CurrentName().unwrap());
        marked("Turn(3)").Select().unwrap();
        wait_for("silk", || pair().ends_with("silk") && marked("Turn(3)").CurrentIsSelected().unwrap().as_bool());
        calm(&app);
        println!("with pictures: {:.1} MB private", cost(&app).0);

        PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
        let t = Instant::now();
        wait_for("the window is gone", || window(pid).is_err());
        assert!(app.0.wait().unwrap().success(), "{}", file("segue.log"));
        println!("gone, with all its memory, after {} ms", t.elapsed().as_millis());
    }
    println!("{}{}log: {}", file("settings.txt"), file("presets.txt"), file("segue.log"));
}
