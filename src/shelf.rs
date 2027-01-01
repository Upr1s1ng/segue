//! Layout of the Library page: search, filters and a scrolling grid of looks. Like `controls`, no Windows calls.
use crate::controls::{info_item, Id, Item, Kind, H, R, W};
use crate::library::{Entry, Filter, TINTS};
use crate::settings::Style;

/// Where looks may show, with room for the ring around the chosen one.
pub const VIEW: R = R::new(14.0, 138.0, W - 28.0, H - 138.0);
/// Message bar, below in the middle.
pub const INFO: R = R::new((W - 744.0) / 2.0, H - 64.0, 744.0, 48.0);
pub const TITLE: R = R::new(64.0, 8.0, 100.0, 32.0);
/// How many looks there are, right of the filters.
pub const COUNT: R = R::new(W - 220.0, 94.0, 200.0, 32.0);
/// What is said when nothing fits.
pub const NOTHING: R = R::new(20.0, 330.0, W - 40.0, 32.0);
pub const TILE: (f32, f32) = (216.0, 121.5);
pub const COLS: usize = 5;
const ACROSS: f32 = TILE.0 + 15.0;
pub const DOWN: f32 = TILE.1 + 40.0;
const TOP: f32 = 6.0;
const BAR: R = R::new(W - 16.0, VIEW.y + 6.0, 12.0, VIEW.h - 12.0);
pub const FIND_MAX: usize = 30;
/// `Id::Only` of the places with a camera.
pub const SCENES: usize = Style::ALL.len() + 1;
pub const TONES: [&str; 3] = ["Any", "Light", "Dark"];

pub struct Shelf<'a> {
    pub looks: &'a [Entry<'static>],
    /// Which of them fit the filter.
    pub list: &'a [usize],
    pub filter: &'a Filter,
    pub loved: &'a [String],
    /// The look in use.
    pub on: Option<usize>,
    pub scroll: f32,
}

fn tile(place: usize, scroll: f32) -> R {
    R::new(20.0 + (place % COLS) as f32 * ACROSS, VIEW.y + TOP + (place / COLS) as f32 * DOWN - scroll, TILE.0, TILE.1)
}

pub fn max_scroll(count: usize) -> f32 {
    (count.div_ceil(COLS) as f32 * DOWN + TOP - VIEW.h).max(0.0)
}

/// Scroll position that brings the look at `place` into view.
pub fn scroll_to(place: usize, now: f32, count: usize) -> f32 {
    let y = (place / COLS) as f32 * DOWN;
    now.clamp((y + DOWN + TOP - VIEW.h).max(0.0), y.max(0.0)).min(max_scroll(count))
}

/// The scroll bar's thumb.
pub fn thumb(count: usize, scroll: f32) -> R {
    let all = max_scroll(count) + VIEW.h;
    let h = (BAR.h * VIEW.h / all).max(32.0);
    R::new(BAR.x + 4.0, BAR.y + (BAR.h - h) * scroll / max_scroll(count).max(1.0), 4.0, h)
}

/// Scroll position with the middle of the thumb at `y`.
pub fn dragged(y: f32, count: usize) -> f32 {
    let h = thumb(count, 0.0).h;
    ((y - BAR.y - h / 2.0) / (BAR.h - h)).clamp(0.0, 1.0) * max_scroll(count)
}

/// In keyboard order.
pub fn items(s: &Shelf, info: Option<&str>) -> Vec<Item> {
    let mut v = vec![];
    let mut add = |id, r, kind, name: &str| v.push(Item { id, r, kind, name: name.into(), enabled: true });
    add(Id::Back, R::new(20.0, 8.0, 32.0, 32.0), Kind::Icon('\u{E72B}'), "Back to settings");
    add(Id::Find, R::new(W - 440.0, 8.0, 260.0, 32.0), Kind::Edit, "Search the library");
    add(Id::Surprise, R::new(W - 168.0, 8.0, 148.0, 32.0), Kind::Button { icon: Some('\u{E8B1}'), main: true }, "Surprise me");
    let f = s.filter;
    let w = (W - 40.0 - 13.0 * 6.0) / 14.0;
    let only = |place: usize| R::new(20.0 + place as f32 * (w + 6.0), 52.0, w, 32.0);
    add(Id::Only(0), only(0), Kind::Choice(f.style.is_none() && !f.scenes), "All");
    add(Id::Only(SCENES), only(1), Kind::Choice(f.scenes), "3D");
    for (i, s) in Style::ALL.into_iter().enumerate() {
        add(Id::Only(i + 1), only(i + 2), Kind::Choice(f.style == Some(s)), s.title());
    }
    for (i, n) in TONES.into_iter().enumerate() {
        add(Id::Tone(i), R::new(20.0 + i as f32 * 60.0, 94.0, 60.0, 32.0), Kind::Choice(f.light == [None, Some(true), Some(false)][i]), n);
    }
    for (i, (n, c)) in TINTS.into_iter().enumerate() {
        add(Id::Tint(i), R::new(228.0 + i as f32 * 38.0, 94.0, 32.0, 32.0), Kind::Tint(c, f.tint == Some(i)), n);
    }
    add(Id::Loved, R::new(598.0, 94.0, 126.0, 32.0), Kind::Heart(f.loved), "Favourites");
    for (place, i) in s.list.iter().enumerate() {
        let (r, l) = (tile(place, s.scroll), &s.looks[*i]);
        add(Id::Shelf(*i), r, Kind::Tile { on: s.on == Some(*i) }, l.name);
        add(Id::Heart(*i), R::new(r.right() - 36.0, r.y + 6.0, 30.0, 30.0), Kind::Heart(s.loved.iter().any(|n| n == l.name)), &format!("Favourite {}", l.name));
    }
    if s.list.is_empty() {
        add(Id::Clear, R::new((W - 140.0) / 2.0, 372.0, 140.0, 32.0), Kind::Button { icon: None, main: false }, "Show all looks");
    }
    let max = max_scroll(s.list.len());
    if max > 0.0 {
        add(Id::Scroll, BAR, Kind::Scroll((100.0 * s.scroll / max).round() as u32), "Scroll");
    }
    if let Some(b) = info {
        v.push(info_item(&INFO, b));
    }
    v
}

/// Things that belong together: Tab goes to one of them, the arrow keys to the others.
fn group(id: Id) -> u8 {
    match id {
        Id::Only(_) => 1,
        Id::Tone(_) => 2,
        Id::Tint(_) => 3,
        Id::Shelf(_) => 4,
        _ => 0,
    }
}

/// The one in a group that Tab goes to: where the focus is, else the chosen one, else the first.
fn door(v: &[Item], g: u8, focus: Option<Id>) -> Option<Id> {
    let focus = match focus {
        Some(Id::Heart(i)) => Some(Id::Shelf(i)),
        f => f,
    };
    let all = || v.iter().filter(|i| group(i.id) == g);
    let on = |i: &&Item| matches!(i.kind, Kind::Tile { on: true } | Kind::Choice(true) | Kind::Tint(_, true));
    all().find(|i| Some(i.id) == focus).or_else(|| all().find(on)).or_else(|| all().next()).map(|i| i.id)
}

/// Whether Tab stops here.
pub fn stops(v: &[Item], id: Id, focus: Option<Id>) -> bool {
    match (id, group(id)) {
        (Id::Scroll, _) => false,
        (Id::Heart(i), _) => door(v, 4, focus) == Some(Id::Shelf(i)),
        (_, 0) => true,
        (_, g) => door(v, g, focus) == Some(id),
    }
}

/// Where `by` steps from `id` lead. Beyond the end is the end, except one row down from the last full row.
pub fn beside(v: &[Item], id: Id, by: isize) -> Option<Id> {
    let all: Vec<Id> = v.iter().map(|i| i.id).filter(|i| group(id) != 0 && group(*i) == group(id)).collect();
    let at = all.iter().position(|i| *i == id)?;
    let to = at.saturating_add_signed(by).min(all.len() - 1);
    // Up from the first row and down from the last lead nowhere.
    let row = by.unsigned_abs() == COLS && to / COLS == at / COLS;
    Some(all[if row { at } else { to }])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::{hit, seen};
    use crate::library::looks;

    #[test]
    fn everything_fits_and_can_be_hit() {
        let looks: Vec<_> = looks().collect();
        let (filter, all) = (Filter::default(), (0..looks.len()).collect::<Vec<_>>());
        for list in [&all[..], &all[..7], &[]] {
            for scroll in [0.0, max_scroll(list.len()) / 3.0, max_scroll(list.len())] {
                let v = items(&Shelf { looks: &looks, list, filter: &filter, loved: &[], on: Some(3), scroll }, None);
                for (n, a) in v.iter().enumerate() {
                    let r = seen(a);
                    assert!(!a.name.is_empty());
                    if r.w < 8.0 || r.h < 8.0 {
                        continue; // scrolled away
                    }
                    assert!(r.x >= 0.0 && r.y >= 0.0 && r.right() <= W && r.bottom() <= H, "{a:?}");
                    assert_eq!(hit(&v, r.x + 2.0, r.y + 2.0, None, None), Some(a.id));
                    for b in v[n + 1..].iter().filter(|b| !matches!((a.id, b.id), (Id::Shelf(i), Id::Heart(j)) if i == j)) {
                        let c = r.cut(&seen(b));
                        assert!(c.w < 0.5 || c.h < 0.5, "{a:?} {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn scrolling_and_the_bar() {
        assert_eq!((max_scroll(0), max_scroll(15)), (0.0, 0.0));
        let max = max_scroll(105);
        for place in 0..105 {
            for from in [0.0, max / 2.0, max] {
                let s = scroll_to(place, from, 105);
                let r = tile(place, s);
                assert!((0.0..=max).contains(&s) && r.y >= VIEW.y && r.bottom() <= VIEW.bottom(), "{place} {from}");
            }
        }
        for at in [0.0, max / 2.0, max] {
            let t = thumb(105, at);
            assert!((dragged(t.y + t.h / 2.0, 105) - at).abs() < 0.5);
        }
    }

    #[test]
    fn arrows_and_tab() {
        let looks: Vec<_> = looks().collect();
        let filter = Filter { style: Some(Style::Ink), ..Default::default() };
        let list: Vec<usize> = (20..32).collect();
        let v = items(&Shelf { looks: &looks, list: &list, filter: &filter, loved: &[], on: Some(22), scroll: 0.0 }, None);
        let go = |from: usize, by: isize| match beside(&v, Id::Shelf(from), by) {
            Some(Id::Shelf(i)) => i,
            x => panic!("{x:?}"),
        };
        assert_eq!([go(20, 1), go(20, -1), go(20, 5), go(20, -5), go(26, 5), go(28, 5), go(31, 5), go(31, 1)], [21, 20, 25, 20, 31, 31, 31, 31]);
        assert_eq!((go(20, isize::MAX), go(31, isize::MIN)), (31, 20));
        assert_eq!(beside(&v, Id::Back, 1), None);
        let tab = |focus| v.iter().map(|i| i.id).filter(|i| stops(&v, *i, focus)).collect::<Vec<_>>();
        let on = [Id::Back, Id::Find, Id::Surprise, Id::Only(3), Id::Tone(0), Id::Tint(0), Id::Loved, Id::Shelf(22), Id::Heart(22)];
        assert_eq!(tab(None), on);
        assert!(tab(Some(Id::Heart(25))).ends_with(&[Id::Shelf(25), Id::Heart(25)]));
    }
}
