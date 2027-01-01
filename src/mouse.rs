//! When to look at the mouse, so that near and far can move with it. No hook: Windows tells us that it moves only while
//! nothing else goes on, and only the first time. Then we look ourselves, often over the desktop and seldom elsewhere.

/// Over the desktop, and over anything else, ms.
const OFTEN: f64 = 16.0;
const SELDOM: f64 = 200.0;
/// Once it has been still for this long, Windows is asked to wake us again.
const STILL: f64 = 400.0;
/// Nobody moves it further than this between two looks. It was put there.
const LEAP: f64 = 0.35;

#[derive(Debug, Default, PartialEq)]
pub struct Mouse {
    /// Windows is to tell us when it moves.
    pub listens: bool,
    /// When to look next. None = when told, or with the next frame.
    pub next: Option<f64>,
    at: Option<(i32, i32)>,
    over: bool,
    moved: f64,
}

impl Mouse {
    /// Windows says it moves.
    pub fn woke(&mut self, now: f64) {
        if self.listens {
            (self.listens, self.next, self.moved) = (false, Some(now), now);
        }
    }

    /// `may`: it counts at all now. `moving`: frames are being drawn, and each one may look. `at`: where the mouse is,
    /// `desk`: the height of the screen there if the desktop is what lies under it.
    /// Returns how far it moved over the desktop, in heights of the screen.
    pub fn look(&mut self, now: f64, may: bool, moving: bool, at: impl FnOnce() -> (i32, i32), desk: impl FnOnce((i32, i32)) -> Option<f64>) -> Option<[f64; 2]> {
        if !may {
            *self = Self::default();
            return None;
        }
        if self.listens && !moving || self.next.is_some_and(|t| now < t) && !moving {
            return None;
        }
        self.listens = false;
        let p = at();
        let was = self.at.replace(p);
        if was.is_none() {
            self.moved = now;
        }
        let Some(w) = was.filter(|w| *w != p) else {
            // Frames may go on without it, for music. They look anyway.
            self.listens = now - self.moved >= STILL && !moving;
            self.next = (!self.listens).then_some(now + if self.over { OFTEN } else { SELDOM });
            return None;
        };
        self.moved = now;
        let high = desk(p);
        // Coming in from a window, the way there does not count.
        let counts = std::mem::replace(&mut self.over, high.is_some());
        self.next = Some(now + if self.over { OFTEN } else { SELDOM });
        let h = high.filter(|h| counts && *h > 0.0)?;
        let d = [(p.0 - w.0) as f64 / h, (p.1 - w.1) as f64 / h];
        (d[0].hypot(d[1]) < LEAP).then_some(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays `ms` of a mouse at `at(t)`, woken as Windows would. Returns what came out and how often we looked.
    fn play(m: &mut Mouse, from: f64, ms: f64, at: impl Fn(f64) -> (i32, i32), desk: Option<f64>) -> (f64, usize) {
        let (mut sum, mut looks, mut last) = (0.0, 0, at(from));
        for t in (0..ms as i32).map(|t| from + t as f64) {
            if at(t) != last {
                last = at(t);
                m.woke(t);
            }
            let looked = std::cell::Cell::new(0);
            let d = m.look(t, true, false, || { looked.set(1); at(t) }, |_| desk);
            looks += looked.get();
            sum += d.map_or(0.0, |d| d[0]);
        }
        (sum, looks)
    }

    #[test]
    fn a_still_mouse_costs_nothing_and_one_over_windows_next_to_nothing() {
        let mut m = Mouse::default();
        let (_, first) = play(&mut m, 0.0, 1000.0, |_| (5, 5), Some(1000.0));
        assert!(m.listens && m.next.is_none() && first < 10, "{first}");
        assert_eq!(play(&mut m, 1000.0, 5000.0, |_| (5, 5), Some(1000.0)).1, 0, "not one look");
        // Somebody works in a window.
        let (d, looks) = play(&mut m, 6000.0, 10_000.0, |t| (t as i32, 0), None);
        assert!(d == 0.0 && looks <= 52, "{looks}");
        assert!(!m.listens, "no flood of messages either");
    }

    #[test]
    fn movement_counts_in_heights_of_the_screen_it_is_on() {
        let way = |high: f64| {
            let mut m = Mouse::default();
            play(&mut m, 0.0, 500.0, |_| (0, 0), Some(high));
            play(&mut m, 500.0, 1000.0, |t| ((t - 500.0) as i32 * 2, 0), Some(high)).0
        };
        let (small, big) = (way(1000.0), way(2000.0));
        assert!((small - 2.0).abs() < 0.15 && (small / big - 2.0).abs() < 0.05, "{small} {big}");
    }

    #[test]
    fn a_leap_and_the_way_in_from_a_window_do_not_count() {
        let mut m = Mouse::default();
        let mut see = |t: f64, x: i32, desk: Option<f64>| m.look(t, true, true, || (x, 0), |_| desk);
        assert_eq!(see(0.0, 0, Some(1000.0)), None);
        assert_eq!(see(16.0, 100, None), None);
        assert_eq!(see(32.0, 120, Some(1000.0)), None, "came in");
        assert_eq!(see(48.0, 130, Some(1000.0)), Some([0.01, 0.0]));
        assert_eq!(see(64.0, 1800, Some(1000.0)), None, "put somewhere else");
        assert_eq!(m.look(80.0, false, true, || (0, 0), |_| None), None);
        assert_eq!(m, Mouse::default(), "forgets it all when it does not count");
    }
}
