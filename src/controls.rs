//! What is in the settings window and where. No Windows calls: one list of items drives drawing,
//! the mouse, the keyboard and screen readers, so they cannot disagree.
//! Lengths are in window units; the window scales them to the screen.
use crate::pair::Turn;
use crate::settings::{Gentle, Preset, Rgb, Settings, DEPTH, POWER, SPEED};

pub const W: f32 = 1190.0;
pub const H: f32 = 752.0;
pub const VIEW: R = R::new(20.0, 4.0, 768.0, 432.0);
/// Where presets may show. Wider than the tiles, for the ring around a chosen one.
pub const STRIP: R = R::new(16.0, 524.0, 776.0, 112.0);
/// Message bar, on the lower edge of the preview.
pub const INFO: R = R::new(32.0, VIEW.y + VIEW.h - 60.0, 744.0, 48.0);
pub const DIALOG: R = R::new((W - 440.0) / 2.0, 230.0, 440.0, 208.0);
const TILE: (f32, f32) = (132.0, 74.0);
const STEP: f32 = TILE.0 + 12.0;
const SIDE: f32 = 808.0;
const SIDE_W: f32 = 362.0;
pub const NAME_MAX: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl R {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    /// Smaller by `d` on every side; negative grows.
    pub fn inset(&self, d: f32) -> Self {
        Self::new(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
    pub fn cut(&self, o: &R) -> Self {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Self::new(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Id {
    Play,
    Full,
    Save,
    Preset(usize),
    Delete(usize),
    Name,
    /// The style and colours in use, the page with all built-in looks, and the user's own pictures.
    Look,
    Library,
    Mine,
    Color(usize),
    Photo,
    Own,
    Speed,
    Power,
    /// Near and far move with the mouse.
    Depth,
    Charger,
    Battery,
    Music,
    Time,
    /// The page with everything Segue reacts to, the reactions only found there, and trying one of them out.
    React,
    Tones,
    Song,
    Device,
    Return,
    Try(usize),
    Lock,
    Startup,
    Games,
    OverApps,
    ToDesktop,
    Gentle(usize),
    /// 0 = lock screen, 1 = desktop.
    Slot(usize),
    /// Which part of that picture shows.
    Pos(usize),
    Swap,
    /// 0 = whichever suits, then as in `Turn::ALL`.
    Turn(usize),
    /// Show and correct which thing in one picture is which in the other. Open: the two pictures, the things found in
    /// them (as in `Dot::id`), and forgetting what the user said.
    Tie,
    Ground(usize),
    Spot(usize),
    Untie,
    Tied,
    Daily,
    Restore,
    Shade,
    Hue,
    Hex,
    Done,
    Info,
    Yes,
    No,
    // On the Library page
    Back,
    Find,
    Surprise,
    /// 0 = all, then as in `Style::ALL`, then `shelf::SCENES`.
    Only(usize),
    /// As in `shelf::TONES`.
    Tone(usize),
    /// As in `library::TINTS`.
    Tint(usize),
    /// Only favourites.
    Loved,
    /// A built-in look, and its heart.
    Shelf(usize),
    Heart(usize),
    Clear,
    Scroll,
    // The page about updates, help and uninstalling
    About,
    Update,
    /// Look for updates every day.
    Updates,
    /// As in `panel::PAGES`.
    Page(usize),
    /// Uninstalling also deletes the settings.
    Purge,
    Uninstall,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Optional icon in front of the label. `main` = accent coloured.
    Button { icon: Option<char>, main: bool },
    /// Icon only; the name is for screen readers.
    Icon(char),
    /// Picture that can be chosen. The label is drawn below it.
    Tile { on: bool },
    /// Place for one of the user's pictures.
    Slot,
    Swatch(Rgb),
    Toggle(bool),
    /// Percent: value, lowest, highest.
    Slider(u32, u32, u32),
    Hue(f32),
    /// One of a few side by side, of which one is chosen.
    Choice(bool),
    /// Saturation and brightness.
    Shade(f32, f32),
    Edit,
    /// A colour to look for, and whether it is chosen.
    Tint(Rgb, bool),
    Heart(bool),
    /// Upright, in percent.
    Scroll(u32),
    /// A picture to point into.
    Ground,
    /// A thing in it, and the number it shares with its partner.
    Spot(Option<usize>),
}

/// A thing found in one of the user's pictures.
#[derive(Clone, Debug, PartialEq)]
pub struct Dot {
    pub side: usize,
    /// Which of the things in that picture.
    pub n: usize,
    pub x: f32,
    pub y: f32,
    pub pair: Option<usize>,
    pub name: String,
}

impl Dot {
    pub fn id(&self) -> Id {
        Id::Spot(self.side * 8 + self.n)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: Id,
    pub r: R,
    pub kind: Kind,
    pub name: String,
    pub enabled: bool,
}

/// Everything the layout depends on.
pub struct Model<'a> {
    pub set: &'a Settings,
    pub startup: bool,
    pub presets: &'a [Preset],
    /// How far the presets are scrolled.
    pub scroll: f32,
    /// What the chosen style and colours are called.
    pub look: &'a str,
    /// Preset whose name is being typed.
    pub naming: Option<usize>,
    /// Colour being picked: which, hue 0..360, saturation, brightness.
    pub pick: Option<(usize, [f32; 3])>,
    /// Question on top of everything, by the word on its first button.
    pub dialog: Option<&'a str>,
    /// A newer version is waiting.
    pub update: bool,
    /// Text of the button on the message bar, if one is up.
    pub info: Option<&'a str>,
    pub can_play: bool,
    /// In safe mode nothing can play on the screen.
    pub safe: bool,
    /// Whether the picture in each slot sticks out over the screen, so its position matters.
    pub room: [bool; 2],
    /// There is something to tie together, and what was found, if the user is at it.
    pub can_tie: bool,
    pub tie: Option<&'a [Dot]>,
    /// Everything Segue reacts to takes the place of the settings on the right.
    pub react: bool,
}

/// The two pictures side by side, over the preview and of the same shape.
pub fn ground(i: usize) -> R {
    let w = 362.0;
    R::new([VIEW.x + 14.0, VIEW.right() - 14.0 - w][i.min(1)], VIEW.y + 84.0, w, w * VIEW.h / VIEW.w)
}

pub const GENTLES: [&str; 3] = ["Auto", "On", "Off"];
pub const SLOTS: [&str; 2] = ["Lock screen", "Desktop"];
pub const TURNS: [&str; 12] = ["Auto", "Melt", "Ink", "Silk", "Ripple", "Depth", "Match", "Travel", "Flight", "Shape", "Glow", "Strokes"];
const COLORS: [&str; 4] = ["Background", "Colour 1", "Colour 2", "Colour 3"];

pub fn turn_word(t: Turn) -> &'static str {
    TURNS[t as usize + 1]
}

/// With the user's own pictures there are no colours to choose.
pub fn headings(mine: bool, react: bool) -> Vec<(&'static str, f32, f32)> {
    let mut v = vec![("Presets", 20.0, 500.0), ("When I unlock", 20.0, 648.0)];
    if react {
        v.push(("React to", SIDE + 44.0, 10.0));
        return v;
    }
    v.extend([("Style", SIDE, 4.0), ("General", SIDE, 490.0)]);
    v.extend_from_slice(if mine { &[("Pictures", SIDE, 140.0), ("Motion", SIDE, 376.0)] } else { &[("Colours", SIDE, 140.0), ("Motion", SIDE, 238.0), ("React to", SIDE, 364.0)] });
    v
}

/// What is said about the pictures, right of their heading.
pub const REMARK: R = R::new(SIDE + 82.0, 140.0, SIDE_W - 82.0, 20.0);

const fn motion(mine: bool) -> f32 {
    if mine { 402.0 } else { 266.0 }
}
/// The transitions take a line more than the colours, so these two move closer together.
const fn motion_row(mine: bool) -> f32 {
    if mine { 37.0 } else { ROW }
}
/// What is said below the preview, on the right.
pub const NOTE: R = R::new(500.0, 446.0, 288.0, 36.0);

const ROW: f32 = 41.0;
/// Everything Segue reacts to, in the order of the page about it.
pub const REACTIONS: [(Id, &str); 8] = [
    (Id::Charger, "Charger"),
    (Id::Battery, "Low battery"),
    (Id::Music, "Music"),
    (Id::Tones, "Bass and treble apart"),
    (Id::Time, "Time of day"),
    (Id::Song, "Next song"),
    (Id::Device, "New device"),
    (Id::Return, "Coming back"),
];
const LIST: f32 = 48.0;
const TALL: f32 = 58.0;
const FORCE: f32 = LIST + 8.0 * TALL + 14.0;
/// What is said about depth and about listening to the sound, at the end of that page.
pub const DEEP: R = R::new(SIDE, FORCE + 2.0 * ROW + 8.0, SIDE_W, 50.0);
pub const LISTENS: R = R::new(SIDE, FORCE + 2.0 * ROW + 62.0, SIDE_W, 76.0);
/// Cards behind the settings, and the lines that part their rows.
const UNLOCK: R = R::new(20.0, 676.0, 768.0, 58.0);
pub const GENTLE: R = R::new(SIDE, 518.0 + 3.0 * ROW, SIDE_W, 58.0);
pub fn cards(mine: bool, react: bool) -> Vec<R> {
    if react {
        return vec![UNLOCK, R::new(SIDE, LIST, SIDE_W, REACTIONS.len() as f32 * TALL), R::new(SIDE, FORCE, SIDE_W, 2.0 * ROW)];
    }
    let mut v = vec![UNLOCK, R::new(SIDE, 518.0, SIDE_W, 3.0 * ROW + GENTLE.h)];
    v.extend(if mine { vec![R::new(SIDE, 168.0, SIDE_W, 196.0), R::new(SIDE, motion(true), SIDE_W, 2.0 * motion_row(true))] } else { vec![R::new(SIDE, 392.0, SIDE_W, 2.0 * ROW), R::new(SIDE, 168.0, SIDE_W, 54.0), R::new(SIDE, 266.0, SIDE_W, 2.0 * ROW)] });
    v
}

pub fn lines(mine: bool, react: bool) -> Vec<R> {
    let across = |y| R::new(SIDE, y, SIDE_W, 1.0);
    let mut v = vec![R::new(UNLOCK.x + UNLOCK.w / 2.0, UNLOCK.y, 1.0, UNLOCK.h)];
    if react {
        v.extend((1..REACTIONS.len()).map(|i| across(LIST + i as f32 * TALL)));
        v.push(across(FORCE + ROW));
        return v;
    }
    v.push(across(motion(mine) + motion_row(mine)));
    v.extend((1..4).map(|i| across(518.0 + i as f32 * ROW)));
    if !mine {
        v.extend([R::new(SIDE + 50.0, 185.0, 1.0, 20.0), across(392.0 + ROW), R::new(SIDE + SIDE_W / 2.0, 392.0, 1.0, 2.0 * ROW)]);
    }
    v
}

pub fn slot(i: usize) -> R {
    R::new([SIDE + 12.0, SIDE + SIDE_W - 12.0 - TILE.0][i.min(1)], 180.0, TILE.0, TILE.1)
}

/// Where a picture of this size lies if it covers `r` and `pos` percent of what sticks out are cut off on the left or top.
pub fn spread(r: &R, (w, h): (f32, f32), pos: u32) -> R {
    let k = (r.w / w).max(r.h / h);
    let at = pos as f32 / 100.0;
    R::new(r.x - (w * k - r.w) * at, r.y - (h * k - r.h) * at, w * k, h * k)
}

/// What a switch does, for those whose name does not say it all. Drawn below the name, read out by screen readers.
pub fn note(id: Id) -> Option<&'static str> {
    match id {
        Id::OverApps => Some("Off: it plays only where no window is open"),
        Id::ToDesktop => Some("Minimizes all windows behind the animation"),
        Id::Slot(_) => Some("Press to choose a picture, or drop one here. Several see-through PNG files at once become its layers, by name, the first at the back"),
        Id::Turn(0) => Some("Picks the one that suits the two pictures"),
        Id::Turn(6) => Some("Moves shapes both pictures have in common. For two pictures of the same scene"),
        Id::Turn(7) => Some("Moves the things both pictures show to their new places, as if a camera moved. For a new view of the same things"),
        Id::Turn(8) => Some("Flies through the first picture into the second"),
        Id::Turn(9) => Some("The main shape of one picture becomes that of the other"),
        Id::Turn(10) => Some("The first picture sinks into its glow, and that lights up the second"),
        Id::Turn(11) => Some("The first picture breaks into brush strokes that settle as the second"),
        Id::Tie => Some("Shows which thing in one picture is which in the other, and lets you change it"),
        Id::Ground(_) => Some("Arrow keys move the pointer, Enter picks the spot. Then do the same in the other picture"),
        Id::Spot(_) => Some("Press, then press the same thing in the other picture"),
        Id::Charger => Some("Light rises, or sinks when unplugged"),
        Id::Battery => Some("Calmer and paler while it lasts"),
        Id::Music => Some("Moves and glows with the beat"),
        Id::Tones => Some("Listens to the sound, keeps nothing"),
        Id::Time => Some("Warm at dusk, dimmer at night"),
        Id::Song => Some("Glides once to the side"),
        Id::Device => Some("A glint for USB and headphones"),
        Id::Return => Some("Wakes up after a minute or more"),
        Id::Depth => Some("Near and far shift against each other when the mouse moves over the desktop"),
        Id::React => Some("All reactions, each with a switch, and a way to try it"),
        Id::Library => Some("Many more styles and colours to choose from"),
        Id::Heart(_) => Some("Keeps this look among your favourites"),
        Id::Updates => Some("When off, Segue looks only when you press the button above"),
        Id::Purge => Some("Settings, presets, favourites and copies of your pictures"),
        Id::Daily => Some("Needs two or more saved pairs"),
        _ => None,
    }
}

/// Label below a tile.
pub fn caption(tile: &R) -> R {
    R::new(tile.x, tile.bottom() + 8.0, tile.w, 16.0)
}

/// Rail and knob centre of a slider.
pub fn rail(r: &R) -> R {
    R::new(r.x + 10.0, r.y + r.h / 2.0 - 2.0, r.w - 20.0, 4.0)
}

pub fn flyout(which: usize) -> R {
    R::new((swatch(which).x - 8.0).min(W - 284.0), swatch(which).bottom() + 10.0, 264.0, 260.0)
}

fn swatch(i: usize) -> R {
    R::new([820.0, 867.0, 905.0, 943.0][i.min(3)], 179.0, 32.0, 32.0)
}

pub fn max_scroll(presets: usize) -> f32 {
    ((presets + 1) as f32 * STEP - 12.0 - 768.0).max(0.0)
}

/// Scroll position that brings preset `i` into view.
pub fn scroll_to(i: usize, now: f32, presets: usize) -> f32 {
    let x = (i + 1) as f32 * STEP;
    now.clamp((x + TILE.0 - 768.0).max(0.0), x).min(max_scroll(presets))
}

pub fn dialog(yes: &str) -> Vec<Item> {
    let button = |id, x, main, name: &str| Item { id, r: R::new(DIALOG.x + x, DIALOG.bottom() - 56.0, 192.0, 32.0), kind: Kind::Button { icon: None, main }, name: name.into(), enabled: true };
    vec![button(Id::Yes, 24.0, true, yes), button(Id::No, 224.0, false, "Cancel")]
}

/// In keyboard order. While a dialog is up there is nothing else.
pub fn items(m: &Model) -> Vec<Item> {
    if let Some(yes) = m.dialog {
        return dialog(yes);
    }
    let mut v = vec![];
    let mut add = |id, r, kind, name: &str, enabled| v.push(Item { id, r, kind, name: name.into(), enabled });
    let text = |main| Kind::Button { icon: None, main };
    add(Id::Play, R::new(20.0, 448.0, 124.0, 32.0), Kind::Button { icon: Some('\u{E768}'), main: true }, "Play unlock", m.can_play);
    add(Id::Full, R::new(152.0, 448.0, 210.0, 32.0), Kind::Button { icon: Some('\u{E740}'), main: false }, "Play on the whole screen", m.can_play && !m.set.off && !m.safe);
    if m.set.mine {
        add(Id::Tie, R::new(370.0, 448.0, 118.0, 32.0), Kind::Button { icon: Some('\u{E71B}'), main: false }, "Link things", m.can_tie);
    }
    if let Some(dots) = m.tie {
        for i in 0..2 {
            add(Id::Ground(i), ground(i), Kind::Ground, ["Point into the lock screen picture", "Point into the desktop picture"][i], true);
            for d in dots.iter().filter(|d| d.side == i) {
                add(d.id(), R::new(d.x - 11.0, d.y - 11.0, 22.0, 22.0), Kind::Spot(d.pair), &d.name, true);
            }
        }
        add(Id::Untie, R::new(VIEW.right() - 194.0, VIEW.y + 16.0, 96.0, 32.0), text(false), "Start over", m.set.pair.is_some_and(|p| p.marks[0].is_some()));
        add(Id::Tied, R::new(VIEW.right() - 90.0, VIEW.y + 16.0, 76.0, 32.0), text(true), "Done", true);
    }

    let tile = |i: usize| R::new(20.0 + i as f32 * STEP - m.scroll, 528.0, TILE.0, TILE.1);
    add(Id::Save, tile(0), Kind::Tile { on: false }, "Save current look", true);
    for (i, p) in m.presets.iter().enumerate() {
        let r = tile(i + 1);
        add(Id::Preset(i), r, Kind::Tile { on: p.is_on(m.set) }, &p.name, true);
        if m.naming == Some(i) {
            add(Id::Name, R::new(r.x, r.bottom() + 5.0, r.w, 24.0), Kind::Edit, "Preset name", true);
        }
        add(Id::Delete(i), R::new(r.right() - 28.0, r.y + 4.0, 24.0, 24.0), Kind::Icon('\u{E74D}'), &format!("Delete {}", p.name), true);
    }

    for (i, (id, n, on)) in [(Id::OverApps, "Play over open apps", m.set.over_apps), (Id::ToDesktop, "Always open to the desktop", m.set.to_desktop)].into_iter().enumerate() {
        let w = UNLOCK.w / 2.0;
        add(id, R::new(UNLOCK.x + i as f32 * w, UNLOCK.y, w, UNLOCK.h), Kind::Toggle(on), n, true);
    }

    let mine = m.set.mine;
    let pairs = m.presets.iter().filter(|p| p.pair.is_some()).count();
    if mine || pairs > 0 {
        add(Id::Daily, R::new(528.0, 493.0, 274.0, 32.0), Kind::Toggle(m.set.daily), "Another saved pair every day", mine && pairs > 1);
    }

    let s = m.set;
    if m.react {
        add(Id::Back, R::new(SIDE, 4.0, 32.0, 32.0), Kind::Icon('\u{E72B}'), "Back to settings", true);
        for (i, (id, n)) in REACTIONS.into_iter().enumerate() {
            let r = R::new(SIDE, LIST + i as f32 * TALL, SIDE_W - 72.0, TALL);
            add(id, r, Kind::Toggle(reacts(s, id)), n, id != Id::Tones || s.music);
            add(Id::Try(i), R::new(r.right(), r.y + 13.0, 58.0, 32.0), text(false), &format!("Try {}", n.to_lowercase()), m.can_play);
        }
        add(Id::Power, R::new(SIDE + 88.0, FORCE, 208.0, ROW), Kind::Slider(s.power, *POWER.start(), *POWER.end()), "Intensity", true);
        add(Id::Depth, R::new(SIDE + 88.0, FORCE + ROW, 208.0, ROW), Kind::Slider(s.depth, *DEPTH.start(), *DEPTH.end()), "Depth", true);
        if let Some(b) = m.info {
            v.push(info_item(&INFO, b));
        }
        return v;
    }
    let w = (SIDE_W - 24.0) / 3.0;
    for (i, (id, n, on)) in [(Id::Look, m.look, !mine), (Id::Library, "Library", false), (Id::Mine, "My pictures", mine)].into_iter().enumerate() {
        add(id, R::new(SIDE + i as f32 * (w + 12.0), 34.0, w, 63.0), Kind::Tile { on }, n, true);
    }
    if mine {
        for i in 0..2 {
            let (r, of) = (slot(i), ["lock screen", "desktop"][i]);
            add(Id::Slot(i), r, Kind::Slot, &format!("Picture for the {of}"), true);
            if i == 0 {
                add(Id::Swap, R::new(SIDE + (SIDE_W - 32.0) / 2.0, r.y + (r.h - 32.0) / 2.0, 32.0, 32.0), Kind::Icon('\u{E8AB}'), "Swap the two pictures", m.set.pair.is_some());
            }
        }
        for i in 0..2 {
            let pos = m.set.pair.map_or(50, |p| [p.a, p.b][i].pos);
            add(Id::Pos(i), R::new(slot(i).x - 6.0, 276.0, TILE.0 + 12.0, 22.0), Kind::Slider(pos, 0, 100), &format!("Position of the {} picture", ["lock screen", "desktop"][i]), m.set.pair.is_some() && m.room[i]);
        }
        let now = m.set.pair.map(|p| p.turn.map_or(0, |t| t as usize + 1));
        for (i, n) in TURNS.into_iter().enumerate() {
            add(Id::Turn(i), R::new(SIDE + 13.0 + (i % 6) as f32 * 56.0, 302.0 + (i / 6) as f32 * 27.0, 56.0, 27.0), Kind::Choice(now == Some(i)), n, now.is_some());
        }
    }
    let colors = m.set.paint().colors;
    for (i, n) in COLORS.into_iter().enumerate().filter(|_| !mine) {
        add(Id::Color(i), swatch(i), Kind::Swatch(colors[i]), n, true);
        if let Some((_, [h, s, b])) = m.pick.filter(|p| p.0 == i) {
            // Right after its swatch, so Tab leads into it.
            let f = flyout(i).inset(12.0);
            add(Id::Shade, R::new(f.x, f.y, f.w, 160.0), Kind::Shade(s, b), "Saturation and brightness", true);
            add(Id::Hue, R::new(f.x, f.y + 172.0, f.w, 20.0), Kind::Hue(h), "Hue", true);
            add(Id::Hex, R::new(f.x, f.y + 204.0, 92.0, 32.0), Kind::Edit, "Hex colour", true);
            add(Id::Done, R::new(f.right() - 64.0, f.y + 204.0, 64.0, 32.0), text(false), "Done", true);
        }
    }
    if !mine {
        add(Id::Photo, R::new(985.0, 179.0, 135.0, 32.0), Kind::Button { icon: Some('\u{E91B}'), main: false }, "From a photo", true);
        add(Id::Own, R::new(1126.0, 179.0, 32.0, 32.0), Kind::Icon('\u{E7A7}'), "Back to the style's own colours", m.set.colors.is_some());
    }

    let slider = |i: f32| R::new(SIDE + 88.0, motion(mine) + i * motion_row(mine), 208.0, motion_row(mine));
    add(Id::Speed, slider(0.0), Kind::Slider(m.set.speed, *SPEED.start(), *SPEED.end()), "Speed", true);
    add(Id::Power, slider(1.0), Kind::Slider(m.set.power, *POWER.start(), *POWER.end()), "Intensity", true);

    add(Id::React, R::new(SIDE + SIDE_W - 116.0, if mine { 369.0 } else { 356.0 }, 116.0, 28.0), Kind::Button { icon: Some('\u{E945}'), main: false }, "Reactions", true);
    let half = SIDE_W / 2.0;
    for (i, (id, n)) in REACTIONS.into_iter().filter(|r| matches!(r.0, Id::Charger | Id::Battery | Id::Music | Id::Time)).enumerate().filter(|_| !mine) {
        add(id, R::new(SIDE + (i % 2) as f32 * half, 392.0 + (i / 2) as f32 * ROW, half, ROW), Kind::Toggle(reacts(s, id)), n, true);
    }
    for (i, (id, n, on)) in [(Id::Lock, "Use on the lock screen", s.lock), (Id::Startup, "Start with Windows", m.startup), (Id::Games, "Pause in games", s.games)].into_iter().enumerate() {
        add(id, R::new(SIDE, 518.0 + i as f32 * ROW, SIDE_W, ROW), Kind::Toggle(on), n, true);
    }
    for (i, g) in Gentle::ALL.into_iter().enumerate() {
        let w = 48.0;
        add(Id::Gentle(i), R::new(GENTLE.right() - 14.0 - (3 - i) as f32 * w, GENTLE.y + 13.0, w, 32.0), Kind::Choice(s.gentle == g), GENTLES[i], true);
    }
    add(Id::Restore, R::new(SIDE, 710.0, 218.0, 32.0), text(false), "Restore my original wallpapers", !s.off);
    let (icon, name) = if m.update { ('\u{E896}', "Update") } else { ('\u{E946}', "About") };
    add(Id::About, R::new(SIDE + 230.0, 710.0, SIDE_W - 230.0, 32.0), Kind::Button { icon: Some(icon), main: m.update }, name, true);
    if let Some(b) = m.info {
        v.push(info_item(&INFO, b));
    }
    v
}

/// Whether the switch of a reaction is on.
fn reacts(s: &Settings, id: Id) -> bool {
    match id {
        Id::Charger => s.charger,
        Id::Battery => s.battery,
        Id::Music => s.music,
        Id::Tones => s.tones,
        Id::Time => s.daylight(s.mine),
        Id::Song => s.song,
        Id::Device => s.device,
        _ => s.back,
    }
}

/// The button on a message bar.
pub fn info_item(bar: &R, label: &str) -> Item {
    let w = 24.0 + 7.5 * label.chars().count() as f32;
    Item { id: Id::Info, r: R::new(bar.right() - 8.0 - w, bar.y + 8.0, w, 32.0), kind: Kind::Button { icon: None, main: false }, name: label.into(), enabled: true }
}

/// Part of an item that can be seen and clicked.
pub fn seen(i: &Item) -> R {
    match i.id {
        Id::Save | Id::Preset(_) | Id::Delete(_) | Id::Name => i.r.cut(&STRIP),
        Id::Shelf(_) | Id::Heart(_) => i.r.cut(&crate::shelf::VIEW),
        _ => i.r,
    }
}

/// The item under the mouse. Later ones lie on top. `info`: where the message bar is, if one is up.
pub fn hit(v: &[Item], x: f32, y: f32, pick: Option<usize>, info: Option<R>) -> Option<Id> {
    let over = |i: &&Item| seen(i).has(x, y);
    if pick.is_some_and(|p| flyout(p).has(x, y)) {
        return v.iter().filter(|i| matches!(i.id, Id::Shade | Id::Hue | Id::Hex | Id::Done)).find(over).map(|i| i.id);
    }
    if info.is_some_and(|r| r.has(x, y)) {
        return v.iter().filter(|i| i.id == Id::Info).find(over).map(|i| i.id);
    }
    v.iter().rev().find(over).map(|i| i.id)
}

/// Hue 0..360, saturation and brightness 0..1.
pub fn to_hsv(c: Rgb) -> [f32; 3] {
    let [r, g, b] = c.map(|v| v as f32 / 255.0);
    let top = r.max(g).max(b);
    let d = top - r.min(g).min(b);
    let h = if d == 0.0 {
        0.0
    } else if top == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if top == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h * 60.0, if top > 0.0 { d / top } else { 0.0 }, top]
}

pub fn to_rgb([h, s, v]: [f32; 3]) -> Rgb {
    [5.0, 3.0, 1.0].map(|n: f32| {
        let k = (n + h / 60.0).rem_euclid(6.0);
        (255.0 * (v - v * s * k.min(4.0 - k).clamp(0.0, 1.0))).round() as u8
    })
}

pub fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

pub fn unhex(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(s, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// One line of text being typed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    text: Vec<char>,
    pub caret: usize,
    /// Other end of the selection.
    pub anchor: usize,
    max: usize,
}

impl Edit {
    /// Everything selected, so typing replaces it.
    pub fn new(s: &str, max: usize) -> Self {
        let text: Vec<char> = s.chars().take(max).collect();
        Self { caret: text.len(), anchor: 0, text, max }
    }
    pub fn text(&self) -> String {
        self.text.iter().collect()
    }
    pub fn len(&self) -> usize {
        self.text.len()
    }
    pub fn range(&self) -> std::ops::Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }
    pub fn selected(&self) -> String {
        self.text[self.range()].iter().collect()
    }
    /// Put `s` where the selection is.
    pub fn insert(&mut self, s: &str) {
        let r = self.range();
        let room = self.max - (self.text.len() - r.len());
        let new: Vec<char> = s.chars().filter(|c| !c.is_control()).take(room).collect();
        self.caret = r.start + new.len();
        self.anchor = self.caret;
        self.text.splice(r, new);
    }
    pub fn delete(&mut self, back: bool) {
        if self.range().is_empty() {
            self.anchor = if back { self.caret.saturating_sub(1) } else { (self.caret + 1).min(self.len()) };
        }
        self.insert("");
    }
    pub fn go(&mut self, to: usize, select: bool) {
        self.caret = to.min(self.len());
        if !select {
            self.anchor = self.caret;
        }
    }
    pub fn step(&mut self, right: bool, select: bool) {
        let r = self.range();
        let to = match (right, select || r.is_empty()) {
            (true, true) => self.caret + 1,
            (false, true) => self.caret.saturating_sub(1),
            (true, false) => r.end,
            (false, false) => r.start,
        };
        self.go(to, select);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pair::Pics;
    use crate::settings::Style;

    fn overlap(a: &R, b: &R) -> bool {
        let c = a.cut(b);
        c.w > 0.5 && c.h > 0.5
    }

    #[test]
    fn everything_fits_and_nothing_overlaps() {
        let mut set = Settings::parse("");
        set.colors = Some(Style::Ink.colors());
        let presets = crate::settings::starters();
        let m = |pick, dialog, naming, info| Model { set: &set, startup: true, presets: &presets, scroll: 0.0, look: "Harbour", naming, pick, dialog, info, can_play: true, safe: false, room: [true; 2], update: false, can_tie: true, tie: None, react: false };
        let pictures = Settings { mine: true, pair: Pics::parse("1.50 2.50 silk"), ..set.clone() };
        for (set, react) in [(&set, false), (&pictures, false), (&set, true), (&pictures, true)] {
            let plain = items(&Model { set, react, ..m(None, None, Some(1), None) });
            for (n, a) in plain.iter().enumerate() {
                assert!(a.r.x >= 0.0 && a.r.y >= 0.0 && a.r.right() <= W && a.r.bottom() <= H, "{a:?} is inside");
                assert!(!a.name.is_empty());
                for b in &plain[n + 1..] {
                    let on_tile = matches!((a.id, b.id), (Id::Preset(i), Id::Delete(j)) if i == j);
                    assert!(on_tile || !overlap(&a.r, &b.r), "{a:?} {b:?}");
                }
                assert_eq!(hit(&plain, a.r.x + 2.0, a.r.y + 2.0, None, None), Some(a.id));
            }
            for r in if react { vec![NOTE, DEEP, LISTENS] } else { vec![NOTE, REMARK] } {
                assert!(r.bottom() <= H);
                assert!(plain.iter().all(|a| !overlap(&a.r, &r)), "{r:?} is free");
            }
            let card = cards(set.mine, react);
            for r in plain.iter().filter(|i| i.r.x >= SIDE - 1.0 && !matches!(i.id, Id::Look | Id::Library | Id::Mine | Id::Restore | Id::About | Id::React | Id::Back)).map(|i| i.r) {
                assert!(card.iter().any(|c| r.x >= c.x && r.y >= c.y && r.right() <= c.right() + 0.1 && r.bottom() <= c.bottom() + 0.1), "{r:?} is on a card");
            }
        }
        // The two pictures lie over the preview and leave room for the message bar.
        let dots = [Dot { side: 0, n: 1, x: ground(0).x + 13.0, y: ground(0).bottom() - 13.0, pair: Some(0), name: "a".into() }];
        let v = items(&Model { set: &pictures, tie: Some(&dots), ..m(None, None, None, Some("Close")) });
        for a in v.iter().filter(|a| matches!(a.id, Id::Ground(_) | Id::Spot(_) | Id::Untie | Id::Tied)) {
            assert_eq!(a.r.cut(&VIEW), a.r, "{a:?}");
            assert!(!overlap(&a.r, &INFO) && v.iter().all(|b| a.id == b.id || !overlap(&a.r, &b.r) || matches!((a.id, b.id), (Id::Ground(_), Id::Spot(_)) | (Id::Spot(_), Id::Ground(_)))), "{a:?}");
        }
        assert_eq!(hit(&v, dots[0].x, dots[0].y, None, None), Some(dots[0].id()), "a thing lies on its picture");
        for i in 0..4 {
            let v = items(&m(Some((i, [10.0, 0.5, 0.5])), None, None, None));
            let f = flyout(i);
            assert!(f.x >= 0.0 && f.right() <= W && f.bottom() <= H);
            for a in v.iter().filter(|a| matches!(a.id, Id::Shade | Id::Hue | Id::Hex | Id::Done)) {
                assert!(a.r.x >= f.x && a.r.y >= f.y && a.r.right() <= f.right() + 0.01 && a.r.bottom() <= f.bottom() + 0.01);
                assert_eq!(hit(&v, a.r.x + 1.0, a.r.y + 1.0, Some(i), None), Some(a.id), "nothing below the flyout gets the click");
            }
            assert_eq!(hit(&v, flyout(i).x + 2.0, flyout(i).y + 2.0, Some(i), None), None);
        }
        assert_eq!(items(&m(None, Some("Restore"), None, None)).len(), 2, "a dialog blocks the rest");
        let v = items(&m(None, None, None, Some("Undo")));
        assert!(!v.iter().any(|a| a.id != Id::Info && overlap(&a.r, &INFO)));
        assert!([Id::OverApps, Id::ToDesktop].iter().all(|id| note(*id).is_some()));
    }

    #[test]
    fn presets_scroll_into_view() {
        assert_eq!(max_scroll(3), 0.0);
        let max = max_scroll(12);
        assert!(max > 0.0);
        for i in 0..12 {
            for from in [0.0, max / 2.0, max] {
                let s = scroll_to(i, from, 12);
                let x = 20.0 + (i + 1) as f32 * STEP - s;
                assert!((0.0..=max).contains(&s) && x >= 20.0 && x + TILE.0 <= 788.1, "{i} {from} {s} {x}");
            }
        }
    }

    #[test]
    fn colours_survive_the_picker() {
        for c in [[0, 0, 0], [255, 255, 255], [232, 93, 74], [16, 22, 43], [31, 158, 143], [90, 90, 90], [255, 0, 255]] {
            assert_eq!(to_rgb(to_hsv(c)), c);
            assert_eq!(unhex(&hex(c)), Some(c));
        }
        assert_eq!(unhex(" E85D4a"), Some([232, 93, 74]));
        for bad in ["", "#12", "#12345g", "+12345", "é2345"] {
            assert_eq!(unhex(bad), None);
        }
    }

    #[test]
    fn typing() {
        let mut e = Edit::new("Ribbons 1", 12);
        e.insert("Zoë");
        assert_eq!((e.text().as_str(), e.caret), ("Zoë", 3));
        e.insert(" 1234567890\n");
        assert_eq!(e.text(), "Zoë 12345678", "stops at the limit");
        e.delete(true);
        e.go(0, false);
        e.delete(false);
        assert_eq!(e.text(), "oë 1234567");
        e.step(true, true);
        e.step(true, true);
        assert_eq!(e.selected(), "oë");
        e.step(false, false);
        assert_eq!((e.caret, e.range().len()), (0, 0));
        e.delete(true);
        e.go(99, true);
        e.delete(true);
        assert_eq!(e.text(), "");
        e.delete(false);
    }
}
