//! The settings window, run as `segue --settings`. A process of its own, so closing it gives every byte back.
//! Messages, mouse, keys and screen readers all become `In`; one `tick` and one `draw` do the rest.
use crate::canvas::{color, Align, Canvas, Color, Font};
use crate::controls::{self, caption, flyout, hit, items, rail, Dot, Edit, Id, Item, Kind, Model, R};
use crate::engine::{smooth, Daytime, Engine, Event, Look, Moment};
use crate::budget::Budget;
use crate::gfx::{Gfx, Pane, Quality, Surface};
use crate::library::{self, Entry, Filter};
use crate::safety::{self, Mark, Reason};
use crate::pair::{self, Pic, Pics, Turn, MARKS};
use crate::settings::{self, Gentle, Paint, Preset, Settings, Style};
use crate::studio::{Done, Job, Shown, Studio};
use crate::win::{self, now_ms, Cmd};
use crate::travel::Scene;
use crate::update::{self, State, Step, Version};
use crate::{about, album, depth, faults, lockscreen, log, palette, setup, shelf, startup, uia};
use std::collections::HashMap;
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Power::POWERBROADCAST_SETTING;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("SegueSettings");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0);
/// Preview of an unlock: lock screen, then the blur of the sign-in, then the engine takes over.
const SHARP_MS: f64 = 900.0;
const BLUR_MS: f64 = 250.0;
/// A slider that is being dragged is not written to disk at every step.
const SAVE_MS: f64 = 200.0;
const INFO_MS: f64 = 6000.0;
/// How long a made-up mouse shows what depth does.
const DEEP_MS: f64 = 2600.0;
/// Posted by the tray process: safe mode or Gentle has changed.
const WM_NEWS: u32 = WM_APP + 1;
const WM_ABOUT: u32 = WM_APP + 2;
/// How long a slider has to rest before its picture is cut again, and how long that picture then stays in view.
const FRAME_MS: f64 = 300.0;
const FRAMED_MS: f64 = 1000.0;
/// Further than this and a press on a slot moves the picture instead of asking for another.
const GRAB: f32 = 4.0;
/// How often to look whether other windows cover this one, while there is something to draw.
const COVERED_MS: f64 = 400.0;
/// New small pictures in one frame, at most.
const THUMBS: usize = 8;
/// Pictures of looks to keep while the Library page scrolls.
const SHELF: usize = 60;
/// How long the mouse rests on a look before that plays, how long it shows its lock screen first, and its fades.
const AIM_MS: f64 = 200.0;
const TEASE_MS: f64 = 450.0;
const FADE_MS: f32 = 150.0;
/// On the "Library" tile: a few very different ones.
const COVER: [Style; 4] = [Style::Aurora, Style::Glass, Style::Paper, Style::Dunes];
/// Give the driver time to recover after a loss.
const AFTER_LOSS_MS: u64 = 1000;

#[derive(Clone, Debug, PartialEq)]
pub enum In {
    /// Mouse, in pixels.
    Move(f32, f32),
    Down(f32, f32),
    Up,
    Leave,
    Wheel(f32),
    Key { vk: u16, shift: bool, ctrl: bool },
    Char(u16),
    /// From a screen reader.
    Press(Id),
    Value(Id, f64),
    Text(Id, String),
    Focus(Id),
    /// Light, dark or the accent colour changed.
    Theme,
    Dpi,
    Front,
    /// The PC is locked, or no longer.
    Locked(bool),
    /// Files let go over the window, in pixels.
    Drop(Vec<PathBuf>, f32, f32),
    /// The display is on.
    Display(bool),
    /// Which search for an update, and how far it is.
    Update(u32, Step),
    /// How far the depth model is.
    Depth(depth::Step),
    /// Show the page about updates.
    About,
    Paint,
    Close,
}

static QUEUE: Mutex<Vec<In>> = Mutex::new(Vec::new());

/// From any thread.
pub fn push(i: In) {
    if let Ok(mut q) = QUEUE.lock() {
        // Only the latest mouse position matters.
        if let (In::Move(..), Some(last @ In::Move(..))) = (&i, q.last_mut()) {
            *last = i;
        } else {
            q.push(i);
        }
    }
}

struct Theme {
    dark: bool,
    accent: Color,
    on_accent: Color,
    back: Color,
    text: Color,
    soft: Color,
    off: Color,
    card: Color,
    line: Color,
    /// Buttons: at rest, under the mouse, pressed.
    ctl: [Color; 3],
    ctl_line: Color,
    strong: Color,
    knob: Color,
    float: Color,
    field: Color,
}

fn reg_dword(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)) }.is_ok().then_some(v)
}

impl Theme {
    fn read() -> Self {
        let dark = reg_dword(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("AppsUseLightTheme")) == Some(0);
        // Eight shades, lightest first, four bytes each. Windows' own controls use these two.
        let (mut b, mut n) = ([0u8; 32], 32u32);
        let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent");
        let known = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, w!("AccentPalette"), RRF_RT_REG_BINARY, None, Some(b.as_mut_ptr() as _), Some(&mut n)) }.is_ok();
        let i = if dark { 4 } else { 16 };
        let accent = known.then(|| (b[i] as u32) << 16 | (b[i + 1] as u32) << 8 | b[i + 2] as u32);
        Self::new(dark, accent)
    }

    fn new(dark: bool, accent: Option<u32>) -> Self {
        let accent = accent.unwrap_or(if dark { 0x60CDFF } else { 0x005FB8 });
        let ink = |a: f32| if dark { color(0xFFFFFF, a) } else { color(0, a) };
        let white = |a: f32| color(0xFFFFFF, a);
        Self {
            dark,
            accent: color(accent, 1.0),
            on_accent: if dark { color(0, 1.0) } else { white(1.0) },
            back: color(if dark { 0x202020 } else { 0xF3F3F3 }, 1.0),
            text: ink(if dark { 1.0 } else { 0.894 }),
            soft: ink(if dark { 0.773 } else { 0.62 }),
            off: ink(0.363),
            card: white(if dark { 0.051 } else { 0.70 }),
            line: color(0, if dark { 0.15 } else { 0.07 }),
            ctl: if dark { [white(0.061), white(0.084), white(0.033)] } else { [white(0.75), color(0xF9F9F9, 0.5), color(0xF9F9F9, 0.3)] },
            ctl_line: ink(if dark { 0.08 } else { 0.12 }),
            strong: ink(if dark { 0.545 } else { 0.446 }),
            knob: color(if dark { 0x454545 } else { 0xFFFFFF }, 1.0),
            float: color(if dark { 0x2C2C2C } else { 0xFCFCFC }, 1.0),
            field: color(if dark { 0x1F1F1F } else { 0xFFFFFF }, 1.0),
        }
    }
}

/// What needs a second thought.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    Restore,
    Uninstall { purge: bool },
}

impl Ask {
    /// The question, what it means, and the word on the button.
    fn words(self) -> [&'static str; 3] {
        match self {
            Self::Restore => ["Restore your original wallpapers?", "Your own lock screen picture and desktop wallpaper come back, and Segue switches off. Your presets are kept.", "Restore"],
            Self::Uninstall { purge: false } => ["Uninstall Segue?", "Your own lock screen picture and desktop wallpaper come back. Your settings stay for next time.", "Uninstall"],
            Self::Uninstall { purge: true } => ["Uninstall Segue?", "Your own lock screen picture and wallpaper come back. Settings, presets and picture copies are deleted for good.", "Uninstall"],
        }
    }
    fn from(self) -> Id {
        if self == Self::Restore { Id::Restore } else { Id::Uninstall }
    }
}

/// Our own web pages, as on the buttons of the About page.
const PAGES: [&str; 3] = ["/blob/main/CHANGELOG.md", "/issues/new/choose", "/blob/main/PRIVACY.md"];

const TIE_HELP: &str = "Drag from a thing in one picture to the same thing in the other";

/// Said on the page with all reactions.
const LISTENS: &str = "Without \"Bass and treble apart\" Segue only knows how loud it is. With it, Segue hears what this PC plays, never the microphone, and turns it into three numbers at once. No sound is recorded, stored or sent.";

const NOT_REMOVED: &str = "The uninstaller did not start. Use Windows Settings > Apps > Installed apps instead.";

/// The page about updates, help and uninstalling.
struct About {
    open: bool,
    step: Step,
    /// Found on an earlier day.
    waiting: Option<Version>,
    purge: bool,
    installed: bool,
    /// The search or download that counts, and how to stop it.
    turn: u32,
    stop: Option<Arc<AtomicBool>>,
}

enum Act {
    Undo(usize, Preset),
    TurnOn,
    Animate,
    LockSettings,
    Nothing,
}

struct Info {
    text: String,
    button: &'static str,
    act: Act,
    until: Option<f64>,
}

/// A reaction shown once, because its switch was just turned on.
struct Demo {
    id: Id,
    until: f64,
}

#[derive(Default)]
struct Tie {
    /// The first spot of a pair: which picture, and where in the window.
    from: Option<(usize, (f32, f32))>,
    /// It was only just picked, with the mouse still down.
    fresh: bool,
    /// Where the keyboard points, 0 to 1 of each picture.
    at: [Option<(f32, f32)>; 2],
}

/// Everything on the GPU. Fields drop in order.
struct Stage {
    /// None while the studio is still at it.
    thumbs: Vec<(Paint, Option<ID2D1Bitmap1>)>,
    /// The user's pictures as a whole, as big as it takes to cover this many pixels.
    wholes: Vec<(u64, (u32, u32), Option<ID2D1Bitmap1>)>,
    /// The Library page: small pictures of looks, the newest last, and one look that plays.
    shelf: Vec<(usize, ID2D1Bitmap1)>,
    tease: Option<(Pane, ID2D1Bitmap1)>,
    view: ID2D1Bitmap1,
    pane: Pane,
    target: ID2D1Bitmap1,
    canvas: Canvas,
    /// None in tests, which draw into `picture`.
    surface: Option<Surface>,
    #[cfg_attr(not(test), allow(dead_code))]
    picture: Option<ID3D11Texture2D>,
    gfx: Gfx,
}

fn pixels(scale: f32) -> (u32, u32) {
    ((controls::W * scale).round() as u32, (controls::H * scale).round() as u32)
}

impl Stage {
    /// `soft`: without the GPU, in safe mode.
    fn new(hwnd: Option<HWND>, scale: f32, lost: HANDLE, soft: bool) -> Result<Self> {
        let gfx = Gfx::new(lost, soft)?;
        let (w, h) = pixels(scale);
        let (surface, picture) = match hwnd {
            Some(hw) => (Some(gfx.surface(hw, w, h)?), None),
            None => (None, Some(gfx.canvas(w, h)?)),
        };
        let mut canvas = Canvas::new(gfx.device())?;
        canvas.scale = scale;
        let back = surface.as_ref().map(Surface::back).or(picture.as_ref()).ok_or(E_POINTER)?;
        let target = canvas.bitmap(back, true)?;
        let px = |v: f32| (v * scale).round() as u32;
        let pane = gfx.pane(px(controls::VIEW.w), px(controls::VIEW.h))?;
        let view = canvas.bitmap(&pane.picture, false)?;
        Ok(Self { thumbs: vec![], wholes: vec![], shelf: vec![], tease: None, view, pane, target, canvas, surface, picture, gfx })
    }

    fn missing(&self, want: &[Paint]) -> bool {
        want.iter().any(|p| !self.thumbs.iter().any(|(q, _)| q == p))
    }

    /// Small pictures of these looks, made once and a few at a time.
    fn want_thumbs(&mut self, want: &[Paint], studio: &Studio) -> Result<()> {
        self.thumbs.retain(|(p, _)| want.contains(p));
        let mut room = THUMBS;
        let still = Engine::new(0.0, false, Daytime::Any).still();
        for p in want {
            if let (Some(pics), false) = (p.pics, self.thumbs.iter().any(|(q, _)| q == p)) {
                studio.ask(Job::Thumb(pics, self.tile()));
                self.thumbs.push((*p, None));
            } else if room > 0 && !self.thumbs.iter().any(|(q, _)| q == p) {
                room -= 1;
                let pane = self.gfx.pane(self.tile().0, self.tile().1)?;
                self.gfx.draw_pane(&pane, p, None, &still, Quality::FULL);
                self.thumbs.push((*p, Some(self.canvas.bitmap(&pane.picture, false)?)));
            }
        }
        Ok(())
    }

    /// Pictures of the looks in view, a few at a time. True if some are still missing.
    fn stock(&mut self, looks: &[Entry<'static>], view: &[usize]) -> Result<bool> {
        let new: Vec<usize> = view.iter().copied().filter(|i| !self.shelf.iter().any(|(j, _)| i == j)).collect();
        if !new.is_empty() {
            let still = Engine::new(0.0, false, Daytime::Any).still();
            self.teaser()?;
            for i in new.iter().take(THUMBS) {
                if let Some((pane, _)) = &self.tease {
                    let t = self.gfx.snap(pane, &looks[*i].paint(), &still)?;
                    self.shelf.push((*i, self.canvas.bitmap(&t, false)?));
                }
            }
            while self.shelf.len() > SHELF {
                let Some(old) = self.shelf.iter().position(|(i, _)| !view.contains(i)) else { break };
                self.shelf.remove(old);
            }
        }
        Ok(new.len() > THUMBS)
    }

    /// Something to play a look in, as big as its picture.
    fn teaser(&mut self) -> Result<()> {
        if self.tease.is_none() {
            let px = |v: f32| (v * self.canvas.scale).round() as u32;
            let pane = self.gfx.pane(px(shelf::TILE.0), px(shelf::TILE.1))?;
            let b = self.canvas.bitmap(&pane.picture, false)?;
            self.tease = Some((pane, b));
        }
        Ok(())
    }

    /// Pixels of a small picture, and of the preview.
    fn tile(&self) -> (u32, u32) {
        let s = self.canvas.scale;
        ((132.0 * s).round() as u32, (74.0 * s).round() as u32)
    }

    fn big(&self) -> (u32, u32) {
        let s = self.canvas.scale;
        ((controls::VIEW.w * s).round() as u32, (controls::VIEW.h * s).round() as u32)
    }

    /// Whole pictures for the slots and for choosing a position. Others are let go.
    fn want_wholes(&mut self, want: &[(u64, (u32, u32))], studio: &Studio) {
        self.wholes.retain(|w| want.contains(&(w.0, w.1)));
        for (id, size) in want {
            if !self.wholes.iter().any(|w| (w.0, w.1) == (*id, *size)) {
                studio.ask(Job::Whole(*id, *size));
                self.wholes.push((*id, *size, None));
            }
        }
    }

    fn whole(&self, id: u64, size: (u32, u32)) -> Option<&ID2D1Bitmap1> {
        self.wholes.iter().find(|w| (w.0, w.1) == (id, size)).and_then(|w| w.2.as_ref())
    }
}

/// Where a drag on a slot began, and the position the picture had.
struct Grab {
    x: f32,
    y: f32,
    pos: u32,
    moved: bool,
}

/// A look on the Library page that plays its unlock in place.
struct Tease {
    look: usize,
    engine: Engine,
    /// Shows its lock screen since then.
    intro: Option<f64>,
    alpha: f32,
}

impl Tease {
    fn new(look: usize, set: &Settings, now: f64) -> Self {
        let mut engine = Engine::new(now, false, Daytime::Any);
        for e in [Event::Guarded(true), Event::Animations(true), Event::Motion(set.motion()), Event::LockFrame(Daytime::Any), Event::Lock] {
            engine.on(e, now);
        }
        Self { look, engine, intro: Some(now), alpha: 0.0 }
    }

    fn moving(&self) -> bool {
        self.intro.is_some() || self.engine.moving() || self.engine.playing() || self.alpha < 1.0
    }

    fn look(&self, now: f64, blur: bool) -> Look {
        let v = self.engine.view();
        let mut l = match (self.intro, v.overlay) {
            (Some(t), _) => Look { blur: smooth(TEASE_MS, TEASE_MS + BLUR_MS, now - t) as f32, ..Look::lock(Daytime::Any) },
            (_, Some(o)) => Look { alpha: 1.0, ..o },
            _ => v.desktop,
        };
        if !blur {
            l.blur = 0.0;
        }
        l
    }
}

/// The Library page. It keeps its filter while the window is open.
struct Library {
    open: bool,
    looks: Vec<Entry<'static>>,
    loved: Vec<String>,
    filter: Filter,
    /// The looks that fit.
    list: Vec<usize>,
    /// Where the page is, and where it is scrolling to.
    scroll: f32,
    to: f32,
    /// The look under the mouse or in focus, and since when.
    aim: Option<(usize, f64)>,
    tease: Option<Tease>,
}

impl Library {
    fn new() -> Self {
        let looks: Vec<_> = library::looks().collect();
        Self { open: false, list: (0..looks.len()).collect(), looks, loved: library::favourites(), filter: Filter::default(), scroll: 0.0, to: 0.0, aim: None, tease: None }
    }

    fn sift(&mut self) {
        self.list = (0..self.looks.len()).filter(|i| self.filter.takes(&self.looks[*i], self.loved.iter().any(|n| n == self.looks[*i].name))).collect();
        self.list.sort_by_key(|i| std::cmp::Reverse(self.filter.weight(&self.looks[*i])));
        self.to = self.to.min(shelf::max_scroll(self.list.len()));
        self.scroll = self.scroll.min(shelf::max_scroll(self.list.len()));
    }

    fn place(&self, look: usize) -> Option<usize> {
        self.list.iter().position(|i| *i == look)
    }

    /// Bring this look into view.
    fn show(&mut self, look: usize) {
        if let Some(p) = self.place(look) {
            self.to = shelf::scroll_to(p, self.to, self.list.len());
        }
    }

    fn moving(&self) -> bool {
        self.scroll != self.to || self.tease.as_ref().is_some_and(Tease::moving) || self.aim.map(|a| a.0) != self.tease.as_ref().map(|t| t.look)
    }
}

pub struct Panel {
    stage: Stage,
    lib: Library,
    about: About,
    studio: Studio,
    /// What the preview was last given, and the pair that was asked for since.
    shown: Option<Box<Shown>>,
    asked: Option<Pics>,
    /// The user is showing us which thing goes where.
    tie: Option<Tie>,
    /// The transition under the mouse or in focus, since when, and whether it has had its turn.
    aim: Option<(usize, f64, bool)>,
    /// The one that plays without being chosen.
    tried: Option<usize>,
    ask_at: Option<f64>,
    /// The depth model on its way, or why not. None = nobody has asked.
    deep: Option<depth::Step>,
    /// The next pictures are the same ones with better depth.
    sharper: bool,
    /// What the preview draws. Behind `set` while pictures are being worked on.
    seen: Paint,
    /// Slot whose picture is being moved, and how long the preview shows just that.
    framing: Option<(usize, f64)>,
    grab: Option<Grab>,
    /// Sizes of the pictures we have met.
    sizes: HashMap<u64, (u32, u32)>,
    screens: Vec<(u32, u32)>,
    lost: HANDLE,
    hwnd: Option<HWND>,
    scale: f32,
    theme: Theme,
    /// Windows draws its own background behind us.
    mica: bool,

    set: Settings,
    presets: Vec<Preset>,
    startup: bool,
    lock_changed: bool,
    /// The user chose other pictures here, or a style instead. Otherwise Segue may be ahead of us.
    pics_changed: bool,
    save_at: Option<f64>,

    safety: safety::State,
    mark: Mark,
    budget: Budget,
    locked: bool,
    display: bool,
    /// Other windows hide this one, as last seen, and when to look again.
    covered: (bool, f64),

    engine: Engine,
    /// Fading out after a change of style or colours.
    old: Option<Paint>,
    intro: Option<f64>,
    demo: Option<Demo>,
    /// The page with all reactions is open, and the one that was tried last.
    react: bool,
    last: Id,
    animations: bool,
    blur: bool,

    items: Vec<Item>,
    scroll: f32,
    naming: Option<usize>,
    pick: Option<(usize, [f32; 3])>,
    edit: Edit,
    dialog: Option<Ask>,
    info: Option<Info>,
    mouse: Option<(f32, f32)>,
    hot: Option<Id>,
    down: Option<Id>,
    focus: Option<Id>,
    /// Rings around the focused item only for people who use the keyboard.
    keys: bool,
    /// Where each switch's knob is right now, 0 to 1.
    knobs: HashMap<Id, f32>,
    half: Option<u16>,
    /// The key just pressed a button, so its character is not text.
    spent: bool,

    now: f64,
    drawn: f64,
    redraw: bool,
    quit: bool,
}

impl Panel {
    fn new(hwnd: Option<HWND>, scale: f32, theme: Theme, mica: bool) -> Result<Self> {
        let lost = unsafe { CreateEventW(None, false, false, None)? };
        let set = settings::get();
        let now = now_ms();
        let safety = safety::get();
        let screens = album::sizes();
        // Worked out before, so the window opens with the right picture.
        let shown = set.paint().pics.and_then(|p| crate::studio::at_hand(&p, *screens.first()?, (controls::VIEW.w as u32, controls::VIEW.h as u32)));
        let mut mark = Mark::new(safety::WINDOW);
        mark.set(safety.safe.is_none());
        let mut p = Self {
            stage: Stage::new(hwnd, scale, lost, safety.safe.is_some())?,
            studio: Studio::new(hwnd),
            lib: Library::new(),
            about: About { open: false, step: Step::Idle, waiting: State::get().waiting(), purge: false, installed: setup::installed(), turn: 0, stop: None },
            seen: if shown.is_some() { set.paint() } else { set.fluid() },
            framing: (shown.is_none() && set.paint().pics.is_some()).then_some((1, now)),
            shown,
            asked: None,
            tie: None,
            aim: None,
            tried: None,
            ask_at: None,
            deep: None,
            sharper: false,
            grab: None,
            sizes: HashMap::new(),
            screens,
            safety,
            mark,
            budget: Budget::default(),
            locked: false,
            display: true,
            covered: (false, now),
            lost,
            hwnd,
            scale,
            theme,
            mica,
            presets: settings::presets(),
            startup: startup::is_on(),
            lock_changed: false,
            pics_changed: false,
            save_at: None,
            engine: Engine::new(now, false, Self::daytime(&set)),
            old: None,
            intro: None,
            demo: None,
            animations: true,
            blur: true,
            items: vec![],
            scroll: 0.0,
            naming: None,
            pick: None,
            edit: Edit::default(),
            dialog: None,
            react: false,
            last: Id::Charger,
            info: None,
            mouse: None,
            hot: None,
            down: None,
            focus: None,
            keys: false,
            knobs: HashMap::new(),
            half: None,
            spent: false,
            now,
            drawn: 0.0,
            redraw: true,
            quit: false,
            set,
        };
        p.engine.on(Event::Guarded(true), now);
        p.engine.on(Event::Motion(p.set.motion()), now);
        p.engine.on(Event::Depth(p.set.depth as f64 / 100.0), now);
        p.preferences();
        p.say_state();
        p.follow();
        p.arrange();
        Ok(p)
    }

    fn daytime(s: &Settings) -> Daytime {
        if s.daylight(s.paint().pics.is_some()) { Daytime::at(win::time_of_day().0).0 } else { Daytime::Any }
    }

    /// At what time of day the lock picture is drawn. The user's own is always shown as it is.
    fn lock_time(&self) -> Daytime {
        if self.seen.pics.is_some() { Daytime::Any } else { Self::daytime(&self.set) }
    }

    fn preferences(&mut self) {
        self.animations = win::animations_on();
        self.blur = win::transparency_on();
        self.engine.on(Event::Animations(self.animations), self.now);
        self.engine.on(Event::Safe(self.safe()), self.now);
        if !self.animations || self.safe() {
            self.intro = None;
        }
    }

    /// What the user should know as long as it lasts.
    fn say_state(&mut self) {
        if self.set.off {
            self.say("Segue is off. Your own wallpapers are showing.", "Turn Segue on", Act::TurnOn, None);
        } else if let Some(s) = self.safety.safe {
            self.say(s.words(), "Turn animation back on", Act::Animate, None);
        }
    }

    fn safe(&self) -> bool {
        self.safety.safe.is_some()
    }

    /// Read again what the tray process knows about the GPU.
    fn look_up(&mut self) {
        let was = std::mem::replace(&mut self.safety, safety::get());
        if was.safe != self.safety.safe {
            self.preferences();
            self.old = None;
            self.rebuild();
            if !self.safe() && self.info.as_ref().is_some_and(|i| matches!(i.act, Act::Animate)) {
                self.info = None;
            }
            self.say_state();
        }
    }

    fn gentle(&self) -> bool {
        match self.set.gentle {
            Gentle::Auto => self.safety.gentle.is_some(),
            g => g == Gentle::On,
        }
    }

    /// What Gentle does right now, for the line below its name.
    fn gentle_note(&self) -> &'static str {
        match (self.set.gentle, self.safety.gentle) {
            (Gentle::On, _) => "30 fps and softer motion",
            (Gentle::Off, _) => "Full motion while it keeps up",
            (_, Some(Reason::Faults)) => "On: recent graphics trouble",
            (_, Some(Reason::Saver)) => "On: battery saver",
            (_, Some(Reason::Budget)) => "On: frames took too long",
            (_, None) => "Off now, nothing is wrong",
        }
    }

    /// What there is to know about depth, on the page with all reactions.
    fn deep_note(&self) -> String {
        let (own, on) = (self.set.mine && self.set.pair.is_some(), self.set.depth > 0);
        match self.deep {
            _ if on && self.gentle() => "Depth waits while Gentle is on. Gentle is under General, one page back.".into(),
            Some(depth::Step::Loading(n)) if on => format!("Near and far move with the mouse. Fetching the depth model: {n}%"),
            Some(depth::Step::Failed) if on && own => "The depth model could not be fetched, so Segue guesses what is near. Move the slider to try again.".into(),
            _ if depth::have() || !own => "Near and far move with the mouse over the desktop. Your pictures never leave this PC.".into(),
            _ => "Near and far move with the mouse. Turning this on fetches a small depth model once, 27 MB from huggingface.co.".into(),
        }
    }

    /// Get the depth model if the user wants depth in their own pictures. Without it we guess.
    fn deepen(&mut self) {
        let wants = self.set.depth > 0 && self.set.mine && self.set.pair.is_some() && !self.safe();
        // Tests go online only to this PC.
        if !wants || self.deep.is_some() || depth::have() || cfg!(test) && std::env::var_os("SEGUE_DEPTH_URL").is_none() {
            return;
        }
        self.deep = Some(depth::Step::Loading(0));
        let h = self.hwnd.map_or(0, |h| h.0 as usize);
        depth::fetch(move |s| {
            push(In::Depth(s));
            if h != 0 {
                win::post(HWND(h as _), WM_NULL, 0);
            }
        });
    }

    fn say(&mut self, text: &str, button: &'static str, act: Act, ms: Option<f64>) {
        self.info = Some(Info { text: text.into(), button, act, until: ms.map(|m| self.now + m) });
        uia::announce(text);
    }

    /// The settings page.
    fn laid(&self, naming: Option<usize>, pick: Option<(usize, [f32; 3])>, dialog: Option<&str>, info: Option<&str>) -> Vec<Item> {
        let dots = self.tie.as_ref().map(|_| self.dots());
        items(&Model {
            set: &self.set,
            startup: self.startup,
            presets: &self.presets,
            scroll: self.scroll,
            look: self.lib.looks.iter().find(|l| l.paint() == self.set.fluid()).map_or("Own colours", |l| l.name),
            naming,
            pick,
            dialog,
            info,
            can_play: self.animations && !self.safe() && !self.playing(),
            safe: self.safe(),
            room: self.room(),
            can_tie: self.scene().is_some() || self.tie.is_some(),
            tie: dots.as_deref(),
            react: self.react,
            update: self.about.waiting.is_some(),
        })
    }

    fn shelved(&self) -> Vec<Item> {
        let l = &self.lib;
        shelf::items(&shelf::Shelf { looks: &l.looks, list: &l.list, filter: &l.filter, loved: &l.loved, on: self.chosen(), scroll: l.scroll }, self.info.as_ref().map(|i| i.button))
    }

    /// The built-in look in use.
    fn chosen(&self) -> Option<usize> {
        self.lib.looks.iter().position(|l| !self.set.mine && l.paint() == self.set.fluid())
    }

    /// Where the message bar is, if there is one.
    fn bar(&self) -> Option<R> {
        self.info.as_ref().filter(|_| !self.about.open).map(|_| if self.lib.open { shelf::INFO } else { controls::INFO })
    }

    fn arrange(&mut self) {
        if !self.set.mine || self.set.pair.is_none() {
            self.tie = None;
        }
        let ask = self.dialog.map(|d| d.words()[2]);
        self.items = if self.lib.open {
            self.shelved()
        } else if self.about.open {
            self.abouts(ask)
        } else {
            self.laid(self.naming, self.pick, ask, self.info.as_ref().map(|i| i.button))
        };
        self.hot = self.mouse.and_then(|(x, y)| hit(&self.items, x, y, self.pick.map(|p| p.0), self.bar()));
        // Whatever had the focus may be gone.
        if self.focus.is_some_and(|f| !self.items.iter().any(|i| i.id == f)) {
            self.focus = None;
        }
        uia::update(&self.items, self.focus, self.scale, self.typing().then(|| self.edit.text()), &self.hex(), &self.lib.filter.query, self.gentle_note());
        self.redraw = true;
    }

    fn item(&self, id: Id) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    fn playing(&self) -> bool {
        self.intro.is_some() || self.engine.playing()
    }

    fn typing(&self) -> bool {
        matches!(self.focus, Some(Id::Name | Id::Hex | Id::Find))
    }

    fn hex(&self) -> String {
        self.pick.map_or(String::new(), |(i, _)| controls::hex(self.set.paint().colors[i]))
    }

    // ---- Input

    fn input(&mut self, i: In) {
        match i {
            In::Move(x, y) => {
                let (x, y) = (x / self.scale, y / self.scale);
                // The preview looks back at the mouse as the desktop does.
                if let Some((u, v)) = self.mouse.filter(|m| self.down.is_none() && self.demo.is_none() && controls::VIEW.has(m.0, m.1) && controls::VIEW.has(x, y)) {
                    self.engine.on(Event::Mouse([x - u, y - v].map(|d| (d / controls::VIEW.h) as f64)), self.now);
                }
                self.mouse = Some((x, y));
                if let Some(d) = self.down {
                    self.drag(d);
                } else {
                    let was = self.hot;
                    self.hot = self.mouse.and_then(|(x, y)| hit(&self.items, x, y, self.pick.map(|p| p.0), self.bar()));
                    self.redraw |= was != self.hot;
                    return;
                }
            }
            In::Leave => self.mouse = None,
            In::Down(x, y) => {
                self.mouse = Some((x / self.scale, y / self.scale));
                self.keys = false;
                self.arrange();
                let on = self.hot.filter(|id| self.item(*id).is_some_and(|i| i.enabled));
                let (mx, my) = self.mouse.unwrap_or_default();
                if let Some((p, _)) = self.pick {
                    if !flyout(p).has(mx, my) && on != Some(Id::Color(p)) {
                        self.close_pick();
                    }
                }
                self.focus_on(on);
                self.arrange(); // the flyout or a text box may have closed
                self.down = on.filter(|d| self.item(*d).is_some());
                if let Some(d) = self.down {
                    if self.typing() {
                        self.edit.go(self.caret_at(d), false);
                    }
                    self.drag(d);
                    match d {
                        Id::Ground(n) => self.point(n, (mx, my)),
                        Id::Spot(_) => self.press(d),
                        _ => {}
                    }
                }
            }
            In::Up => {
                let moved = self.grab.take().is_some_and(|g| g.moved);
                if let Some(d) = self.down.take() {
                    match self.item(d).map(|i| i.kind) {
                        Some(Kind::Slot) if moved => {}
                        Some(Kind::Ground | Kind::Spot(_)) => self.let_go(),
                        Some(Kind::Slider(..)) if matches!(d, Id::Pos(_)) => {}
                        Some(Kind::Slider(..)) if d == Id::Depth => self.show_reaction(d),
                        Some(Kind::Slider(..)) => self.show_motion(),
                        Some(Kind::Hue(_) | Kind::Shade(..) | Kind::Edit | Kind::Scroll(_)) | None => {}
                        _ if self.hot == Some(d) => self.press(d),
                        _ => {}
                    }
                }
            }
            In::Wheel(d) if self.lib.open => self.lib.to = (self.lib.to - d * shelf::DOWN).clamp(0.0, shelf::max_scroll(self.lib.list.len())),
            In::Wheel(_) if self.about.open => {}
            In::Wheel(d) => {
                if self.mouse.is_some_and(|(x, y)| controls::STRIP.has(x, y)) {
                    self.scroll = (self.scroll - d * 144.0).clamp(0.0, controls::max_scroll(self.presets.len()));
                }
            }
            In::Key { vk, shift, ctrl } => self.key(VIRTUAL_KEY(vk), shift, ctrl),
            In::Char(c) => self.char(c),
            In::Press(id) => {
                if self.item(id).is_some_and(|i| i.enabled) {
                    self.press(id);
                }
            }
            In::Value(id, v) => {
                self.slide(id, v as f32);
                if !matches!(id, Id::Pos(_) | Id::Scroll) {
                    self.show_motion();
                }
            }
            In::Drop(files, x, y) => {
                self.mouse = Some((x / self.scale, y / self.scale));
                self.dropped(files);
            }
            In::Text(id, s) => {
                if self.item(id).is_some() {
                    self.focus_on(Some(id));
                    self.edit.go(0, false);
                    self.edit.go(usize::MAX, true);
                    self.edit.insert(&s);
                    self.finish_edit();
                }
            }
            In::Focus(id) => {
                self.keys = true;
                self.focus_on(Some(id));
            }
            In::Theme => {
                self.theme = Theme::read();
                self.preferences();
                self.dress();
            }
            In::Dpi => self.resize(),
            In::Locked(on) => self.locked = on,
            In::Display(on) => self.display = on,
            In::Front => {
                self.covered.1 = 0.0;
                // Segue itself may have changed something meanwhile, or the user in Task Manager.
                if self.save_at.is_none() && !self.lock_changed && !self.pics_changed {
                    self.set = settings::get();
                }
                let screens = album::sizes();
                if screens != self.screens {
                    (self.screens, self.asked) = (screens, None); // cut for these as well
                }
                self.look_up();
                self.startup = startup::is_on();
                self.engine.on(Event::Time(Self::daytime(&self.set)), self.now);
                self.engine.on(Event::Motion(self.set.motion()), self.now);
            }
            In::Update(turn, step) => {
                if turn == self.about.turn && step != self.about.step {
                    if let Step::Found(v) = step {
                        self.about.waiting = Some(v);
                    }
                    if !matches!(step, Step::Loading(1..)) {
                        uia::announce(&about::state(&step, self.about.installed));
                    }
                    self.about.step = step;
                }
            }
            In::Depth(s) => {
                self.deep = Some(s);
                if !matches!(s, depth::Step::Loading(_)) {
                    uia::announce(&self.deep_note());
                }
                if let (depth::Step::Ready, Some(p)) = (s, self.worn().pics) {
                    (self.asked, self.sharper) = (Some(p), true);
                    self.studio.ask(Job::Show(p, self.stage.big()));
                }
            }
            In::About => self.open_about(),
            In::Paint => {}
            In::Close => {
                self.focus_on(None);
                if self.pics_changed {
                    self.save_at = Some(self.now); // Segue does what is left to do
                }
                self.write(true);
                self.quit = true;
            }
        }
        // The page follows what is typed.
        if self.focus == Some(Id::Find) && self.edit.text() != self.lib.filter.query {
            self.lib.filter.query = self.edit.text();
            self.sifted();
        }
        self.follow();
        self.arrange();
    }

    // ---- The Library page

    fn sifted(&mut self) {
        (self.lib.to, self.lib.scroll) = (0.0, 0.0);
        self.lib.sift();
        uia::announce(&self.count());
    }

    fn count(&self) -> String {
        match self.lib.list.len() {
            0 => "No looks".into(),
            1 => "1 look".into(),
            n => format!("{n} looks"),
        }
    }

    /// Another page takes the window, so nobody sees the big preview.
    fn leave_settings(&mut self) {
        self.close_pick();
        self.focus_on(None);
        self.dialog = None;
        self.end_demo();
        (self.intro, self.framing) = (None, None);
        self.engine.on(Event::Abort, self.now);
    }

    fn open_library(&mut self) {
        self.leave_settings();
        self.lib.open = true;
        if let Some(i) = self.chosen() {
            self.lib.show(i);
            self.lib.scroll = self.lib.to;
        }
        self.arrange();
        if self.keys {
            let first = self.items.iter().map(|i| i.id).find(|i| matches!(i, Id::Shelf(_)) && shelf::stops(&self.items, *i, None));
            self.focus_on(first.or(Some(Id::Back)));
        }
        uia::announce(&format!("Library, {}", self.count()));
    }

    fn close_library(&mut self) {
        self.focus_on(None);
        (self.lib.open, self.lib.aim, self.lib.tease) = (false, None, None);
        self.old = None;
        self.arrange();
        if self.keys {
            self.focus_on(Some(Id::Library));
        }
    }

    // ---- The page about updates and uninstalling

    fn abouts(&self, ask: Option<&str>) -> Vec<Item> {
        about::items(&about::About { step: &self.about.step, daily: self.set.updates, purge: self.about.purge, installed: self.about.installed, ask })
    }

    fn open_about(&mut self) {
        if self.lib.open {
            self.close_library();
        }
        self.leave_settings();
        self.about.open = true;
        if let (Step::Idle | Step::Newest, Some(v)) = (&self.about.step, self.about.waiting) {
            self.about.step = Step::Found(v);
        }
        self.arrange();
        if self.keys {
            self.focus_on(Some(Id::Update));
        }
        uia::announce(&format!("About Segue {}. {}", Version::ours(), about::state(&self.about.step, self.about.installed)));
    }

    fn close_about(&mut self) {
        self.focus_on(None);
        self.about.open = false;
        self.old = None;
        self.arrange();
        if self.keys {
            self.focus_on(Some(Id::About));
        }
    }

    /// Look for a newer version, or get and install it.
    fn update(&mut self, install: bool) {
        self.about.turn += 1;
        self.about.step = if install { Step::Loading(0) } else { Step::Looking };
        uia::announce(&about::state(&self.about.step, self.about.installed));
        let (turn, h) = (self.about.turn, self.hwnd.map_or(0, |h| h.0 as usize));
        self.about.stop = Some(update::start(install, move |s| {
            push(In::Update(turn, s));
            if h != 0 {
                win::post(HWND(h as _), WM_NULL, 0);
            }
        }));
    }

    /// Use this look.
    fn take(&mut self, look: usize) {
        let Some(l) = self.lib.looks.get(look).copied() else { return };
        self.fluid();
        self.restyle(|s| (s.style, s.colors) = (l.style, Some(l.colors).filter(|c| *c != l.style.colors())));
        uia::announce(&format!("{} is on", l.name));
    }

    fn surprise(&mut self) {
        use std::hash::{BuildHasher, Hasher};
        let now = self.chosen();
        let all: Vec<usize> = self.lib.list.iter().copied().filter(|i| Some(*i) != now).collect();
        if all.is_empty() {
            return;
        }
        let dice = std::hash::RandomState::new().build_hasher().finish(); // new keys every time
        let i = all[(dice % all.len() as u64) as usize];
        self.take(i);
        self.lib.show(i);
        self.lib.aim = Some((i, self.now - AIM_MS));
    }

    fn love(&mut self, look: usize) {
        let Some(name) = self.lib.looks.get(look).map(|l| l.name) else { return };
        let on = !self.lib.loved.iter().any(|n| n == name);
        if on {
            self.lib.loved.push(name.into());
        } else {
            self.lib.loved.retain(|n| n != name);
        }
        library::save_favourites(&self.lib.loved);
        uia::toggled(Id::Heart(look), on);
        if self.lib.filter.loved {
            let place = self.lib.place(look).unwrap_or(0);
            self.lib.sift();
            if self.focus == Some(Id::Heart(look)) && self.lib.place(look).is_none() {
                // The next one takes its place.
                let next = self.lib.list.get(place).or(self.lib.list.last()).copied();
                self.arrange();
                self.focus_on(Some(next.map_or(Id::Loved, Id::Shelf)));
            }
        }
    }

    /// The look that should be playing.
    fn aimed(&self) -> Option<usize> {
        if !self.lib.open || !self.animations || self.safe() || self.scroll_held() {
            return None;
        }
        let of = |id| match id {
            Some(Id::Shelf(i) | Id::Heart(i)) => Some(i),
            _ => None,
        };
        // Surprise me: the mouse or the focus is still on the button.
        let surprise = self.lib.aim.map(|a| a.0).filter(|i| (self.hot == Some(Id::Surprise) || self.focus == Some(Id::Surprise)) && Some(*i) == self.chosen());
        of(self.focus.filter(|_| self.keys)).or(of(self.hot)).or(surprise)
    }

    fn scroll_held(&self) -> bool {
        self.down == Some(Id::Scroll)
    }

    fn tick_library(&mut self, now: f64, dt: f32) {
        let far = self.lib.to - self.lib.scroll;
        if far != 0.0 {
            let k = if self.animations { 1.0 - (-dt / 60.0).exp() } else { 1.0 };
            self.lib.scroll = if far.abs() < 0.5 { self.lib.to } else { self.lib.scroll + far * k };
            self.arrange();
        }
        let aim = self.aimed();
        if self.lib.aim.map(|a| a.0) != aim {
            self.lib.aim = aim.map(|i| (i, now));
        }
        if let Some(t) = &mut self.lib.tease {
            let on = aim == Some(t.look);
            t.alpha = (t.alpha + (if on { dt } else { -dt }) / FADE_MS).clamp(0.0, 1.0);
            if t.intro.is_some_and(|s| now - s >= TEASE_MS + BLUR_MS) {
                t.intro = None;
                t.engine.on(Event::Unlock, now);
            }
            t.engine.tick(now);
            if !on && t.alpha == 0.0 {
                self.lib.tease = None;
            }
        }
        if let (None, Some((i, since))) = (&self.lib.tease, self.lib.aim) {
            if now - since >= AIM_MS {
                self.lib.tease = Some(Tease::new(i, &self.set, now));
            }
        }
    }

    // ---- The user's own pictures

    /// The two chosen, whether or not they are showing.
    fn two(&self) -> Option<[Pic; 2]> {
        self.set.pair.map(|p| [p.a, p.b])
    }

    fn room(&self) -> [bool; 2] {
        let sticks_out = |p: Pic| {
            let Some((w, h)) = self.sizes.get(&p.id) else { return false };
            self.screens.iter().any(|s| (*w as f32 / *h as f32 / (s.0 as f32 / s.1 as f32)).ln().abs() > 0.01)
        };
        self.two().map_or([false; 2], |t| t.map(sticks_out))
    }

    /// Other pictures, or the same ones differently.
    fn choose(&mut self, p: Pics) {
        if self.set.pair != Some(p) || !self.set.mine {
            (self.set.pair, self.set.mine, self.pics_changed) = (Some(p), true, true);
            self.save_soon();
        }
    }

    /// One file, the layers of a picture, or a picture for each slot.
    fn import(&mut self, slot: usize, files: Vec<PathBuf>) {
        self.studio.ask(Job::Import(vec![(slot, files)]));
        self.set.mine = true;
        self.pics_changed = true;
        self.close_pick();
    }

    fn dropped(&mut self, files: Vec<PathBuf>) {
        let (x, y) = self.mouse.unwrap_or_default();
        // On a slot it goes there, on the rest of the settings to the nearer one, and elsewhere onto the desktop.
        let slot = if self.set.mine && x > controls::slot(0).x { (x > (controls::slot(0).right() + controls::slot(1).x) / 2.0) as usize } else { 1 };
        let slot = if controls::VIEW.has(x, y) { 1 } else { slot };
        if !files.is_empty() {
            self.import(slot, files);
        }
    }

    fn reframe(&mut self, slot: usize, pos: f32) {
        let Some(mut p) = self.set.pair else { return };
        [&mut p.a, &mut p.b][slot].pos = pos.round().clamp(0.0, 100.0) as u32;
        self.framing = Some((slot, self.now + FRAMED_MS));
        self.intro = None;
        self.choose(p);
        self.ask_at = Some(self.now + FRAME_MS);
    }

    /// The pictures taken apart, if that was done for what is chosen now.
    fn scene(&self) -> Option<&Scene> {
        let p = self.set.pair.filter(|_| self.set.mine)?;
        let s = self.shown.as_ref().filter(|s| s.pics.same_work(&p) && s.maps.plain != Turn::Rings)?;
        s.maps.scene.as_deref()
    }

    /// The things in both pictures.
    fn dots(&self) -> Vec<Dot> {
        let Some(s) = self.scene() else { return vec![] };
        let mut v = vec![];
        for (side, things) in s.found.iter().enumerate() {
            let r = controls::ground(side);
            for (n, t) in things.iter().enumerate().filter(|(_, t)| t.r > 0.0) {
                let pair = s.ties.iter().position(|t| t[side] as usize == n);
                // The middle of a planet may be far outside.
                let to = |v: f32, lo: f32, len: f32| (lo + v * r.h).clamp(lo + 13.0, lo + len - 13.0);
                let (x, y) = (to(t.x, r.x, r.w), to(t.y, r.y, r.h));
                let place = |v: f32, w: [&'static str; 3]| w[((v * 3.0) as usize).min(2)];
                let (across, down) = (place((x - r.x) / r.w, ["left", "middle", "right"]), place((y - r.y) / r.h, ["top", "middle", "bottom"]));
                let goes = pair.map_or("not matched".into(), |p| format!("pair {}", p + 1));
                v.push(Dot { side, n, x, y, pair, name: format!("Thing {} in the {} picture, {down} {across}, {goes}", n + 1, ["lock screen", "desktop"][side]) });
            }
        }
        v
    }

    /// Where a whole picture lies behind its place on the page.
    fn behind(&self, side: usize) -> Option<R> {
        let p = self.two()?[side];
        let (w, h) = *self.sizes.get(&p.id)?;
        Some(controls::spread(&controls::ground(side), (w as f32, h as f32), p.pos))
    }

    /// The user means the thing at this spot of the window. Two spots make a pair.
    fn point(&mut self, side: usize, at: (f32, f32)) {
        let Some(t) = &mut self.tie else { return };
        match t.from.filter(|f| f.0 != side) {
            None => {
                (t.from, t.fresh) = (Some((side, at)), true);
                uia::announce("Now the same thing in the other picture");
            }
            Some((_, first)) => {
                t.from = None;
                let (a, b) = if side == 1 { (first, at) } else { (at, first) };
                self.link(a, b);
            }
        }
        self.redraw = true;
    }

    /// The mouse button went up: over the other picture that makes a pair, over nothing it was a mistake.
    fn let_go(&mut self) {
        let Some((x, y)) = self.mouse else { return };
        let Some(t) = &mut self.tie else { return };
        let Some((side, (fx, fy))) = t.from.filter(|_| std::mem::take(&mut t.fresh)) else { return };
        if controls::ground(1 - side).has(x, y) {
            // On a thing's number the middle of the thing is meant.
            let on = self.dots().into_iter().find(|d| d.side != side && (d.x - x).hypot(d.y - y) < 11.0);
            self.point(1 - side, on.map_or((x, y), |d| (d.x, d.y)));
        } else if (x - fx).hypot(y - fy) > 16.0 {
            self.tie = Some(Tie { from: None, ..self.tie.take().unwrap_or_default() });
        }
    }

    fn link(&mut self, a: (f32, f32), b: (f32, f32)) {
        let (Some(mut p), Some(ra), Some(rb)) = (self.set.pair, self.behind(0), self.behind(1)) else { return };
        let part = |(x, y): (f32, f32), r: R| [(x - r.x) / r.w, (y - r.y) / r.h].map(|v| (v * 1000.0).round().clamp(0.0, 1000.0) as u16);
        let ([ax, ay], [bx, by]) = (part(a, ra), part(b, rb));
        // A new word about the same thing replaces the old one.
        let things = self.scene().map(|s| s.found.clone()).unwrap_or_default();
        let on = |side: usize, (x, y): (f32, f32)| {
            let r = controls::ground(side);
            let (x, y) = ((x - r.x) / r.h, (y - r.y) / r.h);
            (0..things[side].len()).filter(|n| (things[side][*n].x - x).hypot(things[side][*n].y - y) < things[side][*n].r).min_by(|n, k| things[side][*n].r.total_cmp(&things[side][*k].r))
        };
        let same = |side: usize, old: (f32, f32), new: (f32, f32)| (old.0 - new.0).hypot(old.1 - new.1) < 12.0 || on(side, old).is_some_and(|n| on(side, new) == Some(n));
        let mut marks: Vec<pair::Mark> = p.marks.iter().flatten().copied().filter(|m| {
            let (u, v) = Self::ends(m, ra, rb);
            !same(0, u, a) && !same(1, v, b)
        }).collect();
        marks.push([ax, ay, bx, by]);
        let spare = marks.len().saturating_sub(MARKS);
        p.marks = std::array::from_fn(|i| marks.get(i + spare).copied());
        // Asked for something else, they would not see what they just did.
        p.turn = p.turn.map(|_| Turn::Travel);
        self.framing = None;
        self.choose(p);
        uia::announce("Linked");
    }

    /// Where a mark is in the window.
    fn ends(m: &pair::Mark, a: R, b: R) -> ((f32, f32), (f32, f32)) {
        let at = |x: u16, y: u16, r: R| (r.x + x as f32 / 1000.0 * r.w, r.y + y as f32 / 1000.0 * r.h);
        (at(m[0], m[1], a), at(m[2], m[3], b))
    }

    /// What is chosen, or what is being tried out instead.
    fn worn(&self) -> Paint {
        let mut paint = self.set.paint();
        if let (Some(p), Some(i)) = (&mut paint.pics, self.tried) {
            p.turn = Self::turn(i);
        }
        paint
    }

    fn turn(i: usize) -> Option<Turn> {
        i.checked_sub(1).map(|i| Turn::ALL[i.min(Turn::ALL.len() - 1)])
    }

    /// Both pictures are there and nothing else is going on in the preview.
    fn can_try(&self) -> bool {
        let there = self.set.paint().pics.is_some_and(|p| self.shown.as_ref().is_some_and(|s| s.pics.same_work(&p)));
        let free = !self.lib.open && !self.about.open && self.dialog.is_none() && self.tie.is_none() && self.framing.is_none() && self.down.is_none();
        there && free && self.animations && !self.safe()
    }

    /// Pointing at a transition plays it on the user's own pictures. It ends on the same desktop as the chosen one.
    fn try_turn(&mut self, now: f64) {
        let of = |id| if let Some(Id::Turn(i)) = id { Some(i) } else { None };
        let aim = of(self.focus.filter(|_| self.keys)).or(of(self.hot));
        if self.aim.map(|a| a.0) != aim {
            self.aim = aim.map(|i| (i, now, false));
        }
        match self.aim {
            Some((i, since, false)) if now - since >= AIM_MS && self.can_try() => {
                self.aim = Some((i, since, true));
                self.tried = Some(i);
                self.follow();
                self.play();
                self.arrange();
            }
            _ if self.tried.is_some() && !self.playing() => {
                self.tried = None;
                self.redraw = true;
            }
            _ => {}
        }
    }

    /// Get the preview to where the settings are. Pictures take a moment.
    fn follow(&mut self) {
        let paint = self.worn();
        let Some(p) = paint.pics else {
            if paint != self.seen {
                self.wear(paint);
            }
            self.asked = None;
            self.ask_at = None;
            return;
        };
        if self.shown.as_ref().is_some_and(|s| s.pics.same_work(&p)) && self.asked.is_none_or(|a| a.same_work(&p)) {
            self.asked = Some(p);
            self.ask_at = None;
            if paint != self.seen {
                self.wear(paint);
            }
        } else if !self.asked.is_some_and(|a| a.same_work(&p)) && self.down.is_none() && self.ask_at.is_none_or(|t| self.now >= t) {
            self.ask_at = None;
            self.asked = Some(p);
            self.studio.ask(Job::Show(p, self.stage.big()));
        }
    }

    /// Change what the preview draws.
    fn wear(&mut self, paint: Paint) {
        let was = std::mem::replace(&mut self.seen, paint);
        self.end_demo();
        self.engine.on(Event::Pictures(paint.pics.is_some()), self.now);
        self.engine.on(Event::Time(Self::daytime(&self.set)), self.now);
        if paint.pics.is_some() && paint.pics.map(|p| p.b) == was.pics.map(|p| p.b) {
            return; // the desktop stays the same
        }
        if self.framing.is_none() {
            self.old = Some(was);
        }
        self.engine.on(Event::Restyle, self.now);
    }

    /// Textures for what is to be drawn, and none for anything else.
    fn supply(&mut self) -> Result<()> {
        let all: Vec<Pics> = [Some(self.seen), self.old].into_iter().flatten().filter_map(|p| p.pics).collect();
        self.stage.gfx.keep(&all);
        if let (Some(p), Some(s)) = (self.seen.pics, &self.shown) {
            if !self.stage.gfx.has(&p, (s.a.w, s.a.h)) {
                self.stage.gfx.load(&p, &s.a, &s.b, &s.maps)?;
            }
            let v = self.engine.view();
            if v.overlay.is_none() && v.desktop.pose == 1.0 && v.desktop.stirred() && !self.stage.gfx.lively(&p, (s.b.w, s.b.h)) {
                self.stage.gfx.enliven(&p, &s.b, &s.maps.alive)?;
            }
        }
        Ok(())
    }

    /// The studio is through with something.
    fn done(&mut self, d: Done) {
        match d {
            Done::Imported(all) => self.imported(all),
            Done::Whole(id, size, r) => match r {
                Ok((i, own)) => {
                    self.sizes.insert(id, own);
                    let b = self.stage.canvas.image(&i);
                    if let (Some(w), Ok(b)) = (self.stage.wholes.iter_mut().find(|w| (w.0, w.1) == (id, size)), b) {
                        w.2 = Some(b);
                    }
                }
                Err(e) => log!("settings: picture {id:016x}: {e}"),
            },
            Done::Thumb(p, r) => match r.and_then(|i| self.stage.canvas.image(&i)) {
                Ok(b) => {
                    if let Some(t) = self.stage.thumbs.iter_mut().find(|t| t.0.pics == Some(p)) {
                        t.1 = Some(b);
                    }
                }
                Err(e) => log!("settings: pictures {}: {e}", p.text()),
            },
            Done::Shown(p, r) => {
                let wanted = self.asked.is_some_and(|a| a.same_work(&p));
                match r {
                    Ok(s) if wanted => {
                        let was = self.said();
                        if std::mem::take(&mut self.sharper) {
                            self.stage.gfx.keep(&[]);
                        }
                        self.shown = Some(s);
                        self.follow();
                        let now = self.said();
                        if !now.is_empty() && now != was {
                            uia::announce(&now);
                        }
                        if self.pics_changed {
                            self.save_soon();
                        }
                    }
                    Err(e) if wanted => {
                        log!("settings: pictures {}: {e}", p.text());
                        self.say("One of these pictures is gone or damaged. Choose it again.", "Close", Act::Nothing, Some(INFO_MS));
                    }
                    _ => {} // the user has moved on
                }
            }
        }
        self.arrange();
    }

    fn imported(&mut self, all: Vec<(usize, PathBuf, Result<album::Copied>)>) {
        let mut good = [None; 2];
        for (i, path, r) in all {
            match r {
                Ok(c) => {
                    good[i.min(1)] = Some(Pic { id: c.id, pos: 50 });
                    if c.layers > 1 {
                        let text = format!("Made of {} layers, in the order of their names with the first at the back.", c.layers);
                        self.say(&text, "Close", Act::Nothing, Some(INFO_MS));
                    } else if c.small {
                        self.say("This picture is small, so it will look a little soft.", "Close", Act::Nothing, Some(INFO_MS));
                    }
                }
                Err(e) => {
                    log!("settings: a picture could not be used: {e}");
                    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                    let text = match ext.as_str() {
                        _ if e.code() == ERROR_BAD_LENGTH.to_hresult() => "The layers of a picture all have to be of the same size.",
                        _ if e.code() == E_OUTOFMEMORY => "This picture is too big. Up to 200 megapixels work.",
                        "heic" | "heif" | "avif" => "Windows needs “HEIF Image Extensions” from its Store to read this file.",
                        _ => "This file could not be read as a picture. Try a JPG or PNG.",
                    };
                    self.say(text, "Close", Act::Nothing, Some(INFO_MS));
                }
            }
        }
        let was = self.set.pair;
        // The first picture goes both ways, so there is always something to see.
        let a = good[0].or(was.map(|p| p.a)).or(good[1]);
        let b = good[1].or(was.map(|p| p.b)).or(good[0]);
        if let (Some(a), Some(b), true) = (a, b, good != [None; 2]) {
            self.framing = None;
            self.choose(Pics { a, b, turn: was.and_then(|p| p.turn), marks: Default::default() });
            self.follow();
        }
    }

    /// Which transition plays, where the choice itself does not say.
    fn remark(&self) -> String {
        let Some(p) = self.worn().pics else {
            return if self.set.mine { "Choose one, or drop two here".into() } else { String::new() };
        };
        let Some(s) = self.shown.as_ref().filter(|s| s.pics.same_work(&p)) else { return "Getting them ready…".into() };
        let word = controls::turn_word(s.maps.play(p.turn));
        match p.turn {
            None => format!("Auto plays {word}"),
            Some(Turn::Travel) if s.maps.play(p.turn) != Turn::Travel => format!("Nothing in common, so {word} plays"),
            Some(t) if s.maps.play(p.turn) != t => format!("Not alike enough, so {word} plays"),
            _ => String::new(),
        }
    }

    /// Why Auto chose what it plays.
    fn reason(&self) -> Option<&'static str> {
        let p = self.worn().pics.filter(|p| p.turn.is_none())?;
        self.shown.as_ref().filter(|s| s.pics.same_work(&p)).map(|s| s.maps.why.text())
    }

    /// Both, for screen readers.
    fn said(&self) -> String {
        [Some(self.remark()), self.reason().map(Into::into)].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(". ")
    }

    fn focus_on(&mut self, id: Option<Id>) {
        if self.focus == id {
            return;
        }
        match self.focus {
            Some(Id::Hex) => self.finish_edit(),
            Some(Id::Name) => {
                self.finish_edit();
                self.naming = None;
            }
            _ => {}
        }
        self.focus = id;
        match id {
            Some(Id::Hex) => self.edit = Edit::new(&self.hex(), 7),
            Some(Id::Find) => self.edit = Edit::new(&self.lib.filter.query, shelf::FIND_MAX),
            Some(Id::Shelf(i) | Id::Heart(i)) => self.lib.show(i),
            Some(Id::Preset(i) | Id::Delete(i)) => self.scroll = controls::scroll_to(i, self.scroll, self.presets.len()),
            Some(Id::Save) => self.scroll = 0.0,
            _ => {}
        }
        if let Some(id) = id {
            uia::focused(id);
        }
    }

    /// Take over what was typed, if it makes sense.
    fn finish_edit(&mut self) {
        let t = self.edit.text();
        match (self.focus, self.naming) {
            (Some(Id::Name), Some(i)) => {
                if let Some(p) = self.presets.get_mut(i).filter(|p| !t.trim().is_empty() && p.name != t.trim()) {
                    p.name = t.trim().into();
                    settings::save_presets(&self.presets);
                }
            }
            (Some(Id::Hex), _) => {
                if let Some(c) = controls::unhex(&t).filter(|c| controls::hex(*c) != self.hex()) {
                    self.pick_color(controls::to_hsv(c));
                }
                self.edit = Edit::new(&self.hex(), 7);
            }
            _ => {}
        }
    }

    fn close_pick(&mut self) {
        if let Some((i, _)) = self.pick {
            if matches!(self.focus, Some(Id::Shade | Id::Hue | Id::Hex | Id::Done)) {
                self.focus_on(Some(Id::Color(i)));
            }
            self.pick = None;
        }
    }

    fn caret_at(&self, id: Id) -> usize {
        match (self.item(id), self.mouse) {
            (Some(i), Some((x, _))) => self.stage.canvas.char_at(&self.edit.text(), edit_font(id), x - i.r.x - 8.0),
            _ => 0,
        }
    }

    /// The mouse is held down on `id`.
    fn drag(&mut self, id: Id) {
        let (Some(i), Some((x, y))) = (self.item(id), self.mouse) else { return };
        let part = |a: f32, len: f32| (a / len).clamp(0.0, 1.0);
        match i.kind {
            Kind::Slot => {
                let Id::Slot(n) = id else { return };
                let Some(p) = self.two().map(|t| t[n]) else { return };
                let (r, room, own) = (i.r, self.room()[n], self.sizes.get(&p.id).copied());
                let g = self.grab.get_or_insert(Grab { x, y, pos: p.pos, moved: false });
                g.moved |= (x - g.x).abs().max((y - g.y).abs()) > GRAB;
                if let (true, true, Some((w, h))) = (g.moved, room, own) {
                    let all = controls::spread(&r, (w as f32, h as f32), 0);
                    let (dx, dy) = (all.w - r.w, all.h - r.h);
                    let by = if dx > dy { (g.x - x) / dx } else { (g.y - y) / dy.max(1.0) };
                    let to = g.pos as f32 + by * 100.0;
                    self.reframe(n, to);
                }
            }
            Kind::Slider(_, lo, hi) => {
                let t = rail(&i.r);
                self.slide(id, lo as f32 + part(x - t.x, t.w) * (hi - lo) as f32);
            }
            Kind::Hue(_) => {
                let t = rail(&i.r);
                self.slide(id, part(x - t.x, t.w) * 360.0);
            }
            Kind::Shade(..) => {
                let (s, v) = (part(x - i.r.x, i.r.w), 1.0 - part(y - i.r.y, i.r.h));
                if let Some((_, [h, ..])) = self.pick {
                    self.pick_color([h, s, v]);
                }
            }
            Kind::Scroll(_) => {
                self.lib.to = shelf::dragged(y, self.lib.list.len());
                self.lib.scroll = self.lib.to;
            }
            Kind::Edit => {
                let to = self.caret_at(id);
                self.edit.go(to, true);
            }
            _ => {}
        }
    }

    fn slide(&mut self, id: Id, v: f32) {
        let ten = |r: std::ops::RangeInclusive<u32>| ((v / 10.0).round() as u32 * 10).clamp(*r.start(), *r.end());
        match id {
            Id::Speed => self.set.speed = ten(settings::SPEED),
            Id::Power => self.set.power = ten(settings::POWER),
            Id::Depth => {
                self.set.depth = ten(settings::DEPTH);
                self.engine.on(Event::Depth(self.set.depth as f64 / 100.0), self.now);
                if self.deep == Some(depth::Step::Failed) {
                    self.deep = None;
                }
            }
            Id::Pos(n) => return self.reframe(n, v),
            Id::Scroll => {
                self.lib.to = v.clamp(0.0, 100.0) / 100.0 * shelf::max_scroll(self.lib.list.len());
                return;
            }
            Id::Hue => {
                if let Some((_, [_, s, b])) = self.pick {
                    self.pick_color([v.clamp(0.0, 360.0), s, b]);
                }
            }
            _ => return,
        }
        if id != Id::Hue {
            self.save_soon();
        }
    }

    fn pick_color(&mut self, hsv: [f32; 3]) {
        let Some((i, now)) = &mut self.pick else { return };
        *now = hsv;
        let mut c = self.set.paint().colors;
        c[*i] = controls::to_rgb(hsv);
        self.set.colors = Some(c);
        self.seen = self.set.paint(); // right away
        if self.focus == Some(Id::Hex) {
            self.edit = Edit::new(&self.hex(), 7);
        }
        self.save_soon();
    }

    fn key(&mut self, k: VIRTUAL_KEY, shift: bool, ctrl: bool) {
        self.spent = false;
        if k == VK_ESCAPE {
            if self.dialog.is_some() {
                self.press(Id::No);
            } else if self.tie.is_some() && !self.lib.open && !self.about.open && self.pick.is_none() && self.naming.is_none() {
                if self.tie.as_mut().is_none_or(|t| t.from.take().is_none()) {
                    self.tie = None;
                    self.arrange();
                    self.focus_on(Some(Id::Tie));
                }
            } else if let Some((i, _)) = self.pick {
                self.edit = Edit::new(&self.hex(), 7);
                self.close_pick();
                self.focus_on(Some(Id::Color(i)));
            } else if let Some(i) = self.naming {
                self.edit = Edit::default();
                self.focus_on(Some(Id::Preset(i)));
            } else if self.about.open || self.react && !self.lib.open {
                self.press(Id::Back);
            } else if self.lib.open {
                if self.focus == Some(Id::Find) && self.edit.len() > 0 {
                    self.edit = Edit::new("", shelf::FIND_MAX);
                } else {
                    self.press(Id::Back);
                }
            }
            return;
        }
        if k == VK_F && ctrl && self.lib.open {
            return self.focus_on(Some(Id::Find));
        }
        if k == VK_TAB {
            self.keys = true;
            let v: Vec<Id> = self.items.iter().filter(|i| i.enabled && shelf::stops(&self.items, i.id, self.focus)).map(|i| i.id).collect();
            let at = self.focus.and_then(|f| v.iter().position(|i| *i == f));
            let n = v.len();
            let to = match (at, shift) {
                (None, false) => 0,
                (None, true) => n - 1,
                (Some(i), false) => (i + 1) % n,
                (Some(i), true) => (i + n - 1) % n,
            };
            self.focus_on(Some(v[to]));
            return;
        }
        let Some(f) = self.focus else { return };
        let Some(kind) = self.item(f).map(|i| i.kind) else { return };
        let side = match k {
            VK_LEFT | VK_DOWN => -1.0,
            VK_RIGHT | VK_UP => 1.0,
            _ => 0.0,
        };
        match kind {
            Kind::Edit => return self.edit_key(k, shift, ctrl),
            Kind::Slider(v, lo, hi) => {
                let (pos, step) = (matches!(f, Id::Pos(_)), if matches!(f, Id::Pos(_)) { 5.0 } else { 10.0 });
                let to = match k {
                    VK_HOME => lo as f32,
                    VK_END => hi as f32,
                    _ if side != 0.0 => v as f32 + side * step,
                    _ => return,
                };
                self.slide(f, to.max(0.0));
                if f == Id::Depth {
                    self.show_reaction(f);
                } else if !pos {
                    self.show_motion();
                }
            }
            Kind::Ground if side != 0.0 => {
                if let (Id::Ground(n), Some(t)) = (f, &mut self.tie) {
                    let (x, y) = t.at[n].unwrap_or((0.5, 0.5));
                    let up = matches!(k, VK_UP | VK_DOWN);
                    let (x, y) = (if up { x } else { x + side * 0.02 }.clamp(0.0, 0.999), if up { y - side * 0.03 } else { y }.clamp(0.0, 0.999));
                    t.at[n] = Some((x, y));
                    uia::announce(&format!("{:.0} across, {:.0} down", x * 100.0, y * 100.0));
                }
            }
            Kind::Hue(h) if side != 0.0 => self.slide(f, h + side * 4.0),
            Kind::Shade(s, v) if side != 0.0 => {
                let up = matches!(k, VK_UP | VK_DOWN);
                let (ds, dv) = if up { (0.0, side) } else { (side, 0.0) };
                if let Some((_, [h, ..])) = self.pick {
                    self.pick_color([h, (s + ds * 0.02).clamp(0.0, 1.0), (v + dv * 0.02).clamp(0.0, 1.0)]);
                }
            }
            _ => {}
        }
        self.keys = true;
        if self.lib.open {
            let (row, grid) = (shelf::COLS as isize, matches!(f, Id::Shelf(_)));
            let by = match k {
                VK_LEFT => -1,
                VK_RIGHT => 1,
                VK_UP if grid => -row,
                VK_DOWN if grid => row,
                VK_PRIOR if grid => -3 * row,
                VK_NEXT if grid => 3 * row,
                VK_HOME => isize::MIN,
                VK_END => isize::MAX,
                _ => 0,
            };
            if let Some(to) = shelf::beside(&self.items, f, by).filter(|_| by != 0) {
                return self.focus_on(Some(to));
            }
        }
        match (k, f) {
            (VK_SPACE | VK_RETURN, _) if !matches!(kind, Kind::Slider(..) | Kind::Hue(_) | Kind::Shade(..)) => {
                self.spent = true;
                if self.item(f).is_some_and(|i| i.enabled) {
                    self.press(f);
                }
            }
            (VK_DELETE, Id::Preset(i)) => self.press(Id::Delete(i)),
            (VK_LEFT | VK_RIGHT, Id::Look | Id::Library | Id::Mine | Id::Preset(_) | Id::Color(_) | Id::Gentle(_) | Id::Turn(_) | Id::Slot(_)) => {
                let go = |i: usize| if side > 0.0 { Some(i + 1) } else { i.checked_sub(1) };
                let to = match f {
                    Id::Look => go(0).map(|_| Id::Library),
                    Id::Library => go(1).map(|i| if i == 0 { Id::Look } else { Id::Mine }),
                    Id::Mine => (side < 0.0).then_some(Id::Library),
                    Id::Preset(i) => go(i).map(Id::Preset),
                    Id::Color(i) => go(i).map(Id::Color),
                    Id::Gentle(i) => go(i).map(Id::Gentle),
                    Id::Turn(i) => go(i).map(Id::Turn),
                    Id::Slot(i) => go(i).map(Id::Slot),
                    _ => None,
                };
                if let Some(t) = to.filter(|t| self.item(*t).is_some()) {
                    self.focus_on(Some(t));
                }
            }
            _ => {}
        }
    }

    fn edit_key(&mut self, k: VIRTUAL_KEY, shift: bool, ctrl: bool) {
        match k {
            VK_LEFT | VK_RIGHT => self.edit.step(k == VK_RIGHT, shift),
            VK_HOME => self.edit.go(0, shift),
            VK_END => self.edit.go(usize::MAX, shift),
            VK_BACK => self.edit.delete(true),
            VK_DELETE => self.edit.delete(false),
            VK_RETURN => match self.naming {
                Some(i) if self.focus == Some(Id::Name) => self.focus_on(Some(Id::Preset(i))),
                _ => self.finish_edit(),
            },
            VK_A if ctrl => {
                self.edit.go(0, false);
                self.edit.go(usize::MAX, true);
            }
            VK_C | VK_X if ctrl && !self.edit.range().is_empty() => {
                if let Err(e) = copy(&self.edit.selected()) {
                    log!("settings: cannot copy: {e}");
                } else if k == VK_X {
                    self.edit.insert("");
                }
            }
            VK_V if ctrl => {
                if let Some(s) = paste() {
                    self.edit.insert(&s);
                }
            }
            _ => {}
        }
    }

    fn char(&mut self, c: u16) {
        // Once only: input methods and the emoji panel type without a key of their own.
        let spent = std::mem::take(&mut self.spent) && c == 32;
        if spent || !self.typing() || c < 32 || c == 127 {
            return;
        }
        // Characters beyond the first 65536 come in two halves.
        let units = match (self.half.take(), c) {
            (_, 0xD800..=0xDBFF) => {
                self.half = Some(c);
                return;
            }
            (Some(a), 0xDC00..=0xDFFF) => vec![a, c],
            _ => vec![c],
        };
        if let Ok(s) = String::from_utf16(&units) {
            self.edit.insert(&s);
        }
    }

    /// Do what `id` is for.
    fn press(&mut self, id: Id) {
        if !matches!(id, Id::Turn(_)) && self.tried.take().is_some() {
            self.follow();
        }
        match id {
            Id::Play => {
                self.focus_on(None);
                self.play();
            }
            Id::Full => {
                self.save();
                if !tell(Cmd::Preview) {
                    // Not running, so there is nobody to play it yet.
                    start_segue();
                    self.say("Segue was not running and is starting now. Try again in a moment.", "Close", Act::Nothing, Some(INFO_MS));
                }
            }
            Id::Save => {
                let s = &self.set;
                let pair = s.pair.filter(|_| s.mine);
                let word = if pair.is_some() { "pictures" } else { s.style.name() };
                let name = (1..).map(|n| format!("{}{} {n}", word[..1].to_uppercase(), &word[1..])).find(|n| !self.presets.iter().any(|p| p.name == *n)).unwrap_or_default();
                self.presets.insert(0, Preset { name: name.clone(), style: s.style, colors: s.colors.filter(|_| pair.is_none()), pair, speed: s.speed, power: s.power });
                settings::save_presets(&self.presets);
                self.focus_on(None);
                self.scroll = 0.0;
                self.naming = Some(0);
                self.arrange();
                self.focus_on(Some(Id::Name));
                self.edit = Edit::new(&name, controls::NAME_MAX);
            }
            Id::Preset(i) => {
                if let Some(p) = self.presets.get(i).cloned() {
                    self.framing = None;
                    match p.pair {
                        Some(pics) => {
                            self.choose(pics);
                            self.restyle(|s| (s.speed, s.power) = (p.speed, p.power));
                        }
                        None => {
                            self.fluid();
                            self.restyle(|s| (s.style, s.colors, s.speed, s.power) = (p.style, p.colors, p.speed, p.power));
                        }
                    }
                    self.engine.on(Event::Motion(self.set.motion()), self.now);
                }
            }
            Id::Delete(i) if i < self.presets.len() => {
                self.focus_on(None);
                self.naming = None;
                let p = self.presets.remove(i);
                settings::save_presets(&self.presets);
                self.scroll = self.scroll.min(controls::max_scroll(self.presets.len()));
                self.say(&format!("Deleted {}", p.name), "Undo", Act::Undo(i, p), Some(INFO_MS));
                self.arrange();
                if self.keys {
                    self.focus_on(Some(Id::Info));
                }
            }
            Id::Mine => {
                self.close_pick();
                self.pics_changed |= !self.set.mine;
                self.restyle(|s| s.mine = true);
            }
            Id::Look => {
                if self.set.mine {
                    self.fluid();
                    self.restyle(|_| {});
                }
            }
            Id::Library => self.open_library(),
            Id::Back if self.about.open => self.close_about(),
            Id::Back if self.lib.open => self.close_library(),
            Id::Back | Id::React => {
                self.close_pick();
                self.focus_on(None);
                (self.react, self.tie) = (id == Id::React, None);
                self.arrange();
                if self.keys {
                    self.focus_on(Some(if self.react { Id::Charger } else { Id::React }));
                }
                if self.react {
                    uia::announce("Reactions");
                }
            }
            Id::Try(i) => {
                let id = controls::REACTIONS[i.min(controls::REACTIONS.len() - 1)].0;
                self.show_reaction(id);
            }
            Id::Only(i) => {
                self.lib.filter.scenes = i == shelf::SCENES;
                self.lib.filter.style = i.checked_sub(1).and_then(|i| Style::ALL.get(i).copied());
                self.sifted();
            }
            Id::Tone(i) => {
                self.lib.filter.light = [None, Some(true), Some(false)][i.min(2)];
                self.sifted();
            }
            Id::Tint(i) => {
                let f = &mut self.lib.filter;
                f.tint = (f.tint != Some(i)).then_some(i);
                self.sifted();
            }
            Id::Loved => {
                self.lib.filter.loved = !self.lib.filter.loved;
                self.sifted();
            }
            Id::Clear => {
                self.lib.filter = Filter::default();
                self.sifted();
                if self.keys {
                    self.focus_on(Some(Id::Find));
                }
            }
            Id::Shelf(i) => self.take(i),
            Id::Heart(i) => self.love(i),
            Id::Surprise => self.surprise(),
            Id::Slot(n) => match browse(self.hwnd, w!("Choose a picture, or all the PNG layers of one"), true) {
                Ok(f) if f.is_empty() => {}
                Ok(f) => self.import(n, f),
                Err(e) => log!("settings: choosing a picture: {e}"),
            },
            Id::Swap => {
                if let Some(p) = self.set.pair {
                    self.framing = None;
                    self.choose(Pics { a: p.b, b: p.a, marks: p.marks.map(|m| m.map(|[x, y, u, v]| [u, v, x, y])), ..p });
                    uia::announce("Swapped");
                }
            }
            Id::Turn(i) => {
                if let Some(p) = self.set.pair {
                    let going = self.tried == Some(i) && self.playing();
                    (self.tried, self.aim) = (None, Some((i, self.now, true)));
                    self.choose(Pics { turn: Self::turn(i), ..p });
                    self.follow();
                    uia::announce(&self.said());
                    self.arrange();
                    // At rest they all look the same.
                    let ready = self.seen.pics == self.set.pair && self.item(Id::Play).is_some_and(|i| i.enabled);
                    if ready && !going {
                        self.play();
                    }
                }
            }
            Id::Tie => {
                if self.tie.take().is_none() {
                    (self.framing, self.demo, self.tie) = (None, None, Some(Tie::default()));
                    uia::announce(TIE_HELP);
                }
            }
            Id::Ground(n) => {
                let ((x, y), r) = (self.tie.as_ref().and_then(|t| t.at[n]).unwrap_or((0.5, 0.5)), controls::ground(n));
                self.point(n, (r.x + x * r.w, r.y + y * r.h));
            }
            Id::Spot(_) => {
                if let Some(d) = self.dots().into_iter().find(|d| d.id() == id) {
                    self.point(d.side, (d.x, d.y));
                }
            }
            Id::Untie => {
                if let Some(p) = self.set.pair {
                    self.choose(Pics { marks: Default::default(), ..p });
                }
            }
            Id::Tied => {
                self.tie = None;
                self.focus_on(None);
                if self.item(Id::Play).is_some_and(|i| i.enabled) {
                    self.play();
                }
            }
            Id::Color(i) => {
                let open = self.pick.is_some_and(|p| p.0 == i);
                self.close_pick();
                if !open {
                    self.pick = Some((i, controls::to_hsv(self.set.paint().colors[i])));
                }
            }
            Id::Done => self.close_pick(),
            Id::Photo => match browse(self.hwnd, w!("Take colours from a photo"), false).and_then(|f| f.first().map(|f| palette::from_photo(f)).transpose()) {
                Ok(None) => {}
                Ok(Some(c)) => self.restyle(|s| s.colors = Some(c)),
                Err(e) => {
                    log!("settings: photo: {e}");
                    self.say("This file could not be read as a picture. Try a JPG or PNG.", "Close", Act::Nothing, Some(INFO_MS));
                }
            },
            Id::Own => self.restyle(|s| s.colors = None),
            Id::Charger | Id::Battery | Id::Music | Id::Tones | Id::Time | Id::Song | Id::Device | Id::Return | Id::Lock | Id::Games | Id::OverApps | Id::ToDesktop | Id::Daily => {
                let s = &mut self.set;
                let v = match id {
                    Id::Charger => &mut s.charger,
                    Id::Battery => &mut s.battery,
                    Id::Music => &mut s.music,
                    Id::Tones => &mut s.tones,
                    Id::Time if s.mine => &mut s.time_own,
                    Id::Time => &mut s.time,
                    Id::Song => &mut s.song,
                    Id::Device => &mut s.device,
                    Id::Return => &mut s.back,
                    Id::Lock => &mut s.lock,
                    Id::OverApps => &mut s.over_apps,
                    Id::ToDesktop => &mut s.to_desktop,
                    Id::Daily => &mut s.daily,
                    _ => &mut s.games,
                };
                *v = !*v;
                let on = *v;
                self.lock_changed |= id == Id::Lock;
                uia::toggled(id, on);
                self.save_soon();
                if id == Id::Time {
                    self.engine.on(Event::Time(Self::daytime(&self.set)), self.now);
                }
                if on {
                    self.show_reaction(id);
                } else {
                    self.end_demo();
                }
            }
            Id::Gentle(i) => {
                self.set.gentle = Gentle::ALL[i.min(2)];
                self.save_soon();
                uia::announce(self.gentle_note());
            }
            Id::Startup => {
                let r = startup::set(!self.startup);
                self.startup = startup::is_on();
                uia::toggled(id, self.startup);
                if let Err(e) = r {
                    log!("settings: start with Windows: {e}");
                    self.say("Windows did not accept this change.", "Close", Act::Nothing, Some(INFO_MS));
                }
            }
            Id::Restore => {
                self.close_pick();
                self.ask(Ask::Restore);
            }
            Id::No => {
                let from = self.dialog.take().map(Ask::from);
                self.arrange();
                self.focus_on(from);
            }
            Id::Yes if matches!(self.dialog, Some(Ask::Uninstall { .. })) => {
                self.dialog = None;
                self.save();
                self.about.step = match setup::uninstall(self.about.purge) {
                    Ok(()) => Step::Removing,
                    Err(e) => {
                        log!("settings: cannot uninstall: {e}");
                        Step::Failed(NOT_REMOVED)
                    }
                };
                uia::announce(&about::state(&self.about.step, self.about.installed));
            }
            Id::About => self.open_about(),
            Id::Update if about::by_hand(&self.about.step, self.about.installed) => update::browse("/releases/latest"),
            Id::Update => match self.about.step {
                Step::Found(_) => self.update(true),
                Step::Loading(_) => {
                    if let Some(s) = self.about.stop.take() {
                        s.store(true, Relaxed);
                    }
                    self.about.turn += 1; // whatever it still says no longer counts
                    self.about.step = self.about.waiting.map_or(Step::Idle, Step::Found);
                }
                _ => self.update(false),
            },
            Id::Updates => {
                self.set.updates = !self.set.updates;
                uia::toggled(id, self.set.updates);
                self.save_soon();
                if self.set.updates && matches!(self.about.step, Step::Idle | Step::Failed(_)) {
                    self.update(false);
                }
            }
            Id::Page(i) => match PAGES.get(i) {
                Some(p) => update::browse(p),
                None => win::open(&log::dir().to_string_lossy()),
            },
            Id::Purge => {
                self.about.purge = !self.about.purge;
                uia::toggled(id, self.about.purge);
            }
            Id::Uninstall => self.ask(Ask::Uninstall { purge: self.about.purge }),
            Id::Yes => {
                self.dialog = None;
                self.save();
                // Read again: Segue may have written a new lock picture since.
                let kept = lockscreen::can_restore(&settings::get());
                self.set.off = true;
                settings::change(|s| s.off = true);
                if !tell(Cmd::Settings) {
                    start_segue(); // it puts everything back and then waits in the tray
                }
                if kept {
                    self.say("Your own wallpapers are back. Segue is off.", "Turn Segue on", Act::TurnOn, None);
                } else {
                    self.say("Your wallpaper is back. Windows gave no copy of your old lock picture, so choose one.", "Open Settings", Act::LockSettings, None);
                }
            }
            Id::Info => match self.info.take().map(|i| i.act) {
                Some(Act::Undo(i, p)) => {
                    let i = i.min(self.presets.len());
                    self.presets.insert(i, p);
                    settings::save_presets(&self.presets);
                    self.arrange();
                    self.focus_on(Some(Id::Preset(i)));
                    self.say_state();
                }
                Some(Act::TurnOn) => {
                    self.set.off = false;
                    settings::change(|s| s.off = false);
                    if !tell(Cmd::Settings) {
                        start_segue();
                    }
                    self.say_state();
                }
                Some(Act::Animate) => {
                    safety::leave();
                    self.look_up();
                    if !tell(Cmd::Settings) {
                        start_segue();
                    }
                }
                Some(Act::LockSettings) => {
                    unsafe { ShellExecuteW(None, w!("open"), w!("ms-settings:lockscreen"), None, None, SW_SHOWNORMAL) };
                    self.say_state();
                }
                _ => self.say_state(),
            },
            Id::Name | Id::Hex | Id::Find => self.focus_on(Some(id)),
            _ => {}
        }
    }

    fn ask(&mut self, a: Ask) {
        self.dialog = Some(a);
        let [title, more, _] = a.words();
        uia::announce(&format!("{title} {more}"));
        self.arrange();
        self.focus_on(Some(Id::No));
    }

    // ---- Settings

    fn restyle(&mut self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.set);
        self.follow();
        self.save_soon();
    }

    /// Away from the user's own pictures, back to a style.
    fn fluid(&mut self) {
        self.pics_changed |= self.set.mine;
        self.set.mine = false;
        self.framing = None;
    }

    fn save_soon(&mut self) {
        self.save_at = Some(self.now + SAVE_MS);
    }

    fn save(&mut self) {
        self.write(false);
    }

    /// Only what this window is for; the rest of the file belongs to Segue. Pictures that are not ready yet wait for
    /// the next time, unless it is the last.
    fn write(&mut self, last: bool) {
        if self.save_at.take().is_none() {
            return;
        }
        let (m, lock) = (self.set.clone(), std::mem::take(&mut self.lock_changed));
        let waits = m.paint().pics.is_some_and(|p| !self.shown.as_ref().is_some_and(|s| [s.pics.a, s.pics.b] == [p.a, p.b]));
        let pics = self.pics_changed && (last || !waits);
        self.pics_changed &= !pics;
        settings::change(|s| {
            (s.style, s.colors, s.speed, s.power, s.depth, s.games) = (m.style, m.colors, m.speed, m.power, m.depth, m.games);
            (s.over_apps, s.to_desktop, s.gentle, s.updates) = (m.over_apps, m.to_desktop, m.gentle, m.updates);
            if m.daily && !s.daily {
                s.pair_day = faults::today(); // the first change is tomorrow
            }
            s.daily = m.daily;
            if pics {
                (s.mine, s.pair) = (m.mine, m.pair);
            }
            (s.charger, s.battery, s.music, s.time) = (m.charger, m.battery, m.music, m.time);
            (s.tones, s.time_own, s.song, s.device, s.back) = (m.tones, m.time_own, m.song, m.device, m.back);
            if lock {
                s.lock = m.lock;
                if m.lock {
                    // Asked for again, so forget how it went last time.
                    s.lock_key.clear();
                    s.lock_manual = false;
                }
            }
        });
        tell(Cmd::Settings);
    }

    // ---- The preview

    fn play(&mut self) {
        self.end_demo();
        (self.framing, self.tie) = (None, None);
        self.engine.on(Event::LockFrame(self.lock_time()), self.now);
        self.engine.on(Event::Lock, self.now);
        self.intro = Some(self.now);
    }

    /// A push, so a change of speed or intensity can be seen. Pictures only move on their way into each other.
    fn show_motion(&mut self) {
        self.engine.on(Event::Motion(self.set.motion()), self.now);
        if self.react {
            return self.show_reaction(self.last);
        }
        if self.seen.pics.is_some() && self.item(Id::Play).is_some_and(|i| i.enabled) {
            return self.play();
        }
        self.engine.on(Event::Restyle, self.now);
    }

    /// Show a reaction once in the preview, whether or not it is switched on.
    fn show_reaction(&mut self, id: Id) {
        self.end_demo();
        if self.playing() || !self.animations || self.safe() {
            return;
        }
        let e = match id {
            Id::Charger => Event::Charger(true),
            Id::Battery => Event::LowBattery(true),
            Id::Music | Id::Tones => Event::Music { on: true, flow: !self.gentle() || self.seen.pics.is_some() && self.set.gentle == Gentle::On },
            Id::Time => Event::Time(if Self::daytime(&self.set) == Daytime::Dusk { Daytime::Night } else { Daytime::Dusk }),
            Id::Song => Event::Moment(Moment::Song),
            Id::Device => Event::Moment(Moment::Device),
            Id::Return => Event::Moment(Moment::Back),
            Id::Depth if self.set.depth > 0 => Event::Depth(self.set.depth as f64 / 100.0),
            _ => return,
        };
        self.last = id;
        self.engine.on(e, self.now);
        let ms = match id {
            Id::Charger => 3500.0,
            Id::Depth => DEEP_MS,
            Id::Song | Id::Device | Id::Return => return,
            _ => 6000.0,
        };
        self.demo = Some(Demo { id, until: self.now + ms });
    }

    fn end_demo(&mut self) {
        let e = match self.demo.take().map(|d| d.id) {
            Some(Id::Charger) => Event::Charger(false),
            Some(Id::Battery) => Event::LowBattery(false),
            Some(Id::Music | Id::Tones) => Event::Music { on: false, flow: false },
            Some(Id::Time) => Event::Time(Self::daytime(&self.set)),
            _ => return,
        };
        self.engine.on(e, self.now);
    }

    fn moving(&self) -> bool {
        if self.lib.open {
            return self.lib.moving();
        }
        let sliding = self.items.iter().any(|i| matches!(i.kind, Kind::Toggle(on) if self.knobs.get(&i.id).is_some_and(|k| *k != on as u8 as f32)));
        sliding || !self.about.open && (self.playing() || self.engine.moving() || self.demo.is_some() || self.tried.is_some() || self.can_try() && self.aim.is_some_and(|a| !a.2))
    }

    /// Advance to `now`.
    fn tick(&mut self, now: f64) {
        let dt = (now - self.now).clamp(0.0, 100.0) as f32;
        let played = self.playing();
        self.now = now;
        self.redraw |= self.moving();
        if self.intro.is_some_and(|t| now - t >= SHARP_MS + BLUR_MS) {
            self.intro = None;
            self.engine.on(Event::Unlock, now);
        }
        if let Some(d) = &self.demo {
            // Made-up music, two beats a second, with a voice and a cymbal in between.
            let hit = |at: f64, k: f64| (-(now / 500.0 + at).fract() * k).exp();
            match d.id {
                Id::Music if !self.set.tones => self.engine.on(Event::Loudness(0.35 + 0.65 * hit(0.0, 5.0)), now),
                Id::Music | Id::Tones => self.engine.on(Event::Tones([hit(0.0, 5.0), 0.3 + 0.5 * hit(0.25, 2.0), 0.9 * hit(0.5, 6.0)]), now),
                // The mouse goes once around.
                Id::Depth => {
                    let at = |t: f64| { let a = (1.0 - (d.until - t) / DEEP_MS).clamp(0.0, 1.0) * std::f64::consts::TAU; [0.16 * a.sin(), 0.10 * (1.0 - a.cos())] };
                    let (a, b) = (at(now - dt as f64), at(now));
                    self.engine.on(Event::Mouse([b[0] - a[0], b[1] - a[1]]), now);
                }
                _ => {}
            }
            if now >= d.until || played {
                self.end_demo();
            }
        }
        self.engine.tick(now);
        if self.lib.open {
            self.tick_library(now, dt);
        }
        for i in &self.items {
            if let Kind::Toggle(on) = i.kind {
                let to = on as u8 as f32;
                let k = self.knobs.entry(i.id).or_insert(to);
                let step = if self.animations { dt / 120.0 } else { 1.0 };
                *k += (to - *k).clamp(-step, step);
            }
        }
        while let Some(d) = self.studio.take() {
            self.done(d);
        }
        self.try_turn(now);
        self.follow();
        if let Some((slot, t)) = self.framing {
            let ready = self.seen == self.set.paint();
            if now >= t && ready && self.down.is_none() {
                self.framing = None;
                self.redraw = true;
                self.arrange();
                // From the lock picture there is only one way back to the desktop.
                if slot == 0 && !self.lib.open && !self.about.open && self.item(Id::Play).is_some_and(|i| i.enabled) {
                    self.play();
                }
            }
        }
        if self.save_at.is_some_and(|t| now >= t) {
            self.save();
            self.deepen();
        }
        if self.info.as_ref().and_then(|i| i.until).is_some_and(|t| now >= t) {
            self.info = None;
            self.say_state();
            self.arrange();
        }
        if played != self.playing() {
            self.arrange();
        }
    }

    // ---- Drawing

    fn draw(&mut self) -> Result<()> {
        if self.lib.open {
            return self.draw_library();
        }
        if self.about.open {
            return self.draw_about();
        }
        let v = self.engine.view();
        if v.swap == 0.0 {
            self.old = None;
        }
        let (mut look, desk) = match v.overlay {
            Some(o) => (Look { alpha: 1.0, ..o }, 1.0 - o.alpha),
            None => (v.desktop, 1.0),
        };
        let (mut lock, mut desk) = (0.0, desk);
        if let Some(t) = self.intro {
            let t = self.now - t;
            look = Look::lock(self.lock_time());
            look.blur = smooth(SHARP_MS, SHARP_MS + BLUR_MS, t) as f32;
            lock = 1.0 - smooth(SHARP_MS, SHARP_MS + 200.0, t) as f32;
            desk = 0.0;
        }
        if !self.blur {
            look.blur = 0.0;
        }
        if let Some((slot, _)) = self.framing.filter(|_| self.framed().is_some()) {
            (lock, desk) = if slot == 0 { (1.0, 0.0) } else { (0.0, 1.0) };
        }
        let mut want: Vec<Paint> = COVER.iter().map(|s| Paint::style(*s, None)).chain(self.tile_paint()).collect();
        self.presets.iter().map(Preset::paint).map(small).chain([self.set.fluid()]).for_each(|p| if !want.contains(&p) { want.push(p) });
        let mut wholes: Vec<_> = self.two().filter(|_| self.set.mine).into_iter().flatten().map(|p| (p.id, self.stage.tile())).collect();
        let big = self.stage.big();
        for (i, p) in self.two().filter(|_| self.set.mine).into_iter().flatten().enumerate() {
            if self.tie.is_some() || self.framing.is_some_and(|f| f.0 == i) || self.stage.whole(p.id, big).is_some() {
                wholes.push((p.id, big));
            }
        }
        wholes.dedup();
        self.stage.want_wholes(&wholes, &self.studio);
        // Hovering over a button is not worth a trip to the disk, the fluid is.
        let missing = self.stage.missing(&want) || self.seen.pics.is_some_and(|p| self.shown.as_ref().is_some_and(|s| !self.stage.gfx.has(&p, (s.a.w, s.a.h))));
        self.mark.set(!self.safe() && (self.mark.is_on() || missing || self.playing() || self.engine.moving() || self.down.is_some()));
        self.stage.gfx.start();
        self.supply()?;
        self.stage.want_thumbs(&want, &self.studio)?;
        self.budget.gentle = self.gentle();
        let q = Quality { scale: self.budget.scale(self.engine.rush(), self.now - self.drawn) as f32, light: self.gentle(), exact: false };
        let s = &self.stage;
        s.gfx.draw_pane(&s.pane, &self.seen, self.old.as_ref().map(|p| (p, v.swap)), &look, q);

        s.canvas.begin(&s.target, if self.mica { color(0, 0.0) } else { self.theme.back });
        let r = self.draw_all(lock, desk);
        self.finish(r)?;
        self.redraw = self.stage.missing(&want);
        if !self.redraw {
            // Small pictures need their shader only once.
            let used: Vec<Style> = [Some(self.seen), self.old].into_iter().flatten().map(|p| p.style).collect();
            self.stage.gfx.shed(&used);
        }
        Ok(())
    }

    /// Everything of this frame is drawn. `r`: how that went.
    fn finish(&mut self, r: Result<()>) -> Result<()> {
        let s = &self.stage;
        s.canvas.end().and(r)?;
        s.gfx.stop();
        if let Some(w) = &s.surface {
            s.gfx.present(w)?;
        }
        self.drawn = self.now;
        Ok(())
    }

    fn draw_library(&mut self) -> Result<()> {
        let view: Vec<usize> = self.items.iter().filter(|i| controls::seen(i).h > 0.0).filter_map(|i| if let Id::Shelf(n) = i.id { Some(n) } else { None }).collect();
        let missing = view.iter().any(|i| !self.stage.shelf.iter().any(|(j, _)| i == j));
        self.mark.set(!self.safe() && (self.mark.is_on() || missing || self.lib.tease.is_some()));
        self.stage.gfx.start();
        let more = self.stage.stock(&self.lib.looks, &view)?;
        if let Some(t) = &self.lib.tease {
            self.stage.teaser()?;
            self.budget.gentle = self.gentle();
            if let Some((pane, _)) = &self.stage.tease {
                let q = Quality { light: self.gentle(), ..Quality::FULL }; // so small that size does not matter
                self.stage.gfx.draw_pane(pane, &self.lib.looks[t.look].paint(), None, &t.look(self.now, self.blur), q);
            }
        }
        let s = &self.stage;
        s.canvas.begin(&s.target, if self.mica { color(0, 0.0) } else { self.theme.back });
        let r = self.draw_shelf();
        self.finish(r)?;
        self.redraw = more;
        Ok(())
    }

    fn draw_about(&mut self) -> Result<()> {
        self.stage.gfx.start();
        let s = &self.stage;
        s.canvas.begin(&s.target, if self.mica { color(0, 0.0) } else { self.theme.back });
        let r = self.draw_abouts();
        self.finish(r)?;
        self.redraw = false;
        Ok(())
    }

    fn draw_abouts(&self) -> Result<()> {
        let (c, t) = (&self.stage.canvas, &self.theme);
        c.text("About Segue", about::TITLE, Font::Title, Align::Left, false, t.text)?;
        for r in about::CARDS {
            c.fill(r, 4.0, t.card);
            c.frame(r, 4.0, 1.0, t.line);
        }
        about::LINES.into_iter().for_each(|r| c.fill(r, 0.0, t.line));
        for (s, y) in about::HEADINGS {
            c.text(s, R::new(about::HEAD_X, y, 300.0, 20.0), Font::Strong, Align::Left, false, t.text)?;
        }
        c.text(&format!("Segue {}", Version::ours()), about::NAME, Font::Title, Align::Left, false, t.text)?;
        c.text(&about::state(&self.about.step, self.about.installed), about::STATE, Font::Body, Align::Left, true, t.soft)?;
        if let Step::Loading(n) = self.about.step {
            c.fill(about::BAR, 2.0, t.ctl_line);
            c.fill(R::new(about::BAR.x, about::BAR.y, about::BAR.w * n as f32 / 100.0, about::BAR.h), 2.0, t.accent);
        }
        let words = if self.about.installed { "Your own lock screen picture and wallpaper come back first." } else { "This copy was not installed. Quit it from the tray and delete the file." };
        c.text(words, about::WORDS, Font::Body, Align::Left, false, t.text)?;
        let behind = self.abouts(None);
        behind.iter().try_for_each(|i| self.draw_item(i))?;
        self.draw_dialog()?;
        if self.dialog.is_some() { self.items.iter().try_for_each(|i| self.draw_item(i)) } else { Ok(()) }
    }

    fn draw_dialog(&self) -> Result<()> {
        let (c, t) = (&self.stage.canvas, &self.theme);
        let Some([title, more, _]) = self.dialog.map(Ask::words) else { return Ok(()) };
        let d = controls::DIALOG;
        c.fill(R::new(0.0, 0.0, controls::W, controls::H), 0.0, color(0, 0.4));
        c.shadow(d, 8.0, 1.0);
        c.fill(d, 8.0, t.back);
        c.clip(Some(R::new(d.x, d.y, d.w, d.h - 80.0)));
        c.fill(d, 8.0, t.float);
        c.clip(None);
        c.frame(d, 8.0, 1.0, t.ctl_line);
        c.text(title, R::new(d.x + 24.0, d.y + 20.0, d.w - 48.0, 28.0), Font::Title, Align::Left, false, t.text)?;
        c.text(more, R::new(d.x + 24.0, d.y + 58.0, d.w - 48.0, 48.0), Font::Body, Align::Left, true, t.text)
    }

    fn draw_shelf(&self) -> Result<()> {
        let (c, t) = (&self.stage.canvas, &self.theme);
        c.text("Library", shelf::TITLE, Font::Title, Align::Left, false, t.text)?;
        c.text(&self.count(), shelf::COUNT, Font::Small, Align::Right, false, t.soft)?;
        if self.lib.list.is_empty() {
            c.text(if self.lib.filter == (Filter { loved: true, ..Default::default() }) { "No favourites yet. Press the heart on a look you like." } else { "No look is like that." }, shelf::NOTHING, Font::Body, Align::Middle, false, t.soft)?;
        }
        for i in self.items.iter().filter(|i| i.id != Id::Info) {
            let grid = matches!(i.id, Id::Shelf(_) | Id::Heart(_));
            if grid {
                if controls::seen(i).h <= 0.0 && i.r.bottom() + 30.0 < shelf::VIEW.y || i.r.y > shelf::VIEW.bottom() {
                    continue;
                }
                c.clip(Some(shelf::VIEW));
            }
            let r = self.draw_item(i);
            if grid {
                c.clip(None);
            }
            r?;
        }
        self.draw_info(shelf::INFO)?;
        self.items.iter().filter(|i| i.id == Id::Info).try_for_each(|i| self.draw_item(i))
    }

    /// The message bar without its button.
    fn draw_info(&self, r: R) -> Result<()> {
        let (c, t) = (&self.stage.canvas, &self.theme);
        if let Some(i) = &self.info {
            c.shadow(r, 6.0, if t.dark { 1.0 } else { 0.5 });
            c.fill(r, 6.0, t.float);
            c.frame(r, 6.0, 1.0, t.ctl_line);
            c.text(&i.text, R::new(r.x + 16.0, r.y, self.item(Id::Info).map_or(r.right(), |i| i.r.x) - r.x - 24.0, r.h), Font::Body, Align::Left, false, t.text)?;
        }
        Ok(())
    }

    /// One look on the Library page.
    fn draw_look(&self, n: usize, i: &Item, hot: bool) -> Result<()> {
        let (c, t, r) = (&self.stage.canvas, &self.theme, i.r);
        let l = &self.lib.looks[n];
        match self.stage.shelf.iter().find(|(j, _)| *j == n) {
            Some((_, b)) => c.picture(b, r, 6.0)?,
            None => {
                let [a, b, d] = l.colors[0];
                c.fill(r, 6.0, color((a as u32) << 16 | (b as u32) << 8 | d as u32, 1.0));
            }
        }
        if let (Some(p), Some((_, b))) = (self.lib.tease.as_ref().filter(|p| p.look == n), &self.stage.tease) {
            c.veil(b, r, r, 6.0, p.alpha)?;
        }
        if hot && !matches!(i.kind, Kind::Tile { on: true }) {
            c.frame(r, 6.0, 2.0, color(0xFFFFFF, 0.6));
        }
        let under = R::new(r.x + 1.0, r.bottom() + 7.0, r.w - 2.0, 18.0);
        c.text(&i.name, under, Font::Body, Align::Left, false, t.text)?;
        c.text(l.style.title(), under, Font::Small, Align::Right, false, t.soft)
    }

    /// The picture being moved, and where it lies behind the preview.
    fn framed(&self) -> Option<(&ID2D1Bitmap1, R)> {
        let p = self.two()?[self.framing?.0];
        let (w, h) = *self.sizes.get(&p.id)?;
        Some((self.stage.whole(p.id, self.stage.big())?, controls::spread(&controls::VIEW, (w as f32, h as f32), p.pos)))
    }

    /// For the "My pictures" tile. While the next pair is in the making it keeps the last one.
    fn tile_paint(&self) -> Option<Paint> {
        let shown = self.shown.as_ref().filter(|_| self.set.mine).map(|s| s.pics);
        shown.or(self.set.pair).map(Paint::pictures).map(small)
    }

    /// Both pictures next to each other, and lines between the things that are the same.
    fn draw_tie(&self) -> Result<()> {
        let (c, t, v) = (&self.stage.canvas, &self.theme, controls::VIEW);
        let (Some(tie), Some(two)) = (&self.tie, self.two()) else { return Ok(()) };
        c.fill(v, 8.0, t.float);
        c.frame(v, 8.0, 1.0, t.line);
        c.text("Which thing goes where", R::new(v.x + 14.0, v.y + 14.0, 500.0, 20.0), Font::Strong, Align::Left, false, t.text)?;
        c.text(TIE_HELP, R::new(v.x + 14.0, v.y + 36.0, 540.0, 18.0), Font::Small, Align::Left, false, t.soft)?;
        for (i, pic) in two.iter().enumerate() {
            let r = controls::ground(i);
            // The small one is there already.
            let whole = [self.stage.big(), self.stage.tile()].into_iter().find_map(|s| self.stage.whole(pic.id, s));
            match whole.zip(self.behind(i)) {
                Some((b, all)) => c.part(b, all, r, 4.0)?,
                None => c.fill(r, 4.0, t.ctl[0]),
            }
            c.frame(r, 4.0, 1.0, t.ctl_line);
            c.text(controls::SLOTS[i], R::new(r.x, r.bottom() + 6.0, r.w, 18.0), Font::Small, Align::Middle, false, t.text)?;
        }
        if let Some(s) = self.scene() {
            for (i, found) in s.found.iter().enumerate() {
                let r = controls::ground(i);
                c.clip(Some(r));
                found.iter().filter(|t| t.round > 0.0).for_each(|t| c.ring(r.x + t.x * r.h, r.y + t.y * r.h, t.r * r.h, 1.5, color(0xFFFFFF, 0.6)));
                c.clip(None);
            }
        }
        let tie_line = |a: (f32, f32), b: (f32, f32)| {
            c.line(a, b, 4.0, color(0, 0.45));
            c.line(a, b, 2.0, color(0xFFFFFF, 0.9));
        };
        let words = match self.scene() {
            Some(s) => {
                let dots = self.dots();
                for (n, _) in s.ties.iter().enumerate() {
                    let of = |side| dots.iter().find(|d| d.side == side && d.pair == Some(n)).map(|d| (d.x, d.y));
                    if let (Some(a), Some(b)) = (of(0), of(1)) {
                        tie_line(a, b);
                    }
                }
                match (tie.from, s.ties.len()) {
                    (Some(_), _) => "Now the same thing in the other picture".into(),
                    (_, 0) => "Nothing is linked yet".into(),
                    (_, 1) => "1 thing moves to its new place".into(),
                    (_, n) => format!("{n} things move to their new places"),
                }
            }
            None => {
                if let (Some(p), Some(a), Some(b)) = (self.set.pair, self.behind(0), self.behind(1)) {
                    for (a, b) in p.marks.iter().flatten().map(|m| Self::ends(m, a, b)).filter(|(a, b)| controls::ground(0).has(a.0, a.1) && controls::ground(1).has(b.0, b.1)) {
                        tie_line(a, b);
                    }
                }
                "Working it out…".into()
            }
        };
        c.text(&words, R::new(v.x + 14.0, controls::ground(0).bottom() + 34.0, v.w - 28.0, 20.0), Font::Body, Align::Middle, false, t.text)?;
        if let Some((_, a)) = tie.from {
            if let (true, Some(m)) = (tie.fresh, self.mouse) {
                tie_line(a, m);
            }
            c.ring(a.0, a.1, 14.0, 5.0, color(0, 0.45));
            c.ring(a.0, a.1, 14.0, 2.5, color(0xFFFFFF, 1.0));
        }
        Ok(())
    }

    fn draw_all(&self, mut lock: f32, mut desk: f32) -> Result<()> {
        let (c, t) = (&self.stage.canvas, &self.theme);
        let v = controls::VIEW;
        c.picture(&self.stage.view, v, 8.0)?;
        if let Some((b, all)) = self.framed() {
            c.part(b, all, v, 8.0)?;
        }
        if self.tie.is_some() {
            (lock, desk) = (0.0, 0.0);
            self.draw_tie()?;
        }
        if lock > 0.0 {
            let white = color(0xFFFFFF, lock);
            c.text(&clock(true), R::new(v.x, v.y + 56.0, v.w, 70.0), Font::Clock, Align::Middle, false, white)?;
            c.text(&date(), R::new(v.x, v.y + 124.0, v.w, 24.0), Font::Strong, Align::Middle, false, white)?;
        }
        if desk > 0.0 {
            let bar = R::new(v.x, v.bottom() - 20.0, v.w, 20.0);
            c.clip(Some(bar));
            c.fill(v, 8.0, color(0x202020, 0.82 * desk));
            c.clip(None);
            for i in 0..5 {
                c.fill(R::new(v.x + v.w / 2.0 - 34.0 + i as f32 * 15.0, bar.y + 5.5, 9.0, 9.0), 2.0, color(0xFFFFFF, 0.55 * desk));
            }
            c.text(&clock(false), R::new(bar.x, bar.y, bar.w - 8.0, 20.0), Font::Tiny, Align::Right, false, color(0xFFFFFF, desk))?;
        }
        let note = if self.safe() { "Still pictures only" } else if self.animations { "Changes apply right away" } else { "Animation effects are off in Windows" };
        c.text(self.reason().filter(|_| !self.safe() && self.animations).unwrap_or(note), controls::NOTE, Font::Small, Align::Right, true, t.soft)?;

        for (s, x, y) in controls::headings(self.set.mine, self.react) {
            c.text(s, R::new(x, y, 300.0, 20.0), Font::Strong, Align::Left, false, t.text)?;
        }
        for r in controls::cards(self.set.mine, self.react) {
            c.fill(r, 4.0, t.card);
            c.frame(r, 4.0, 1.0, t.line);
        }
        for r in controls::lines(self.set.mine, self.react) {
            c.fill(r, 0.0, if r.h == 20.0 { t.ctl_line } else { t.line });
        }

        if self.react {
            c.text(&self.deep_note(), controls::DEEP, Font::Small, Align::Left, true, t.soft)?;
            c.text(LISTENS, controls::LISTENS, Font::Small, Align::Left, true, t.soft)?;
        } else {
            c.text(&self.remark(), controls::REMARK, Font::Small, Align::Right, false, t.soft)?;
            let g = controls::GENTLE;
            c.text("Gentle", R::new(g.x + 14.0, g.y + 9.0, 190.0, 20.0), Font::Body, Align::Left, false, t.text)?;
            c.text(self.gentle_note(), R::new(g.x + 14.0, g.y + 30.0, 196.0, 18.0), Font::Small, Align::Left, false, t.soft)?;
        }

        let floats = |i: &&Item| matches!(i.id, Id::Shade | Id::Hue | Id::Hex | Id::Done | Id::Info | Id::Yes | Id::No);
        // While a dialog is up the list holds nothing else, but the window behind it still has to be there.
        let behind;
        let list = if self.dialog.is_some() {
            behind = self.laid(None, None, None, None);
            &behind
        } else {
            &self.items
        };
        for i in list.iter().filter(|i| !floats(i)) {
            let strip = matches!(i.id, Id::Save | Id::Preset(_) | Id::Delete(_) | Id::Name);
            if strip {
                c.clip(Some(controls::STRIP));
            }
            let r = self.draw_item(i);
            if strip {
                c.clip(None);
            }
            r?;
        }
        if let Some((p, _)) = self.pick {
            let f = flyout(p);
            c.shadow(f, 8.0, if t.dark { 1.0 } else { 0.5 });
            c.fill(f, 8.0, t.float);
            c.frame(f, 8.0, 1.0, t.ctl_line);
        }
        if self.dialog.is_none() {
            self.draw_info(controls::INFO)?;
        }
        self.draw_dialog()?;
        self.items.iter().filter(floats).try_for_each(|i| self.draw_item(i))
    }

    fn draw_item(&self, i: &Item) -> Result<()> {
        let (c, t, r) = (&self.stage.canvas, &self.theme, i.r);
        let hot = self.hot == Some(i.id) && i.enabled && self.down.is_none_or(|d| d == i.id);
        let held = hot && self.down == Some(i.id);
        let focus = self.keys && self.focus == Some(i.id);
        let state = if held { 2 } else { hot as usize };
        let faded = |x: Color| Color { a: x.a * [1.0, 0.9, 0.8][state], ..x };
        let text = if i.enabled { t.text } else { t.off };
        let button = |r: R| {
            c.fill(r, 4.0, t.ctl[state]);
            c.frame(r, 4.0, 1.0, t.ctl_line);
        };
        let mut ring = (r.inset(-3.0), 6.0);
        match i.kind {
            Kind::Button { icon, main } => {
                let ink = if main && i.enabled { t.on_accent } else { text };
                if main && i.enabled {
                    c.fill(r, 4.0, faded(t.accent));
                } else {
                    button(r);
                }
                match icon {
                    Some(g) => {
                        c.text(g.encode_utf8(&mut [0; 4]), R::new(r.x + 12.0, r.y, 16.0, r.h), Font::Icon, Align::Middle, false, ink)?;
                        c.text(&i.name, R::new(r.x + 36.0, r.y, r.w - 38.0, r.h), Font::Body, Align::Left, false, ink)?;
                    }
                    None => c.text(if matches!(i.id, Id::Try(_)) { "Try" } else { &i.name }, r, Font::Body, Align::Middle, false, ink)?,
                }
            }
            Kind::Icon(g) => {
                if let Id::Delete(n) = i.id {
                    let near = |x: Option<Id>| matches!(x, Some(Id::Preset(m) | Id::Delete(m)) if m == n);
                    if !near(self.hot) && !(self.keys && near(self.focus)) {
                        return Ok(());
                    }
                    c.fill(r, 4.0, color(if hot { 0x3A3A3A } else { 0x141414 }, 0.85));
                    c.text(g.encode_utf8(&mut [0; 4]), r, Font::Icon, Align::Middle, false, color(0xFFFFFF, 1.0))?;
                    ring = (r, 4.0);
                } else {
                    button(r);
                    c.text(g.encode_utf8(&mut [0; 4]), r, Font::Icon, Align::Middle, false, text)?;
                }
            }
            Kind::Tile { on } => {
                let paint = match i.id {
                    Id::Look => Some(self.set.fluid()),
                    Id::Mine => self.tile_paint(),
                    Id::Preset(n) => self.presets.get(n).map(Preset::paint).map(small),
                    _ => None,
                };
                let mark = if i.id == Id::Save { "\u{E710}" } else { "\u{E91B}" };
                let thumb = |p: Paint| self.stage.thumbs.iter().find(|(q, _)| *q == p).and_then(|(_, b)| b.as_ref());
                match paint.and_then(thumb) {
                    _ if matches!(i.id, Id::Shelf(_)) => {
                        let Id::Shelf(n) = i.id else { return Ok(()) };
                        self.draw_look(n, i, hot)?;
                    }
                    _ if i.id == Id::Library => {
                        let (w, h) = ((r.w - 2.0) / 2.0, (r.h - 2.0) / 2.0);
                        for (n, s) in COVER.into_iter().enumerate() {
                            let q = R::new(r.x + (n % 2) as f32 * (w + 2.0), r.y + (n / 2) as f32 * (h + 2.0), w, h);
                            match thumb(Paint::style(s, None)) {
                                Some(b) => c.part(b, controls::spread(&q, (132.0, 74.0), 50), q, 3.0)?,
                                None => c.fill(q, 3.0, t.ctl[0]),
                            }
                        }
                    }
                    Some(b) => c.part(b, controls::spread(&r, (132.0, 74.0), 50), r, 4.0)?,
                    None => {
                        button(r);
                        c.text(mark, r, Font::Icon, Align::Middle, false, t.soft)?;
                    }
                }
                if on {
                    c.frame(r.inset(-3.0), 6.0, 2.0, t.accent);
                    ring = (r.inset(1.0), 3.0);
                } else if hot && !matches!(i.id, Id::Save | Id::Shelf(_)) {
                    c.frame(r, 4.0, 2.0, color(0xFFFFFF, 0.6));
                }
                if !matches!((i.id, self.naming), (Id::Preset(a), Some(b)) if a == b) && !matches!(i.id, Id::Shelf(_)) {
                    let align = if matches!(i.id, Id::Look | Id::Library | Id::Mine) { Align::Middle } else { Align::Left };
                    c.text(&i.name, caption(&r), Font::Small, align, false, t.text)?;
                }
            }
            Kind::Slot => {
                let Id::Slot(n) = i.id else { return Ok(()) };
                let p = self.two().map(|t| t[n]);
                match p.and_then(|p| Some((p, self.stage.whole(p.id, self.stage.tile())?, self.sizes.get(&p.id)?))) {
                    Some((p, b, (w, h))) => {
                        c.part(b, controls::spread(&r, (*w as f32, *h as f32), p.pos), r, 4.0)?;
                        c.frame(r, 4.0, if hot { 2.0 } else { 1.0 }, if hot { color(0xFFFFFF, 0.6) } else { t.ctl_line });
                    }
                    None => {
                        button(r);
                        c.text(if p.is_some() { "\u{E91B}" } else { "\u{E710}" }, r, Font::Icon, Align::Middle, false, t.soft)?;
                    }
                }
                c.text(controls::SLOTS[n], caption(&r), Font::Small, Align::Middle, false, t.text)?;
            }
            Kind::Ground => {
                if let (true, Id::Ground(n), Some(tie)) = (focus, i.id, &self.tie) {
                    let (x, y) = tie.at[n].unwrap_or((0.5, 0.5));
                    let (x, y) = (r.x + x * r.w, r.y + y * r.h);
                    for (w, ink) in [(4.0, color(0, 0.6)), (2.0, color(0xFFFFFF, 1.0))] {
                        c.line((x - 12.0, y), (x + 12.0, y), w, ink);
                        c.line((x, y - 12.0), (x, y + 12.0), w, ink);
                    }
                }
            }
            Kind::Spot(pair) => {
                let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                c.dot(x, y, if hot { 12.0 } else { 11.0 }, if pair.is_some() { t.accent } else { color(0x202020, 0.75) });
                c.ring(x, y, 10.5, 1.5, color(0xFFFFFF, 0.9));
                if let Some(n) = pair {
                    c.text(&(n + 1).to_string(), r, Font::Small, Align::Middle, false, t.on_accent)?;
                }
                ring = (r.inset(-3.0), 14.0);
            }
            Kind::Swatch(rgb) => {
                let n = (rgb[0] as u32) << 16 | (rgb[1] as u32) << 8 | rgb[2] as u32;
                c.fill(r, 4.0, color(n, 1.0));
                c.frame(r, 4.0, 1.0, Color { a: if hot { 0.7 } else { 0.25 }, ..t.text });
                if matches!((i.id, self.pick), (Id::Color(a), Some((b, _))) if a == b) {
                    c.frame(r.inset(-3.0), 6.0, 2.0, t.accent);
                }
            }
            Kind::Choice(on) => {
                if on {
                    c.fill(r, 4.0, faded(t.accent));
                } else {
                    button(r);
                }
                let font = if matches!(i.id, Id::Turn(_)) { Font::Small } else { Font::Body };
                c.text(&i.name, r, font, Align::Middle, false, if on { t.on_accent } else { text })?;
            }
            Kind::Toggle(on) => {
                let mut line = R::new(r.x + 14.0, r.y, r.w - 70.0, r.h);
                if let Some(n) = controls::note(i.id).filter(|_| r.h > 50.0) {
                    c.text(n, R::new(line.x, r.y + 30.0, line.w, 18.0), Font::Small, Align::Left, false, t.soft)?;
                    line = R::new(line.x, r.y + 9.0, line.w, 20.0);
                }
                c.text(&i.name, line, Font::Body, Align::Left, false, text)?;
                let b = R::new(r.right() - 54.0, r.y + (r.h - 20.0) / 2.0, 40.0, 20.0);
                let k = self.knobs.get(&i.id).copied().unwrap_or(on as u8 as f32);
                let x = b.x + 10.0 + 20.0 * k;
                let size = if hot { 7.0 } else { 6.0 };
                if on {
                    c.fill(b, 10.0, faded(t.accent));
                    c.dot(x, b.y + 10.0, size, t.on_accent);
                } else {
                    c.fill(b, 10.0, t.ctl[state]);
                    c.frame(b, 9.5, 1.0, t.strong);
                    c.dot(x, b.y + 10.0, size, t.soft);
                }
                ring = (r.inset(2.0), 4.0);
            }
            Kind::Slider(v, lo, hi) => {
                // Below its picture a slider needs no words.
                let bare = matches!(i.id, Id::Pos(_));
                if !bare {
                    let row = R::new(r.x - 74.0, r.y, 334.0, r.h);
                    c.text(&i.name, row, Font::Body, Align::Left, false, text)?;
                    let s = match i.id {
                        Id::Speed => format!("{}.{}×", v / 100, v / 10 % 10),
                        Id::Depth if v == 0 => "Off".into(),
                        _ => format!("{v}%"),
                    };
                    c.text(&s, row, Font::Body, Align::Right, false, text)?;
                }
                let l = rail(&r);
                let x = l.x + l.w * (v - lo) as f32 / (hi - lo) as f32;
                c.fill(l, 2.0, if i.enabled { t.strong } else { t.ctl_line });
                if !i.enabled {
                    return Ok(());
                }
                c.fill(R::new(l.x, l.y, x - l.x, l.h), 2.0, t.accent);
                self.draw_knob(x, l.y + 2.0, hot, held);
                ring = (if bare { r } else { R::new(r.x, r.y + 6.0, r.w, r.h - 12.0) }, 4.0);
            }
            Kind::Tint(rgb, on) => {
                let n = (rgb[0] as u32) << 16 | (rgb[1] as u32) << 8 | rgb[2] as u32;
                let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                c.dot(x, y, if hot { 11.0 } else { 10.0 }, color(n, 1.0));
                if on {
                    c.ring(x, y, 14.0, 2.0, t.accent);
                }
                ring = (r.inset(-1.0), 6.0);
            }
            Kind::Heart(on) => {
                let glyph = if on { "\u{EB52}" } else { "\u{EB51}" };
                if let Id::Heart(n) = i.id {
                    let near = |x: Option<Id>| matches!(x, Some(Id::Shelf(m) | Id::Heart(m)) if m == n);
                    if !on && !near(self.hot) && !(self.keys && near(self.focus)) {
                        return Ok(());
                    }
                    c.fill(r, 15.0, color(if hot { 0x3A3A3A } else { 0x141414 }, 0.7));
                    c.text(glyph, r, Font::Icon, Align::Middle, false, color(if on { 0xFF6B81 } else { 0xFFFFFF }, 1.0))?;
                    ring = (r, 15.0);
                } else {
                    if on {
                        c.fill(r, 4.0, faded(t.accent));
                    } else {
                        button(r);
                    }
                    let ink = if on { t.on_accent } else { text };
                    c.text(glyph, R::new(r.x + 10.0, r.y, 16.0, r.h), Font::Icon, Align::Middle, false, ink)?;
                    c.text(&i.name, R::new(r.x + 34.0, r.y, r.w - 36.0, r.h), Font::Body, Align::Left, false, ink)?;
                }
            }
            Kind::Scroll(_) => {
                let b = shelf::thumb(self.lib.list.len(), self.lib.scroll);
                let b = if hot { R::new(b.x - 2.0, b.y, b.w + 3.0, b.h) } else { b };
                c.fill(b, b.w / 2.0, t.strong);
            }
            Kind::Hue(h) => {
                let l = rail(&r);
                let all = [0xFF0000, 0xFFFF00, 0x00FF00, 0x00FFFF, 0x0000FF, 0xFF00FF, 0xFF0000].map(|n| color(n, 1.0));
                c.blend(R::new(l.x, l.y - 4.0, l.w, 12.0), 6.0, &all, false)?;
                self.draw_knob(l.x + l.w * h / 360.0, l.y + 2.0, hot, held);
            }
            Kind::Shade(s, v) => {
                let [a, b, d] = controls::to_rgb([self.pick.map_or(0.0, |p| p.1[0]), 1.0, 1.0]);
                let pure = color((a as u32) << 16 | (b as u32) << 8 | d as u32, 1.0);
                c.blend(r, 4.0, &[color(0xFFFFFF, 1.0), pure], false)?;
                c.blend(r, 4.0, &[color(0, 0.0), color(0, 1.0)], true)?;
                let (x, y) = (r.x + s * r.w, r.y + (1.0 - v) * r.h);
                c.ring(x, y, 8.0, 1.0, color(0, 1.0));
                c.ring(x, y, 7.0, 2.0, color(0xFFFFFF, 1.0));
            }
            Kind::Edit => {
                let mine = self.focus == Some(i.id);
                let f = edit_font(i.id);
                c.fill(r, 4.0, t.field);
                c.frame(r, 4.0, 1.0, t.ctl_line);
                let s = if mine { self.edit.text() } else if i.id == Id::Find { self.lib.filter.query.clone() } else { self.hex() };
                if i.id == Id::Find && s.is_empty() {
                    c.text("Search names, styles and colours", R::new(r.x + 9.0, r.y - 1.0, r.w - 12.0, r.h), f, Align::Left, false, t.soft)?;
                }
                let line = if mine { (2.0, t.accent) } else { (1.0, t.strong) };
                c.fill(R::new(r.x + 1.0, r.bottom() - line.0, r.w - 2.0, line.0), 0.5, line.1);
                c.clip(Some(r.inset(2.0)));
                let head = |n: usize| c.width(&s.chars().take(n).collect::<String>(), f);
                // Long names slide left so the caret stays in view.
                let x = r.x + 8.0 - if mine { (head(self.edit.caret) - r.w + 18.0).max(0.0) } else { 0.0 };
                if mine {
                    let sel = self.edit.range();
                    let (a, b) = (head(sel.start), head(sel.end));
                    c.fill(R::new(x + a, r.y + 4.0, b - a, r.h - 9.0), 0.0, Color { a: 0.4, ..t.accent });
                    c.fill(R::new(x + head(self.edit.caret), r.y + 4.0, 1.0, r.h - 9.0), 0.0, t.text);
                }
                let r = c.text(&s, R::new(x, r.y - 1.0, 600.0, r.h), f, Align::Left, false, t.text);
                c.clip(None);
                r?;
                return Ok(()); // the line below shows the focus
            }
        }
        if focus {
            c.frame(ring.0, ring.1, 2.0, t.text);
        }
        Ok(())
    }

    fn draw_knob(&self, x: f32, y: f32, hot: bool, held: bool) {
        let (c, t) = (&self.stage.canvas, &self.theme);
        c.dot(x, y, 10.5, t.ctl_line);
        c.dot(x, y, 10.0, t.knob);
        c.dot(x, y, if held { 4.5 } else if hot { 6.5 } else { 5.5 }, t.accent);
    }

    // ---- The window

    /// Title bar and background as Windows draws them.
    fn dress(&mut self) {
        let Some(h) = self.hwnd else { return };
        self.mica = dress(h, self.theme.dark);
    }

    /// Another monitor, or another scaling.
    fn resize(&mut self) {
        let Some(h) = self.hwnd else { return };
        self.scale = place(h, false);
        self.rebuild();
    }

    fn rebuild(&mut self) {
        // The old swap chain has to let go of the window first, so the new stage cannot be built beside it.
        self.stage.surface = None;
        self.mark.set(!self.safe());
        // Right after a loss the GPU may not be back yet, and a window is better than none.
        match Stage::new(self.hwnd, self.scale, self.lost, self.safe()).or_else(|_| Stage::new(self.hwnd, self.scale, self.lost, true)) {
            Ok(s) => self.stage = s,
            Err(e) => {
                log!("settings: cannot draw: {e}");
                self.quit = true;
            }
        }
        self.redraw = true;
    }

    /// Windows took the GPU away.
    fn lose(&mut self) {
        log!("settings: GPU device lost: {}", self.stage.gfx.reason());
        (self.intro, self.old) = (None, None);
        self.engine.on(Event::Abort, self.now);
        if safety::lose() {
            safety::told(); // right here
        }
        std::thread::sleep(std::time::Duration::from_millis(AFTER_LOSS_MS));
        let was = self.safe();
        self.look_up();
        if self.safe() == was {
            self.rebuild();
        }
        self.arrange();
        tell(Cmd::Settings);
    }

    /// Nobody can see the window.
    fn unseen(&mut self, h: HWND) -> bool {
        if self.locked || !self.display || unsafe { IsIconic(h) }.as_bool() {
            return true;
        }
        if self.redraw && self.now >= self.covered.1 {
            self.covered = (win::hidden(h), self.now + COVERED_MS);
        }
        self.covered.0
    }

    /// Whether the GPU still works on the last frame. Takes note of what that one cost.
    fn working(&mut self) -> bool {
        let busy = self.stage.gfx.busy();
        if let Some(ms) = self.stage.gfx.cost() {
            self.budget.cost(ms, self.budget.gap(self.engine.view().gap));
        }
        busy
    }

    fn run(mut self) -> Result<()> {
        let h = self.hwnd.ok_or(E_HANDLE)?;
        let mut fails = 0;
        while !self.quit {
            unsafe {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            for i in QUEUE.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default() {
                self.input(i);
            }
            self.tick(now_ms());
            let busy = self.working();
            let hidden = self.unseen(h);
            // Slow drifting looks the same with fewer frames.
            let runs = if self.lib.open { self.lib.tease.as_ref().is_some_and(Tease::moving) } else { !self.about.open && self.engine.moving() };
            let slow = runs && self.now - self.drawn < self.budget.gap(0.0);
            let early = !self.redraw || busy || slow || (!self.lib.open && !self.about.open && self.engine.moving() && !self.playing() && self.down.is_none() && self.now - self.drawn < self.engine.view().gap.min(30.0));
            if !hidden && !early {
                match self.draw() {
                    Ok(()) => fails = 0,
                    Err(e) => {
                        log!("settings: drawing failed: {e}");
                        if self.stage.gfx.lost() {
                            self.lose();
                            continue;
                        }
                        fails += 1;
                        if fails > 3 {
                            return Err(e);
                        }
                        self.rebuild();
                    }
                }
            }
            if !self.moving() && !self.redraw && !busy && !self.stage.gfx.busy() && self.mark.is_on() {
                self.mark.set(false);
                self.budget.rest();
            }
            unsafe {
                if !hidden && (self.redraw || self.moving() || self.mark.is_on()) {
                    win::next_refresh(&[]);
                    continue;
                }
                // Covered: look again in a while. Otherwise a message will tell when somebody can see it again.
                let again = (self.redraw && self.covered.0 && !self.locked && self.display && !IsIconic(h).as_bool()).then_some(self.covered.1);
                if self.mark.is_on() && !self.stage.gfx.busy() {
                    self.mark.set(false); // hidden, so nothing is drawn, whatever still moves
                }
                let last = self.mark.is_on().then_some(now_ms() + 50.0);
                let next = [again, last, self.save_at, self.ask_at, self.framing.map(|f| f.1).filter(|t| *t > self.now), self.info.as_ref().and_then(|i| i.until)].into_iter().flatten().reduce(f64::min);
                let ms = next.map_or(INFINITE, |t| (t - now_ms()).max(0.0).ceil() as u32);
                if MsgWaitForMultipleObjectsEx(Some(&[self.lost]), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) == WAIT_OBJECT_0 {
                    self.lose();
                }
            }
        }
        Ok(())
    }
}

/// What tells two small pictures apart. How they turn into each other cannot be seen there.
fn small(p: Paint) -> Paint {
    Paint { pics: p.pics.map(|p| Pics { turn: None, marks: Default::default(), ..p }), ..p }
}

fn edit_font(id: Id) -> Font {
    if id == Id::Name { Font::Small } else { Font::Body }
}

/// Have an open settings window read the safety file again.
pub fn news() {
    if std::env::var_os("SEGUE_TEST").is_none() {
        win::windows_of_class(CLASS).into_iter().for_each(|h| win::post(h, WM_NEWS, 0));
    }
}

/// False if Segue is not running. Tests never talk to the user's own copy.
fn tell(c: Cmd) -> bool {
    if cfg!(test) {
        return true;
    }
    unsafe { FindWindowW(win::MAIN_CLASS, None).and_then(|h| PostMessageW(Some(h), win::WM_CMD, WPARAM(c as usize), LPARAM(0))) }.is_ok()
}

fn start_segue() {
    if let Err(e) = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn()) {
        log!("settings: cannot start Segue: {e}");
    }
}

fn clock(big: bool) -> String {
    let mut b = [0u16; 32];
    let flags = if big { TIME_NOSECONDS | TIME_NOTIMEMARKER } else { TIME_NOSECONDS };
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), flags, None, None, Some(&mut b)) };
    String::from_utf16_lossy(&b[..(n as usize).saturating_sub(1)])
}

fn date() -> String {
    let mut b = [0u16; 80];
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), None, w!("dddd, d MMMM"), Some(&mut b), None) };
    String::from_utf16_lossy(&b[..(n as usize).saturating_sub(1)])
}

struct Clipboard;

impl Clipboard {
    fn open() -> Result<Self> {
        unsafe { OpenClipboard(None) }.map(|_| Self)
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn copy(s: &str) -> Result<()> {
    let s: Vec<u16> = s.encode_utf16().chain([0]).collect();
    unsafe {
        let _open = Clipboard::open()?;
        EmptyClipboard()?;
        let m = GlobalAlloc(GMEM_MOVEABLE, s.len() * 2)?;
        std::ptr::copy_nonoverlapping(s.as_ptr(), GlobalLock(m) as *mut u16, s.len());
        let _ = GlobalUnlock(m);
        SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(m.0)))?; // now Windows owns it
    }
    Ok(())
}

fn paste() -> Option<String> {
    unsafe {
        let _open = Clipboard::open().ok()?;
        let m = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?.0);
        let p = GlobalLock(m) as *const u16;
        if p.is_null() {
            return None;
        }
        let all = std::slice::from_raw_parts(p, (GlobalSize(m) / 2).min(200));
        let s = String::from_utf16_lossy(all.split(|c| *c == 0).next().unwrap_or_default());
        let _ = GlobalUnlock(m);
        Some(s)
    }
}

/// Ask for a picture file, or for several. None at all if cancelled.
fn browse(owner: Option<HWND>, title: PCWSTR, several: bool) -> Result<Vec<PathBuf>> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        d.SetTitle(title)?;
        if several {
            d.SetOptions(d.GetOptions()? | FOS_ALLOWMULTISELECT)?;
        }
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Pictures"), pszSpec: w!("*.jpg;*.jpeg;*.png;*.bmp;*.gif;*.tif;*.tiff;*.webp;*.heic;*.heif;*.avif") }])?;
        if let Err(e) = d.Show(owner) {
            return if e.code() == ERROR_CANCELLED.to_hresult() { Ok(vec![]) } else { Err(e) };
        }
        let all = d.GetResults()?;
        (0..all.GetCount()?).map(|i| {
            let p = all.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = PathBuf::from(p.to_string().unwrap_or_default());
            CoTaskMemFree(Some(p.0 as _));
            Ok(path)
        }).collect()
    }
}

/// True if Windows puts its own material behind us.
fn dress(h: HWND, dark: bool) -> bool {
    unsafe {
        let on = BOOL::from(dark);
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &on as *const _ as _, 4);
        let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 });
        DwmSetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &DWMSBT_MAINWINDOW as *const _ as _, 4).is_ok()
    }
}

/// Size the window for the monitor it is on and return the scale. Shrinks to fit small screens.
fn place(h: HWND, centre: bool) -> f32 {
    unsafe {
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut i);
        let dpi = GetDpiForWindow(h).max(96);
        let (w, wh) = ((i.rcWork.right - i.rcWork.left) as f32, (i.rcWork.bottom - i.rcWork.top) as f32);
        let mut edge = RECT::default();
        let _ = AdjustWindowRectExForDpi(&mut edge, STYLE, false, WS_EX_NOREDIRECTIONBITMAP, dpi);
        let (ew, eh) = (edge.right - edge.left, edge.bottom - edge.top);
        let scale = (dpi as f32 / 96.0).min((w * 0.98 - ew as f32) / controls::W).min((wh * 0.98 - eh as f32) / controls::H).max(0.5);
        let (cw, ch) = pixels(scale);
        let (tw, th) = (cw as i32 + ew, ch as i32 + eh);
        let mut now = RECT::default();
        let _ = GetWindowRect(h, &mut now);
        let (x, y) = if centre {
            ((i.rcWork.left + i.rcWork.right - tw) / 2, (i.rcWork.top + i.rcWork.bottom - th) / 2)
        } else {
            (now.left, now.top)
        };
        let _ = SetWindowPos(h, None, x, y, tw, th, SWP_NOZORDER | SWP_NOACTIVATE);
        scale
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let xy = || ((l.0 & 0xFFFF) as i16 as f32, (l.0 >> 16 & 0xFFFF) as i16 as f32);
    match m {
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut t);
            push(In::Move(xy().0, xy().1));
        }
        WM_MOUSELEAVE => push(In::Leave),
        WM_LBUTTONDOWN => {
            SetCapture(h);
            push(In::Down(xy().0, xy().1));
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            push(In::Up);
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let d = (w.0 >> 16 & 0xFFFF) as i16 as f32 / 120.0;
            push(In::Wheel(if m == WM_MOUSEWHEEL { d } else { -d }));
        }
        WM_KEYDOWN => {
            let is = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
            push(In::Key { vk: w.0 as u16, shift: is(VK_SHIFT), ctrl: is(VK_CONTROL) });
        }
        WM_ABOUT => push(In::About),
        WM_CHAR => push(In::Char(w.0 as u16)),
        WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => push(In::Theme),
        WM_DPICHANGED => {
            let r = &*(l.0 as *const RECT);
            let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            push(In::Dpi);
        }
        WM_ACTIVATE => {
            if w.0 & 0xFFFF != 0 {
                push(In::Front);
            }
            return DefWindowProcW(h, m, w, l);
        }
        WM_PAINT => {
            let _ = ValidateRect(Some(h), None);
            push(In::Paint);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_GETOBJECT => return uia::answer(h, w, l).unwrap_or_else(|| DefWindowProcW(h, m, w, l)),
        WM_NEWS => push(In::Front),
        WM_WTSSESSION_CHANGE => match w.0 as u32 {
            WTS_SESSION_LOCK => push(In::Locked(true)),
            WTS_SESSION_UNLOCK => push(In::Locked(false)),
            _ => {}
        },
        WM_POWERBROADCAST => {
            if w.0 as u32 == PBT_POWERSETTINGCHANGE && l.0 != 0 {
                let s = &*(l.0 as *const POWERBROADCAST_SETTING);
                if s.PowerSetting == win::CONSOLE_DISPLAY_STATE {
                    push(In::Display(s.Data[0] != 0));
                }
            }
            return LRESULT(1);
        }
        WM_DROPFILES => {
            let d = HDROP(w.0 as _);
            let mut at = POINT::default();
            let _ = DragQueryPoint(d, &mut at);
            let files = (0..DragQueryFileW(d, u32::MAX, None).min(2)).map(|i| {
                let mut b = vec![0u16; DragQueryFileW(d, i, None) as usize + 1];
                let n = DragQueryFileW(d, i, Some(&mut b)) as usize;
                PathBuf::from(HSTRING::from_wide(&b[..n]).to_os_string())
            });
            push(In::Drop(files.collect(), at.x as f32, at.y as f32));
            DragFinish(d);
        }
        WM_CLOSE => push(In::Close),
        WM_ENDSESSION if w.0 != 0 => push(In::Close),
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

/// Entry point of the settings process.
/// `about`: open the page about updates right away.
pub fn run(about: bool) -> Result<()> {
    unsafe {
        // A test runs beside the user's own window and leaves it alone.
        let open = if std::env::var_os("SEGUE_TEST").is_some() { None } else { FindWindowW(CLASS, None).ok() };
        if let Some(h) = open {
            let _ = ShowWindow(h, SW_RESTORE);
            if about {
                win::post(h, WM_ABOUT, 0);
            }
            let _ = SetForegroundWindow(h); // only ever after a click in the tray menu
            return Ok(());
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let hi: HINSTANCE = GetModuleHandleW(None)?.into();
        let icon = |w, h| LoadImageW(Some(hi), PCWSTR(1 as _), IMAGE_ICON, GetSystemMetrics(w), GetSystemMetrics(h), LR_DEFAULTCOLOR).map(|i| HICON(i.0)).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: hi,
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: icon(SM_CXICON, SM_CYICON),
            hIconSm: icon(SM_CXSMICON, SM_CYSMICON),
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(Error::from_thread());
        }
        // Open on the monitor the user is looking at.
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let h = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, CLASS, w!("Segue"), STYLE, p.x, p.y, 100, 100, None, None, Some(hi), None)?;
        let scale = place(h, true);
        let theme = Theme::read();
        let mica = dress(h, theme.dark);
        uia::start(h);
        DragAcceptFiles(h, true);
        album::tidy();
        update::tidy();
        // Tests send these messages themselves, whatever the real PC does.
        let watch = || if std::env::var_os("SEGUE_TEST").is_some() { Ok(()) } else { win::watch_screen(h) };
        if let Err(e) = watch() {
            log!("settings: will not hear about locking: {e}");
        }
        safety::check(safety::WINDOW);
        let mut panel = Panel::new(Some(h), scale, theme, mica)?;
        if about {
            panel.open_about();
        }
        panel.draw()?; // so the window never shows empty
        if std::env::var_os("SEGUE_TEST").is_some() {
            // Tests must not get in the way of whoever is using the PC.
            SetWindowPos(h, Some(HWND_BOTTOM), -4000, 100, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)?;
        } else {
            let _ = ShowWindow(h, SW_SHOW);
            let _ = SetForegroundWindow(h);
        }
        // Without the tray program nothing chosen here would show. If there is one already, a second leaves by itself.
        let alone = if std::env::var_os("SEGUE_TEST").is_some() { win::test_screens().is_some() } else { FindWindowW(win::MAIN_CLASS, None).is_err() };
        if alone {
            log!("settings: Segue is not running, starting it");
            start_segue();
        }
        let r = panel.run();
        uia::stop(h);
        album::tidy(); // nothing can be undone any more
        let _ = DestroyWindow(h);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    fn panel(dark: bool, scale: f32) -> (Panel, MutexGuard<'static, ()>) {
        let one = log::ONE.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        for f in ["settings.txt", "presets.txt", "safety.txt", "update.txt"] {
            let _ = std::fs::remove_file(log::dir().join(f));
        }
        let _ = std::fs::remove_dir_all(album::dir());
        let mut p = Panel::new(None, scale, Theme::new(dark, None), false).unwrap();
        p.animations = true;
        p.blur = true;
        p.engine.on(Event::Animations(true), p.now);
        p.arrange();
        (p, one)
    }

    fn click(p: &mut Panel, id: Id) {
        let r = controls::seen(p.item(id).unwrap_or_else(|| panic!("{id:?} is there")));
        let (x, y) = ((r.x + r.w / 2.0) * p.scale, (r.y + r.h / 2.0) * p.scale);
        p.input(In::Move(x, y));
        p.input(In::Down(x, y));
        p.input(In::Up);
    }

    fn key(p: &mut Panel, k: VIRTUAL_KEY) {
        p.input(In::Key { vk: k.0, shift: false, ctrl: false });
        if k == VK_SPACE {
            p.input(In::Char(32));
        }
    }

    /// The first look of a style, by way of the Library page.
    fn choose(p: &mut Panel, s: Style) {
        click(p, Id::Library);
        p.input(In::Press(Id::Shelf(library::looks().position(|l| l.style == s).unwrap())));
        click(p, Id::Back);
    }

    fn wait(p: &mut Panel, ms: f64) {
        let end = p.now + ms;
        while p.now < end {
            p.tick(p.now + 10.0);
        }
    }

    /// Until the studio has nothing left to do. Real time, while the window's own clock stands still.
    fn worked(p: &mut Panel, what: &str, done: impl Fn(&Panel) -> bool) {
        let t = std::time::Instant::now();
        while !done(p) {
            assert!(t.elapsed().as_secs() < 30, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(5));
            p.tick(p.now);
            p.draw().unwrap();
        }
    }

    fn calm(p: &Panel) -> bool {
        let there = p.stage.thumbs.iter().all(|t| t.1.is_some()) && p.stage.wholes.iter().all(|w| w.2.is_some());
        p.seen == p.set.paint() && there && !p.redraw
    }

    fn sample(name: &str) -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pictures")).join(name)
    }

    fn give(p: &mut Panel, files: &[PathBuf], on: Option<Id>) {
        let (x, y) = on.map_or((400.0, 200.0), |id| (p.item(id).unwrap().r.x + 9.0, p.item(id).unwrap().r.y + 9.0));
        let was = p.set.pair;
        p.info = None;
        p.input(In::Drop(files.to_vec(), x * p.scale, y * p.scale));
        worked(p, "the picture arrives", |p| p.set.pair != was || p.info.is_some());
    }

    fn at(name: &str) -> usize {
        library::looks().position(|l| l.name == name).unwrap()
    }

    #[test]
    fn the_library_finds_shows_and_applies_looks() {
        let (mut p, _one) = panel(true, 1.0);
        let _ = std::fs::remove_file(log::dir().join("favourites.txt"));
        p.lib.loved.clear();
        p.draw().unwrap();
        assert!(p.stage.shelf.is_empty(), "no picture before the page opens");
        click(&mut p, Id::Library);
        while p.redraw {
            p.draw().unwrap();
        }
        let n = p.stage.shelf.len();
        assert!((15..=25).contains(&n), "only what is in view: {n}");
        wait(&mut p, 1000.0);
        assert!(!p.moving() && !p.redraw, "at rest");

        // Chosen, and Segue hears of it.
        click(&mut p, Id::Shelf(at("Lagoon")));
        wait(&mut p, 300.0);
        assert_eq!(settings::get().paint(), library::looks().nth(at("Lagoon")).unwrap().paint());
        assert_eq!(p.item(Id::Shelf(at("Lagoon"))).unwrap().kind, Kind::Tile { on: true });
        click(&mut p, Id::Shelf(at("Harbour")));
        assert_eq!(p.set.colors, None, "the first of a style is the style itself");

        // Filters add up, and the wheel does not go too far.
        p.input(In::Wheel(-100.0));
        wait(&mut p, 1500.0);
        assert!(p.lib.scroll == shelf::max_scroll(library::looks().count()) && p.lib.scroll > 0.0);
        while p.redraw {
            p.draw().unwrap();
        }
        assert!(p.stage.shelf.len() > n && p.stage.shelf.len() <= SHELF);
        click(&mut p, Id::Only(3));
        assert!(p.lib.list.len() == 9 && p.lib.scroll == 0.0);
        click(&mut p, Id::Tone(1));
        assert!((1..9).contains(&p.lib.list.len()));
        click(&mut p, Id::Tint(3));
        click(&mut p, Id::Tint(3));
        assert_eq!(p.lib.filter.tint, None, "a second press lets go");
        click(&mut p, Id::Find);
        "xyz".encode_utf16().for_each(|c| p.input(In::Char(c)));
        assert!(p.lib.list.is_empty() && p.count() == "No looks");
        p.draw().unwrap();
        click(&mut p, Id::Clear);
        assert_eq!(p.lib.list.len(), library::looks().count());
        p.input(In::Text(Id::Find, "dark blue".into()));
        assert!(p.lib.list.contains(&at("Ultramarine")));
        key(&mut p, VK_ESCAPE);
        assert!(p.lib.open && p.lib.filter.query.is_empty());

        // Favourites are remembered.
        for name in ["Honey", "Moss"] {
            p.input(In::Press(Id::Heart(at(name))));
        }
        assert_eq!(library::favourites(), ["Honey", "Moss"]);
        click(&mut p, Id::Loved);
        assert_eq!(p.lib.list, [at("Moss"), at("Honey")]);
        p.input(In::Focus(Id::Heart(at("Moss"))));
        key(&mut p, VK_SPACE);
        assert_eq!((p.lib.list.clone(), p.focus), (vec![at("Honey")], Some(Id::Shelf(at("Honey")))), "the next one has the focus");

        // Surprise me stays within the filter and takes another one every time.
        click(&mut p, Id::Loved);
        p.input(In::Press(Id::Only(5)));
        for _ in 0..10 {
            let was = p.chosen();
            click(&mut p, Id::Surprise);
            assert!(p.chosen() != was && p.set.style == Style::Paper);
        }
        wait(&mut p, AIM_MS + 200.0);
        assert_eq!(p.lib.tease.as_ref().map(|t| Some(t.look)), Some(p.chosen()), "and shows how it moves");
        click(&mut p, Id::Back);
        assert!(!p.lib.open && p.lib.tease.is_none() && p.item(Id::Look).unwrap().name == library::of(&p.set.paint()).unwrap().name);
    }

    #[test]
    fn a_look_plays_under_the_mouse_and_ends_where_its_picture_is() {
        let (mut p, _one) = panel(true, 1.0);
        click(&mut p, Id::Library);
        p.input(In::Leave);
        let i = at("Lagoon");
        let r = p.item(Id::Shelf(i)).unwrap().r;
        let shot = |p: &mut Panel| {
            p.draw().unwrap();
            while p.redraw {
                p.draw().unwrap();
            }
            p.stage.gfx.read(p.stage.picture.as_ref().unwrap(), pixels(1.0)).unwrap()
        };
        let before = shot(&mut p);
        // Just passing by plays nothing.
        p.input(In::Move(r.x + 9.0, r.y + 60.0));
        wait(&mut p, 100.0);
        p.input(In::Leave);
        wait(&mut p, 500.0);
        assert!(p.lib.tease.is_none() && !p.moving());
        p.input(In::Move(r.x + 9.0, r.y + 60.0));
        wait(&mut p, AIM_MS + 400.0);
        assert!(p.lib.tease.is_some() && p.moving() && shot(&mut p) != before);
        wait(&mut p, 12_000.0);
        assert!(!p.moving(), "comes to rest");
        shot(&mut p);
        p.input(In::Leave);
        wait(&mut p, 400.0);
        assert!(p.lib.tease.is_none() && shot(&mut p) == before);
        // The same with the keyboard, but not where nothing may move.
        p.input(In::Focus(Id::Shelf(i)));
        wait(&mut p, 400.0);
        assert!(p.lib.tease.is_some());
        p.animations = false;
        wait(&mut p, 400.0);
        assert!(p.lib.tease.is_none() && !p.moving());
    }

    #[test]
    fn the_library_works_with_the_keyboard() {
        let (mut p, _one) = panel(false, 1.25);
        p.input(In::Focus(Id::Library));
        key(&mut p, VK_RETURN);
        assert_eq!(p.focus, Some(Id::Shelf(0)), "starts at the look in use");
        [VK_RIGHT, VK_DOWN, VK_DOWN].into_iter().for_each(|k| key(&mut p, k));
        assert_eq!(p.focus, Some(Id::Shelf(11)));
        key(&mut p, VK_END);
        wait(&mut p, 1500.0);
        let end = library::looks().count() - 1;
        let last = p.item(Id::Shelf(end)).unwrap();
        assert!(p.focus == Some(Id::Shelf(end)) && controls::seen(last) == last.r, "scrolls along");
        key(&mut p, VK_TAB);
        assert_eq!(p.focus, Some(Id::Heart(end)));
        let mut seen = std::collections::HashSet::new();
        for _ in 0..12 {
            key(&mut p, VK_TAB);
            p.draw().unwrap();
            seen.insert(p.focus.unwrap());
        }
        for id in [Id::Back, Id::Find, Id::Surprise, Id::Only(0), Id::Tone(0), Id::Tint(0), Id::Loved] {
            assert!(seen.contains(&id), "{id:?} in {seen:?}");
        }
        p.input(In::Focus(Id::Only(0)));
        key(&mut p, VK_RIGHT);
        key(&mut p, VK_SPACE);
        assert!(p.lib.filter.scenes && p.lib.list.len() == library::looks().filter(|l| l.scene()).count(), "3D comes after All");
        (0..4).for_each(|_| key(&mut p, VK_RIGHT));
        key(&mut p, VK_SPACE);
        assert!(!p.lib.filter.scenes);
        assert_eq!(p.lib.filter.style, Some(Style::Aurora));
        p.input(In::Key { vk: VK_F.0, shift: false, ctrl: true });
        assert_eq!(p.focus, Some(Id::Find));
        key(&mut p, VK_ESCAPE);
        assert_eq!((p.lib.open, p.focus), (false, Some(Id::Library)));
        key(&mut p, VK_RETURN);
        p.input(In::Focus(Id::Surprise));
        key(&mut p, VK_SPACE);
        wait(&mut p, 1000.0);
        assert!(p.lib.tease.is_some() && p.lib.tease.as_ref().map(|t| t.look) == p.chosen(), "a surprise plays here too");
        assert_eq!(controls::seen(p.item(Id::Shelf(p.chosen().unwrap())).unwrap()).h, shelf::TILE.1, "and is in view");
    }

    #[test]
    fn the_about_page_updates_and_uninstalls() {
        let (mut p, _one) = panel(true, 1.0);
        p.about.installed = true;
        let v = Version([99, 1, 2]);
        assert_eq!(p.item(Id::About).unwrap().name, "About");
        click(&mut p, Id::About);
        assert!(p.about.open && p.item(Id::Charger).is_none());
        // What a search from before says no longer counts.
        p.about.turn = 5;
        p.input(In::Update(4, Step::Found(v)));
        assert_eq!(p.about.step, Step::Idle);
        p.input(In::Update(5, Step::Found(v)));
        assert_eq!(p.item(Id::Update).unwrap().name, "Update to 99.1.2");
        p.input(In::Update(5, Step::Loading(40)));
        assert!(!p.item(Id::Uninstall).unwrap().enabled);
        click(&mut p, Id::Update);
        assert_eq!(p.about.step, Step::Found(v), "stopped");
        p.input(In::Update(5, Step::Installing));
        assert_eq!(p.about.step, Step::Found(v));

        // Nothing is removed without a second yes, and Escape says no.
        click(&mut p, Id::Purge);
        click(&mut p, Id::Uninstall);
        assert_eq!((p.dialog, p.items.len(), p.focus), (Some(Ask::Uninstall { purge: true }), 2, Some(Id::No)));
        p.draw().unwrap();
        key(&mut p, VK_ESCAPE);
        assert_eq!((p.dialog, p.focus, p.about.open), (None, Some(Id::Uninstall), true));
        // Tests are not installed, so a yes ends here.
        click(&mut p, Id::Uninstall);
        click(&mut p, Id::Yes);
        assert!(matches!(p.about.step, Step::Failed(_)) && p.dialog.is_none());

        // Every control with the keyboard, and back out.
        p.focus_on(None);
        let mut seen = vec![];
        while { key(&mut p, VK_TAB); !seen.contains(&p.focus) } {
            seen.push(p.focus);
        }
        assert_eq!(seen.len(), p.items.iter().filter(|i| i.enabled).count());
        wait(&mut p, 1000.0);
        p.draw().unwrap();
        assert!(!p.moving() && !p.redraw, "at rest");
        key(&mut p, VK_ESCAPE);
        assert!(!p.about.open && p.focus == Some(Id::About));
        assert_eq!(p.item(Id::About).unwrap().name, "Update", "one is waiting");
        assert!(p.item(Id::Charger).is_some());
    }

    #[test]
    fn every_word_about_updates_fits() {
        let (p, _one) = panel(true, 1.0);
        let c = &p.stage.canvas;
        let v = Version([10, 20, 30]);
        for step in [Step::Idle, Step::Looking, Step::Newest, Step::Found(v), Step::Installing, Step::Removing, Step::Failed(update::NO_NET), Step::Failed(update::BAD_FILE), Step::Failed(update::BLOCKED), Step::Failed(NOT_REMOVED)] {
            for installed in [true, false] {
                let s = about::state(&step, installed);
                assert!(c.width(&s, Font::Body) < 1.8 * about::STATE.w, "{s}"); // two lines, broken between words
                let items = about::items(&about::About { step: &step, daily: false, purge: false, installed, ask: None });
                for i in items.iter().filter(|i| matches!(i.kind, Kind::Button { .. })) {
                    let icon = if matches!(i.kind, Kind::Button { icon: Some(_), .. }) { 38.0 } else { 16.0 };
                    assert!(c.width(&i.name, Font::Body) + icon <= i.r.w, "{}", i.name);
                }
            }
        }
        for a in [Ask::Restore, Ask::Uninstall { purge: false }, Ask::Uninstall { purge: true }] {
            assert!(c.width(a.words()[1], Font::Body) < 1.8 * (controls::DIALOG.w - 48.0), "{a:?} {}", c.width(a.words()[1], Font::Body));
        }
        let about = p.item(Id::About).unwrap().r;
        assert!(c.width("Update", Font::Body).max(c.width("About", Font::Body)) + 38.0 <= about.w);
        for id in [Id::Updates, Id::Purge] {
            assert!(c.width(controls::note(id).unwrap(), Font::Small) < 640.0);
        }
    }

    #[test]
    #[ignore = "writes pictures"]
    fn about_page() {
        for dark in [true, false] {
            let n = if dark { "dark" } else { "light" };
            let (mut p, _one) = panel(dark, 1.5);
            p.about.installed = true;
            p.about.waiting = Some(Version([0, 1, 9]));
            p.arrange();
            while { p.draw().unwrap(); p.redraw } {}
            shot(&mut p, &format!("{n}-about-waiting"));
            click(&mut p, Id::About);
            p.input(In::Leave);
            p.draw().unwrap();
            shot(&mut p, &format!("{n}-about"));
            p.about.step = Step::Loading(63);
            p.arrange();
            p.draw().unwrap();
            shot(&mut p, &format!("{n}-about-loading"));
            p.about.step = Step::Failed(update::BLOCKED);
            p.about.purge = true;
            p.arrange();
            click(&mut p, Id::Uninstall);
            wait(&mut p, 500.0);
            p.draw().unwrap();
            shot(&mut p, &format!("{n}-about-ask"));
        }
    }

    #[test]
    #[ignore = "writes pictures"]
    fn library_page() {
        for dark in [true, false] {
            let n = if dark { "dark" } else { "light" };
            let (mut p, _one) = panel(dark, 1.5);
            p.lib.loved = vec!["Lagoon".into(), "Ember".into()];
            let full = |p: &mut Panel, name: String| {
                while { p.draw().unwrap(); p.redraw } {}
                shot(p, &name);
            };
            full(&mut p, format!("{n}-main"));
            click(&mut p, Id::Library);
            p.input(In::Leave);
            full(&mut p, format!("{n}-library"));
            click(&mut p, Id::Only(shelf::SCENES));
            p.input(In::Leave);
            full(&mut p, format!("{n}-library-3d"));
            click(&mut p, Id::Only(0));
            let r = p.item(Id::Shelf(7)).unwrap().r;
            p.input(In::Move((r.x + 20.0) * 1.5, (r.y + 60.0) * 1.5));
            wait(&mut p, 1300.0);
            full(&mut p, format!("{n}-library-hover"));
            p.input(In::Focus(Id::Shelf(60)));
            wait(&mut p, 1500.0);
            full(&mut p, format!("{n}-library-keys"));
            p.input(In::Text(Id::Find, "light blue".into()));
            full(&mut p, format!("{n}-library-search"));
            p.input(In::Text(Id::Find, "zzz".into()));
            full(&mut p, format!("{n}-library-none"));
        }
    }

    #[test]
    fn my_pictures() {
        let (mut p, _one) = panel(true, 1.0);
        let on = |p: &Panel| settings::get().paint().pics == p.set.pair;
        click(&mut p, Id::Mine);
        wait(&mut p, 1500.0);
        assert!(settings::get().mine && settings::get().paint().pics.is_none(), "nothing chosen yet, so the style stays");
        assert!(p.item(Id::Color(0)).is_none() && p.item(Id::Charger).is_none() && !p.item(Id::Swap).unwrap().enabled);

        // One picture goes both ways.
        give(&mut p, &[sample("wide-colours.png")], Some(Id::Slot(0)));
        let one = p.set.pair.unwrap();
        assert_eq!(one.a, one.b);
        worked(&mut p, "ready", calm);
        assert!(p.remark().contains("Ripple") && p.old.is_some(), "{}", p.remark());
        wait(&mut p, 1500.0);
        assert!(on(&p), "only now does Segue hear of it");

        // Another for the lock screen, and one Windows cannot read.
        give(&mut p, &[sample("turned.jpg")], Some(Id::Slot(0)));
        let two = p.set.pair.unwrap();
        assert!(two.a != one.a && two.b == one.b);
        give(&mut p, &[sample("text.png")], Some(Id::Slot(1)));
        assert!(p.set.pair == Some(two) && p.info.as_ref().unwrap().text.contains("could not be read"));
        click(&mut p, Id::Info);

        // Swapped, and with a transition of its own, which plays at once.
        worked(&mut p, "ready", calm);
        click(&mut p, Id::Swap);
        assert_eq!(p.set.pair, Some(Pics { a: two.b, b: two.a, turn: None, marks: Default::default() }));
        worked(&mut p, "ready", calm);
        click(&mut p, Id::Turn(3));
        assert!(p.set.pair.unwrap().turn == Some(Turn::Silk) && p.playing() && p.remark().is_empty());
        wait(&mut p, 12_000.0);
        assert!(!p.moving());
        p.input(In::Value(Id::Speed, 140.0));
        assert!(p.playing(), "shows the new speed");
        wait(&mut p, 12_000.0);
        click(&mut p, Id::Turn(6));
        assert!(p.remark().starts_with("Not alike enough"), "{}", p.remark());
        wait(&mut p, 12_000.0);

        // Pointing at one plays it once and changes nothing, with the mouse and with the keys.
        assert!(!p.playing() && !p.moving(), "the one just chosen does not start over");
        let (kept, rest) = (p.set.pair, settings::get().pair);
        let r = p.item(Id::Turn(9)).unwrap().r;
        p.input(In::Move(r.x + 9.0, r.y + 9.0));
        wait(&mut p, 100.0);
        assert!(!p.playing(), "passing by is not pointing");
        wait(&mut p, 300.0);
        assert!(p.playing() && p.seen.pics.unwrap().turn == Some(Turn::Shape) && p.remark().is_empty());
        p.draw().unwrap();
        p.input(In::Leave);
        wait(&mut p, 100.0);
        assert!(p.playing(), "it may finish");
        wait(&mut p, 12_000.0);
        assert!(!p.moving() && p.seen == p.set.paint() && p.tried.is_none());
        p.input(In::Focus(Id::Turn(8)));
        key(&mut p, VK_RIGHT);
        wait(&mut p, 400.0);
        assert!(p.playing() && p.seen.pics.unwrap().turn == Some(Turn::Shape));
        key(&mut p, VK_LEFT);
        wait(&mut p, 400.0);
        assert!(p.playing() && p.seen.pics.unwrap().turn == Some(Turn::Flight), "the next one starts at once");
        assert!((p.set.pair, settings::get().pair) == (kept, rest));
        key(&mut p, VK_RETURN);
        assert!(p.playing() && p.set.pair.unwrap().turn == Some(Turn::Flight) && p.tried.is_none());
        p.input(In::Leave);
        click(&mut p, Id::Turn(0));
        assert!(p.reason().is_some() && p.said().starts_with("Auto plays") && p.said().ends_with('.'), "{}", p.said());
        wait(&mut p, 12_000.0);
        assert!(!p.moving());

        // The upright photo can be moved, with the keys and by hand; the wide one fits only nearly.
        let at = |p: &Panel| p.set.pair.unwrap().b.pos;
        assert!(p.item(Id::Pos(1)).unwrap().enabled);
        p.input(In::Focus(Id::Pos(1)));
        key(&mut p, VK_RIGHT);
        assert_eq!((at(&p), p.framing.map(|f| f.0)), (55, Some(1)));
        let r = p.item(Id::Slot(1)).unwrap().r;
        p.input(In::Down(r.x + 60.0, r.y + 40.0));
        p.input(In::Move(r.x + 60.0, r.y + 20.0));
        assert!(at(&p) > 60, "pushed up, so more of the lower part shows: {}", at(&p));
        let kept = settings::get().pair;
        wait(&mut p, 1000.0);
        assert_eq!(settings::get().pair, kept, "not while the button is down");
        p.input(In::Up);
        wait(&mut p, 400.0);
        worked(&mut p, "ready", |p| p.seen == p.set.paint());
        wait(&mut p, 3000.0);
        assert!(on(&p) && p.framing.is_none());

        // Kept as a preset, left for a style, and brought back.
        click(&mut p, Id::Save);
        key(&mut p, VK_RETURN);
        assert_eq!((settings::presets()[0].name.as_str(), settings::presets()[0].pair), ("Pictures 1", p.set.pair));
        assert!(!p.item(Id::Daily).unwrap().enabled, "one pair is not enough");
        let mine = p.set.pair;
        choose(&mut p, Style::Blobs);
        assert!(!p.set.mine && p.item(Id::Color(0)).is_some());
        wait(&mut p, 1500.0);
        assert!(settings::get().paint().pics.is_none());
        click(&mut p, Id::Preset(0));
        worked(&mut p, "ready", calm);
        wait(&mut p, 1500.0);
        assert!(on(&p) && p.set.pair == mine && p.presets[0].is_on(&p.set));
        click(&mut p, Id::Swap);
        worked(&mut p, "ready", calm);
        click(&mut p, Id::Save);
        key(&mut p, VK_RETURN);
        click(&mut p, Id::Daily);
        wait(&mut p, 300.0);
        assert!(settings::get().daily && settings::get().pair_day == faults::today());

        // Closing at once loses nothing, and what nobody uses is thrown away.
        click(&mut p, Id::Swap);
        p.input(In::Close);
        assert!(on(&p));
        album::tidy();
        assert_eq!(std::fs::read_dir(album::dir()).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "png")).count(), 2);
        // The next window starts with them, without waiting.
        let q = Panel::new(None, 1.0, Theme::new(true, None), false).unwrap();
        assert!(q.set.pair == p.set.pair && (q.seen.pics == q.set.pair || q.framing.is_some()));
    }

    #[test]
    fn several_files_are_layers_or_a_pair() {
        let (mut p, _one) = panel(true, 1.0);
        give(&mut p, &["layer 10.png", "layer 1.png", "layer 2.png"].map(sample), None);
        let two = p.set.pair.unwrap();
        assert!(two.a.id == two.b.id && p.info.as_ref().unwrap().text.contains("3 layers"), "one picture");
        give(&mut p, &[sample("wide-colours.png"), sample("turned.jpg")], None);
        let two = p.set.pair.unwrap();
        assert!(two.a.id != two.b.id, "one for each slot");
        give(&mut p, &[sample("layer 1.png"), sample("clear.png")], Some(Id::Slot(0)));
        assert!(p.info.as_ref().unwrap().text.contains("same size") && p.set.pair == Some(two));
    }

    /// Two pictures of a red ball, elsewhere and of another size.
    fn balls() -> [PathBuf; 2] {
        [([300.0, 250.0], 80.0, "ball-a.png"), ([700.0, 200.0], 130.0, "ball-b.png")].map(|([x, y], r, name)| {
            let px: Vec<u8> = (0..540).flat_map(|j| (0..960).flat_map(move |i| if (i as f32 - x).hypot(j as f32 - y) < r { [50, 60, 210, 255] } else { [200, (170 + j / 20) as u8, 150, 255] })).collect();
            let _ = std::fs::create_dir_all(log::dir());
            let p = log::dir().join(name);
            palette::save_png(&p, 960, 540, &px).unwrap();
            p
        })
    }

    #[test]
    fn things_can_be_linked_by_hand_and_with_the_keyboard() {
        let (mut p, _one) = panel(true, 1.0);
        assert!(p.item(Id::Tie).is_none(), "only for pictures");
        click(&mut p, Id::Mine);
        assert!(!p.item(Id::Tie).unwrap().enabled);
        give(&mut p, &balls(), None);
        worked(&mut p, "ready", calm);
        wait(&mut p, 3000.0);
        click(&mut p, Id::Tie);
        let numbers = |p: &Panel| p.items.iter().filter(|i| matches!(i.kind, Kind::Spot(Some(_)))).count();
        assert_eq!(numbers(&p), 2, "the ball was found in both: {:?}", p.dots());
        p.draw().unwrap();

        // Dragged from one picture to the other.
        let marks = |p: &Panel| p.set.pair.unwrap().marks.iter().flatten().copied().collect::<Vec<_>>();
        let (a, b) = (controls::ground(0), controls::ground(1));
        let drag = |p: &mut Panel, from: (f32, f32), to: (f32, f32)| {
            p.input(In::Move(from.0, from.1));
            p.input(In::Down(from.0, from.1));
            p.input(In::Move((from.0 + to.0) / 2.0, to.1));
            p.draw().unwrap();
            p.input(In::Move(to.0, to.1));
            p.input(In::Up);
        };
        drag(&mut p, (a.x + 0.8 * a.w, a.y + 0.8 * a.h), (b.x + 0.2 * b.w, b.y + 0.7 * b.h));
        let one = marks(&p);
        assert!(one.len() == 1 && one[0].iter().zip([800, 800, 200, 700]).all(|(v, w)| v.abs_diff(w) <= 4), "{one:?}");
        worked(&mut p, "taken apart again", calm);
        assert!(p.scene().unwrap().marked && p.remark().ends_with("Travel"), "{}", p.remark());
        wait(&mut p, 1500.0);
        assert_eq!(settings::get().pair, p.set.pair, "kept");
        // Let go outside: nothing happens. The same thing again: the new word counts.
        drag(&mut p, (a.x + 0.5 * a.w, a.y + 0.2 * a.h), (a.x + 0.5 * a.w, a.y - 30.0));
        assert!(marks(&p) == one && p.tie.as_ref().unwrap().from.is_none());
        drag(&mut p, (b.x + 0.5 * b.w, b.y + 0.9 * b.h), (a.x + 0.8 * a.w, a.y + 0.79 * a.h));
        assert!(marks(&p).len() == 1 && marks(&p) != one, "{:?}", marks(&p));
        worked(&mut p, "ready", calm);
        click(&mut p, Id::Untie);
        assert!(marks(&p).is_empty());
        worked(&mut p, "ready", calm);

        // With keys only: arrows, Enter, over to the other picture, Enter.
        p.input(In::Focus(Id::Ground(0)));
        (0..5).for_each(|_| key(&mut p, VK_RIGHT));
        key(&mut p, VK_RETURN);
        assert!(p.tie.as_ref().unwrap().from.is_some());
        p.input(In::Focus(Id::Ground(1)));
        key(&mut p, VK_DOWN);
        p.draw().unwrap();
        key(&mut p, VK_RETURN);
        assert!(marks(&p).len() == 1 && marks(&p)[0][0].abs_diff(600) <= 4 && marks(&p)[0][3].abs_diff(530) <= 4, "{:?}", marks(&p));
        worked(&mut p, "ready", calm);
        // What a screen reader presses.
        click(&mut p, Id::Untie);
        worked(&mut p, "ready", calm);
        let spots: Vec<Id> = p.items.iter().filter(|i| matches!(i.kind, Kind::Spot(Some(_)))).map(|i| i.id).collect();
        spots.iter().for_each(|id| p.input(In::Press(*id)));
        assert_eq!(marks(&p).len(), 1);

        // Swapped with the pictures, and gone with them.
        let m = marks(&p)[0];
        click(&mut p, Id::Swap);
        assert_eq!(marks(&p), [[m[2], m[3], m[0], m[1]]]);
        key(&mut p, VK_ESCAPE);
        assert!(p.tie.is_none() && p.item(Id::Ground(0)).is_none());
        give(&mut p, &[sample("turned.jpg")], Some(Id::Slot(0)));
        assert!(marks(&p).is_empty());
    }

    #[test]
    fn every_word_about_pictures_fits() {
        let (p, _one) = panel(true, 1.0);
        let c = &p.stage.canvas;
        for t in controls::TURNS {
            assert!(c.width(t, Font::Small) < 54.0, "{t}");
            assert!(c.width(&format!("Not alike enough, so {t} plays"), Font::Small) < controls::REMARK.w);
            assert!(c.width(&format!("Nothing in common, so {t} plays"), Font::Small) < controls::REMARK.w);
        }
        for w in crate::blend::Why::ALL {
            assert!(c.width(w.text(), Font::Small) < 1.8 * controls::NOTE.w, "two lines: {}", w.text());
        }
        assert!(c.width("Link things", Font::Body) < 118.0 - 40.0 && c.width("Start over", Font::Body) < 88.0 && c.width(TIE_HELP, Font::Small) < 540.0);
        for s in library::looks().map(|l| l.name).chain(["Own colours", "Library", "My pictures"]) {
            assert!(c.width(s, Font::Small) < 112.0, "{s} {}", c.width(s, Font::Small));
        }
        assert!(c.width("Another saved pair every day", Font::Body) < 274.0 - 70.0, "{}", c.width("Another saved pair every day", Font::Body));
        for s in ["Windows needs “HEIF Image Extensions” from its Store to read this file.", "One of these pictures is gone or damaged. Choose it again.", "This picture is small, so it will look a little soft."] {
            assert!(c.width(s, Font::Body) < controls::INFO.w - 120.0, "{s}");
        }
    }

    fn shot(p: &mut Panel, name: &str) {
        p.draw().unwrap();
        let size = pixels(p.scale);
        let b = p.stage.gfx.read(p.stage.picture.as_ref().unwrap(), size).unwrap();
        let dir = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/out/samples"));
        std::fs::create_dir_all(&dir).unwrap();
        palette::save_png(&dir.join(format!("settings-{name}.png")), size.0, size.1, &b).unwrap();
    }

    #[test]
    #[ignore = "writes pictures"]
    fn pictures() {
        for dark in [true, false] {
            let n = if dark { "dark" } else { "light" };
            let (mut p, _one) = panel(dark, 1.5);
            shot(&mut p, n);
            click(&mut p, Id::Color(2));
            p.input(In::Leave);
            shot(&mut p, &format!("{n}-colour"));
            key(&mut p, VK_ESCAPE);
            click(&mut p, Id::Save);
            shot(&mut p, &format!("{n}-save"));
            key(&mut p, VK_RETURN);
            key(&mut p, VK_DELETE);
            shot(&mut p, &format!("{n}-deleted"));
            click(&mut p, Id::Restore);
            shot(&mut p, &format!("{n}-restore"));
            key(&mut p, VK_ESCAPE);
            safety::enter(safety::Safe::Died);
            p.input(In::Front);
            shot(&mut p, &format!("{n}-safe"));
        }
        let (mut p, _one) = panel(true, 1.0);
        click(&mut p, Id::Play);
        p.input(In::Leave);
        for (i, t) in [400.0, 850.0, 700.0, 900.0].into_iter().enumerate() {
            wait(&mut p, t);
            shot(&mut p, &format!("play-{i}"));
        }
    }

    /// `TIE=lock.jpg,desktop.jpg`
    #[test]
    #[ignore = "writes pictures"]
    fn linking() {
        let Ok(two) = std::env::var("TIE") else { return };
        let files: Vec<PathBuf> = two.split(',').map(PathBuf::from).collect();
        for dark in [true, false] {
            let n = if dark { "dark" } else { "light" };
            let (mut p, _one) = panel(dark, 1.5);
            click(&mut p, Id::Mine);
            give(&mut p, &files, None);
            worked(&mut p, "ready", calm);
            wait(&mut p, 3000.0);
            shot(&mut p, &format!("travel-{n}"));
            println!("{}", p.remark());
            click(&mut p, Id::Tie);
            p.input(In::Leave);
            p.draw().unwrap();
            worked(&mut p, "both pictures", |p| p.stage.wholes.iter().all(|w| w.2.is_some()));
            shot(&mut p, &format!("link-{n}"));
            let (a, b) = (controls::ground(0), controls::ground(1));
            p.input(In::Down((a.x + 100.0) * 1.5, (a.y + 120.0) * 1.5));
            p.input(In::Move((b.x + 60.0) * 1.5, (b.y + 90.0) * 1.5));
            shot(&mut p, &format!("link-drag-{n}"));
            p.input(In::Up);
            shot(&mut p, &format!("link-working-{n}"));
            worked(&mut p, "ready", calm);
            p.input(In::Leave);
            shot(&mut p, &format!("link-done-{n}"));
        }
    }

    #[test]
    #[ignore = "writes pictures"]
    fn pages() {
        let web = |n: &str| PathBuf::from("C:/Windows/Web").join(n);
        for dark in [true, false] {
            let n = if dark { "dark" } else { "light" };
            let (mut p, _one) = panel(dark, 1.5);
            click(&mut p, Id::Mine);
            p.input(In::Leave);
            wait(&mut p, 1500.0);
            shot(&mut p, &format!("{n}-mine-empty"));
            give(&mut p, &[web("Screen/img100.jpg"), web("Wallpaper/Windows/img19.jpg")], None);
            p.info = None;
            worked(&mut p, "ready", calm);
            wait(&mut p, 1500.0);
            click(&mut p, Id::Save);
            key(&mut p, VK_RETURN);
            p.input(In::Leave);
            worked(&mut p, "ready", calm);
            wait(&mut p, 1500.0);
            shot(&mut p, &format!("{n}-mine"));
            give(&mut p, &[made_tall()], Some(Id::Slot(0)));
            worked(&mut p, "ready", calm);
            p.input(In::Focus(Id::Pos(0)));
            key(&mut p, VK_LEFT);
            worked(&mut p, "the whole picture", |p| p.stage.wholes.iter().all(|w| w.2.is_some()));
            shot(&mut p, &format!("{n}-mine-moving"));
            click(&mut p, Id::Turn(2));
            p.input(In::Leave);
            wait(&mut p, 1700.0);
            shot(&mut p, &format!("{n}-mine-play"));
        }
    }

    /// The left part of a wide picture, upright.
    fn made_tall() -> PathBuf {
        let from = PathBuf::from("C:/Windows/Web/Screen/img100.jpg");
        let i = crate::pair::load(&from, (900, 1600), (0.5, 0.5)).unwrap();
        let to = log::dir().join("upright.png");
        palette::save_png(&to, i.w, i.h, &i.px).unwrap();
        to
    }

    #[test]
    fn changes_are_saved_and_leave_the_rest_alone() {
        let (mut p, _one) = panel(true, 1.0);
        settings::change(|s| s.lock_key = "kept".into());
        choose(&mut p, Style::Ink);
        click(&mut p, Id::Music);
        p.input(In::Value(Id::Speed, 143.0));
        assert_ne!(settings::get().style, Style::Ink, "not at every step");
        wait(&mut p, 300.0);
        let s = settings::get();
        assert_eq!((s.style, s.music, s.speed, s.lock_key.as_str()), (Style::Ink, false, 140, "kept"));
        assert!(p.demo.is_none(), "nothing to show for switching off");
        click(&mut p, Id::OverApps);
        click(&mut p, Id::ToDesktop);
        wait(&mut p, 300.0);
        assert!(settings::get().over_apps && settings::get().to_desktop);
        click(&mut p, Id::ToDesktop);
        wait(&mut p, 300.0);
        assert!(settings::get().over_apps && !settings::get().to_desktop);
        click(&mut p, Id::Lock);
        p.input(In::Close);
        assert!(p.quit && settings::get().lock != s.lock, "closing does not lose the last change");
    }

    #[test]
    fn presets_can_be_saved_named_applied_deleted_and_brought_back() {
        let (mut p, _one) = panel(true, 1.0);
        let before = p.presets.len();
        p.input(In::Focus(Id::Save));
        key(&mut p, VK_SPACE);
        assert_eq!((p.focus, p.edit.text().as_str()), (Some(Id::Name), "Ribbons 1"), "the space is not text");
        "Zoë 🌊".encode_utf16().for_each(|c| p.input(In::Char(c)));
        key(&mut p, VK_RETURN);
        assert_eq!(settings::presets()[0].name, "Zoë 🌊");
        assert_eq!(p.focus, Some(Id::Preset(0)));
        click(&mut p, Id::Preset(1));
        assert!(p.presets[1].is_on(&p.set) && !p.presets[0].is_on(&p.set));
        assert!(p.old.is_some(), "fades to the new look");
        p.input(In::Focus(Id::Preset(0)));
        key(&mut p, VK_DELETE);
        assert_eq!(settings::presets().len(), before);
        click(&mut p, Id::Info);
        assert_eq!(settings::presets()[0].name, "Zoë 🌊");
        key(&mut p, VK_DELETE);
        wait(&mut p, INFO_MS + 100.0);
        assert!(p.info.is_none());
        // Leaving in the middle of typing keeps the name, Escape does not.
        click(&mut p, Id::Save);
        p.input(In::Char('A' as u16));
        click(&mut p, Id::Look);
        assert_eq!((p.presets[0].name.as_str(), p.naming), ("A", None));
        click(&mut p, Id::Save);
        p.input(In::Char('B' as u16));
        key(&mut p, VK_ESCAPE);
        assert_eq!(p.presets[0].name, "Blobs 1");
    }

    #[test]
    fn colours() {
        let (mut p, _one) = panel(false, 1.25);
        click(&mut p, Id::Color(1));
        let own = p.set.paint().colors;
        let r = p.item(Id::Shade).unwrap().r;
        p.input(In::Down((r.x + r.w - 0.5) * 1.25, (r.y + 0.5) * 1.25));
        p.input(In::Move(5000.0, -50.0));
        p.input(In::Up);
        let c = p.set.colors.unwrap();
        assert_eq!((c[0], c[2], c[3]), (own[0], own[2], own[3]));
        assert_eq!(*c[1].iter().max().unwrap(), 255);
        click(&mut p, Id::Hex);
        p.input(In::Key { vk: VK_A.0, shift: false, ctrl: true });
        "#12ab34".encode_utf16().for_each(|c| p.input(In::Char(c)));
        key(&mut p, VK_RETURN);
        assert_eq!(p.set.colors.unwrap()[1], [0x12, 0xab, 0x34]);
        // Black has no hue, but the bar must not lose its place.
        let hue = p.pick.unwrap().1[0];
        p.input(In::Focus(Id::Shade));
        (0..60).for_each(|_| key(&mut p, VK_DOWN));
        assert_eq!((p.set.colors.unwrap()[1], p.pick.unwrap().1[0]), ([0, 0, 0], hue));
        key(&mut p, VK_ESCAPE);
        assert_eq!((p.pick, p.focus), (None, Some(Id::Color(1))));
        click(&mut p, Id::Color(1));
        click(&mut p, Id::Look);
        assert_eq!(p.pick, None, "a click elsewhere closes it");
        click(&mut p, Id::Own);
        assert_eq!(p.set.colors, None);
        assert!(!p.item(Id::Own).unwrap().enabled);
    }

    #[test]
    fn the_preview_plays_and_everything_comes_to_rest() {
        let (mut p, _one) = panel(true, 1.0);
        click(&mut p, Id::Play);
        assert!(p.playing() && !p.item(Id::Play).unwrap().enabled);
        wait(&mut p, SHARP_MS + BLUR_MS + 200.0);
        assert!(p.engine.view().overlay.is_some());
        wait(&mut p, 12_000.0);
        assert!(!p.playing() && !p.moving() && p.item(Id::Play).unwrap().enabled);
        for id in [Id::Charger, Id::Battery, Id::Music, Id::Time] {
            click(&mut p, id);
            click(&mut p, id);
            assert!(p.moving(), "{id:?} shows what it does");
            wait(&mut p, 20_000.0);
            assert!(!p.moving(), "{id:?} ends");
        }
        p.draw().unwrap();
        assert!(!p.redraw, "nothing is drawn at rest");
    }

    /// What the big preview shows.
    fn seen(p: &Panel) -> Vec<u8> {
        p.stage.gfx.read(&p.stage.pane.picture, p.stage.big()).unwrap()
    }

    #[test]
    fn every_reaction_has_a_switch_and_can_be_tried_with_one_press() {
        let (mut p, _one) = panel(true, 1.0);
        for mine in [false, true] {
            if mine {
                give(&mut p, &[sample("wide-colours.png")], None);
                p.info = None;
                worked(&mut p, "ready", calm);
            }
            wait(&mut p, 20_000.0);
            click(&mut p, Id::React);
            assert!(p.item(Id::Speed).is_none() && p.item(Id::Swap).is_none() && p.item(Id::Play).is_some());
            assert_eq!(p.item(Id::Time).unwrap().kind, Kind::Toggle(!mine), "the user's own colours stay unless they ask");
            p.draw().unwrap();
            let rest = seen(&p);
            for (i, (_, name)) in controls::REACTIONS.into_iter().enumerate() {
                click(&mut p, Id::Try(i));
                let mut shown = false;
                for _ in 0..10 {
                    wait(&mut p, 150.0);
                    p.draw().unwrap();
                    shown |= seen(&p) != rest;
                }
                assert!(shown, "{name} can be seen, mine: {mine}");
                wait(&mut p, 25_000.0);
                assert!(!p.moving(), "{name} ends, mine: {mine}");
                p.draw().unwrap();
                assert!(!mine || seen(&p) == rest, "{name} ends on exactly the picture");
            }
            key(&mut p, VK_ESCAPE);
            assert!(!p.react && p.item(Id::Speed).is_some());
        }
        let was = settings::get();
        click(&mut p, Id::React);
        for (id, _) in controls::REACTIONS {
            click(&mut p, id);
        }
        wait(&mut p, 300.0);
        let s = settings::get();
        assert_eq!((s.charger, s.battery, s.song, s.device, s.back), (!was.charger, !was.battery, !was.song, !was.device, !was.back));
        assert!(s.time_own && s.time && !s.music, "the pictures have a switch of their own");
        assert!(!p.item(Id::Tones).unwrap().enabled && !s.tones, "without music there is nothing to tell apart");
        for (id, _) in controls::REACTIONS {
            assert!(p.stage.canvas.width(controls::note(id).unwrap(), Font::Small) < p.item(id).unwrap().r.w - 70.0, "{id:?} fits");
        }
        // With the keyboard.
        p.input(In::Press(Id::Back));
        p.input(In::Focus(Id::React));
        key(&mut p, VK_RETURN);
        assert_eq!(p.focus, Some(Id::Charger));
        key(&mut p, VK_TAB);
        assert_eq!(p.focus, Some(Id::Try(0)));
        key(&mut p, VK_SPACE);
        assert!(p.engine.moving());
        key(&mut p, VK_ESCAPE);
        assert_eq!(p.focus, Some(Id::React));
    }

    #[test]
    fn depth_is_off_until_asked_for_and_shows_itself() {
        let (mut p, _one) = panel(true, 1.0);
        give(&mut p, &balls(), None);
        p.info = None;
        worked(&mut p, "ready", calm);
        wait(&mut p, 20_000.0);
        p.draw().unwrap();
        let rest = seen(&p);
        let over = |p: &mut Panel, x: f32| p.input(In::Move(controls::VIEW.x + x, controls::VIEW.y + 200.0));
        over(&mut p, 100.0);
        over(&mut p, 200.0);
        wait(&mut p, 50.0);
        assert!(!p.moving(), "off at first");

        click(&mut p, Id::React);
        p.input(In::Focus(Id::Depth));
        key(&mut p, VK_END);
        assert!(p.item(Id::Depth).unwrap().kind == Kind::Slider(100, 0, 100) && p.moving());
        wait(&mut p, 600.0);
        p.draw().unwrap();
        assert!(seen(&p) != rest, "shows what it does");
        wait(&mut p, 9000.0);
        assert!(!p.moving() && settings::get().depth == 100);
        p.draw().unwrap();
        assert!(seen(&p) == rest, "and ends on exactly the picture");
        // Under the real mouse too.
        over(&mut p, 100.0);
        over(&mut p, 200.0);
        wait(&mut p, 150.0);
        p.draw().unwrap();
        assert!(p.moving() && seen(&p) != rest);
        wait(&mut p, 9000.0);
        p.draw().unwrap();
        assert!(!p.moving() && seen(&p) == rest);
        key(&mut p, VK_HOME);
        wait(&mut p, 300.0);
        assert!(!p.moving() && settings::get().depth == 0);

        // Every word of the note fits, whatever it says.
        for on in [0, 100] {
            p.set.depth = on;
            for gentle in [Gentle::Off, Gentle::On] {
                p.set.gentle = gentle;
                for deep in [None, Some(depth::Step::Loading(100)), Some(depth::Step::Failed), Some(depth::Step::Ready)] {
                    p.deep = deep;
                    let note = p.deep_note();
                    let lines = p.stage.canvas.width(&note, Font::Small) / controls::DEEP.w;
                    assert!(lines < 2.7, "{lines} {note}");
                }
            }
        }
    }

    /// Writes pictures of the page with all reactions.
    #[test]
    #[ignore]
    fn reactions_page() {
        for dark in [true, false] {
            let (mut p, _one) = panel(dark, 1.5);
            p.input(In::Leave);
            wait(&mut p, 1500.0);
            shot(&mut p, &format!("{}-react-button", if dark { "dark" } else { "light" }));
            click(&mut p, Id::React);
            click(&mut p, Id::Try(0));
            p.set.depth = 60;
            p.arrange();
            wait(&mut p, 900.0);
            shot(&mut p, &format!("{}-react", if dark { "dark" } else { "light" }));
        }
    }

    #[test]
    fn restore_asks_first_and_can_be_undone() {
        let (mut p, _one) = panel(true, 1.0);
        click(&mut p, Id::Restore);
        assert_eq!((p.items.len(), p.focus), (2, Some(Id::No)));
        key(&mut p, VK_ESCAPE);
        assert!(!settings::get().off && p.focus == Some(Id::Restore));
        click(&mut p, Id::Restore);
        click(&mut p, Id::Yes);
        assert!(settings::get().off);
        assert!(!p.item(Id::Restore).unwrap().enabled && !p.item(Id::Full).unwrap().enabled);
        wait(&mut p, 10_000.0);
        assert!(p.info.is_some(), "stays until switched on again");
        click(&mut p, Id::Info);
        assert!(!settings::get().off && p.info.is_none());
    }

    #[test]
    fn gentle_is_chosen_like_any_other_setting() {
        let (mut p, _one) = panel(true, 1.0);
        assert!(!p.gentle() && p.gentle_note().starts_with("Off now"));
        safety::set_gentle(Some(Reason::Faults));
        p.input(In::Front);
        assert!(p.gentle() && p.gentle_note().contains("recent graphics trouble"));
        click(&mut p, Id::Gentle(2));
        wait(&mut p, 300.0);
        assert_eq!((settings::get().gentle, p.gentle()), (Gentle::Off, false));
        p.input(In::Focus(Id::Gentle(2)));
        key(&mut p, VK_LEFT);
        assert_eq!(p.focus, Some(Id::Gentle(1)));
        key(&mut p, VK_SPACE);
        wait(&mut p, 300.0);
        assert_eq!((settings::get().gentle, p.gentle()), (Gentle::On, true));
        let on = |p: &Panel| (0..3).filter(|i| p.item(Id::Gentle(*i)).unwrap().kind == Kind::Choice(true)).collect::<Vec<_>>();
        assert_eq!(on(&p), [1]);
        for n in ["30 fps and softer motion", "Full motion while it keeps up", "On: recent graphics trouble", "On: frames took too long", "Off now, nothing is wrong"] {
            assert!(p.stage.canvas.width(n, Font::Small) < 196.0, "{n} fits");
        }
    }

    #[test]
    fn safe_mode_says_so_and_can_be_left() {
        let (mut p, _one) = panel(true, 1.0);
        for why in [safety::Safe::Died, safety::Safe::Lost, safety::Safe::Failed] {
            safety::enter(why);
            p.input(In::Front);
            assert!(p.safe() && p.info.as_ref().unwrap().text == why.words());
            assert!(!p.item(Id::Play).unwrap().enabled && !p.item(Id::Full).unwrap().enabled);
            let room = p.item(Id::Info).unwrap().r.x - controls::INFO.x - 24.0;
            assert!(p.stage.canvas.width(why.words(), Font::Body) < room, "{} fits", why.words());
            choose(&mut p, Style::Blobs);
            click(&mut p, Id::Charger);
            click(&mut p, Id::Charger);
            assert!(!p.engine.moving(), "nothing moves");
            wait(&mut p, 10_000.0);
            p.draw().unwrap();
            assert!(p.info.is_some() && !p.mark.is_on());
            click(&mut p, Id::Info);
            assert!(!p.safe() && safety::get().safe.is_none() && p.info.is_none());
            assert_eq!(p.item(Id::Play).unwrap().enabled, p.animations, "unless Windows' animation effects are off");
        }
        // Losing the GPU here counts too.
        p.lose();
        assert!(!p.safe() && p.stage.gfx.reason().contains("pretended"));
        p.draw().unwrap();
    }

    #[test]
    fn every_control_can_be_reached_with_the_keyboard() {
        let (mut p, _one) = panel(true, 1.0);
        let want = p.items.iter().filter(|i| i.enabled).count();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..want {
            key(&mut p, VK_TAB);
            p.draw().unwrap();
            seen.insert(p.focus.unwrap());
        }
        assert_eq!(seen.len(), want);
    }
}
