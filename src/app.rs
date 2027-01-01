//! The host: feeds messages to the engine and makes the screen match its view.
use crate::budget::{Budget, CHOKED_MS};
use crate::engine::{Daytime, Engine, Event, Look, Moment, View};
use crate::gfx::{self, Gfx, Quality};
use crate::layout::{self, Rect};
use crate::lockscreen::{self, Outcome};
use crate::mouse::Mouse;
use crate::music::{self, Meter};
use crate::pair::Pics;
use crate::safety::{self, Mark, Reason, Safe};
use crate::settings::{self, frame_key, Gentle, Paint, Settings};
use crate::tray::{self, Tray};
use crate::unlock::{self, Games};
use crate::{album, faults, log, wallpaper};
use crate::watchdog::Guard;
use crate::win::{self, now_ms, Cmd, Hook, Monitor, Msg, Owned};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// While drawing, how often to check whether the desktop is still visible.
const SCAN_MS: f64 = 500.0;
/// Bursts of display messages settle for this long before we rebuild.
const SETTLE_MS: f64 = 400.0;
/// Keep overlay surfaces this long after use, for quick lock/unlock runs.
const KEEP_OVERLAY_MS: f64 = 1500.0;
/// Failed attempts to draw behind the icons before a still wallpaper takes over.
const LAYER_TRIES: u32 = 3;
/// Leave the PC alone for this long after an unlock or a change before exporting the lock image.
const EXPORT_MS: f64 = 1500.0;
const EXPORT_AFTER_UNLOCK_MS: f64 = 10_000.0;
const LOW_BATTERY: u32 = 20;
/// Give the driver time to recover before asking anything of it again.
const AFTER_LOSS_MS: f64 = 1000.0;
/// Failures in a row before we stop trying and go to safe mode.
const DRAW_TRIES: u32 = 4;
const BUILD_TRIES: u32 = 8; // a new driver takes up to a minute to install
/// A still that cannot be made right now is looked at again this much later.
const AGAIN_MS: f64 = 500.0;
/// In safe mode every new still is a new wallpaper, so a slider being dragged waits until it has settled.
const STILL_MS: f64 = 1000.0;
/// How often to look for new GPU trouble in Windows' log, and how long after an unlock.
const LOOK_EVERY_MS: f64 = 6.0 * 3_600_000.0;
const LOOK_AFTER_MS: f64 = 20_000.0;
const EASY_GAP: f64 = 48.0;
/// A break is at least this long. Then the screen needs a moment until it really shows something.
const BREAK_MS: f64 = 60_000.0;
const WARM_MS: f64 = 1200.0;
/// After waking up Windows finds all its devices anew. None of them was just connected.
const FOUND_MS: f64 = 15_000.0;
/// Something with several parts reports more than once.
const DEVICE_MS: f64 = 4000.0;
/// What moves with the mouse stays loaded this long after it.
const KEEP_DEPTH_MS: f64 = 12_000.0;
/// Tests only: stands in for `Gfx::lost`.
static FAKE_LOST: AtomicBool = AtomicBool::new(false);

/// One monitor. Fields drop in order: surfaces before the windows they draw to.
struct Mon {
    at: Monitor,
    desktop: Option<(gfx::Surface, Owned)>,
    overlay: Option<(gfx::Overlay, Owned)>,
    /// What the overlay shows now.
    shown: Option<Look>,
    covered: bool,
    /// What the desktop layer shows now.
    drawn: Option<Look>,
    /// At full size, so nothing is left to do.
    fine: bool,
}

#[derive(Default)]
struct Stats {
    frames: u32,
    slow: u32,
    worst: f64,
    last: Option<f64>,
    /// When the late frames came, at most a handful.
    late: Vec<f64>,
    /// Time on the GPU: frames, sum, worst.
    gpu: (u32, f64, f64),
}

impl Stats {
    /// `gap`: pause that was intended.
    fn frame(&mut self, now: f64, gap: f64) {
        if let Some(l) = self.last {
            let d = now - l - (gap - 12.0).max(0.0);
            self.slow += (d > 25.0) as u32;
            if d > 25.0 && self.late.len() < 12 {
                self.late.push(now);
            }
            self.worst = self.worst.max(d);
        }
        self.frames += 1;
        self.last = Some(now);
    }

    fn cost(&mut self, ms: f64) {
        self.gpu = (self.gpu.0 + 1, self.gpu.1 + ms, self.gpu.2.max(ms));
    }

    fn gpu_text(&self) -> String {
        format!("GPU {:.0} ms in {} frames, worst {:.1} ms", self.gpu.1, self.gpu.0, self.gpu.2)
    }
}

pub struct App {
    main: HWND,
    engine: Engine,
    mons: Vec<Mon>,
    gfx: Option<Gfx>,
    guard: Guard,
    _tray: Tray,
    _hooks: [Hook; 3],
    covers: Vec<HWND>,
    cover_hooks: Vec<Hook>,
    set: Settings,
    paint: Paint,
    /// Fading out after a change of style or colours.
    old: Option<Paint>,
    /// Pictures a helper process is getting ready.
    making: Option<Pics>,
    /// Pictures that cannot be used, so a style stands in for them.
    bad: Option<Pics>,
    meter: Option<Meter>,
    hears_music: bool,
    /// Tell us about connected devices.
    plugs: Option<(win::UsbWatch, music::Plugs)>,
    /// Devices that turn up before this are not news.
    settled_at: f64,
    /// When the screen went off, and when to welcome somebody back.
    off_since: Option<f64>,
    back_at: Option<f64>,
    music: bool,
    mains: bool,
    percent: u32,
    low: bool,
    time: Daytime,
    /// 0 when Windows does not blur the sign-in background.
    blur: f32,
    /// Lock frame being exported.
    export: Option<(String, Daytime)>,
    /// What the still wallpaper shows, if there is one.
    still: Option<(Paint, Look)>,
    /// What it is about to show, and when.
    still_at: Option<((Paint, Look), f64)>,
    layer_fails: u32,
    /// Signalled when the GPU goes away.
    lost: HANDLE,

    /// Still pictures only, made without the GPU.
    safe: bool,
    safety: safety::State,
    mark: Mark,
    budget: Budget,
    /// Pause that was meant to follow the last frame.
    gap: f64,
    /// Gentle is on, and why if we decided that ourselves.
    gentle: (bool, Option<Reason>),
    saver: bool,
    /// Windows' log has been read at least once.
    looked: bool,
    look_at: Option<f64>,
    looked_at: f64,
    mouse: Mouse,
    /// Windows has been asked to tell us when it moves.
    follows: bool,
    /// The mouse may go on in a moment: what it takes is kept until then.
    keep_at: Option<f64>,
    /// Tests: when a made-up movement began and whether it is over the desktop, and whether the real one counts.
    fake: Option<(f64, bool)>,
    real: bool,
    /// Something is still to be drawn, or the GPU still has a frame of ours.
    owed: bool,
    /// After an unlock covered desktops get their final picture too.
    finish: bool,
    /// Last frame that was really drawn.
    paced: f64,

    overlay_up: bool,
    busy: bool,
    trimmed: bool,
    // Deadlines. None = nothing planned, so an idle Segue waits without a timeout.
    rebuild_at: Option<f64>,
    time_at: Option<f64>,
    export_at: Option<f64>,
    /// When to go on to the next pair of the day.
    page_at: Option<f64>,
    scan_at: Option<f64>,
    free_at: Option<f64>,
    guard_at: Option<f64>,
    guard_born: f64,
    fails: u32,
    draw_fails: u32,
    games: Games<HWND>,
    /// Monitors the current unlock plays on; the others keep their final picture. None = all, as in a preview.
    stage: Option<Vec<Rect>>,
    /// Windows to minimize as soon as the overlay hides them.
    minimize: Vec<HWND>,
    /// Message that started the current transition, for the log.
    began: f64,
    play: Stats,
    live: Stats,
    test: bool,
    split: bool,
    uncover: bool,
    no_layer: bool,
    no_overlay: bool,
    heavy: bool,
}

fn due(d: &mut Option<f64>, now: f64) -> bool {
    let hit = d.is_some_and(|t| now >= t);
    if hit {
        *d = None;
    }
    hit
}

impl App {
    pub fn new() -> Result<Self> {
        // Before anything touches the GPU.
        safety::check(safety::TRAY);
        if win::windows_of_class(crate::panel::CLASS).is_empty() {
            safety::check(safety::WINDOW);
        }
        let main = win::main_window()?;
        let locked = win::session_locked() == Some(true);
        let now = now_ms();
        let lost = unsafe { CreateEventW(None, false, false, None)? };
        let set = settings::get();
        let (mains, percent) = win::power();
        let time = if set.daylight(set.paint().pics.is_some()) { Daytime::at(win::time_of_day().0).0 } else { Daytime::Any };
        let mut a = Self {
            main,
            engine: Engine::new(now, locked, time),
            mons: vec![],
            gfx: None,
            guard: Guard::new()?,
            _tray: Tray::start(main),
            _hooks: win::global_hooks(),
            covers: vec![],
            cover_hooks: vec![],
            paint: set.paint(),
            set,
            old: None,
            making: None,
            bad: None,
            meter: None,
            hears_music: false,
            plugs: None,
            settled_at: now + FOUND_MS,
            off_since: None,
            back_at: None,
            music: false,
            mains,
            percent,
            low: false,
            time,
            blur: 1.0,
            export: None,
            still: None,
            still_at: None,
            layer_fails: 0,
            lost,
            safe: false,
            safety: safety::get(),
            mark: Mark::new(safety::TRAY),
            budget: Budget::default(),
            gap: 0.0,
            gentle: (true, None),
            saver: win::saver(),
            looked: false,
            look_at: Some(now),
            looked_at: now,
            mouse: Mouse::default(),
            follows: false,
            keep_at: None,
            fake: None,
            real: false,
            owed: false,
            finish: false,
            paced: now,
            overlay_up: false,
            busy: false,
            trimmed: false,
            rebuild_at: Some(now),
            time_at: Some(now),
            export_at: None,
            page_at: None,
            scan_at: Some(now),
            free_at: None,
            guard_at: None,
            guard_born: now,
            fails: 0,
            draw_fails: 0,
            games: Games::new(),
            stage: None,
            minimize: vec![],
            began: now,
            play: Stats::default(),
            live: Stats::default(),
            test: std::env::var_os("SEGUE_TEST").is_some(),
            split: false,
            uncover: false,
            no_layer: false,
            no_overlay: false,
            heavy: false,
        };
        a.follow_safety(now);
        let alive = a.guard.alive();
        a.engine.on(Event::Guarded(alive), now);
        a.engine.on(Event::Off(a.set.off), now);
        tray::OFF.store(a.set.off, Relaxed);
        a.preferences(now);
        // The lock screen may still show last night's frame.
        let shown = Daytime::ALL.into_iter().find(|d| a.set.lock_key.ends_with(d.name()));
        a.engine.on(Event::Pictures(a.paint.pics.is_some()), now);
        a.engine.settle();
        a.engine.on(Event::LockFrame(shown.unwrap_or(a.lock_time())), now);
        a.apply(now);
        log!("started, pid {}, locked: {locked}, watchdog: {alive}", std::process::id());
        Ok(a)
    }

    pub fn run(mut self) -> Result<()> {
        // An unlock is a busy moment for the PC. We use little CPU, but need it on time.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) }?;
        loop {
            unsafe {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    if m.message == WM_QUIT {
                        return Ok(());
                    }
                    DispatchMessageW(&m);
                }
            }
            for m in win::take() {
                if matches!(m, Msg::Cmd(Cmd::Quit) | Msg::End) {
                    log!("quit");
                    self.drop_overlays();
                    self.own_wallpaper_back();
                    // At shutdown it stays: the next thing to be seen is the lock screen, and we are back after it.
                    if m != Msg::End {
                        self.own_lock_picture_back();
                    }
                    return Ok(());
                }
                self.handle(m);
            }
            self.housekeeping();
            self.watch_mouse();
            self.frame();
            self.wait();
        }
    }

    fn handle(&mut self, m: Msg) {
        let now = now_ms();
        if !matches!(m, Msg::Windows | Msg::Input | Msg::Moved | Msg::Battery(_) | Msg::Preferences) {
            log!("event: {m:?}");
        }
        match m {
            Msg::Cmd(Cmd::Preview) => {
                self.scan(now);
                if !self.engine.playing() {
                    self.stage = None;
                }
                self.engine.on(Event::Preview, now);
                self.start_play(now);
                if !self.engine.playing() {
                    log!("no preview (fullscreen app: {}, locked: {}, animations: {})", self.engine.fullscreen(), self.engine.locked(), self.engine.animate());
                }
            }
            Msg::Cmd(Cmd::Pause) => {
                self.engine.on(Event::TogglePause, now);
                tray::PAUSED.store(self.engine.paused(), Relaxed);
            }
            Msg::Cmd(Cmd::Settings) => {
                let was = std::mem::replace(&mut self.set, settings::get());
                if was.off != self.set.off {
                    log!("switched off: {}", self.set.off);
                    self.engine.on(Event::Off(self.set.off), now);
                    tray::OFF.store(self.set.off, Relaxed);
                    self.rebuild_at = Some(now);
                }
                if was.games != self.set.games {
                    self.scan_at = Some(now);
                }
                self.follow_safety(now);
                self.bad = None;
                self.apply(now);
            }
            Msg::Cmd(Cmd::Quit) | Msg::End => {}
            Msg::Mains(on) => {
                if on != self.mains {
                    self.mains = on;
                    if self.set.charger {
                        self.engine.on(Event::Charger(on), now);
                    }
                    self.conditions(now);
                }
            }
            Msg::Battery(p) => {
                self.percent = p;
                self.conditions(now);
            }
            Msg::Saver(on) => {
                self.saver = on;
                self.update_gentle(now);
            }
            Msg::Looked => {
                self.looked = true;
                self.safety = safety::get();
                self.update_gentle(now);
            }
            Msg::Update => {
                if let Some(v) = crate::update::news() {
                    tray::say(tray::Page::About, "A new version of Segue is ready", &format!("Click here to get version {v}."));
                }
            }
            Msg::Pictures { ok } => self.made(ok, now),
            Msg::Music(on) => {
                self.music = on;
                self.budget.forgive();
                self.update_gentle(now);
            }
            Msg::Song => {
                if self.set.song {
                    self.engine.on(Event::Moment(Moment::Song), now);
                }
            }
            Msg::Device => {
                // Each one pushes the time on, so a hub full of them is one piece of news.
                let news = now >= self.settled_at;
                self.settled_at = self.settled_at.max(now + DEVICE_MS);
                if news && self.set.device {
                    self.engine.on(Event::Moment(Moment::Device), now);
                }
            }
            Msg::Clock => self.time_at = Some(now),
            Msg::Preferences => self.preferences(now),
            Msg::LockScreen(o) => self.exported(o, now),
            Msg::Lock => {
                if !self.engine.locked() {
                    self.games.lock(now); // a second message would find the game gone
                }
                self.minimize.clear();
                self.engine.on(Event::Lock, now);
                self.better();
            }
            Msg::Unlock => {
                self.finish = true;
                self.unlock(now);
                self.scan_at = Some(now + SCAN_MS);
                if self.gfx.is_none() {
                    self.rebuild_at = Some(now); // do not sit out a long back-off in front of the user
                }
                self.plan_export(now + EXPORT_AFTER_UNLOCK_MS);
            }
            Msg::Connect => {
                if win::session_locked() == Some(false) {
                    self.finish = true;
                    self.engine.on(Event::Attach, now);
                }
                self.rebuild_at = Some(now + SETTLE_MS);
            }
            Msg::Suspend => self.engine.on(Event::Suspend, now),
            Msg::Resume => {
                self.engine.on(Event::Resume, now);
                self.awake(now);
            }
            Msg::Display(on) => {
                self.engine.on(Event::Display(on), now);
                if on {
                    self.awake(now);
                    if self.off_since.take().is_some_and(|t| now - t >= BREAK_MS) && self.set.back {
                        self.back_at = Some(now + WARM_MS);
                    }
                } else {
                    self.off_since.get_or_insert(now);
                }
            }
            Msg::Input => {
                if self.overlay_up {
                    log!("dismissed by input at +{:.0} ms", now - self.began);
                }
                self.engine.on(Event::Input, now);
            }
            Msg::Moved => self.mouse.woke(now),
            Msg::Screens | Msg::Shell | Msg::DesktopGone => {
                self.layer_fails = 0;
                self.still = None; // may need another size
                if m != Msg::DesktopGone || self.desktop_missing() {
                    self.rebuild_at = Some(now + SETTLE_MS);
                }
            }
            Msg::Windows => self.scan(now),
            Msg::Test(n) if self.test => self.inject(n, now),
            Msg::Test(_) => {}
        }
    }

    /// Catch up on what was left undone while nobody could look.
    fn awake(&mut self, now: f64) {
        self.finish = true;
        self.settled_at = self.settled_at.max(now + FOUND_MS);
        self.plan_export(now + EXPORT_AFTER_UNLOCK_MS);
    }

    fn start_play(&mut self, now: f64) {
        self.began = now;
        self.play = Stats::default();
        if self.overlay_up && self.engine.playing() {
            // Straight from one transition into the next: the watchdog has to count from here.
            self.guard.overlay(false);
            self.guard.overlay(true);
        }
    }

    /// Decide, monitor by monitor, whether this unlock plays.
    fn unlock(&mut self, now: f64) {
        self.scan(now);
        self.budget.forgive();
        self.update_gentle(now);
        self.check_time(now); // hours may have passed asleep
        if self.engine.unlocking() {
            log!("unlock: already playing");
            return;
        }
        let (hwnds, wins): (Vec<_>, Vec<_>) = win::top_windows().into_iter().unzip();
        let rects: Vec<Rect> = self.monitors().iter().map(|m| m.rect).collect();
        // Exclusive games minimize themselves when the PC locks, but they are still running.
        let kept = self.games.unlock().is_some_and(win::exists);
        let plan = unlock::decide(&rects, &wins, self.set.rules(), kept || win::exclusive_game(), self.engine.blocked());
        let open = wins.iter().filter(|w| w.app && !w.minimized).count();
        for (r, why) in rects.iter().zip(&plan.why) {
            log!("unlock: {}x{} at {},{}: {} (app windows open: {open}, over apps: {}, to desktop: {})", r.w(), r.h(), r.l, r.t, why.text(), self.set.over_apps, self.set.to_desktop);
        }
        let stage: Vec<Rect> = rects.iter().zip(&plan.why).filter(|(_, w)| w.plays()).map(|(r, _)| *r).collect();
        if kept && self.set.games {
            self.engine.on(Event::Fullscreen(true), now);
        }
        if stage.is_empty() {
            self.stage = None;
            self.engine.on(Event::QuietUnlock, now);
            return;
        }
        self.minimize = plan.minimize.into_iter().map(|i| hwnds[i]).collect();
        self.stage = Some(stage);
        self.engine.on(Event::Unlock, now);
        self.start_play(now);
    }

    fn plays_on(&self, r: &Rect) -> bool {
        self.stage.as_ref().is_none_or(|s| s.contains(r))
    }

    fn inject(&mut self, n: usize, now: f64) {
        match n {
            1 => loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
            },
            2 => self.lose(now),
            3 => {
                // Pretend the screen is two monitors, or stop pretending.
                self.split = !self.split;
                self.rebuild_at = Some(now + SETTLE_MS);
            }
            4 => panic!("test crash"),
            5 => {
                // Act as if the desktop were uncovered, to measure the live layer.
                self.uncover = !self.uncover;
                self.scan(now);
            }
            7 | 8 => self.engine.on(Event::Charger(n == 7), now),
            9 => {
                self.low = !self.low;
                self.engine.on(Event::LowBattery(self.low), now);
            }
            10 => {
                self.music = !self.music;
                self.budget.forgive();
                self.update_gentle(now);
            }
            11 => {
                // The next part of the day.
                let i = Daytime::ALL.iter().position(|d| *d == self.time).unwrap_or(0);
                self.set_time(Daytime::ALL[i % 4 + 1], now);
            }
            12 => {
                // Act as if Windows did not let us draw behind the icons, or stop.
                self.no_layer = !self.no_layer;
                self.layer_fails = 0;
                self.tear_down();
                self.rebuild_at = Some(now);
            }
            13 => {
                // What Windows does when it takes the GPU away from an idle Segue: the signal comes while we wait.
                let lost = self.lost.0 as usize;
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    FAKE_LOST.store(true, Relaxed);
                    let _ = unsafe { SetEvent(HANDLE(lost as _)) };
                });
            }
            14 => self.no_overlay = !self.no_overlay,
            15 => {
                // The GPU side of a lock image export.
                if let (Some(g), Some(size)) = (&self.gfx, self.lock_size()) {
                    self.mark.set(true);
                    let _ = supply(g, &self.paint, &[size], Need { pair: true, alive: false });
                    let _ = g.capture(size, &self.paint, &Look::lock(self.time));
                    self.trimmed = false;
                }
            }
            16 => self.heavy = !self.heavy, // act as if every frame took too long
            17 => self.engine.on(Event::Moment(Moment::Song), now),
            18 => self.engine.on(Event::Moment(Moment::Device), now),
            19 => self.engine.on(Event::Moment(Moment::Back), now),
            20 => self.fake = Some((now, true)), // somebody moves the mouse over the desktop for a second
            21 => self.real = !self.real,
            22 => self.fake = Some((now, false)), // over other windows, for five
            23 => {
                self.saver = !self.saver;
                self.update_gentle(now);
            }
            _ => {
                let s = std::mem::take(&mut self.live);
                log!("live: {} frames, {} over 25 ms, worst {:.1} ms, moving: {}, {}", s.frames, s.slow, s.worst, self.engine.moving(), s.gpu_text());
            }
        }
    }

    /// Near and far move against each other with the mouse.
    fn watch_mouse(&mut self) {
        let now = now_ms();
        let may = self.engine.looking() && !self.overlay_up && self.gfx.is_some() && (!self.test || self.real || self.fake.is_some());
        let fake = self.fake.map(|f| now - f.0);
        let over = self.fake.is_some_and(|f| f.1);
        // A way round that ends where it began.
        let made_up = |t: f64| ((500.0 * (t / 160.0).sin()) as i32, (300.0 * (t / 160.0).cos()) as i32);
        let d = self.mouse.look(now, may, self.engine.moving(), || fake.map_or_else(win::cursor, made_up), |p| if fake.is_some() { over.then_some(1080.0) } else { win::desktop_at(p) });
        if let Some(d) = d {
            self.engine.on(Event::Mouse(d), now);
            self.keep_at = Some(now + KEEP_DEPTH_MS);
        }
        if fake.is_some_and(|t| t > if over { 1000.0 } else { 5000.0 }) {
            (self.fake, self.mouse) = (None, Mouse::default());
        }
        if self.mouse.listens != self.follows {
            self.follows = self.mouse.listens;
            win::follow(self.main, self.follows);
        }
    }

    fn housekeeping(&mut self) {
        let now = now_ms();
        due(&mut self.keep_at, now);
        if !self.guard.alive() && self.guard_at.is_none() {
            // One that dies young will do so again; do not start a process every second for ever.
            let delay = if now - self.guard_born < 60_000.0 { 30_000.0 } else { 1000.0 };
            log!("watchdog is gone, starting a new one in {delay:.0} ms");
            self.engine.on(Event::Guarded(false), now);
            self.guard_at = Some(now + delay);
        }
        if due(&mut self.guard_at, now) {
            self.guard_born = now;
            if self.guard.start() {
                self.guard.busy(self.busy);
                self.engine.on(Event::Guarded(true), now);
            } else {
                self.guard_at = Some(now + 30_000.0);
            }
        }
        // Asked every time: the wait that `lost` ended has already reset it.
        if FAKE_LOST.load(Relaxed) || self.gfx.as_ref().is_some_and(Gfx::lost) {
            self.lose(now);
        }
        if due(&mut self.look_at, now) {
            self.look(now);
        }
        if due(&mut self.time_at, now) {
            self.check_time(now);
        }
        if due(&mut self.back_at, now) {
            // If it was locked, the unlock is the welcome, and the engine keeps quiet.
            self.engine.on(Event::Moment(Moment::Back), now);
        }
        if due(&mut self.page_at, now) {
            self.next_page(now);
        }
        if due(&mut self.export_at, now) {
            self.export(now);
        }
        if self.can_build() && due(&mut self.rebuild_at, now) {
            match self.rebuild() {
                Ok(()) => self.fails = 0,
                Err(e) => {
                    let delay = (500.0 * 2f64.powi(self.fails as i32)).min(30_000.0);
                    self.fails = (self.fails + 1).min(10);
                    if self.fails >= BUILD_TRIES {
                        self.give_up(now);
                        return;
                    }
                    self.rebuild_at = Some(now + delay);
                    log!("rebuild failed ({e}), trying again in {delay:.0} ms");
                }
            }
        }
        if due(&mut self.scan_at, now) {
            self.scan(now);
        }
        if due(&mut self.free_at, now) {
            self.mons.iter_mut().for_each(|m| (m.overlay, m.shown) = (None, None));
            self.trimmed = false;
        }
        self.keep_still(now);
    }

    /// Take over what the user chose.
    fn apply(&mut self, now: f64) {
        let paint = self.wish();
        if paint != self.paint {
            match paint.pics {
                // What is there stays until the pictures can take over.
                Some(p) if !self.ready(&p) => self.make(p),
                _ => self.wear(paint, now),
            }
        }
        // Tests bring their own music, whatever is playing on this PC.
        if (self.set.music || self.set.song) && !self.hears_music && !self.test {
            self.hears_music = true;
            music::watch(self.main);
        }
        if !self.set.device || self.test {
            self.plugs = None;
        } else if self.plugs.is_none() {
            self.plugs = win::UsbWatch::new(self.main).and_then(|u| Ok((u, music::Plugs::new(self.main)?))).inspect_err(|e| log!("devices: {e}")).ok();
        }
        self.engine.on(Event::Motion(self.set.motion()), now);
        self.leave_lock_screen();
        self.time_at = Some(now);
        self.update_gentle(now);
        self.conditions(now);
        self.plan_export(now + EXPORT_MS);
    }

    /// Change what is drawn.
    fn wear(&mut self, paint: Paint, now: f64) {
        log!("style: {}", paint.pics.map_or(paint.style.name().into(), |p| p.text()));
        let was = std::mem::replace(&mut self.paint, paint);
        self.follow_paint(now);
        // Another lock picture or another way to get to the same desktop picture changes nothing that can be seen now.
        if paint.pics.is_some() && paint.pics.map(|p| p.b) == was.pics.map(|p| p.b) && !self.engine.playing() {
            return;
        }
        self.old = Some(was).filter(|p| p.pics.is_none_or(|p| self.ready(&p)));
        self.engine.on(Event::Restyle, now);
        self.mons.iter_mut().for_each(|m| (m.drawn, m.shown) = (None, None)); // also when there is no fade to do it
    }

    /// The engine treats the user's pictures differently from a style.
    fn follow_paint(&mut self, now: f64) {
        self.engine.on(Event::Pictures(self.paint.pics.is_some()), now);
        self.time_at = Some(now);
        self.conditions(now);
    }

    /// At what time of day the lock picture is drawn. The user's own is always shown as it is.
    fn lock_time(&self) -> Daytime {
        if self.paint.pics.is_some() { Daytime::Any } else { self.time }
    }

    /// Music may keep the desktop moving. Hours of it would be hours of drawing, so on battery, or when the GPU is not to
    /// be trusted with it, it is a single swell.
    fn follows(&self) -> bool {
        let own = self.paint.pics.is_some() && self.set.gentle == Gentle::On && !self.saver;
        self.mains && (!self.gentle.0 || own)
    }

    // ---- The user's own pictures

    /// What the user wants to see, or the style in its place if their pictures cannot be read.
    fn wish(&self) -> Paint {
        let p = self.set.paint();
        if p.pics.is_some() && p.pics == self.bad { self.set.fluid() } else { p }
    }

    fn sizes(&self) -> Vec<(u32, u32)> {
        let size = |r: &Rect| (r.w() as u32, r.h() as u32);
        album::distinct(self.lock_size().into_iter().chain(self.monitors().iter().map(|m| size(&m.rect))))
    }

    fn ready(&self, p: &Pics) -> bool {
        album::is_ready(p, &self.sizes())
    }

    /// Have a helper process get these pictures ready. The answer comes as `Msg::Pictures`.
    fn make(&mut self, p: Pics) {
        if self.making.is_some() {
            return; // looked at again when that one is done
        }
        self.making = Some(p);
        let args = std::iter::once(p.text()).chain(self.sizes().iter().map(|(w, h)| format!("{w}x{h}"))).collect::<Vec<_>>();
        let main = self.main.0 as usize;
        std::thread::spawn(move || {
            let r = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--pictures").args(args).status());
            let ok = r.as_ref().is_ok_and(|s| s.success());
            if !ok {
                log!("pictures: could not get them ready: {r:?}");
            }
            win::post(HWND(main as _), win::WM_PICTURES, ok as usize);
        });
    }

    /// The depth model has come since these were worked out. Nobody is looking now.
    fn better(&mut self) {
        if let Some(p) = self.paint.pics.filter(|p| !self.safe && !album::is_best(p, &self.sizes())) {
            self.make(p);
        }
    }

    fn made(&mut self, ok: bool, now: f64) {
        let Some(p) = self.making.take() else { return };
        if !ok && !self.ready(&p) {
            self.bad = Some(p); // until the settings change or Segue starts again
        }
        if self.page_at.is_some_and(f64::is_infinite) {
            self.page_at = Some(now);
        }
        self.apply(now);
        self.rebuild_at = Some(now);
    }

    /// The next of the saved pairs, once a day.
    fn next_page(&mut self, now: f64) {
        let today = faults::today();
        if !self.pages() || self.set.pair_day == today || self.engine.dark() {
            return; // looked at again at the next unlock
        }
        if self.engine.playing() || self.making.is_some() {
            self.page_at = Some(now + AGAIN_MS);
            return;
        }
        let mut saved = settings::presets();
        saved.retain(|p| p.pair.is_none() || p.pair != self.bad);
        let next = settings::next_pair(&saved, self.set.pair);
        if let Some(p) = next.filter(|p| !self.ready(p)) {
            self.page_at = Some(f64::INFINITY); // `made` goes on from here
            self.make(p);
            return;
        }
        log!("pair of the day: {}", next.map_or("the same".into(), |p| p.text()));
        settings::change(|s| {
            s.pair_day = today;
            s.pair = next.or(s.pair);
        });
        self.set = settings::get();
        self.apply(now);
    }

    fn pages(&self) -> bool {
        self.set.mine && self.set.daily && !self.set.off
    }

    /// Battery and music, as far as the user wants to see them.
    fn conditions(&mut self, now: f64) {
        // A little slack, so a battery hovering at the limit does not flicker.
        let low = self.set.battery && !self.mains && self.percent <= LOW_BATTERY + if self.low { 3 } else { 0 };
        if low != self.low {
            log!("low battery: {low}");
            self.low = low;
            self.engine.on(Event::LowBattery(low), now);
        }
        let on = self.set.music && self.music;
        let flow = on && self.follows();
        self.engine.on(Event::Music { on, flow }, now);
        let kept = self.meter.take().filter(|m| self.set.tones == m.apart);
        self.meter = if flow { kept.or_else(|| Some(Meter::new(self.set.tones))) } else { None };
    }

    fn check_time(&mut self, now: f64) {
        if now - self.looked_at > LOOK_EVERY_MS {
            self.look_at.get_or_insert(now + LOOK_AFTER_MS);
        }
        let (minute, second) = win::time_of_day();
        let (d, left) = Daytime::at(minute);
        self.time_at = Some(now + left as f64 * 60_000.0 - second as f64 * 1000.0 + 500.0);
        self.set_time(if self.set.daylight(self.paint.pics.is_some()) { d } else { Daytime::Any }, now);
        if self.pages() && self.set.pair_day != faults::today() {
            self.page_at.get_or_insert(now + EXPORT_AFTER_UNLOCK_MS);
        }
    }

    fn set_time(&mut self, d: Daytime, now: f64) {
        if d != self.time {
            log!("time of day: {}", d.name());
            self.time = d;
            self.engine.on(Event::Time(d), now);
            self.plan_export(now + EXPORT_MS);
        }
    }

    fn preferences(&mut self, now: f64) {
        let on = win::animations_on();
        if on != self.engine.effects() {
            log!("Windows' animation effects: {on}");
            self.engine.on(Event::Animations(on), now);
        }
        self.blur = if win::transparency_on() { 1.0 } else { 0.0 };
    }

    // ---- The lock image

    fn owns_lock(&self) -> bool {
        self.set.lock && !self.set.off
    }

    /// Give the user's own lock picture back once we are no longer wanted there.
    fn leave_lock_screen(&mut self) {
        if !self.owns_lock() && !self.set.lock_key.is_empty() {
            lockscreen::restore();
            self.set.lock_key.clear();
            settings::change(|s| s.lock_key.clear());
        }
    }

    /// The same, but waits: we are about to quit. The next start sets ours again.
    fn own_lock_picture_back(&mut self) {
        let wrote = self.export.is_some() || !self.set.lock_key.is_empty();
        if wrote && !self.set.lock_manual && lockscreen::restore().join().unwrap_or(false) {
            settings::change(|s| s.lock_key.clear());
        }
    }

    fn lock_size(&self) -> Option<(u32, u32)> {
        let all: Vec<Rect> = win::monitors().iter().map(|m| m.rect).collect();
        // The main screen is the one at the origin.
        all.iter().find(|r| (r.l, r.t) == (0, 0)).or(all.first()).map(|r| (r.w() as u32, r.h() as u32))
    }

    /// Bring the lock screen up to date at `when`, if it needs it.
    fn plan_export(&mut self, when: f64) {
        self.export_at = (self.owns_lock() && self.export.is_none()).then_some(when);
    }

    fn export(&mut self, now: f64) {
        if !self.owns_lock() || self.engine.dark() || self.engine.fullscreen() {
            return; // planned again when that is over
        }
        let ready = self.safe || self.gfx.as_ref().is_some_and(|g| !g.busy());
        let (true, Some(size), false) = (ready, self.lock_size(), self.engine.playing()) else {
            self.export_at = Some(now + EXPORT_AFTER_UNLOCK_MS);
            return;
        };
        let time = self.lock_time();
        let key = frame_key(&self.paint, size, time);
        let base = |k: &str| k.rsplit_once(' ').map(|(a, _)| a.to_string());
        // Someone who sets the picture by hand is not asked to do so again four times a day.
        if key == self.set.lock_key || (self.set.lock_manual && base(&key) == base(&self.set.lock_key)) {
            return;
        }
        if let Some(p) = self.paint.pics.filter(|p| !self.ready(p)) {
            return self.make(p); // `made` plans it again
        }
        match self.stills(&[size], &self.paint.clone(), &Look::lock(time)).map(|mut v| v.remove(0)) {
            Ok(px) => {
                self.trimmed = false;
                lockscreen::start(self.main, px, size, !self.set.lock_key.is_empty(), self.set.lock_manual);
                self.export = Some((key, time));
            }
            Err(e) => log!("lock screen: cannot export a frame: {e}"),
        }
    }

    fn exported(&mut self, o: Outcome, now: f64) {
        let Some((key, time)) = self.export.take() else { return };
        match o {
            Outcome::Set | Outcome::Manual => {
                self.engine.on(Event::LockFrame(time), now);
                settings::change(|s| {
                    s.lock_key = key;
                    s.lock_manual = o == Outcome::Manual;
                });
            }
            Outcome::Foreign => settings::change(|s| {
                s.lock = false;
                s.lock_key.clear();
            }),
            Outcome::Failed => return,
        }
        self.set = settings::get();
        self.leave_lock_screen(); // switched off while Windows was busy
        self.plan_export(now + EXPORT_MS); // something may have changed meanwhile
    }

    // ---- The still wallpaper, only when there is no live layer

    fn keep_still(&mut self, now: f64) {
        let wanted = (self.safe && !self.set.off) || self.layer_fails >= LAYER_TRIES;
        let want = (self.paint, self.engine.still());
        if !wanted || self.still == Some(want) {
            self.still_at = None;
            return;
        }
        if self.still_at.is_none_or(|(w, _)| w != want) {
            self.still_at = Some((want, now + if self.still.is_some() { STILL_MS } else { 0.0 }));
        }
        let ready = self.safe || self.gfx.as_ref().is_some_and(|g| !g.busy());
        if self.engine.dark() || self.still_at.is_some_and(|(_, t)| now < t) {
            return;
        }
        if self.engine.playing() || !ready {
            self.still_at = Some((want, now + AGAIN_MS));
            return;
        }
        if let Some(p) = self.paint.pics.filter(|p| !self.ready(p)) {
            self.still_at = None;
            return self.make(p);
        }
        self.still_at = None;
        let rects: Vec<Rect> = self.monitors().iter().map(|m| m.rect).collect();
        let sizes: Vec<_> = rects.iter().map(|r| (r.w() as u32, r.h() as u32)).collect();
        let r = self.stills(&sizes, &want.0, &want.1).and_then(|v| wallpaper::set_still(&rects.into_iter().zip(v).collect::<Vec<_>>()));
        log!("{}, still wallpaper instead: {r:?}", if self.safe { "safe mode" } else { "cannot draw behind the icons" });
        self.still = Some(want); // also after an error, to not try again in a loop
    }

    /// Frames as pixels. In safe mode the processor makes them.
    fn stills(&mut self, sizes: &[(u32, u32)], p: &Paint, l: &Look) -> Result<Vec<Vec<u8>>> {
        if let Some(pics) = &p.pics {
            // Nothing to draw: at either end they are the user's own pixels.
            return sizes.iter().map(|s| album::read_to_play(pics, *s).map(|r| if l.pose < 0.5 { r.a.px } else { r.b.px })).collect();
        }
        let soft;
        let g = if self.safe {
            soft = Gfx::new(self.lost, true)?;
            &soft
        } else {
            self.mark.set(true); // `frame` takes it off again
            self.gfx.as_ref().ok_or(E_POINTER)?
        };
        self.trimmed = false;
        sizes.iter().map(|s| g.capture(*s, p, l)).collect()
    }

    fn own_wallpaper_back(&mut self) {
        self.still = None;
        if let Err(e) = wallpaper::restore() {
            log!("wallpaper: cannot put the user's own back: {e}");
        }
    }

    /// Let go of everything on the GPU.
    fn tear_down(&mut self) {
        FAKE_LOST.store(false, Relaxed);
        self.drop_overlays();
        self.mons.clear();
        self.gfx = None;
        self.owed = false;
        self.mark.set(false);
    }

    /// Windows took the GPU away.
    fn lose(&mut self, now: f64) {
        log!("GPU device lost: {:?}", self.gfx.as_ref().map(Gfx::reason));
        self.tear_down();
        self.engine.on(Event::Abort, now); // do not pick a transition up again in the middle
        safety::lose();
        self.rebuild_at = Some(now + AFTER_LOSS_MS);
        self.follow_safety(now);
        self.update_gentle(now);
    }

    /// It keeps failing without the GPU being lost. Stop trying.
    fn give_up(&mut self, now: f64) {
        safety::enter(Safe::Failed);
        self.follow_safety(now);
    }

    /// Go to safe mode or leave it, whichever `safety.txt` says.
    fn follow_safety(&mut self, now: f64) {
        self.safety = safety::get();
        let safe = self.safety.safe;
        if safe.is_some() != self.safe {
            log!("safe mode: {safe:?}");
            self.safe = safe.is_some();
            tray::SAFE.store(self.safe, Relaxed);
            self.engine.on(Event::Safe(self.safe), now);
            self.tear_down();
            (self.fails, self.draw_fails, self.layer_fails) = (0, 0, 0);
            self.budget = Budget::default();
            self.budget.gentle = self.gentle.0;
            self.still = None;
            self.rebuild_at = Some(now);
            crate::panel::news();
        }
        if let (Some(s), false) = (safe, self.safety.told) {
            safety::told();
            self.safety.told = true;
            if self.test {
                log!("would tell the user: {}", s.words());
            } else {
                tray::say(tray::Page::Settings, "Segue has stopped animating", &format!("{} You can turn animation back on in Settings.", s.words()));
            }
        }
    }

    // ---- Going easy on the GPU

    fn update_gentle(&mut self, now: f64) {
        let auto = match self.set.gentle {
            Gentle::On => (true, None),
            Gentle::Off => (false, None),
            Gentle::Auto if self.safety.recent(crate::faults::today()) => (true, Some(Reason::Faults)),
            Gentle::Auto if self.saver => (true, Some(Reason::Saver)),
            Gentle::Auto if self.budget.tired() => (true, Some(Reason::Budget)),
            // Until the log has been read, assume the worse.
            Gentle::Auto => (!self.looked, None),
        };
        if auto != self.gentle || self.safety.gentle != auto.1 {
            log!("gentle: {}, because of {:?}", auto.0, auto.1);
            self.safety.gentle = auto.1;
            safety::set_gentle(auto.1);
            self.gentle = auto;
            crate::panel::news();
        }
        self.budget.gentle = auto.0;
        let depth = if auto.0 || self.saver || self.safe { 0.0 } else { self.set.depth as f64 / 100.0 };
        self.engine.on(Event::Depth(depth), now);
        self.conditions(now);
    }

    /// Have a helper process read Windows' log. It is gone after a moment, and the answer comes as `Msg::Looked`.
    fn look(&mut self, now: f64) {
        self.looked_at = now;
        let news = self.set.updates && !self.test && crate::update::State::get().due(safety::now());
        let main = self.main.0 as usize;
        std::thread::spawn(move || {
            let r = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--look").status());
            if !r.as_ref().is_ok_and(|s| s.success()) {
                log!("could not read Windows' log: {r:?}");
            }
            win::post(HWND(main as _), win::WM_LOOKED, 0);
            if news && std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--update-look").status()).is_ok() {
                win::post(HWND(main as _), win::WM_UPDATE, 0);
            }
        });
    }

    /// Whether the GPU still works on our last frame. Takes note of what that one cost.
    fn working(&mut self, now: f64) -> bool {
        let Some(g) = &self.gfx else { return false };
        let busy = g.busy();
        let took = if busy { Some(now - self.paced).filter(|t| *t > CHOKED_MS && self.overlay_up) } else { None };
        if let Some(ms) = g.cost() {
            self.cost(if self.heavy { 15.0 } else { ms }, now);
        } else if let Some(ms) = took {
            log!("the GPU has been busy with a frame for {ms:.0} ms, ending the transition");
            self.engine.on(Event::Abort, now);
        }
        busy
    }

    fn cost(&mut self, ms: f64, now: f64) {
        if self.overlay_up { self.play.cost(ms) } else { self.live.cost(ms) }
        self.budget.cost(ms, self.gap);
        if ms > CHOKED_MS {
            log!("a frame took the GPU {ms:.0} ms, ending the transition");
            self.engine.on(Event::Abort, now);
        }
        if self.budget.tired() && self.gentle == (false, None) {
            self.update_gentle(now);
        }
    }

    /// Behind the lock screen everything is made ready, but not drawn.
    fn can_build(&self) -> bool {
        !self.engine.asleep() || self.set.off || self.safe
    }

    fn desktop_missing(&self) -> bool {
        self.mons.iter().any(|m| !m.desktop.as_ref().is_some_and(|(_, w)| win::exists(w.0)))
    }

    fn monitors(&self) -> Vec<Monitor> {
        let v = win::monitors();
        if !self.split {
            return v;
        }
        v.into_iter()
            .flat_map(|m| {
                let x = m.rect.l + m.rect.w() / 3;
                let part = |l, r| Monitor { rect: Rect { l, r, ..m.rect }, work: Rect { l, r, ..m.work } };
                [part(m.rect.l, x), part(x, m.rect.r)]
            })
            .collect()
    }

    /// Bring surfaces in line with the monitors, Explorer and the GPU.
    fn rebuild(&mut self) -> Result<()> {
        if self.set.off || self.safe {
            self.tear_down();
            self.layer_fails = 0;
            if self.set.off {
                self.own_wallpaper_back();
            }
            return Ok(()); // `keep_still` does the rest in safe mode
        }
        let t = now_ms();
        if let Some(p) = self.paint.pics.filter(|p| !self.ready(p)) {
            // New monitors, most likely. What is there stays until the pictures fit.
            self.make(p);
            return Ok(()); // `made` comes back here
        }
        let want = self.monitors();
        let same = self.gfx.as_ref().is_some_and(|g| !g.lost())
            && want.iter().map(|m| m.rect).eq(self.mons.iter().map(|m| m.at.rect))
            && !self.desktop_missing();
        if same {
            self.mons.iter_mut().zip(want).for_each(|(m, w)| m.at = w);
            return Ok(());
        }
        if self.gfx.as_ref().is_none_or(Gfx::lost) {
            self.drop_overlays();
            self.mons.clear();
            self.gfx = None;
            self.mark.set(true);
            self.gfx = Some(Gfx::new(self.lost, false)?);
        }
        let Some(g) = &self.gfx else { return Ok(()) };
        if g.busy() {
            self.rebuild_at = Some(t + 20.0);
            return Ok(());
        }
        // Behind the lock screen the picture has to wait for the unlock.
        let draw = !self.engine.dark();
        if draw {
            self.mark.set(true);
            supply(g, &self.paint, &want.iter().map(|m| (m.rect.w() as u32, m.rect.h() as u32)).collect::<Vec<_>>(), Need::default())?;
            g.start();
        }
        let (scene, still) = (self.engine.view().desktop, self.engine.still());
        let mut no_shell = None;
        let mut new = Vec::with_capacity(want.len());
        for at in want {
            let (w, h) = (at.rect.w() as u32, at.rect.h() as u32);
            let look = if self.plays_on(&at.rect) { scene } else { still };
            let hidden = self.no_layer.then(|| Err(Error::new(E_FAIL, "refused by test")));
            let desktop = match hidden.unwrap_or_else(|| win::desktop_window(at.rect)) {
                Ok(win) => {
                    let s = g.surface(win.0, w, h)?;
                    if draw {
                        g.draw_desktop(&s, &self.paint, None, &look, 1.0)?;
                        g.present(&s)?;
                    }
                    win::show_desktop(win.0);
                    Some((s, win))
                }
                Err(e) => {
                    no_shell = Some(e);
                    None
                }
            };
            new.push(Mon { at, desktop, overlay: None, shown: None, covered: false, drawn: draw.then_some(look), fine: true });
        }
        if draw {
            g.stop();
            self.paced = now_ms();
        }
        // The old layers go away only now, so the plain wallpaper never flashes through.
        self.drop_overlays();
        self.mons = new;
        self.scan_at = Some(now_ms());
        self.trimmed = false;
        let sizes: Vec<_> = self.mons.iter().map(|m| format!("{}x{}", m.at.rect.w(), m.at.rect.h())).collect();
        log!("built {} in {:.0} ms", sizes.join(" + "), now_ms() - t);
        let now = now_ms();
        self.plan_export(now + EXPORT_MS); // the size may have changed
        // Overlays still work without Explorer; keep trying for the desktop layer, but not forever.
        if let Some(e) = no_shell {
            self.layer_fails += 1;
            if self.layer_fails < LAYER_TRIES {
                return Err(e);
            }
            self.engine.on(Event::Layer(false), now);
        } else {
            self.layer_fails = 0;
            self.engine.on(Event::Layer(true), now);
            self.own_wallpaper_back();
        }
        Ok(())
    }

    /// See which monitors are covered and whether something runs fullscreen.
    fn scan(&mut self, now: f64) {
        let (hwnds, wins): (Vec<_>, Vec<_>) = win::top_windows().into_iter().filter(|(_, w)| !w.minimized).unzip();
        let mut full = None;
        let mut any_visible = false;
        for m in &mut self.mons {
            m.covered = !self.uncover && layout::covered(m.at.work, &wins);
            any_visible |= !m.covered;
            full = full.or(layout::fullscreen(m.at.rect, &wins).map(|i| hwnds[i]));
        }
        self.games.seen(full, now);
        let on = self.set.games && (full.is_some() || win::exclusive_game());
        if on != self.engine.fullscreen() {
            log!("fullscreen app in front: {on}");
            self.engine.on(Event::Fullscreen(on), now);
            if !on {
                self.plan_export(now + EXPORT_AFTER_UNLOCK_MS);
            }
        }
        self.engine.on(Event::Visible(any_visible || self.mons.is_empty()), now);
        // While at rest, only these windows moving can bring the desktop back.
        let covers: Vec<HWND> = if self.engine.moving() { vec![] } else { covering(&self.mons, &hwnds, &wins) };
        if covers != self.covers {
            self.cover_hooks.clear();
            self.cover_hooks = win::watch_covers(&covers);
            self.covers = covers;
        }
    }

    fn frame(&mut self) {
        let now = now_ms();
        self.working(now);
        self.engine.tick(now);
        if self.stage.is_some() && self.engine.arrived() && !self.engine.locked() {
            self.stage = None;
        }
        if !self.engine.playing() {
            self.minimize.clear(); // only ever behind an overlay
        }
        let mut view = self.engine.view();
        if let Some(o) = &mut view.overlay {
            o.blur *= self.blur;
        }
        if view.swap == 0.0 {
            self.old = None;
        }
        match self.draw(view, now) {
            Ok(drawn) => {
                if drawn {
                    self.draw_fails = 0;
                }
            }
            Err(e) => {
                // Counted apart from `fails`: rebuilding can work every time and drawing still fail.
                let delay = (200.0 * 2f64.powi(self.draw_fails as i32)).min(30_000.0);
                self.draw_fails += 1;
                if self.gfx.as_ref().is_some_and(Gfx::lost) {
                    self.lose(now);
                } else if let Some(p) = self.paint.pics.filter(|p| !self.ready(p)) {
                    // Somebody cleaned up our folder. No reason to doubt the GPU: the style stands in until it is there again.
                    log!("pictures: gone ({e}), making them again");
                    self.draw_fails = 0;
                    (self.paint, self.old) = (self.set.fluid(), None);
                    self.follow_paint(now);
                    self.mons.iter_mut().for_each(|m| (m.drawn, m.shown) = (None, None));
                    self.make(p);
                } else if self.draw_fails >= DRAW_TRIES {
                    log!("drawing failed ({e}) {} times in a row", self.draw_fails);
                    self.give_up(now);
                } else {
                    log!("drawing failed ({e}), rebuilding in {delay:.0} ms");
                    self.tear_down();
                    self.rebuild_at = Some(now + delay);
                }
            }
        }
        if !self.engine.moving() && !self.owed && self.mark.is_on() {
            // Done drawing, but only once the GPU is through with the last frame too.
            self.owed = self.working(now);
            if !self.owed {
                self.mark.set(false);
                self.budget.rest();
                self.mons.iter().filter_map(|m| m.desktop.as_ref()).for_each(|(s, _)| s.rest());
            }
        }
        let moving = self.moving();
        if moving != self.busy {
            self.busy = moving;
            self.guard.busy(moving);
            self.live.last = None;
        }
        if moving {
            self.trimmed = false;
            self.scan_at.get_or_insert(now + SCAN_MS);
        } else if !self.trimmed && self.free_at.is_none() && self.rebuild_at.is_none() && self.keep_at.is_none() {
            self.trimmed = true;
            self.scan_at.get_or_insert(now); // start watching the covering windows
            if let Some(g) = &self.gfx {
                if self.mons.iter().all(|m| m.overlay.is_none()) {
                    g.keep(&[]);
                }
                g.shed(&[self.paint.style]);
                g.trim();
            }
        }
    }

    /// False if there was nothing to draw with.
    fn draw(&mut self, v: View, now: f64) -> Result<bool> {
        let Some(g) = self.gfx.take() else { return Ok(false) };
        let r = self.draw_with(&g, v, now).map(|_| true);
        self.gfx = Some(g);
        r
    }

    fn draw_with(&mut self, g: &Gfx, v: View, now: f64) -> Result<()> {
        // One frame at a time: nothing new before the GPU is through with the last one.
        let busy = g.busy();
        self.owed = false;
        let dark = self.engine.dark();
        if v.overlay.is_none() && self.overlay_up {
            if !dark && !busy {
                self.mons.iter().filter_map(|m| m.overlay.as_ref()).try_for_each(|(o, _)| g.blank_overlay(o))?;
                self.hide_overlays();
            } else {
                self.drop_overlays(); // no drawing now, so the old picture has to go together with its window
            }
            let s = &self.play;
            log!("overlay gone at +{:.0} ms, {} frames, {} over 25 ms, worst {:.1} ms, late at {:.0?}, {}", now - self.began, s.frames, s.slow, s.worst, s.late.iter().map(|t| t - self.began).collect::<Vec<_>>(), s.gpu_text());
        }
        if v.prepare {
            self.free_at = None;
            let stage = self.stage.clone().filter(|_| v.overlay.is_some());
            for m in self.mons.iter_mut().filter(|m| m.overlay.is_none() && stage.as_ref().is_none_or(|s| s.contains(&m.at.rect))) {
                if self.no_overlay {
                    return Err(Error::new(E_FAIL, "refused by test"));
                }
                let w = win::overlay_window(m.at.rect)?;
                m.overlay = Some((g.overlay(w.0, m.at.rect.w() as u32, m.at.rect.h() as u32)?, w));
                m.shown = None;
            }
        } else if self.free_at.is_none() && self.mons.iter().any(|m| m.overlay.is_some()) {
            self.free_at = Some(now + KEEP_OVERLAY_MS);
        }
        let sizes: Vec<_> = self.mons.iter().map(|m| (m.at.rect.w() as u32, m.at.rect.h() as u32)).collect();
        // What the unlock takes, and what reacting on the desktop takes. At rest neither is there.
        let need = Need { pair: v.prepare || v.overlay.is_some() || v.desktop.pose < 1.0, alive: v.desktop.pose == 1.0 && v.desktop.stirred() };
        if v.prepare {
            supply(g, &self.paint, &sizes, need)?;
        }
        if dark {
            return Ok(());
        }
        if busy {
            self.owed = true;
            return Ok(());
        }

        // Gentle follows music with 20 frames a second. The unlock needs its 30.
        let easy = self.gentle.0 && !self.engine.playing() && self.engine.listening();
        let gap = self.budget.gap(if easy { v.gap.max(EASY_GAP) } else { v.gap });
        let calm = v.overlay.is_none();
        if (self.overlay_up && now - self.paced < gap) || (calm && self.engine.moving() && self.live.last.is_some_and(|l| now - l < gap)) {
            return Ok(());
        }
        // To music it never rushes, but a smaller picture has to help there as well.
        let rush = if self.engine.listening() { 1.0 } else { self.engine.rush() };
        let scale = self.budget.scale(rush, now - self.paced) as f32;
        let mut open = false;
        let mut begin = |mark: &mut Mark| {
            if !open {
                open = true;
                mark.set(true);
                g.start();
            }
        };
        let stage = self.stage.clone();
        let plays = |r: &Rect| stage.as_ref().is_none_or(|s| s.contains(r));
        let mut covers = vec![];
        if let Some(l) = v.overlay {
            // The frame that takes over from the lock screen is complete. After that a picture that stands still is not drawn again.
            let q = Quality { scale, light: self.gentle.0, exact: !self.overlay_up && l.alpha >= 1.0 };
            for (i, m) in self.mons.iter_mut().enumerate().filter(|(_, m)| plays(&m.at.rect) && m.shown != Some(l)) {
                if let Some((o, _)) = &m.overlay {
                    supply(g, &self.paint, &sizes, need)?;
                    begin(&mut self.mark);
                    g.draw_overlay(o, &self.paint, &l, q);
                    m.shown = Some(l);
                    covers.push(i);
                }
            }
        }
        // Nothing of the desktop shows through a solid overlay.
        let solid = v.overlay.is_some_and(|o| o.alpha >= 1.0);
        let shared = v.overlay.is_some_and(|o| Look { blur: 0.0, alpha: 1.0, ..o } == v.desktop);
        let still = self.engine.still();
        let mut desks = vec![];
        for (i, m) in self.mons.iter_mut().enumerate() {
            let Some((s, _)) = &m.desktop else { continue };
            let plays = plays(&m.at.rect);
            if solid && plays {
                continue;
            }
            // Where nothing plays, the end of the movement is there from the start.
            let look = if plays { v.desktop } else { still };
            // After an unlock even a covered desktop is finished, so no old frame can show later.
            let done = m.drawn == Some(look) && v.swap == 0.0 && (m.fine || self.engine.moving());
            if done || (calm && m.covered && m.drawn.is_some() && !self.finish) {
                continue;
            }
            supply(g, &self.paint, &sizes, need)?;
            if self.old.is_some_and(|p| supply(g, &p, &sizes, need).is_err()) {
                self.old = None; // then without a fade
            }
            begin(&mut self.mark);
            let scale = if plays { scale } else { 1.0 };
            match &m.overlay {
                Some((o, _)) if shared && plays && o.sharp() => g.copy_overlay(o, s),
                _ => g.draw_desktop(s, &self.paint, self.old.as_ref().map(|p| (p, v.swap)), &look, scale)?,
            }
            // A frame of a style change is never the final one.
            m.drawn = (v.swap == 0.0).then_some(look);
            m.fine = scale >= 1.0;
            desks.push(i);
        }
        self.finish = false;
        if open {
            g.stop();
            self.paced = now;
            self.gap = gap;
        }
        for (o, _) in covers.iter().filter_map(|i| self.mons[*i].overlay.as_ref()) {
            g.present_overlay(o)?;
        }
        for (s, _) in desks.iter().filter_map(|i| self.mons[*i].desktop.as_ref()) {
            g.present(s)?;
        }

        if v.overlay.is_some() {
            if covers.is_empty() {
                self.play.last = None; // standing still, not late
            } else {
                self.play.frame(now, gap);
            }
            if !self.overlay_up && !covers.is_empty() {
                self.guard.overlay(true);
                covers.iter().filter_map(|i| self.mons[*i].overlay.as_ref()).for_each(|(_, w)| win::show_overlay(w.0, true));
                win::listen(self.main, true);
                self.overlay_up = true;
                log!("overlay shown at +{:.1} ms", now_ms() - self.began);
                let todo = std::mem::take(&mut self.minimize);
                if !todo.is_empty() {
                    log!("minimized {} of {} open windows", win::minimize(&todo), todo.len());
                }
            }
        } else if !desks.is_empty() {
            self.live.frame(now, gap);
            if self.engine.listening() {
                if let Some(m) = &mut self.meter {
                    let heard = m.level(now);
                    self.engine.on(heard, now);
                }
            }
        }
        Ok(())
    }

    fn hide_overlays(&mut self) {
        if self.overlay_up {
            self.mons.iter().filter_map(|m| m.overlay.as_ref()).for_each(|(_, w)| win::show_overlay(w.0, false));
            self.mons.iter_mut().for_each(|m| m.shown = None);
            win::listen(self.main, false);
            self.guard.overlay(false);
            self.overlay_up = false;
        }
    }

    fn drop_overlays(&mut self) {
        self.hide_overlays();
        self.mons.iter_mut().for_each(|m| m.overlay = None);
        self.free_at = None;
    }

    fn moving(&self) -> bool {
        (self.engine.moving() || self.owed) && self.gfx.is_some() && !self.mons.is_empty()
    }

    fn wait(&self) {
        let mut h = vec![self.lost];
        h.extend(self.guard.handle().filter(|_| self.guard_at.is_none()));
        unsafe {
            if self.moving() {
                // One tick per screen refresh, however many monitors there are.
                win::next_refresh(&h);
                return;
            }
            let build = self.rebuild_at.filter(|_| self.can_build());
            let still = self.still_at.map(|(_, t)| t).filter(|_| !self.engine.dark());
            let next = [build, still, self.look_at, self.time_at, self.back_at, self.page_at.filter(|t| t.is_finite()), self.export_at, self.scan_at, self.free_at, self.guard_at, self.keep_at, self.mouse.next].into_iter().flatten().reduce(f64::min);
            let ms = next.map_or(INFINITE, |t| (t - now_ms()).max(0.0).ceil() as u32);
            MsgWaitForMultipleObjectsEx(Some(&h), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.mons.clear();
        unsafe {
            let _ = DestroyWindow(self.main);
        }
    }
}

/// What is about to be drawn: one picture turning into the other, or the second one reacting. With neither it is the
/// second one as it is, which both can show.
#[derive(Clone, Copy, Default)]
struct Need {
    pair: bool,
    alive: bool,
}

/// Have the pictures `paint` needs on the GPU, for each size of screen. Costs nothing if they are there.
fn supply(g: &Gfx, paint: &Paint, sizes: &[(u32, u32)], need: Need) -> Result<()> {
    let Some(p) = paint.pics else { return Ok(()) };
    for s in sizes {
        if need.pair && !g.has(&p, *s) {
            let r = album::read_to_play(&p, *s)?;
            g.load(&p, &r.a, &r.b, &r.maps)?;
        }
        if !g.lively(&p, *s) && (need.alive || !need.pair && !g.has(&p, *s)) {
            let (b, a) = album::read_alive(&p, *s)?;
            g.enliven(&p, &b, &a)?;
        }
    }
    Ok(())
}

/// Opaque or fullscreen windows that keep any monitor from showing its desktop.
fn covering(mons: &[Mon], hwnds: &[HWND], wins: &[layout::Win]) -> Vec<HWND> {
    let mut v = vec![];
    for m in mons {
        if let Some(i) = layout::fullscreen(m.at.rect, wins) {
            v.push(hwnds[i]);
        }
        if m.covered {
            // Front to back until the monitor is full; anything behind cannot matter yet.
            let n = (1..=wins.len()).find(|n| layout::covered(m.at.work, &wins[..*n])).unwrap_or(0);
            v.extend(hwnds[..n].iter().zip(wins).filter(|(_, w)| w.opaque && layout::visible_fraction(m.at.work, &[**w]) < 1.0).map(|(h, _)| *h));
        }
    }
    v.dedup();
    v
}
