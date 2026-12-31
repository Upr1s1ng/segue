//! Rectangle maths: what is visible, what is fullscreen. No Windows calls.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Rect {
    pub const fn new(l: i32, t: i32, r: i32, b: i32) -> Self {
        Self { l, t, r, b }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    fn area(&self) -> i64 {
        self.w().max(0) as i64 * self.h().max(0) as i64
    }
    pub fn cut(&self, o: &Rect) -> Rect {
        Rect::new(self.l.max(o.l), self.t.max(o.t), self.r.min(o.r), self.b.min(o.b))
    }
    pub fn contains(&self, o: &Rect) -> bool {
        self.l <= o.l && self.t <= o.t && self.r >= o.r && self.b >= o.b
    }
}

/// A window on screen, front to back order kept by the caller.
#[derive(Clone, Copy, Debug, Default)]
pub struct Win {
    pub rect: Rect,
    /// Hides what is behind it.
    pub opaque: bool,
    /// Could be a fullscreen app (not a tool window, click-through layer or ordinary maximized window).
    pub can_fullscreen: bool,
    /// An ordinary app window, not a tool window, popup or widget.
    pub app: bool,
    /// Then nothing else here is filled in.
    pub minimized: bool,
}

/// Part of `area` (0..1) not hidden by any opaque window.
pub fn visible_fraction(area: Rect, wins: &[Win]) -> f64 {
    let mut left = vec![area];
    for w in wins.iter().filter(|w| w.opaque) {
        let mut next = Vec::with_capacity(left.len());
        for r in left {
            let c = r.cut(&w.rect);
            if c.area() == 0 {
                next.push(r);
                continue;
            }
            next.extend(
                [
                    Rect::new(r.l, r.t, r.r, c.t),
                    Rect::new(r.l, c.b, r.r, r.b),
                    Rect::new(r.l, c.t, c.l, c.b),
                    Rect::new(c.r, c.t, r.r, c.b),
                ]
                .into_iter()
                .filter(|p| p.area() > 0),
            );
        }
        left = next;
        if left.is_empty() {
            break;
        }
    }
    left.iter().map(Rect::area).sum::<i64>() as f64 / area.area().max(1) as f64
}

/// A sliver of desktop between tiled windows is not worth animating.
pub fn covered(area: Rect, wins: &[Win]) -> bool {
    visible_fraction(area, wins) < 0.01
}

/// Index of a window filling the whole monitor with nothing big in front of it.
pub fn fullscreen(monitor: Rect, wins: &[Win]) -> Option<usize> {
    for (i, w) in wins.iter().enumerate() {
        if w.can_fullscreen && w.rect.contains(&monitor) {
            return Some(i);
        }
        if w.opaque && w.rect.cut(&monitor).area() * 2 >= monitor.area() {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    const MON: Rect = Rect::new(0, 0, 1920, 1080);
    const WORK: Rect = Rect::new(0, 0, 1920, 1032);

    fn win(l: i32, t: i32, r: i32, b: i32) -> Win {
        Win { rect: Rect::new(l, t, r, b), opaque: true, can_fullscreen: true, ..Default::default() }
    }

    #[test]
    fn coverage() {
        assert!(!covered(WORK, &[]));
        assert!(covered(WORK, &[win(-8, -8, 1928, 1040)]), "maximized");
        assert!(covered(WORK, &[win(0, 0, 960, 1032), win(960, 0, 1920, 1032)]), "two halves");
        assert!(covered(WORK, &[win(0, 0, 1000, 1032), win(900, 0, 1920, 1031)]), "overlapping, 1px gap");
        assert!((visible_fraction(WORK, &[win(0, 0, 960, 1032)]) - 0.5).abs() < 1e-9);
        assert!((visible_fraction(MON, &[win(100, 100, 200, 200), win(150, 150, 250, 250)]) * 2_073_600.0 - 2_056_100.0).abs() < 1.0);
        let glass = Win { opaque: false, ..win(0, 0, 1920, 1080) };
        assert!(!covered(WORK, &[glass]));
    }

    #[test]
    fn second_monitor_is_separate() {
        let two = Rect::new(-2560, -200, 0, 1240);
        let max = win(-2568, -208, 8, 1200);
        assert!(!covered(WORK, &[max]));
        assert!(covered(Rect::new(-2560, -200, 0, 1192), &[max]));
        assert_eq!(fullscreen(MON, &[win(-2560, -200, 0, 1240)]), None);
        assert_eq!(fullscreen(two, &[win(-2560, -200, 0, 1240)]), Some(0));
    }

    #[test]
    fn fullscreen_detection() {
        let game = win(0, 0, 1920, 1080);
        assert_eq!(fullscreen(MON, &[game]), Some(0));
        assert_eq!(fullscreen(MON, &[win(500, 400, 900, 700), game]), Some(1), "small dialog in front");
        assert_eq!(fullscreen(MON, &[win(-8, -8, 1928, 1040), game]), None, "maximized app in front");
        assert_eq!(fullscreen(MON, &[win(-8, -8, 1928, 1040)]), None, "maximized is not fullscreen");
        let not = Win { can_fullscreen: false, opaque: false, ..game };
        assert_eq!(fullscreen(MON, &[not]), None, "overlay tool window");
        assert_eq!(fullscreen(MON, &[not, game]), Some(1));
    }
}
