//! What the user chose. Kept in a small text file.
use crate::engine::Motion;
use crate::log;
use crate::pair::Pics;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use windows::core::w;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

/// Sliders, in percent. Any slower and a preview would outlast the watchdog's patience.
pub const SPEED: RangeInclusive<u32> = 60..=160;
pub const POWER: RangeInclusive<u32> = 0..=200;
pub const DEPTH: RangeInclusive<u32> = 0..=100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Ribbons,
    Blobs,
    Ink,
    Aurora,
    Paper,
    Chrome,
    Glass,
    Dunes,
    Threads,
    Contours,
    Stars,
    Dots,
    Planet,
    Valley,
    Crystal,
    Island,
    City,
    Diorama,
}

pub type Rgb = [u8; 3];
/// Background first, then the three colours of the fluid.
pub type Colors = [Rgb; 4];

impl Style {
    pub const ALL: [Self; 12] = [
        Self::Ribbons,
        Self::Blobs,
        Self::Ink,
        Self::Aurora,
        Self::Paper,
        Self::Chrome,
        Self::Glass,
        Self::Dunes,
        Self::Threads,
        Self::Contours,
        Self::Stars,
        Self::Dots,
    ];
    /// Places with a camera, "3D" in the library.
    pub const SCENES: [Self; 6] = [Self::Planet, Self::Valley, Self::Crystal, Self::Island, Self::City, Self::Diorama];
    pub const COUNT: usize = Self::ALL.len() + Self::SCENES.len();

    pub fn every() -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().chain(Self::SCENES)
    }

    pub fn name(self) -> &'static str {
        ["ribbons", "blobs", "ink", "aurora", "paper", "chrome", "glass", "dunes", "threads", "contours", "stars", "dots", "planet", "valley", "crystal", "island", "city", "diorama"][self as usize]
    }

    pub fn title(self) -> &'static str {
        ["Ribbons", "Blobs", "Ink", "Aurora", "Paper", "Chrome", "Glass", "Dunes", "Threads", "Contours", "Stars", "Dots", "Planet", "Valley", "Crystal", "Island", "City", "Diorama"][self as usize]
    }

    /// The first of its looks in the library.
    pub fn colors(self) -> Colors {
        crate::library::looks().find(|l| l.style == self).map_or([[0; 3]; 4], |l| l.colors)
    }
}

/// Go easy on the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gentle {
    /// On while the GPU has recent trouble, on battery saver, or when frames take too long.
    Auto,
    On,
    Off,
}

impl Gentle {
    pub const ALL: [Self; 3] = [Self::Auto, Self::On, Self::Off];

    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::On => "on",
            Self::Off => "off",
        }
    }
}

/// What to draw: a style and its colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub style: Style,
    pub colors: Colors,
    /// The user's own two pictures instead of the style.
    pub pics: Option<Pics>,
}

impl Paint {
    pub fn style(style: Style, colors: Option<Colors>) -> Self {
        Self { style, colors: colors.unwrap_or(style.colors()), pics: None }
    }

    /// Fine lines and dots shimmer when they are drawn small and stretched. These styles are cheap enough without.
    pub fn fine(&self) -> bool {
        self.pics.is_none() && matches!(self.style, Style::Glass | Style::Threads | Style::Contours | Style::Dots | Style::City)
    }

    /// The style does not show, but two equal looks have to compare as equal.
    pub fn pictures(p: Pics) -> Self {
        Self { pics: Some(p), ..Self::style(Style::Ribbons, None) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub style: Style,
    /// None = the style's own.
    pub colors: Option<Colors>,
    /// The user's own two pictures are chosen instead of a style, and which ones. None until there are any.
    pub mine: bool,
    pub pair: Option<Pics>,
    /// Another saved pair every day, and the day of the last change as YYYYMMDD.
    pub daily: bool,
    pub pair_day: u32,
    pub charger: bool,
    pub battery: bool,
    pub music: bool,
    pub time: bool,
    /// The same for the user's own pictures. Somebody chose those colours, so it is off until they ask for it.
    pub time_own: bool,
    /// Another song, a device connected, back after a break.
    pub song: bool,
    pub device: bool,
    pub back: bool,
    /// Listen to low, middle and high tones apart. Takes the sound itself and not only its loudness, so it is a choice.
    pub tones: bool,
    pub speed: u32,
    pub power: u32,
    /// How far near and far move against each other with the mouse, in percent. 0 = not at all.
    pub depth: u32,
    /// Do nothing while something runs fullscreen.
    pub games: bool,
    pub gentle: Gentle,
    /// Play even if app windows are open.
    pub over_apps: bool,
    /// Minimize everything at unlock, behind the overlay.
    pub to_desktop: bool,
    /// Look for a newer version every day. Off means Segue goes online only when asked to.
    pub updates: bool,
    /// The user asked for their own wallpapers back.
    pub off: bool,
    /// Keep the lock screen picture in step.
    pub lock: bool,
    /// Which frame the lock screen shows now, empty if none of ours.
    pub lock_key: String,
    /// Windows refused the picture, so the user sets it by hand.
    pub lock_manual: bool,
}

fn file() -> PathBuf {
    log::dir().join("settings.txt")
}

pub fn get() -> Settings {
    Settings::parse(&std::fs::read_to_string(file()).unwrap_or_default())
}

/// Always starts from the file: the settings window is a process of its own, and both sides write.
pub fn change(f: impl FnOnce(&mut Settings)) {
    alone(|| {
        let mut s = get();
        f(&mut s);
        save(&file(), &s.text());
    })
}

/// No other process of ours writes meanwhile.
pub fn alone<T>(f: impl FnOnce() -> T) -> T {
    unsafe {
        let one = CreateMutexW(None, false, w!("Local\\SegueSettings"));
        if let Ok(m) = &one {
            WaitForSingleObject(*m, 2000);
        }
        let r = f();
        if let Ok(m) = one {
            let _ = ReleaseMutex(m);
            let _ = CloseHandle(m);
        }
        r
    }
}

/// Written beside and renamed, so a crash cannot leave half a file.
pub fn save(to: &Path, text: &str) {
    let _ = std::fs::create_dir_all(log::dir());
    let tmp = to.with_extension("tmp");
    if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, to)) {
        log!("cannot save {}: {e}", to.display());
    }
}

/// A saved look. Only the settings window writes these.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub style: Style,
    pub colors: Option<Colors>,
    pub pair: Option<Pics>,
    pub speed: u32,
    pub power: u32,
}

/// In the place of a style's name.
const PICTURES: &str = "pictures";

impl Preset {
    pub fn paint(&self) -> Paint {
        self.pair.map_or(Paint::style(self.style, self.colors), Paint::pictures)
    }

    pub fn is_on(&self, s: &Settings) -> bool {
        self.paint() == s.paint() && (self.speed, self.power) == (s.speed, s.power)
    }

    fn text(&self) -> String {
        let (what, how) = match &self.pair {
            Some(p) => (PICTURES, p.text()),
            None => (self.style.name(), self.colors.as_ref().map(hex).unwrap_or_default()),
        };
        format!("{what}\t{how}\t{}\t{}\t{}\n", self.speed, self.power, self.name.replace(['\t', '\n', '\r'], " "))
    }

    fn parse(line: &str) -> Option<Self> {
        let v: Vec<&str> = line.splitn(5, '\t').collect();
        let [style, colors, speed, power, name] = v[..] else { return None };
        let pair = if style == PICTURES { Some(Pics::parse(colors)?) } else { None };
        Some(Self {
            name: name.trim().into(),
            style: if pair.is_some() { Style::Ribbons } else { Style::every().find(|s| s.name() == style)? },
            colors: if pair.is_some() { None } else { unhex(colors) },
            pair,
            speed: percent(speed, SPEED)?,
            power: percent(power, POWER)?,
        })
    }
}

fn percent(s: &str, r: RangeInclusive<u32>) -> Option<u32> {
    s.parse().ok().map(|n: u32| n.clamp(*r.start(), *r.end()))
}

fn presets_file() -> PathBuf {
    log::dir().join("presets.txt")
}

pub fn presets() -> Vec<Preset> {
    match std::fs::read_to_string(presets_file()) {
        Ok(s) => s.lines().filter_map(Preset::parse).collect(),
        Err(_) => starters(),
    }
}

/// Something to try before the user has saved anything.
pub fn starters() -> Vec<Preset> {
    vec![
        Preset { name: "Ember".into(), style: Style::Blobs, colors: Some([[28, 14, 20], [226, 72, 48], [250, 170, 70], [150, 40, 84]]), pair: None, speed: 80, power: 80 },
        Preset { name: "Lagoon".into(), style: Style::Ribbons, colors: Some([[9, 20, 34], [46, 190, 150], [150, 232, 190], [84, 92, 204]]), pair: None, speed: 100, power: 120 },
        Preset { name: "Paper and ink".into(), style: Style::Ink, colors: None, pair: None, speed: 70, power: 60 },
    ]
}

/// The saved pair after `now`, round and round. None if there is no other.
pub fn next_pair(p: &[Preset], now: Option<Pics>) -> Option<Pics> {
    let all: Vec<Pics> = p.iter().filter_map(|p| p.pair).collect();
    let at = all.iter().position(|p| Some(*p) == now).map_or(0, |i| i + 1);
    all.get(at % all.len().max(1)).copied().filter(|p| Some(*p) != now)
}

pub fn save_presets(p: &[Preset]) {
    save(&presets_file(), &p.iter().map(Preset::text).collect::<String>());
}

fn hex(c: &Colors) -> String {
    c.iter().map(|c| format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2])).collect::<Vec<_>>().join(" ")
}

pub fn unhex(s: &str) -> Option<Colors> {
    let v: Vec<Rgb> = s
        .split_whitespace()
        .filter(|w| w.len() == 6)
        .filter_map(|w| u32::from_str_radix(w, 16).ok())
        .map(|n| [(n >> 16) as u8, (n >> 8) as u8, n as u8])
        .collect();
    v.try_into().ok()
}

impl Settings {
    pub fn paint(&self) -> Paint {
        self.pair.filter(|_| self.mine).map_or(self.fluid(), Paint::pictures)
    }

    /// The chosen style, whether or not pictures take its place.
    pub fn fluid(&self) -> Paint {
        Paint::style(self.style, self.colors)
    }

    pub fn rules(&self) -> crate::unlock::Rules {
        crate::unlock::Rules { games: self.games, over_apps: self.over_apps, to_desktop: self.to_desktop }
    }

    /// Whether the light follows the time of day on what is shown.
    pub fn daylight(&self, pictures: bool) -> bool {
        if pictures { self.time_own } else { self.time }
    }

    pub fn motion(&self) -> Motion {
        Motion { speed: self.speed as f64 / 100.0, power: self.power as f64 / 100.0 }
    }

    fn text(&self) -> String {
        format!(
            "style={}\ncolors={}\nmine={}\npair={}\ndaily={}\npair_day={}\ncharger={}\nbattery={}\nmusic={}\ntime={}\ntime_own={}\nsong={}\ndevice={}\nback={}\ntones={}\nspeed={}\npower={}\ndepth={}\ngames={}\ngentle={}\nover_apps={}\nto_desktop={}\nupdates={}\noff={}\nlock={}\nlock_key={}\nlock_manual={}\n",
            self.style.name(),
            self.colors.as_ref().map(hex).unwrap_or_default(),
            self.mine,
            self.pair.map(|p| p.text()).unwrap_or_default(),
            self.daily,
            self.pair_day,
            self.charger,
            self.battery,
            self.music,
            self.time,
            self.time_own,
            self.song,
            self.device,
            self.back,
            self.tones,
            self.speed,
            self.power,
            self.depth,
            self.games,
            self.gentle.name(),
            self.over_apps,
            self.to_desktop,
            self.updates,
            self.off,
            self.lock,
            self.lock_key,
            self.lock_manual,
        )
    }

    /// Anything missing or unreadable keeps its default.
    pub fn parse(text: &str) -> Self {
        let get = |k: &str| text.lines().filter_map(|l| l.split_once('=')).find(|(a, _)| a.trim() == k).map(|(_, v)| v.trim());
        let on = |k: &str, d: bool| get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
        Self {
            style: Style::every().find(|s| Some(s.name()) == get("style")).unwrap_or(Style::Ribbons),
            colors: get("colors").and_then(unhex),
            mine: on("mine", false),
            pair: get("pair").and_then(Pics::parse),
            daily: on("daily", false),
            pair_day: get("pair_day").and_then(|v| v.parse().ok()).unwrap_or(0),
            charger: on("charger", true),
            battery: on("battery", true),
            music: on("music", true),
            time: on("time", true),
            time_own: on("time_own", false),
            song: on("song", true),
            device: on("device", true),
            back: on("back", true),
            tones: on("tones", false),
            speed: get("speed").and_then(|v| percent(v, SPEED)).unwrap_or(100),
            power: get("power").and_then(|v| percent(v, POWER)).unwrap_or(100),
            depth: get("depth").and_then(|v| percent(v, DEPTH)).unwrap_or(0),
            games: on("games", true),
            gentle: Gentle::ALL.into_iter().find(|g| Some(g.name()) == get("gentle")).unwrap_or(Gentle::Auto),
            over_apps: on("over_apps", false),
            to_desktop: on("to_desktop", false),
            updates: on("updates", false),
            off: on("off", false),
            lock: on("lock", true),
            lock_key: get("lock_key").unwrap_or_default().into(),
            lock_manual: on("lock_manual", false),
        }
    }
}

/// Names one exact lock frame: anything that changes a pixel is in here.
pub fn frame_key(p: &Paint, size: (u32, u32), time: crate::engine::Daytime) -> String {
    let what = match p.pics {
        Some(p) => format!("{PICTURES} {}", p.a.text()), // the other one is never seen there
        None => format!("{} {}", p.style.name(), hex(&p.colors)),
    };
    format!("{} {what} {}x{} {}", env!("CARGO_PKG_VERSION"), size.0, size.1, time.name())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Daytime;
    use crate::pair::Pic;

    #[test]
    fn survives_a_round_trip_and_rubbish() {
        let d = Settings::parse("");
        assert!(d.charger && d.battery && d.music && d.time && d.lock && d.colors.is_none());
        assert!(d.song && d.device && d.back && !d.tones && !d.time_own, "nothing listens to the sound or changes the user's colours unasked");
        assert_eq!(d.depth, 0, "the mouse moves nothing unasked");
        assert!(!d.over_apps && !d.to_desktop && d.gentle == Gentle::Auto);
        let s = Settings { style: Style::Ink, colors: Some(Style::Blobs.colors()), music: false, time_own: true, song: false, device: false, back: false, tones: true, speed: 60, power: 200, depth: 40, games: false, gentle: Gentle::On, over_apps: true, to_desktop: true, off: true, lock_key: "a b".into(), lock_manual: true, ..d.clone() };
        assert_eq!(Settings::parse(&s.text()), s);
        assert_eq!(Settings::parse("style=nope\ncolors=12 zz\nmusic=maybe\n\n=\nlock"), d);
    }

    #[test]
    fn presets_survive_a_round_trip_and_rubbish() {
        let p = Preset { name: "Zoë's \t look".into(), style: Style::Ink, colors: None, pair: None, speed: 90, power: 150 };
        let q = Preset { name: "Zoë's   look".into(), ..p.clone() };
        assert_eq!(Preset::parse(p.text().trim_end_matches('\n')), Some(q));
        let c = Preset { name: "c".into(), colors: Some(Style::Blobs.colors()), ..p };
        assert_eq!(Preset::parse(c.text().trim_end()), Some(c));
        for bad in ["", "ink", "ink\t\tfast\t100\tx", "water\t\t100\t100\tx"] {
            assert_eq!(Preset::parse(bad), None);
        }
        let two = Pics::parse("00000000000000ff.50 0123456789abcdef.0 silk").unwrap();
        let w = Preset { name: "Mine".into(), style: Style::Ribbons, colors: None, pair: Some(two), speed: 100, power: 100 };
        assert_eq!(Preset::parse(w.text().trim_end()), Some(w.clone()));
        for bad in ["pictures\t\t100\t100\tx", "pictures\tff.50 ff.101 auto\t100\t100\tx", "pictures\tff.50 zz.1 auto\t100\t100\tx"] {
            assert_eq!(Preset::parse(bad), None);
        }
        let s = Settings { mine: true, pair: Some(two), daily: true, pair_day: 20270102, ..Settings::parse("") };
        assert_eq!(Settings::parse(&s.text()), s);
        assert!(w.is_on(&s) && !w.is_on(&Settings { mine: false, ..s.clone() }));
        assert_eq!(Settings { pair: None, ..s }.paint(), Settings::parse("").paint(), "nothing chosen yet");
        assert_eq!(Settings::parse("speed=5\npower=900").speed, 60);
        assert_eq!(Settings::parse("speed=5\npower=900").power, 200);
    }

    #[test]
    fn a_pair_a_day_goes_round() {
        let pair = |n: u64| Pics { a: Pic { id: n, pos: 50 }, b: Pic { id: n + 1, pos: 50 }, turn: None, marks: Default::default() };
        let mut all = starters();
        assert_eq!(next_pair(&all, None), None);
        all.push(Preset { pair: Some(pair(1)), ..all[0].clone() });
        assert_eq!((next_pair(&all, None), next_pair(&all, Some(pair(1)))), (Some(pair(1)), None), "one is not enough");
        all.insert(1, Preset { pair: Some(pair(5)), ..all[0].clone() });
        assert_eq!([Some(pair(5)), Some(pair(1)), Some(pair(9))].map(|p| next_pair(&all, p)), [Some(pair(1)), Some(pair(5)), Some(pair(5))]);
    }

    #[test]
    fn frame_key_ends_in_the_daytime() {
        let k = frame_key(&Settings::parse("").paint(), (1920, 1080), Daytime::Dusk);
        assert!(k.ends_with("1920x1080 dusk"), "{k}");
    }
}
