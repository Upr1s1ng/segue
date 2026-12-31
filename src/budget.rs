//! Keeps frames cheap. It is told what each one cost on the GPU and answers how big and how often to draw.
//! No Windows calls.

/// A frame may use a little over a third of the time until the next one, here that of a 60 Hz screen.
pub const LIMIT_MS: f64 = 6.0;
/// Two frames in a row like this and we go to the smallest pictures and 30 fps at once.
const SEVERE_MS: f64 = 4.0 * LIMIT_MS;
/// One frame like this ends the transition. Windows resets a GPU that is stuck for 2000 ms.
pub const CHOKED_MS: f64 = 100.0;
/// The average that counts looks back about this many frames. A GPU that has just woken up runs slowly, so the first
/// frames of every unlock take two to four times as long as the rest; those must not count.
const FRAMES: f64 = 16.0;
/// Share of the full width and height while the fluid rushes. The last one also means 30 fps.
const FLOORS: [f64; 5] = [1.0, 0.8, 0.65, 0.5, 0.5];
const GENTLE_FLOOR: f64 = 0.6;
/// A new size is approached this fast, per ms, so it is never seen as a step.
const EASE: f64 = 1.0 / 1000.0;
/// 30 fps. A little less than two refreshes at 60 Hz.
pub const SLOW_GAP: f64 = 30.0;

/// Refreshes of a 60 Hz screen that a pause of `gap` ms takes.
fn refreshes(gap: f64) -> f64 {
    (gap * 60.0 / 1000.0 - 0.01).ceil().max(1.0)
}

#[derive(Default)]
pub struct Budget {
    pub gentle: bool,
    level: usize,
    /// Average cost lately, since the last change.
    mean: Option<f64>,
    severe: bool,
    /// This burst was too expensive.
    over: bool,
    tired: bool,
    floor: Option<f64>,
}

impl Budget {
    /// The GPU has finished a frame that had `gap` ms to itself. A resting GPU clocks down and takes longer for the
    /// same picture, so slow drifting to music looked too expensive when only the time it took was counted.
    pub fn cost(&mut self, ms: f64, gap: f64) {
        let ms = ms / refreshes(gap);
        let severe = ms > SEVERE_MS;
        let twice = severe && self.severe;
        self.severe = severe;
        // A smaller size comes slowly. What frames cost until it is there says nothing about it.
        if !twice && self.floor.is_some_and(|f| f != self.goal()) {
            return;
        }
        let m = self.mean.unwrap_or(LIMIT_MS / 2.0);
        let m = m + (ms.min(SEVERE_MS) - m) / FRAMES;
        self.mean = Some(m);
        if twice || m > LIMIT_MS {
            let last = FLOORS.len() - 1;
            self.tired |= self.level == last;
            self.level = if twice { last } else { (self.level + 1).min(last) };
            self.over = true;
            self.mean = None;
        }
    }

    /// Everything stands still. A burst that stayed cheap earns one level back.
    pub fn rest(&mut self) {
        if !self.over {
            self.level = self.level.saturating_sub(1);
        }
        self.over = false;
        self.severe = false;
        self.mean = None;
        self.floor = None; // nothing on screen that could jump
    }

    fn goal(&self) -> f64 {
        if self.gentle { FLOORS[self.level].min(GENTLE_FLOOR) } else { FLOORS[self.level] }
    }

    /// Something new begins, so try again. What made frames slow is often another app, and over by now.
    pub fn forgive(&mut self) {
        self.tired = false;
    }

    /// Even the smallest pictures were too much.
    pub fn tired(&self) -> bool {
        self.tired
    }

    /// Share of the full size for the next frame. `rush`: how fast the fluid is, 0 to 1. `dt`: ms since the last one.
    pub fn scale(&mut self, rush: f64, dt: f64) -> f64 {
        let goal = self.goal();
        let step = EASE * dt.clamp(0.0, 100.0);
        let f = self.floor.map_or(goal, |f| f + (goal - f).clamp(-step, step));
        self.floor = Some(f);
        1.0 - (1.0 - f) * rush.clamp(0.0, 1.0)
    }

    /// Shortest time between two frames, given what the engine would like.
    pub fn gap(&self, wanted: f64) -> f64 {
        if self.gentle || self.level == FLOORS.len() - 1 { wanted.max(SLOW_GAP) } else { wanted }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cheap_frames_stay_at_full_size() {
        let mut b = Budget::default();
        for i in 0..500 {
            b.cost(if i % 3 == 0 { 9.0 } else { 3.0 }, 12.0); // the odd late one is not ours
            assert_eq!((b.scale(1.0, 16.0), b.gap(12.0)), (1.0, 12.0));
        }
    }

    #[test]
    fn a_gpu_that_wakes_up_slowly_is_not_a_slow_one() {
        // As measured on 2026-12-31 on the real screen, on mains.
        let mut b = Budget::default();
        for _ in 0..20 {
            let slow = [12.5, 9.9, 11.8, 7.9, 13.0, 7.8];
            for ms in [23.0, 13.5].into_iter().chain([1.3; 25]).chain(slow).chain([3.2; 60]) {
                b.cost(ms, 12.0);
                assert_eq!((b.scale(1.0, 16.0), b.gap(12.0)), (1.0, 12.0));
            }
            b.rest();
        }
    }

    #[test]
    fn expensive_frames_shrink_in_small_steps_then_slow_down_then_tire() {
        let mut b = Budget::default();
        let mut last = b.scale(1.0, 16.0);
        for i in 0..200 {
            b.cost(if b.gap(12.0) == 12.0 { 8.0 } else { 14.0 }, b.gap(12.0));
            let s = b.scale(1.0, 16.0);
            assert!(last - s < 0.02 && s <= last, "no visible step: {last} {s}");
            assert!(i > 60 || !b.tired());
            assert!(s <= 0.5 || b.gap(12.0) == 12.0, "smaller first, slower last");
            last = s;
        }
        assert_eq!((last, b.gap(12.0), b.tired()), (0.5, SLOW_GAP, true));
        assert_eq!(b.scale(0.0, 16.0), 1.0, "at rest always full size");
        b.forgive();
        assert!(!b.tired() && b.gap(12.0) == SLOW_GAP, "tries again, but carefully");
    }

    #[test]
    fn two_severe_frames_act_at_once_and_calm_bursts_earn_it_back() {
        let mut b = Budget::default();
        b.scale(1.0, 16.0);
        b.cost(60.0, 12.0);
        assert_eq!(b.gap(12.0), 12.0, "one can be another app's doing");
        b.cost(60.0, 12.0);
        assert_eq!(b.gap(12.0), SLOW_GAP);
        b.rest();
        assert_eq!(b.scale(1.0, 16.0), 0.5, "not after the burst that failed");
        for _ in 0..4 {
            b.cost(2.0, 12.0);
            b.rest();
        }
        assert_eq!((b.scale(1.0, 16.0), b.gap(12.0), b.tired()), (1.0, 12.0, false));
    }

    #[test]
    fn slow_drifting_may_take_its_time() {
        // Aurora to music on 2026-12-31: 10.6 ms per frame, 30 a second. It used to end in Gentle, and the music in nothing.
        let mut b = Budget::default();
        for i in 0..2000 {
            b.cost(if i % 50 == 0 { 26.0 } else { 10.6 }, SLOW_GAP);
        }
        assert_eq!((b.scale(1.0, 16.0), b.tired()), (1.0, false));
        assert_eq!([12.0, 16.6, 30.0, 33.0, 62.0].map(refreshes), [1.0, 1.0, 2.0, 2.0, 4.0]);
    }

    #[test]
    fn gentle_is_30_fps_and_smaller() {
        let mut b = Budget { gentle: true, ..Budget::default() };
        assert_eq!((b.scale(1.0, 16.0), b.scale(0.0, 16.0)), (GENTLE_FLOOR, 1.0));
        assert_eq!((b.gap(12.0), b.gap(62.0)), (SLOW_GAP, 62.0));
    }
}
