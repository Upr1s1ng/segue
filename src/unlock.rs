//! Whether an unlock plays, monitor by monitor, and which windows make way for it. No Windows calls.
use crate::layout::{self, Rect, Win};

/// A fullscreen app that lost the front this recently was cut off by the lock itself.
const GAME_GRACE_MS: f64 = 3000.0;
/// Maximized windows reach a few pixels into the next monitor. That does not count as being there.
const SPILL: i32 = 32;

#[derive(Clone, Copy, Debug, Default)]
pub struct Rules {
    /// Fullscreen apps switch the animation off everywhere.
    pub games: bool,
    pub over_apps: bool,
    pub to_desktop: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    Desktop,
    OverApps,
    Minimized,
    AppOpen,
    Game,
    /// Segue itself does not animate now.
    Blocked(&'static str),
}

impl Why {
    pub fn plays(self) -> bool {
        matches!(self, Self::Desktop | Self::OverApps | Self::Minimized)
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Desktop => "plays, only the desktop is showing",
            Self::OverApps => "plays over open apps",
            Self::Minimized => "plays, open windows are minimized",
            Self::AppOpen => "skipped, an app window is open",
            Self::Game => "skipped, a fullscreen app is running",
            Self::Blocked(s) => s,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Plan {
    /// One per monitor.
    pub why: Vec<Why>,
    /// Windows to minimize once the overlay hides them.
    pub minimize: Vec<usize>,
}

/// `game`: a fullscreen app is known to run, whatever the windows look like.
/// `blocked`: why Segue cannot animate at all, if so.
pub fn decide(mons: &[Rect], wins: &[Win], rules: Rules, game: bool, blocked: Option<&'static str>) -> Plan {
    let all = |w: Why| Plan { why: vec![w; mons.len()], minimize: vec![] };
    if let Some(b) = blocked {
        return all(Why::Blocked(b));
    }
    let open: Vec<(usize, Win)> = wins.iter().copied().enumerate().filter(|(_, w)| !w.minimized).collect();
    let fills = |w: &Win| w.can_fullscreen && mons.iter().any(|m| w.rect.contains(m));
    let shown: Vec<Win> = open.iter().map(|(_, w)| *w).collect();
    // Clearing the desktop would bring up a game that something else covers now.
    let found = mons.iter().any(|m| layout::fullscreen(*m, &shown).is_some()) || (rules.to_desktop && shown.iter().any(fills));
    if rules.games && (game || found) {
        return all(Why::Game);
    }
    let on = |w: &Win, m: &Rect| {
        let c = w.rect.cut(m);
        (w.app || fills(w)) && c.w() >= SPILL && c.h() >= SPILL
    };
    let why: Vec<Why> = mons
        .iter()
        .map(|m| {
            let mut here = shown.iter().filter(|w| on(w, m)).peekable();
            if here.peek().is_none() {
                Why::Desktop
            } else if rules.to_desktop && !here.any(fills) {
                Why::Minimized
            } else if rules.over_apps {
                Why::OverApps
            } else {
                Why::AppOpen
            }
        })
        .collect();
    let hidden = |w: &Win| mons.iter().zip(&why).any(|(m, y)| y.plays() && on(w, m));
    let minimize = open.iter().filter(|(_, w)| rules.to_desktop && !fills(w) && hidden(w)).map(|(i, _)| *i).collect();
    Plan { why, minimize }
}

/// Remembers the fullscreen app that was in front when the PC locked: exclusive games minimize themselves then.
pub struct Games<H> {
    front: Option<H>,
    lost: Option<(H, f64)>,
    at_lock: Option<H>,
}

impl<H: Copy> Games<H> {
    pub fn new() -> Self {
        Self { front: None, lost: None, at_lock: None }
    }

    /// The fullscreen app in front now, if any.
    pub fn seen(&mut self, full: Option<H>, now: f64) {
        if let (Some(h), None) = (self.front, full) {
            self.lost = Some((h, now));
        }
        self.front = full;
    }

    pub fn lock(&mut self, now: f64) {
        self.at_lock = self.front.or(self.lost.filter(|(_, t)| now - t < GAME_GRACE_MS).map(|(h, _)| h));
    }

    pub fn unlock(&mut self) -> Option<H> {
        self.at_lock.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Why::*;
    const A: Rect = Rect::new(0, 0, 1920, 1080);
    const B: Rect = Rect::new(1920, 0, 4480, 1440);
    const DEFAULT: Rules = Rules { games: true, over_apps: false, to_desktop: false };
    const OVER: Rules = Rules { over_apps: true, ..DEFAULT };
    const CLEAR: Rules = Rules { to_desktop: true, ..DEFAULT };

    fn app(l: i32, t: i32, r: i32, b: i32) -> Win {
        Win { rect: Rect::new(l, t, r, b), opaque: true, can_fullscreen: true, app: true, ..Default::default() }
    }
    fn maximized() -> Win {
        Win { can_fullscreen: false, ..app(-8, -8, 1928, 1040) }
    }
    fn small() -> Win {
        app(300, 300, 700, 600)
    }
    fn game() -> Win {
        app(0, 0, 1920, 1080)
    }
    fn minimized() -> Win {
        Win { minimized: true, app: true, rect: Rect::new(-32000, -32000, -31840, -31972), ..Default::default() }
    }
    /// Tray popups, widgets, tool windows.
    fn helper() -> Win {
        Win { app: false, can_fullscreen: false, ..app(1500, 600, 1900, 1030) }
    }
    fn plan(mons: &[Rect], wins: &[Win], rules: Rules) -> (Vec<Why>, Vec<usize>) {
        let p = decide(mons, wins, rules, false, None);
        (p.why, p.minimize)
    }

    #[test]
    fn the_bare_desktop_always_plays() {
        for rules in [DEFAULT, OVER, CLEAR] {
            for wins in [vec![], vec![minimized(), minimized()], vec![helper()]] {
                assert_eq!(plan(&[A], &wins, rules), (vec![Desktop], vec![]), "{rules:?} {wins:?}");
            }
        }
    }

    #[test]
    fn an_open_window_of_any_size_skips_it() {
        for w in [maximized(), small()] {
            assert_eq!(plan(&[A], &[w], DEFAULT), (vec![AppOpen], vec![]));
            assert_eq!(plan(&[A], &[minimized(), helper(), w], DEFAULT), (vec![AppOpen], vec![]));
        }
    }

    #[test]
    fn play_over_open_apps() {
        for w in [maximized(), small()] {
            assert_eq!(plan(&[A], &[w], OVER), (vec![OverApps], vec![]));
        }
    }

    #[test]
    fn always_open_to_the_desktop_minimizes_only_what_is_open() {
        assert_eq!(plan(&[A], &[small(), minimized(), helper(), maximized()], CLEAR), (vec![Minimized], vec![0, 3]));
        let both = Rules { over_apps: true, ..CLEAR };
        assert_eq!(plan(&[A], &[small()], both), (vec![Minimized], vec![0]));
    }

    #[test]
    fn monitors_are_judged_one_by_one() {
        assert_eq!(plan(&[A, B], &[maximized()], DEFAULT), (vec![AppOpen, Desktop], vec![]), "8 pixels of spill do not count");
        assert_eq!(plan(&[A, B], &[app(2000, 100, 2500, 500)], DEFAULT), (vec![Desktop, AppOpen], vec![]));
        assert_eq!(plan(&[A, B], &[app(1700, 100, 2500, 500)], DEFAULT), (vec![AppOpen, AppOpen], vec![]), "across both");
        assert_eq!(plan(&[A, B], &[maximized()], OVER), (vec![OverApps, Desktop], vec![]));
        assert_eq!(plan(&[A, B], &[maximized()], CLEAR), (vec![Minimized, Desktop], vec![0]));
    }

    #[test]
    fn a_fullscreen_game_wins_over_every_setting() {
        for rules in [DEFAULT, OVER, CLEAR, Rules { over_apps: true, ..CLEAR }] {
            assert_eq!(plan(&[A, B], &[game(), app(2000, 100, 2500, 500)], rules), (vec![Game, Game], vec![]), "{rules:?}");
            // Minimized itself at lock, so only the caller knows.
            let p = decide(&[A], &[minimized(), small()], rules, true, None);
            assert_eq!((p.why, p.minimize), (vec![Game], vec![]), "{rules:?}");
        }
        assert_eq!(plan(&[A], &[maximized(), game()], CLEAR), (vec![Game], vec![]), "clearing the desktop would only uncover it");
    }

    #[test]
    fn with_the_game_rule_off_a_game_is_an_app_that_is_never_minimized() {
        let off = |r: Rules| Rules { games: false, ..r };
        assert_eq!(plan(&[A], &[game()], off(DEFAULT)), (vec![AppOpen], vec![]));
        assert_eq!(plan(&[A], &[game()], off(OVER)), (vec![OverApps], vec![]));
        assert_eq!(plan(&[A, B], &[game(), app(2000, 100, 2500, 500)], off(CLEAR)), (vec![AppOpen, Minimized], vec![1]));
        assert_eq!(plan(&[A, B], &[small(), game()], off(CLEAR)), (vec![AppOpen, Desktop], vec![]), "nothing hides a window going away here");
        let p = decide(&[A], &[minimized()], off(CLEAR), true, None);
        assert_eq!((p.why, p.minimize), (vec![Desktop], vec![]));
    }

    #[test]
    fn nothing_is_minimized_when_segue_cannot_animate() {
        let p = decide(&[A, B], &[small()], CLEAR, false, Some("paused"));
        assert_eq!((p.why, p.minimize), (vec![Blocked("paused"); 2], vec![]));
    }

    #[test]
    fn a_game_that_minimizes_itself_at_lock_is_remembered() {
        let at_lock = |f: &dyn Fn(&mut Games<u8>)| {
            let mut g = Games::new();
            f(&mut g);
            g.unlock()
        };
        let hour = 3_600_000.0;
        assert_eq!(at_lock(&|g| { g.seen(Some(1), 0.0); g.lock(hour) }), Some(1), "still in front");
        assert_eq!(at_lock(&|g| { g.seen(Some(1), 0.0); g.seen(None, hour); g.lock(hour + 500.0) }), Some(1), "played for an hour, minimized just before");
        assert_eq!(at_lock(&|g| { g.seen(Some(1), 0.0); g.seen(None, 10.0); g.lock(hour) }), None, "left long ago");
        assert_eq!(at_lock(&|g| { g.seen(Some(1), 0.0); g.lock(1.0); g.seen(None, 2.0) }), Some(1), "minimizes after the lock");
        assert_eq!(at_lock(&|g| g.lock(0.0)), None);
        let mut g = Games::new();
        g.seen(Some(1), 0.0);
        g.lock(1.0);
        assert_eq!((g.unlock(), g.unlock()), (Some(1), None), "counts once");
    }
}
