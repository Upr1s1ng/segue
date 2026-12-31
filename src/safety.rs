//! Remembers GPU trouble across restarts and decides when Segue has to stop drawing.
//! `safety.txt` holds the history. A `drawing` file exists only while we draw, so if the PC goes down
//! in the middle, the next start finds it.
use crate::{faults, log, settings};
use std::io::Write;
use std::path::PathBuf;

const DAY: u64 = 86_400;
/// GPU trouble this recent keeps Gentle on, in days.
const RECENT: i64 = 7;
/// Losing the GPU this often within a day means safe mode.
const LOSSES: usize = 2;
/// The settings window and the tray process both notice the same loss, so what comes this soon after is not a new one.
const SAME: u64 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Safe {
    /// The PC went down while we were drawing.
    Died,
    /// Twice within a day the GPU went away, or Segue hung or crashed while drawing.
    Lost,
    /// Drawing failed again and again.
    Failed,
}

impl Safe {
    /// For the user.
    pub fn words(self) -> &'static str {
        match self {
            Self::Died => "Your PC went down while Segue was drawing. It shows still pictures now.",
            Self::Lost => "Drawing went wrong twice within a day. Segue shows still pictures now.",
            Self::Failed => "Drawing failed several times in a row. Segue shows still pictures now.",
        }
    }
}

/// Why Gentle is on by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Faults,
    Saver,
    Budget,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct State {
    pub safe: Option<Safe>,
    /// The user has been told about it.
    pub told: bool,
    /// When the GPU went away, in seconds since 1970. Emptied when the user turns animation back on.
    losses: Vec<u64>,
    /// Day of the last known trouble, ours or Windows', like 20261229.
    pub fault: u32,
    /// Written by the tray process for the settings window.
    pub gentle: Option<Reason>,
}

const SAFES: [(Safe, &str); 3] = [(Safe::Died, "died"), (Safe::Lost, "lost"), (Safe::Failed, "failed")];
const REASONS: [(Reason, &str); 3] = [(Reason::Faults, "faults"), (Reason::Saver, "saver"), (Reason::Budget, "budget")];

fn name<T: PartialEq>(all: &[(T, &'static str)], v: Option<T>) -> &'static str {
    all.iter().find(|(t, _)| Some(t) == v.as_ref()).map_or("", |(_, n)| n)
}

fn find<T: Copy>(all: &[(T, &'static str)], n: &str) -> Option<T> {
    all.iter().find(|(_, m)| *m == n).map(|(t, _)| *t)
}

impl State {
    fn parse(text: &str) -> Self {
        let get = |k: &str| text.lines().filter_map(|l| l.split_once('=')).find(|(a, _)| a.trim() == k).map_or("", |(_, v)| v.trim());
        Self {
            safe: find(&SAFES, get("safe")),
            told: get("told") == "true",
            losses: get("losses").split_whitespace().filter_map(|n| n.parse().ok()).collect(),
            fault: get("fault").parse().unwrap_or(0),
            gentle: find(&REASONS, get("gentle")),
        }
    }

    fn text(&self) -> String {
        let losses: Vec<String> = self.losses.iter().map(u64::to_string).collect();
        format!("safe={}\ntold={}\nlosses={}\nfault={}\ngentle={}\n", name(&SAFES, self.safe), self.told, losses.join(" "), self.fault, name(&REASONS, self.gentle))
    }

    fn enter(&mut self, why: Safe) {
        if self.safe.is_none() {
            (self.safe, self.told) = (Some(why), false);
        }
    }

    /// The GPU went away at `now`, on the day `today`.
    fn lose(&mut self, now: u64, today: u32) {
        self.losses.retain(|t| *t <= now && now - t < DAY);
        if self.losses.last().is_none_or(|t| now - t >= SAME) {
            self.losses.push(now);
        }
        self.fault = self.fault.max(today);
        if self.losses.len() >= LOSSES {
            self.enter(Safe::Lost);
        }
    }

    fn leave(&mut self) {
        (self.safe, self.told) = (None, false);
        self.losses.clear(); // `fault` stays, so Gentle does too
    }

    pub fn recent(&self, today: u32) -> bool {
        self.fault > 0 && (0..=RECENT).contains(&(faults::day(today) - faults::day(self.fault)))
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn file() -> PathBuf {
    log::dir().join("safety.txt")
}

pub fn get() -> State {
    State::parse(&std::fs::read_to_string(file()).unwrap_or_default())
}

/// The tray process, the watchdog and the settings window all write here.
fn change(f: impl FnOnce(&mut State)) -> State {
    settings::alone(|| {
        let was = get();
        let mut s = was.clone();
        f(&mut s);
        if s != was {
            settings::save(&file(), &s.text());
        }
        s
    })
}

/// Write a GPU loss down. True if that is one too many.
pub fn lose() -> bool {
    change(|s| s.lose(now(), faults::today())).safe.is_some()
}

pub fn enter(why: Safe) {
    change(|s| s.enter(why));
}

pub fn told() {
    change(|s| s.told = true);
}

/// The user wants the animation back.
pub fn leave() {
    change(State::leave);
}

pub fn set_gentle(g: Option<Reason>) {
    change(|s| s.gentle = g);
}

/// Entry point of the short-lived process that reads Windows' log, so the tray process never loads what that takes.
pub fn look() -> windows::core::Result<()> {
    if let Some(d) = faults::latest()? {
        change(|s| s.fault = s.fault.max(d.min(faults::today())));
    }
    Ok(())
}

/// The file that says "drawing right now". Goes all the way to the disk before the first frame does.
pub struct Mark {
    file: PathBuf,
    on: bool,
}

/// One for each process that draws.
pub const TRAY: &str = "drawing.txt";
pub const WINDOW: &str = "drawing-settings.txt";

impl Mark {
    pub fn new(name: &str) -> Self {
        Self { file: log::dir().join(name), on: false }
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    pub fn set(&mut self, on: bool) {
        if on == self.on {
            return;
        }
        self.on = on;
        let r = if on {
            std::fs::File::create(&self.file).and_then(|mut f| {
                f.write_all(now().to_string().as_bytes())?;
                f.sync_all()
            })
        } else {
            std::fs::remove_file(&self.file)
        };
        if let Err(e) = r {
            log!("crash marker: {e}");
        }
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        self.set(false);
    }
}

/// Whether `name` is drawing, or was when it ended.
pub fn drawing(name: &str) -> bool {
    log::dir().join(name).exists()
}

/// Look for a file left behind by `name`, whose process must not be running any more, and go to safe mode if
/// the PC went down since. A process that was merely ended leaves one too, and that means nothing.
pub fn check(name: &str) {
    let f = log::dir().join(name);
    let Ok(s) = std::fs::read_to_string(&f) else { return };
    // An empty file: the power went before the time was written, but after we wanted to draw.
    let then = s.trim().parse().ok().or_else(|| f.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())).unwrap_or(0);
    let died = faults::died_since(then);
    log!("{name} was left behind, the PC went down since: {died}");
    if died {
        enter(Safe::Died);
    }
    let _ = std::fs::remove_file(f);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_losses_within_a_day_are_too_many() {
        let mut s = State::default();
        s.lose(1000, 20261231);
        assert_eq!((s.safe, s.recent(20261231)), (None, true));
        s.lose(1002, 20261231);
        assert_eq!(s.losses, [1000], "noticed by both processes");
        s.lose(1000 + DAY, 20270101);
        assert_eq!(s.safe, None, "a day apart is not the same trouble");
        s.lose(1000 + DAY + 60, 20270101);
        assert_eq!((s.safe, s.told), (Some(Safe::Lost), false));
        s.told = true;
        s.lose(1000 + DAY + 90, 20270101);
        assert!(s.told, "said only once");
        s.leave();
        assert_eq!((s.safe, s.recent(20270101)), (None, true), "back on, but gently");
        s.lose(1000 + DAY + 120, 20270101);
        assert_eq!(s.safe, None, "starts counting again");
        s.lose(500, 20270101);
        assert_eq!(s.losses, [500], "a clock set back does not trap us");
    }

    #[test]
    fn recent_means_a_week() {
        let s = State { fault: 20261229, ..Default::default() };
        assert!(s.recent(20261229) && s.recent(20270105));
        assert!(!s.recent(20270106) && !s.recent(20261228) && !State::default().recent(20261231));
    }

    #[test]
    fn survives_a_round_trip_and_rubbish() {
        let s = State { safe: Some(Safe::Died), told: true, losses: vec![5, 6], fault: 20261229, gentle: Some(Reason::Budget) };
        assert_eq!(State::parse(&s.text()), s);
        assert_eq!(State::parse("safe=maybe\nlosses=a b\nfault=-1\n=\ngentle"), State::default());
    }

    #[test]
    fn the_marker_exists_only_while_drawing() {
        let _ = std::fs::create_dir_all(log::dir());
        let mut m = Mark::new("drawing-unit.txt");
        let f = m.file.clone();
        assert!(!f.exists());
        let t = std::time::Instant::now();
        m.set(true);
        println!("marker on disk in {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        m.set(true);
        assert!(std::fs::read_to_string(&f).unwrap().parse::<u64>().unwrap() + 5 > now());
        m.set(false);
        assert!(!f.exists());
        m.set(true);
        drop(m);
        assert!(!f.exists(), "a normal end leaves nothing behind");
    }
}
