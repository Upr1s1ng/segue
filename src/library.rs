//! The built-in looks: a name, a style and four colours each. The text is part of the exe.
use crate::controls::to_hsv;
use crate::settings::{self, unhex, Colors, Paint, Rgb, Style};
use crate::log;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry<'a> {
    pub style: Style,
    pub colors: Colors,
    pub name: &'a str,
}

/// One look per line: style, background and three colours, name.
pub fn parse(text: &str) -> impl Iterator<Item = Entry<'_>> {
    text.lines().filter_map(|l| {
        let v: Vec<&str> = l.splitn(6, ' ').collect();
        let [style, a, b, c, d, name] = v[..] else { return None };
        Some(Entry { style: Style::every().find(|s| s.name() == style)?, colors: unhex(&format!("{a} {b} {c} {d}"))?, name })
    })
}

pub fn looks() -> impl Iterator<Item = Entry<'static>> {
    parse(include_str!("looks.txt")).chain(parse(include_str!("scenes.txt")))
}

/// Colours to look for, and how they are shown.
pub const TINTS: [(&str, Rgb); 9] = [
    ("Red", [0xE0, 0x3E, 0x36]),
    ("Orange", [0xF0, 0x8A, 0x35]),
    ("Yellow", [0xF2, 0xCB, 0x4A]),
    ("Green", [0x4C, 0xB0, 0x5E]),
    ("Teal", [0x2A, 0xB3, 0xAB]),
    ("Blue", [0x3F, 0x78, 0xE0]),
    ("Purple", [0x86, 0x5C, 0xDC]),
    ("Pink", [0xEE, 0x7F, 0xB2]),
    ("Grey", [0x9A, 0x9C, 0xA2]),
];
const GREY: usize = 8;

/// The place of a colour in `TINTS`. None if it is nearly black.
fn tint(c: Rgb) -> Option<usize> {
    let [h, s, v] = to_hsv(c);
    Some(match h {
        _ if v < 0.35 => return None,
        _ if s * v < 0.16 => GREY,
        // A pale red is a pink.
        _ if !(15.0..345.0).contains(&h) => if s < 0.45 && v > 0.7 { 7 } else { 0 },
        _ if h < 42.0 => 1,
        _ if h < 68.0 => 2,
        _ if h < 160.0 => 3,
        _ if h < 195.0 => 4,
        _ if h < 250.0 => 5,
        _ if h < 290.0 => 6,
        _ => 7,
    })
}

impl Entry<'_> {
    pub fn paint(&self) -> Paint {
        Paint::style(self.style, Some(self.colors))
    }

    pub fn scene(&self) -> bool {
        Style::SCENES.contains(&self.style)
    }

    /// Bright as a whole. Dunes fill the picture with their sand, everything else stands on its background.
    pub fn light(&self) -> bool {
        let luma = |c: Rgb| (0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32) / 255.0;
        if self.style == Style::Dunes { luma(self.colors[2]) > 0.5 } else { luma(self.colors[0]) > 0.5 }
    }

    /// Grey only if there is nothing else.
    fn has(&self, t: usize) -> bool {
        let mut all = self.colors[1..].iter().filter_map(|c| tint(*c));
        if t == GREY { all.all(|x| x == GREY) } else { all.any(|x| x == t) }
    }

    /// How many of its colours are this one.
    fn share(&self, t: usize) -> usize {
        self.colors[1..].iter().filter(|c| tint(**c) == Some(t)).count()
    }

    /// For screen readers.
    pub fn words(&self) -> String {
        format!("{}{}, {}", if self.scene() { "3D, " } else { "" }, self.style.title(), if self.light() { "light" } else { "dark" })
    }
}

/// The look this is, if it is one of ours.
#[cfg(test)]
pub fn of(p: &Paint) -> Option<Entry<'static>> {
    looks().find(|l| l.paint() == *p)
}

/// What the user wants to see of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub style: Option<Style>,
    /// Only places with a camera.
    pub scenes: bool,
    pub light: Option<bool>,
    pub tint: Option<usize>,
    pub loved: bool,
    pub query: String,
}

impl Filter {
    pub fn takes(&self, e: &Entry, loved: bool) -> bool {
        let fits = |w: &str| {
            let tints = TINTS.iter().enumerate().filter(|(i, _)| e.has(*i)).map(|(_, t)| t.0);
            tints.chain([e.name, e.style.name(), if e.light() { "light" } else { "dark" }, if e.scene() { "3d" } else { "" }]).any(|s| s.to_lowercase().split(' ').any(|s| s.starts_with(w)))
        };
        self.style.is_none_or(|s| s == e.style)
            && (e.scene() || !self.scenes)
            && self.light.is_none_or(|l| l == e.light())
            && self.tint.is_none_or(|t| e.has(t))
            && (loved || !self.loved)
            && self.query.to_lowercase().split_whitespace().all(fits)
    }
}

impl Filter {
    /// How much of the colours asked for is in there. The bluest come first.
    pub fn weight(&self, e: &Entry) -> usize {
        let query = self.query.to_lowercase();
        let asked = TINTS.iter().enumerate().filter(|(i, t)| self.tint == Some(*i) || query.split_whitespace().any(|w| w == t.0.to_lowercase()));
        asked.map(|(i, _)| e.share(i)).sum()
    }
}

fn file() -> std::path::PathBuf {
    log::dir().join("favourites.txt")
}

/// Names of the user's favourites. Names we do not know stay: another version may.
pub fn favourites() -> Vec<String> {
    std::fs::read_to_string(file()).unwrap_or_default().lines().map(str::trim).filter(|l| !l.is_empty()).map(Into::into).collect()
}

pub fn save_favourites(f: &[String]) {
    settings::save(&file(), &f.iter().map(|n| format!("{n}\n")).collect::<String>());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(f: &Filter) -> Vec<&'static str> {
        looks().filter(|l| f.takes(l, l.name == "Moss")).map(|l| l.name).collect()
    }

    #[test]
    fn looks_are_found_by_everything_one_can_see() {
        let q = |s: &str| found(&Filter { query: s.into(), ..Default::default() });
        assert_eq!(q("").len(), looks().count());
        assert_eq!(q(" moSS "), ["Moss"]);
        assert_eq!(q("ink").len(), 9, "all of a style, and Paper and ink among them");
        assert!(q("dark blue").contains(&"Ultramarine") && !q("dark blue").contains(&"Blueprint"));
        assert!(q("light blue").contains(&"Blueprint"));
        assert!(q("water").contains(&"Deep water"), "any word of the name");
        assert!(q("xyz").is_empty());
        let all = Filter { style: Some(Style::Ink), scenes: false, light: Some(true), tint: Some(3), loved: true, query: "m".into() };
        assert_eq!(found(&all), ["Moss"]);
        assert!(found(&Filter { light: Some(false), ..all }).is_empty());
        for (i, t) in TINTS.iter().enumerate() {
            let n = found(&Filter { tint: Some(i), ..Default::default() });
            println!("{:<7}{:3} {n:?}", t.0, n.len());
            assert!(n.len() >= 4, "{} is worth a button", t.0);
        }
        for light in [true, false] {
            assert!(found(&Filter { light: Some(light), ..Default::default() }).len() >= 25);
        }
    }

    #[test]
    fn the_bluest_come_first() {
        let l = |n: &str| looks().find(|l| l.name == n).unwrap();
        for f in [Filter { tint: Some(5), ..Default::default() }, Filter { query: "dark Blue".into(), ..Default::default() }] {
            assert!(f.weight(&l("Deep water")) > f.weight(&l("Harbour")) && f.weight(&l("Harbour")) > f.weight(&l("Lava")));
        }
        assert_eq!(Filter::default().weight(&l("Deep water")), 0);
    }

    #[test]
    fn a_look_is_recognised() {
        let l = looks().nth(40).unwrap();
        assert_eq!(of(&l.paint()), Some(l));
        assert_eq!(of(&Paint::style(Style::Ink, Some([[1; 3]; 4]))), None);
    }

    #[test]
    fn every_line_counts_and_every_name_is_its_own() {
        let all: Vec<_> = looks().collect();
        assert_eq!(all.len(), include_str!("looks.txt").lines().count() + include_str!("scenes.txt").lines().count(), "a line cannot be read");
        for (i, l) in all.iter().enumerate() {
            assert!(!l.name.is_empty() && l.name.len() <= 16, "{l:?}");
            assert!(all[..i].iter().all(|o| o.name != l.name && (o.style, o.colors) != (l.style, l.colors)), "{l:?} is there twice");
        }
        for s in Style::ALL {
            assert!(all.iter().filter(|l| l.style == s).count() >= 8, "{s:?}");
        }
    }

    /// Settings without colours of their own must look as they did before there was a library.
    #[test]
    fn every_place_has_its_sets() {
        let all: Vec<_> = looks().filter(|l| l.scene()).collect();
        assert_eq!(found(&Filter { scenes: true, ..Default::default() }).len(), all.len());
        assert_eq!(found(&Filter { query: "3d".into(), ..Default::default() }).len(), all.len());
        for s in Style::SCENES {
            let of = |light| all.iter().filter(|l| l.style == s && l.light() == light).count();
            assert!(of(true) + of(false) >= 6 && of(true) >= 2 && of(false) >= 2, "{s:?}: {} light, {} dark", of(true), of(false));
        }
    }

    #[test]
    fn old_styles_keep_their_colours() {
        assert_eq!(Style::Ribbons.colors(), [[0x10, 0x16, 0x2B], [0xE8, 0x5D, 0x4A], [0xF6, 0xB8, 0x8A], [0x3E, 0x6C, 0xB8]]);
        assert_eq!(Style::Blobs.colors(), [[0x0C, 0x2B, 0x2E], [0xF2, 0x8C, 0x28], [0x1F, 0x9E, 0x8F], [0xF4, 0xD5, 0x8D]]);
        assert_eq!(Style::Ink.colors(), [[0xDD, 0xE6, 0xE6], [0x1D, 0x3A, 0x8A], [0xC0, 0x2F, 0x4E], [0x12, 0x7C, 0x86]]);
    }
}
