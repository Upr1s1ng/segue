//! All timing and state rules, with no Windows calls, so they can be tested with a made-up clock.
//! The host feeds in events and the time, then makes the screen match `view()`.
//!
//! Everything that moves is a critically damped spring: it leaves smoothly, never overshoots, comes to
//! a true stop, and can be given a new goal at any moment without a visible step.

/// Windows fades the lock app out on top of us for about this long after an unlock.
pub const HOLD: f64 = 350.0;
/// The surge at normal speed. Icons, taskbar and windows fade in during its last 30 %.
pub const ANIM: f64 = 1500.0;
/// Preview only: fade in to the frozen frame, which stands in for the lock screen.
pub const INTRO: f64 = 250.0;
pub const PREVIEW_HOLD: f64 = 500.0;
/// Fade-out after any input.
pub const DISMISS: f64 = 120.0;
/// Fluid clock where the desktop comes to rest after an unlock. The lock frame is 0.
pub const REST: f64 = 6.0;
/// Spring time constants, ms.
const SURGE: f64 = 420.0;
/// Without a live layer the overlay has to end on the still picture, so it settles sooner.
const SURGE_STILL: f64 = 230.0;
const DRIFT: f64 = 900.0;
const TONE: f64 = 1500.0;
/// A beat is there at once and fades slowly.
const BEAT: (f64, f64) = (35.0, 130.0);
/// How far one reaction pushes the fluid.
const KICK: f64 = 1.2;
/// Clock units per ms while music plays.
const FLOW: f64 = 0.24 / 1000.0;
/// How much faster it is on a full beat.
const SWELL: f64 = 3.5;
/// A change of style or colours fades over this long.
const SWAP: f64 = 900.0;
const PULSE: f64 = 2600.0;
/// A wave that is overtaken by the next one goes out over this long first.
const LEAVE: f64 = 220.0;
/// The light of the beat: how it rises and falls, and the least time between two rises. Two a second is well below the
/// three that can harm, whatever the music does. Movement may follow every beat, light may not.
const GLOW: (f64, f64) = (70.0, 260.0);
const GLOW_APART: f64 = 480.0;
/// Music takes hold of a picture, and lets go of it, this slowly.
const STIR: f64 = 420.0;
/// All shader rates are multiples of 0.01, so the picture repeats exactly here. Wrapping keeps f32 precise.
/// How far the eye goes along with the mouse: a third of the screen's height takes it most of the way.
const REACH: f64 = 2.4;
/// It goes back to the middle by itself, and everything follows softly.
const BACK_TO_MIDDLE: f64 = 520.0;
const FOLLOW: f64 = 130.0;
/// Faster than this near and far move by more than a third of a pixel between two frames.
const QUICK: f64 = 0.0008;
const WRAP: f64 = 200.0 * std::f64::consts::PI;
/// Longest step taken in one go, so a stall never makes the picture jump.
const MAX_STEP: f64 = 100.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Lock,
    Unlock,
    /// Unlocked, but not a single monitor plays.
    QuietUnlock,
    /// Session is back without a fresh sign-in (user switch, remote connect).
    Attach,
    Input,
    Preview,
    TogglePause,
    Display(bool),
    Suspend,
    Resume,
    /// A fullscreen app started or stopped being in front.
    Fullscreen(bool),
    /// Whether any part of the desktop can be seen.
    Visible(bool),
    /// Whether the watchdog is alive. Nothing topmost is ever shown without it.
    Guarded(bool),
    /// Windows' "Animation effects" setting.
    Animations(bool),
    /// Whether we can draw behind the icons. If not, the wallpaper is a still picture.
    Layer(bool),
    /// Charger plugged in or pulled out.
    Charger(bool),
    LowBattery(bool),
    /// `flow`: keep moving until the music stops, instead of a single push.
    Music { on: bool, flow: bool },
    Loudness(f64),
    /// The same for low, middle and high tones apart.
    Tones([f64; 3]),
    /// Something short happened.
    Moment(Moment),
    /// The user's own pictures are shown, not a style.
    Pictures(bool),
    Time(Daytime),
    /// How far the mouse lets one see to the side, 0..1. 0 = not at all.
    Depth(f64),
    /// The mouse moved over the desktop this far, in heights of its screen.
    Mouse([f64; 2]),
    /// The lock screen now shows a frame made at this time of day.
    LockFrame(Daytime),
    /// Style or colours changed.
    Restyle,
    Motion(Motion),
    /// The user has their own wallpapers back; Segue only waits in the tray.
    Off(bool),
    /// The GPU is not to be trusted: still pictures only.
    Safe(bool),
    /// End a transition at once, because the GPU cannot keep up or is gone.
    Abort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// The next song began.
    Song,
    /// A USB device or headphones were connected.
    Device,
    /// The screen is on again after a break.
    Back,
    /// Music began, but there is no power to follow it.
    Swell,
}

impl Moment {
    /// Over this long, then how long it takes to rise and when it begins to fall, ms.
    const fn times(self) -> (f64, f64, f64) {
        match self {
            Self::Song => (2400.0, 700.0, 800.0),
            Self::Device => (1900.0, 260.0, 1250.0),
            Self::Back => (3200.0, 420.0, 600.0),
            Self::Swell => (2600.0, 700.0, 900.0),
        }
    }
}

/// The user's sliders. Neither changes the lock frame or the picture at rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// 1 = normal. Scales times, never the shader's own rates.
    pub speed: f64,
    /// 1 = normal. How far reactions push, and how strongly the fluid shows speed, beat and ripple.
    pub power: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Real,
    Preview,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Live,
    Locked,
    Play { kind: Kind, t0: f64, dismissed: Option<f64>, started: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Daytime {
    /// The reaction is switched off.
    Any,
    Dawn,
    Day,
    Dusk,
    Night,
}

impl Daytime {
    pub const ALL: [Self; 5] = [Self::Any, Self::Dawn, Self::Day, Self::Dusk, Self::Night];

    pub fn name(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Dawn => "dawn",
            Self::Day => "day",
            Self::Dusk => "dusk",
            Self::Night => "night",
        }
    }

    /// For a time in minutes since midnight: what it is, and in how many minutes that changes.
    pub fn at(minute: u32) -> (Self, u32) {
        let m = minute % 1440;
        match m / 60 {
            5..=7 => (Self::Dawn, 8 * 60 - m),
            8..=16 => (Self::Day, 17 * 60 - m),
            17..=19 => (Self::Dusk, 20 * 60 - m),
            20.. => (Self::Night, 29 * 60 - m),
            _ => (Self::Night, 5 * 60 - m),
        }
    }

    /// For the user's own pictures, whose colours somebody chose. Never brighter than the picture, so nothing is cut off.
    fn mild(self) -> Tone {
        match self {
            Self::Any | Self::Day => [1.0; 5],
            Self::Dawn => [1.0, 0.95, 0.92, 0.95, 0.99],
            Self::Dusk => [1.0, 0.89, 0.76, 1.0, 0.96],
            Self::Night => [0.86, 0.93, 1.0, 0.88, 0.80],
        }
    }

    fn tone(self) -> Tone {
        match self {
            Self::Any => [1.0; 5],
            Self::Dawn => [1.07, 0.97, 0.95, 0.95, 0.98],
            Self::Day => [1.0, 1.0, 1.0, 1.0, 1.06],
            Self::Dusk => [1.12, 0.94, 0.84, 1.05, 0.90],
            Self::Night => [0.84, 0.93, 1.12, 0.86, 0.64],
        }
    }
}

/// Red, green, blue, saturation, light.
pub type Tone = [f64; 5];
const LOW: Tone = [1.12, 0.95, 0.84, 0.45, 0.80];
/// The user's own picture: paler, not another colour.
const PALE: Tone = [1.0, 1.0, 1.0, 0.45, 0.88];

/// How one surface should look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub clock: f32,
    /// 0 = lock screen composition, 1 = desktop composition
    pub pose: f32,
    /// Speed of the fluid, 0..1
    pub energy: f32,
    pub beat: f32,
    /// Charger ripple: radius and strength
    pub wave: (f32, f32),
    /// Light of the beat. Slower than the beat itself, so it never flashes.
    pub glow: f32,
    /// Middle and high tones, 0..1
    pub mid: f32,
    pub high: f32,
    /// How much music stirs a picture of the user's, 0..1
    pub stir: f32,
    /// A glance aside and back, 0..1..0
    pub glide: f32,
    /// Coming back from a break, 0..1..0
    pub wake: f32,
    /// A glint: how far along it is, 0..1, and how strong
    pub glint: (f32, f32),
    /// From how far to one side the desktop is seen: -1..1 each way, no longer than 1. The mouse does that.
    pub lean: [f32; 2],
    pub tone: [f32; 5],
    /// 1 = full blur, 0 = sharp
    pub blur: f32,
    pub alpha: f32,
}

impl Look {
    pub(crate) fn still(clock: f64, pose: f32, d: Daytime) -> Self {
        Self { clock: clock as f32, pose, energy: 0.0, beat: 0.0, wave: (0.0, 0.0), glow: 0.0, mid: 0.0, high: 0.0, stir: 0.0, glide: 0.0, wake: 0.0, glint: (0.0, 0.0), lean: [0.0; 2], tone: d.tone().map(|v| v as f32), blur: 0.0, alpha: 1.0 }
    }

    /// Something is going on that the picture at rest does not show. Light and colour of the day do not count.
    pub fn stirred(&self) -> bool {
        [self.beat, self.wave.1, self.glow, self.mid, self.high, self.stir, self.glide, self.wake, self.glint.1, self.lean[0], self.lean[1]].iter().any(|v| *v != 0.0)
    }

    /// The same without being seen from one side.
    pub fn reacts(&self) -> bool {
        Self { lean: [0.0; 2], ..*self }.stirred()
    }

    /// The picture on the lock screen.
    pub fn lock(d: Daytime) -> Self {
        Self::still(0.0, 0.0, d)
    }

    /// The same frame as Windows shows it behind the sign-in box.
    fn frozen(tone: Tone) -> Self {
        Self { tone: tone.map(|v| v as f32), blur: 1.0, ..Self::lock(Daytime::Any) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub overlay: Option<Look>,
    pub desktop: Look,
    /// Have overlay surfaces ready even though nothing is shown yet.
    pub prepare: bool,
    /// How much of the previous style still shows, 1..0.
    pub swap: f32,
    /// Shortest useful time between two frames, ms. Slow drifting looks the same with fewer.
    pub gap: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
struct Spring {
    x: f64,
    v: f64,
}

impl Spring {
    fn at(x: f64) -> Self {
        Self { x, v: 0.0 }
    }

    /// Exact solution over `dt`, so the frame rate makes no difference.
    fn step(&mut self, goal: f64, tau: f64, dt: f64) {
        let d = self.x - goal;
        let j = self.v + d / tau;
        let e = (-dt / tau).exp();
        self.x = goal + (d + j * dt) * e;
        self.v = (self.v - j * dt / tau) * e;
        // Below anything visible: arrive for real, so drawing can stop.
        if (self.x - goal).abs() < 2e-3 && (self.v * tau).abs() < 2e-3 {
            *self = Self::at(goal);
        }
    }
}

pub struct Engine {
    phase: Phase,
    paused: bool,
    display: bool,
    suspended: bool,
    fullscreen: bool,
    visible: bool,
    guarded: bool,
    /// Windows' setting, and whether we may.
    effects: bool,
    safe: bool,
    animate: bool,
    layer: bool,
    off: bool,
    motion: Motion,
    /// Taken over once no transition is running, so its length never changes half-way.
    next: Motion,
    clock: Spring,
    goal: f64,
    tau: f64,
    pose: Spring,
    tone: [Spring; 5],
    beat: Spring,
    /// Low, middle and high tones.
    loud: [f64; 3],
    mid: Spring,
    high: Spring,
    glow: Spring,
    /// Where the light of the beat is heading, and for how long it has not risen, ms.
    lit: f64,
    unlit: f64,
    stir: Spring,
    /// Age in ms of each moment that is going on, in the order of `Moment`.
    moments: [Option<f64>; 4],
    /// How far the mouse lets one see to the side, 0..1. 0 = not at all.
    depth: f64,
    /// Where the mouse has pulled the eye to. It always goes back to the middle by itself.
    pull: [Spring; 2],
    /// The eye, which follows softly.
    lean: [Spring; 2],
    picture: bool,
    flow: bool,
    music: bool,
    low: bool,
    time: Daytime,
    lock_time: Daytime,
    /// Plugged in?, age in ms
    pulse: Option<(bool, f64)>,
    /// The next one, and for how long the one before has been going out for it.
    after: Option<(bool, f64)>,
    swap: Option<f64>,
    now: f64,
}

pub fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

impl Engine {
    pub fn new(now: f64, locked: bool, time: Daytime) -> Self {
        Self {
            phase: if locked { Phase::Locked } else { Phase::Live },
            paused: false,
            display: true,
            suspended: false,
            fullscreen: false,
            visible: true,
            guarded: false,
            effects: true,
            safe: false,
            animate: true,
            layer: true,
            off: false,
            motion: Motion { speed: 1.0, power: 1.0 },
            next: Motion { speed: 1.0, power: 1.0 },
            clock: Spring::at(REST),
            goal: REST,
            tau: DRIFT,
            pose: Spring::at(1.0),
            tone: time.tone().map(Spring::at),
            beat: Spring::default(),
            loud: [0.0; 3],
            mid: Spring::default(),
            high: Spring::default(),
            glow: Spring::default(),
            lit: 0.0,
            unlit: GLOW_APART,
            stir: Spring::default(),
            moments: [None; 4],
            depth: 0.0,
            pull: Default::default(),
            lean: Default::default(),
            picture: false,
            flow: false,
            music: false,
            low: false,
            time,
            lock_time: time,
            pulse: None,
            after: None,
            swap: None,
            now,
        }
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    pub fn fullscreen(&self) -> bool {
        self.fullscreen
    }

    pub fn animate(&self) -> bool {
        self.animate
    }

    /// Windows' "Animation effects", as last heard.
    pub fn effects(&self) -> bool {
        self.effects
    }

    /// Nobody can see the desktop, so nothing may be drawn.
    pub fn dark(&self) -> bool {
        self.phase == Phase::Locked || self.suspended || !self.display
    }

    /// The screen is off or the PC sleeps. Behind the lock screen the screen is still on.
    pub fn asleep(&self) -> bool {
        self.suspended || !self.display
    }

    /// How much of the detail the eye loses to the movement: 0 at rest, 1 in the rush of an unlock.
    pub fn rush(&self) -> f64 {
        // Near and far that come to rest get all their detail back before they stand still.
        let sway = self.lean[0].v.hypot(self.lean[1].v);
        smooth(0.03, 0.25, self.speed()).max(smooth(0.1 * QUICK, QUICK, sway))
    }

    pub fn playing(&self) -> bool {
        matches!(self.phase, Phase::Play { .. })
    }

    /// A real unlock is on screen, not a preview.
    pub fn unlocking(&self) -> bool {
        matches!(self.phase, Phase::Play { kind: Kind::Real, .. })
    }

    /// Why an unlock cannot play now, whatever is open.
    pub fn blocked(&self) -> Option<&'static str> {
        match self {
            _ if self.off => Some("skipped, Segue is switched off"),
            _ if self.paused => Some("skipped, Segue is paused"),
            _ if self.safe => Some("skipped, Segue is in safe mode"),
            _ if !self.animate => Some("skipped, animation effects are off in Windows"),
            _ if !self.guarded => Some("skipped, the watchdog is not running"),
            _ => None,
        }
    }

    /// The scene is where `still` is, or has passed through it, so a monitor that sat out can join.
    pub fn arrived(&self) -> bool {
        let near = |s: &Spring, goal: f64| (s.x - goal).abs() < 0.01;
        !self.playing() && self.clock.x >= REST - 0.02 && self.pose.x > 0.98 && self.tone.iter().zip(self.tone_goal()).all(|(s, g)| near(s, g))
    }

    pub fn locked(&self) -> bool {
        self.phase == Phase::Locked
    }

    /// Music is moving the fluid right now, so its loudness matters.
    pub fn listening(&self) -> bool {
        self.flowing() && self.moving()
    }

    fn tone_goal(&self) -> Tone {
        // No further than the intensity allows. Above the normal one there is nothing left to take away.
        let part = |t: Tone, k: f64| t.map(|v| 1.0 + (v - 1.0) * k);
        let k = self.next.power.min(1.0);
        if self.picture {
            // Without a layer of ours the wallpaper is the user's own picture, and that is how it stays.
            if !self.layer || !self.animate {
                return [1.0; 5];
            }
            let (t, l) = (part(self.time.mild(), k), if self.low { part(PALE, k) } else { [1.0; 5] });
            return std::array::from_fn(|i| t[i] * l[i]);
        }
        let (t, l) = (self.time.tone(), if self.low { part(LOW, k) } else { [1.0; 5] });
        std::array::from_fn(|i| t[i] * l[i])
    }

    /// The settled desktop as a still picture, for when there is no live layer.
    pub fn still(&self) -> Look {
        Look { tone: self.tone_goal().map(|v| v as f32), ..Look::still(REST, 1.0, Daytime::Any) }
    }

    pub fn on(&mut self, e: Event, now: f64) {
        self.tick(now);
        match e {
            Event::Lock => self.phase = Phase::Locked,
            Event::QuietUnlock => {
                self.display = true;
                self.suspended = false;
                self.phase = Phase::Live;
            }
            Event::Attach => {
                if self.phase == Phase::Locked {
                    self.phase = Phase::Live;
                }
            }
            Event::Unlock => {
                // An unlock means someone is there, whatever the power messages said last.
                self.display = true;
                self.suspended = false;
                // Live is allowed too: the lock message can be missed around sleep.
                if !matches!(self.phase, Phase::Play { kind: Kind::Real, .. }) {
                    self.play(Kind::Real, !self.paused);
                }
            }
            Event::Preview => {
                if self.phase == Phase::Live {
                    self.play(Kind::Preview, true);
                }
            }
            Event::Input => {
                if let Phase::Play { dismissed: d @ None, .. } = &mut self.phase {
                    *d = Some(now);
                }
            }
            Event::TogglePause => {
                self.paused = !self.paused;
                if self.paused {
                    // Coast to a halt from here. A spring this fast into its curve never swings back.
                    self.goal = self.clock.x + self.clock.v * self.tau;
                }
            }
            Event::Display(on) => {
                self.display = on;
                if !on {
                    self.stop();
                }
            }
            Event::Suspend => {
                self.suspended = true;
                self.stop();
            }
            Event::Resume => self.suspended = false,
            Event::Fullscreen(on) => {
                self.fullscreen = on;
                if on {
                    self.stop();
                }
            }
            Event::Visible(v) => self.visible = v,
            Event::Guarded(g) => {
                self.guarded = g;
                if !g {
                    self.stop();
                }
            }
            Event::Animations(_) | Event::Safe(_) => {
                match e {
                    Event::Animations(on) => self.effects = on,
                    Event::Safe(on) => self.safe = on,
                    _ => {}
                }
                self.animate = self.effects && !self.safe;
                if !self.animate {
                    self.stop();
                }
            }
            Event::Abort => self.stop(),
            Event::Layer(on) => self.layer = on,
            Event::Charger(plugged) => {
                if self.react(KICK) {
                    match self.pulse {
                        // The one that is running goes out first. Of several in a row only the last one counts.
                        Some(_) => self.after = Some((plugged, self.after.map_or(0.0, |a| a.1))),
                        None => self.pulse = Some((plugged, 0.0)),
                    }
                }
            }
            Event::LowBattery(low) => {
                if self.low != low {
                    self.low = low;
                    self.react(0.5 * KICK);
                }
            }
            Event::Music { on, flow } => {
                if on && !self.music && self.react(KICK) && self.picture && !flow {
                    self.begin(Moment::Swell);
                }
                self.music = on;
                self.flow = on && flow;
            }
            // Without the tones apart, the middle ones are taken to follow at a distance. The high ones nobody can guess.
            Event::Loudness(l) => self.loud = [l, 0.5 * l, 0.0].map(|v| v.clamp(0.0, 1.0)),
            Event::Tones(t) => self.loud = t.map(|v| v.clamp(0.0, 1.0)),
            Event::Moment(m) => {
                let push = if m == Moment::Back { KICK } else { 0.5 * KICK };
                if self.react(push) {
                    self.begin(m);
                }
            }
            Event::Depth(d) => {
                self.depth = d.clamp(0.0, 1.0);
                if self.depth == 0.0 {
                    self.pull = self.pull.map(|_| Spring::default());
                }
            }
            Event::Mouse(d) => {
                if self.looking() {
                    // The eye goes along with the mouse, so what is near goes the other way.
                    let to = [0, 1].map(|n| self.pull[n].x - d[n] * REACH * self.depth);
                    let far = to[0].hypot(to[1]);
                    // The further out, the harder to pull: there is never an end to run into.
                    let was = self.pull[0].x.hypot(self.pull[1].x);
                    let most = if far > was { far.min(was + (far - was) * (1.0 - was / self.depth).max(0.0)) } else { far };
                    let k = if far > 1e-9 { most / far } else { 0.0 };
                    (0..2).for_each(|n| self.pull[n].x = to[n] * k);
                }
            }
            Event::Pictures(p) => self.picture = p,
            Event::Time(d) => {
                if self.time != d {
                    self.time = d;
                    self.react(KICK);
                }
            }
            Event::LockFrame(d) => self.lock_time = d,
            Event::Restyle => {
                self.swap = Some(0.0);
                self.react(KICK);
            }
            Event::Motion(m) => {
                self.next = m;
                if !self.playing() {
                    self.motion = m;
                }
            }
            Event::Off(off) => {
                self.off = off;
                if off {
                    self.stop();
                }
            }
        }
        if self.phase == Phase::Locked && !self.paused && self.animate {
            // Nobody can see it, so be done: an unlock without a transition finds the final picture.
            (self.goal, self.tau) = (REST, DRIFT);
            self.snap();
        } else if !self.animate {
            self.snap();
        }
    }

    /// Give the fluid a push, if someone can see it.
    fn react(&mut self, push: f64) -> bool {
        let seen = self.phase == Phase::Live && self.awake() && self.layer && !self.paused && self.next.power > 0.0;
        // Nothing in a picture follows the clock by itself.
        if seen && !self.picture {
            self.goal += push * self.motion.power;
            self.tau = self.tau.max(DRIFT / self.motion.speed);
        }
        seen
    }

    /// One that is going on already is not begun again: that would be a step.
    fn begin(&mut self, m: Moment) {
        self.moments[m as usize].get_or_insert(0.0);
    }

    /// Nothing of music, charger or a moment is left.
    fn hush(&mut self) {
        (self.beat, self.mid, self.high, self.glow, self.stir) = Default::default();
        (self.pull, self.lean) = Default::default();
        (self.lit, self.unlit) = (0.0, GLOW_APART);
        (self.pulse, self.after, self.moments) = (None, None, [None; 4]);
    }

    /// The same as a question.
    fn hushed(&self) -> bool {
        [self.beat, self.mid, self.high, self.glow, self.stir] == [Spring::default(); 5] && self.pulse.is_none() && self.moments == [None; 4]
    }

    /// Music may move the user's picture: only once it stands there by itself, so that it sets in from nothing.
    fn stirring(&self) -> bool {
        self.picture && self.flowing() && !self.playing() && self.pose == Spring::at(1.0)
    }

    /// The mouse may move near and far against each other now.
    pub fn looking(&self) -> bool {
        self.depth > 0.0 && self.phase == Phase::Live && self.awake() && self.layer && !self.paused && self.pose == Spring::at(1.0)
    }

    /// Near and far are not where they are at rest.
    pub fn leaning(&self) -> bool {
        (self.pull, self.lean) != Default::default()
    }

    /// Begin at rest.
    pub fn settle(&mut self) {
        self.snap();
    }

    /// Jump to where everything is heading. Behind the lock screen, or with animations off.
    fn snap(&mut self) {
        self.clock = Spring::at(self.goal);
        self.pose = Spring::at(1.0);
        self.tone = self.tone_goal().map(Spring::at);
        self.hush();
        self.swap = None;
    }

    fn play(&mut self, kind: Kind, wanted: bool) {
        self.phase = if wanted && self.guarded && self.animate && !self.fullscreen && !self.off {
            Phase::Play { kind, t0: self.now, dismissed: None, started: false }
        } else {
            Phase::Live
        };
    }

    /// End a running transition at once.
    fn stop(&mut self) {
        if self.playing() {
            self.phase = Phase::Live;
        }
    }

    /// Someone could be looking at the desktop.
    fn awake(&self) -> bool {
        self.animate && !self.off && self.display && !self.suspended && !self.fullscreen && self.visible
    }

    fn flowing(&self) -> bool {
        self.flow && self.layer && !self.paused && self.animate && self.next.power > 0.0
    }

    fn at_rest(&self) -> bool {
        (self.picture || self.clock == Spring::at(self.goal))
            && self.pose == Spring::at(1.0)
            && self.tone == self.tone_goal().map(Spring::at)
            && self.hushed()
            && !self.leaning()
            && self.swap.is_none()
            && !self.flowing()
    }

    /// True while the picture changes by itself.
    pub fn moving(&self) -> bool {
        match self.phase {
            Phase::Play { .. } => true,
            Phase::Locked => false,
            Phase::Live => self.awake() && !self.at_rest(),
        }
    }

    /// Advance to `now`.
    pub fn tick(&mut self, now: f64) {
        let dt = (now - self.now).clamp(0.0, MAX_STEP);
        let was_moving = self.moving();
        self.now = now;
        if !self.playing() {
            self.motion = self.next;
        }
        let Motion { speed, power, .. } = self.motion;

        if let Phase::Play { kind, t0, dismissed, started } = &mut self.phase {
            let (kind, t, dismissed) = (*kind, now - *t0, *dismissed);
            if dismissed.is_some_and(|d| now - d >= DISMISS) || t >= lead(kind) + ANIM / speed {
                self.phase = Phase::Live;
            } else if !*started && t >= opaque_at(kind) && dismissed.is_none() {
                // The overlay hides the desktop from here on, so the scene can go back to the lock frame unseen.
                *started = true;
                self.clock = Spring::at(0.0);
                self.goal = REST;
                self.tau = if self.layer { SURGE } else { SURGE_STILL } / speed;
                self.pose = Spring::at(0.0);
                self.tone = self.lock_time.tone().map(Spring::at);
                self.hush();
                self.swap = None;
                return;
            } else if *started && t < lead(kind) && dismissed.is_none() {
                return; // frozen
            }
        }
        if !was_moving {
            return;
        }
        let flowing = self.flowing();
        if flowing && !self.playing() {
            // The beat pushes directly. By way of the goal it would be smoothed away.
            let push = FLOW * speed * SWELL * (self.beat.x * power).clamp(0.0, 2.0) * dt;
            self.goal += FLOW * speed * dt + push;
            self.clock.x += push;
            self.tau = self.tau.max(DRIFT / speed);
        }
        self.clock.step(self.goal, self.tau, dt);
        if self.clock.x > WRAP {
            self.clock.x -= WRAP;
            self.goal -= WRAP;
        }
        self.pose.step(1.0, self.tau.min(SURGE / speed), dt);
        let (goal, tau) = (self.tone_goal(), if self.playing() { self.tau } else { TONE });
        for (s, g) in self.tone.iter_mut().zip(goal) {
            s.step(g, tau, dt);
        }
        let stirring = self.stirring();
        // With little battery left it goes calmly.
        let calm = if self.picture && self.low { 0.55 } else { 1.0 };
        let [loud, mid, high] = if if self.picture { stirring } else { flowing } { self.loud.map(|v| v * calm) } else { [0.0; 3] };
        let at = |s: &Spring, v: f64, (up, down): (f64, f64)| if v > s.x { up } else { down };
        self.beat.step(loud, at(&self.beat, loud, BEAT), dt);
        self.mid.step(mid, at(&self.mid, mid, (90.0, 240.0)), dt);
        self.high.step(high, at(&self.high, high, (40.0, 160.0)), dt);
        self.stir.step(if stirring { calm } else { 0.0 }, STIR, dt);
        for (p, l) in self.pull.iter_mut().zip(&mut self.lean) {
            p.step(0.0, BACK_TO_MIDDLE, dt);
            l.step(p.x, FOLLOW, dt);
        }
        self.unlit += dt;
        if loud > self.lit && (self.unlit >= GLOW_APART || self.unlit < GLOW.0) {
            // The first moments of a rise still find out how far it goes.
            self.unlit = if self.unlit >= GLOW_APART { 0.0 } else { self.unlit };
            self.lit = loud;
        } else if self.unlit >= GLOW.0 {
            self.lit = loud.min(self.lit);
        }
        self.glow.step(self.lit, at(&self.glow, self.lit, GLOW), dt);
        self.pulse = self.pulse.map(|(p, age)| (p, age + dt * speed)).filter(|(_, age)| *age < PULSE);
        self.after = self.after.map(|(p, gone)| (p, gone + dt));
        if let Some((p, _)) = self.after.filter(|(_, gone)| *gone >= LEAVE || self.pulse.is_none()) {
            (self.pulse, self.after) = (Some((p, 0.0)), None);
        }
        for (m, age) in [Moment::Song, Moment::Device, Moment::Back, Moment::Swell].into_iter().zip(&mut self.moments) {
            *age = age.map(|a| a + dt).filter(|a| *a < m.times().0);
        }
        self.swap = self.swap.map(|age| age + dt).filter(|age| *age < SWAP);
        if self.picture && self.at_rest() {
            // Nobody sees the clock of a picture, but `arrived` looks at it.
            self.goal = self.clock.x.max(REST);
            self.clock = Spring::at(self.goal);
        }
    }

    /// How strong a moment is now, 0..1..0, and how far along, 0..1.
    fn moment(&self, m: Moment) -> (f64, f64) {
        let (long, up, down) = m.times();
        self.moments[m as usize].map_or((0.0, 0.0), |a| (smooth(0.0, up, a) * (1.0 - smooth(down, long, a)), a / long))
    }

    /// Fluid speed as a share of the fastest the unlock surge ever gets.
    fn speed(&self) -> f64 {
        (self.clock.v * std::f64::consts::E * SURGE / self.motion.speed / REST).clamp(0.0, 1.0)
    }

    fn scene(&self) -> Look {
        let power = self.motion.power;
        let wave = self.pulse.map_or((0.0, 0.0), |(plugged, age)| {
            let out = 1.0 - (1.0 - (age / PULSE)).powi(3);
            let left = self.after.map_or(1.0, |(_, gone)| 1.0 - smooth(0.0, LEAVE, gone));
            let amp = smooth(0.0, 450.0, age) * (1.0 - smooth(900.0, PULSE, age)) * power * left;
            if plugged { (2.6 * out, amp) } else { (2.6 * (1.0 - out), -amp) }
        });
        let strong = |m: Moment| self.moment(m).0 * power;
        let glint = self.moment(Moment::Device);
        // A picture at rest is the same picture whatever the clock says.
        let still = self.picture && self.pose.x == 1.0 && self.hushed();
        Look {
            clock: if still { REST } else { self.clock.x } as f32,
            pose: self.pose.x as f32,
            energy: if still { 0.0 } else { self.speed().powi(2) * power } as f32, // squared, so the extra swing builds up from nothing
            beat: (self.beat.x * power + 0.5 * strong(Moment::Swell)) as f32,
            wave: (wave.0 as f32, wave.1 as f32),
            glow: (self.glow.x * power + 0.6 * strong(Moment::Swell)) as f32,
            mid: (self.mid.x * power) as f32,
            high: (self.high.x * power) as f32,
            stir: (self.stir.x * power) as f32,
            glide: strong(Moment::Song) as f32,
            wake: strong(Moment::Back) as f32,
            glint: (smooth(0.0, 1.0, glint.1) as f32, (glint.0 * power) as f32),
            lean: self.lean.map(|s| s.x as f32),
            tone: self.tone.map(|s| s.x as f32),
            blur: 0.0,
            alpha: 1.0,
        }
    }

    pub fn view(&self) -> View {
        let scene = self.scene();
        let frozen = Look::frozen(self.lock_time.tone());
        let view = |overlay, desktop, prepare| View {
            overlay,
            desktop,
            prepare,
            swap: self.swap.map_or(0.0, |age| 1.0 - smooth(0.0, SWAP, age)) as f32,
            gap: match self.speed() {
                _ if self.lean.iter().any(|s| s.v.abs() > QUICK) => 12.0,
                _ if self.playing() || self.pulse.is_some() || self.swap.is_some() || self.moments != [None; 4] => 12.0,
                // The last of it is less than a fifth of a pixel from frame to frame, 16 times a second.
                s if self.leaning() && s < 0.012 && !self.flowing() && self.lean.iter().all(|s| s.v.abs() < QUICK / 4.0) => 62.0,
                s if self.leaning() && s < 0.1 => 30.0,
                _ if self.picture => if self.hushed() && !self.flowing() { 62.0 } else { 30.0 },
                s if s < 0.012 => 62.0,
                s if s < 0.1 => 30.0,
                _ => 12.0, // on fast screens this skips refreshes and stays at 60 to 72 fps
            },
        };
        match self.phase {
            Phase::Live => view(None, scene, false),
            Phase::Locked => view(None, scene, !self.paused && self.animate),
            Phase::Play { kind, t0, dismissed, started } => {
                let a = if started { (self.now - t0 - lead(kind)).max(0.0) } else { 0.0 };
                let mut o = if started { scene } else { frozen };
                let anim = ANIM / self.motion.speed;
                o.blur = 1.0 - smooth(0.0, 0.32 * anim, a) as f32;
                o.alpha = 1.0 - smooth(0.7 * anim, anim, a) as f32;
                if kind == Kind::Preview {
                    let shown = (dismissed.unwrap_or(self.now) - t0).max(0.0);
                    o.alpha *= smooth(0.0, INTRO, shown) as f32;
                }
                if let Some(d) = dismissed {
                    o.alpha *= 1.0 - smooth(0.0, DISMISS, self.now - d) as f32;
                }
                let desktop = if !started && kind == Kind::Real { Look { blur: 0.0, ..frozen } } else { scene };
                view(Some(o), desktop, true)
            }
        }
    }
}

/// Time from the start until the animation itself begins.
fn lead(k: Kind) -> f64 {
    match k {
        Kind::Real => HOLD,
        Kind::Preview => INTRO + PREVIEW_HOLD,
    }
}

fn opaque_at(k: Kind) -> f64 {
    match k {
        Kind::Real => 0.0,
        Kind::Preview => INTRO,
    }
}

/// Longest an overlay can be up. The watchdog limit must stay above it.
#[cfg(test)]
const LONGEST: f64 = INTRO + PREVIEW_HOLD + ANIM * 100.0 / *crate::settings::SPEED.start() as f64;

#[cfg(test)]
mod tests {
    use super::*;
    const F: f64 = 1000.0 / 60.0;
    const FROZEN: fn() -> Look = || Look::frozen(Daytime::Day.tone());

    fn engine() -> Engine {
        let mut e = Engine::new(0.0, false, Daytime::Day);
        e.on(Event::Guarded(true), 0.0);
        e
    }

    /// Step frame by frame, handing every view to `f`.
    fn run(e: &mut Engine, from: f64, to: f64, mut f: impl FnMut(f64, View)) {
        let mut t = from;
        while t < to {
            e.tick(t);
            f(t, e.view());
            t += F;
        }
        e.tick(to);
        f(to, e.view());
    }

    /// Largest change of anything visible between two frames of the same scene.
    fn step(a: &Look, b: &Look) -> f32 {
        let tone = (0..5).map(|i| (a.tone[i] - b.tone[i]).abs()).fold(0.0, f32::max);
        let wave = if a.wave.1 != 0.0 && b.wave.1 != 0.0 { (a.wave.0 - b.wave.0).abs() } else { 0.0 };
        [(a.clock - b.clock).abs(), (a.pose - b.pose).abs(), (a.energy - b.energy).abs(), (a.wave.1 - b.wave.1).abs(), wave, tone].into_iter().fold(0.0, f32::max)
    }

    #[test]
    fn unlock_holds_then_surges_then_stops() {
        let mut e = engine();
        e.on(Event::Lock, 1000.0);
        assert!(!e.moving(), "locked must be idle");
        assert_eq!(e.view().overlay, None);
        assert_eq!(e.view().desktop, e.still());
        e.on(Event::Unlock, 5000.0);
        assert_eq!(e.view().overlay, Some(FROZEN()), "first frame equals the lock frame");
        run(&mut e, 5000.0, 5000.0 + HOLD - 1.0, |_, v| assert_eq!(v.overlay, Some(FROZEN())));
        e.tick(5000.0 + HOLD + ANIM - 1.0);
        assert!(e.view().overlay.is_some());
        e.tick(5000.0 + HOLD + ANIM);
        assert_eq!(e.view().overlay, None);
        assert!(e.moving(), "still gliding");
        run(&mut e, 5000.0 + HOLD + ANIM, 5000.0 + 8000.0, |_, _| {});
        assert!(!e.moving(), "comes to a full stop");
        assert_eq!(e.view().desktop, e.still(), "and stops exactly on the still picture");
    }

    #[test]
    fn behind_the_lock_screen_the_desktop_is_already_finished() {
        let mut e = engine();
        e.on(Event::Charger(true), 0.0);
        e.on(Event::Music { on: true, flow: true }, 0.0);
        run(&mut e, 0.0, 700.0, |_, _| {});
        e.on(Event::Lock, 700.0);
        assert_eq!(e.view().desktop, e.still(), "even when locked in the middle of a movement");
        e.on(Event::Music { on: false, flow: false }, 800.0);
        e.on(Event::Time(Daytime::Night), 9e6);
        assert_eq!(e.view().desktop, e.still(), "and when the hour changes meanwhile");
        assert_eq!(e.view().desktop.tone, Look::lock(Daytime::Night).tone);
    }

    #[test]
    fn a_quiet_unlock_shows_and_moves_nothing() {
        let mut e = engine();
        e.on(Event::Lock, 0.0);
        e.on(Event::Display(false), 10.0);
        e.on(Event::Suspend, 11.0);
        e.on(Event::QuietUnlock, 5000.0);
        run(&mut e, 5000.0, 8000.0, |t, v| {
            assert_eq!((v.overlay, v.desktop, v.prepare), (None, Look::still(REST, 1.0, Daytime::Day), false), "at {t}");
        });
        assert!(!e.moving() && !e.locked());
        e.on(Event::Charger(true), 8000.0);
        assert!(e.moving(), "awake again, although the power messages never came");
    }

    #[test]
    fn other_monitors_join_once_the_surge_has_arrived() {
        let mut e = engine();
        assert!(e.arrived());
        e.on(Event::Lock, 0.0);
        e.on(Event::Music { on: true, flow: true }, 0.0);
        e.on(Event::Unlock, 0.0);
        assert!(!e.arrived());
        let (mut at, mut t) = (None, 0.0);
        while t < 9000.0 && at.is_none() {
            e.tick(t);
            if e.arrived() {
                at = Some(t);
                let v = e.view().desktop;
                assert!(step(&v, &Look { energy: v.energy, ..e.still() }) < 0.05, "no visible jump at {t}: {v:?}");
            }
            t += F;
        }
        assert!(at.is_some_and(|t| t > HOLD + ANIM), "even while music keeps it moving: {at:?}");
    }

    #[test]
    fn everything_behind_shows_only_in_the_last_30_percent() {
        let mut e = engine();
        e.on(Event::Lock, 0.0);
        e.on(Event::Unlock, 0.0);
        run(&mut e, 0.0, HOLD + ANIM - F, |t, v| {
            let a = v.overlay.unwrap().alpha;
            if t <= HOLD + 0.7 * ANIM {
                assert_eq!(a, 1.0, "at {t}");
            }
        });
        assert!(e.view().overlay.unwrap().alpha < 0.01);
    }

    #[test]
    fn overlay_and_desktop_match_and_nothing_jumps() {
        for (kind, time) in [(Event::Unlock, Daytime::Day), (Event::Preview, Daytime::Day), (Event::Unlock, Daytime::Night)] {
            let mut e = engine();
            if kind == Event::Unlock {
                e.on(Event::Lock, 0.0);
            }
            e.on(Event::Time(time), 0.0); // the hour can change while locked
            e.on(kind, 0.0);
            let mut prev: Option<View> = None;
            run(&mut e, 0.0, 9000.0, |t, v| {
                if let Some(o) = v.overlay {
                    if t >= INTRO + F || kind == Event::Unlock {
                        assert_eq!(Look { blur: 0.0, alpha: 1.0, ..o }, v.desktop, "same scene at {t}");
                    }
                }
                if let Some(p) = prev {
                    let shown = |v: &View| v.overlay.map_or(v.desktop, |o| Look { blur: 0.0, alpha: 1.0, ..o });
                    if p.overlay.is_none_or(|o| o.alpha == 1.0) || v.overlay.is_none() {
                        assert!(step(&shown(&p), &shown(&v)) < 0.13, "jump at {t}: {p:?} {v:?}");
                    }
                    let (a, b) = (p.overlay.map_or(0.0, |o| o.alpha), v.overlay.map_or(0.0, |o| o.alpha));
                    assert!((a - b).abs() < 0.16, "alpha jump {a}->{b} at {t}");
                }
                prev = Some(v);
            });
            assert_eq!(e.view().overlay, None);
        }
    }

    #[test]
    fn surge_starts_and_ends_softly() {
        let mut e = engine();
        e.on(Event::Unlock, 0.0);
        let mut v = vec![];
        let mut last = 0.0;
        run(&mut e, 0.0, 8000.0, |_, w| {
            v.push(w.desktop.clock - last);
            last = w.desktop.clock;
        });
        let top = v.iter().cloned().fold(0.0, f32::max);
        let peak = v.iter().position(|x| *x == top).unwrap() as f64 * F - HOLD;
        assert!((300.0..560.0).contains(&peak), "fastest at {peak} ms");
        assert!(v.iter().all(|x| *x >= 0.0), "never flows backwards");
        assert!(v.windows(2).all(|w| (w[1] - w[0]).abs() < top * 0.16), "no sudden change of speed");
    }

    #[test]
    fn preview_starts_and_ends_invisible_and_fits_the_watchdog() {
        let mut e = engine();
        e.on(Event::Preview, 100.0);
        assert_eq!(e.view().overlay.unwrap().alpha, 0.0);
        let (mut up, mut full) = (0.0, false);
        run(&mut e, 100.0, 5000.0, |t, v| {
            if let Some(o) = v.overlay {
                up = t - 100.0;
                full |= o == FROZEN();
            }
        });
        assert!(full, "reaches the frozen frame");
        assert!(up <= LONGEST && LONGEST + 1000.0 < crate::watchdog::OVERLAY_LIMIT_MS as f64);
    }

    #[test]
    fn input_dismisses_quickly_at_any_moment() {
        for at in [0.0, 100.0, 349.0, 400.0, 700.0, 1000.0, 1840.0] {
            for kind in [Event::Unlock, Event::Preview] {
                let mut e = engine();
                e.on(kind, 0.0);
                run(&mut e, 0.0, at, |_, _| {});
                let before = e.view();
                e.on(Event::Input, at);
                assert!((e.view().overlay.unwrap().alpha - before.overlay.unwrap().alpha).abs() < 0.02, "no jump on dismiss at {at}");
                e.on(Event::Input, at + 60.0); // more input must not restart the fade
                assert!(e.view().overlay.map_or(0.0, |o| o.alpha) <= before.overlay.unwrap().alpha);
                e.tick(at + DISMISS);
                assert_eq!(e.view().overlay, None, "gone at {at}");
                run(&mut e, at + DISMISS, at + 9000.0, |_, _| {});
                assert_eq!(e.view().desktop, e.still());
            }
        }
    }

    #[test]
    fn input_outside_a_transition_does_nothing() {
        let mut e = engine();
        e.on(Event::Input, 10.0);
        assert_eq!(e.view().overlay, None);
        e.on(Event::Lock, 20.0);
        e.on(Event::Input, 30.0);
        e.on(Event::Unlock, 40.0);
        assert_eq!(e.view().overlay, Some(FROZEN()));
    }

    #[test]
    fn rapid_lock_unlock() {
        let mut e = engine();
        let mut t = 0.0;
        for i in 0..200 {
            e.on(Event::Lock, t);
            assert_eq!(e.view().overlay, None, "never topmost while locked");
            assert!(!e.moving());
            t += (i * 37 % 400) as f64;
            e.on(Event::Unlock, t);
            assert_eq!(e.view().overlay, Some(FROZEN()));
            t += (i * 91 % 2100) as f64;
            e.tick(t);
        }
        e.tick(t + 3000.0);
        assert_eq!(e.view().overlay, None);
    }

    #[test]
    fn duplicate_and_missing_messages() {
        let mut e = engine();
        e.on(Event::Unlock, 0.0); // lock message was missed
        assert!(e.playing());
        e.tick(600.0);
        let v = e.view();
        e.on(Event::Unlock, 600.0); // duplicate must not restart
        assert_eq!(e.view(), v);
        e.on(Event::Lock, 700.0);
        e.on(Event::Lock, 701.0);
        assert_eq!(e.view().overlay, None);
        e.on(Event::Attach, 800.0);
        assert!(!e.playing() && !e.moving(), "the lock has finished everything");
    }

    #[test]
    fn fullscreen_skips_and_cancels() {
        let mut e = engine();
        e.on(Event::Music { on: true, flow: true }, 0.0);
        assert!(e.moving());
        e.on(Event::Fullscreen(true), 0.0);
        assert!(!e.moving());
        e.on(Event::Lock, 1.0);
        e.on(Event::Unlock, 2.0);
        assert_eq!(e.view().overlay, None);
        e.on(Event::Preview, 3.0);
        assert!(!e.playing());
        e.on(Event::Fullscreen(false), 4.0);
        e.on(Event::Preview, 5.0);
        assert!(e.playing());
        e.on(Event::Fullscreen(true), 6.0);
        assert_eq!(e.view().overlay, None, "game starting mid-way wins");
    }

    #[test]
    fn sliders_change_the_way_but_not_the_goal() {
        for (speed, power) in [(0.6, 2.0), (1.6, 2.0), (1.6, 0.0), (1.0, 0.5)] {
            for ev in [Event::Unlock, Event::Preview, Event::Charger(true), Event::Music { on: true, flow: false }] {
                let mut e = engine();
                e.on(Event::Motion(Motion { speed, power }), 0.0);
                e.on(ev, 0.0);
                let transition = e.playing();
                if ev == Event::Unlock {
                    assert_eq!(e.view().overlay, Some(FROZEN()), "the lock image stays right");
                }
                let mut prev: Option<View> = None;
                let mut gone = 0.0;
                // What can be seen: the overlay while it covers everything, else the desktop.
                let shown = |v: &View| v.overlay.map_or(v.desktop, |o| Look { blur: 0.0, alpha: 1.0, ..o });
                run(&mut e, 0.0, 30_000.0, |t, v| {
                    if let Some(p) = prev.filter(|p| p.overlay.is_none_or(|o| o.alpha == 1.0) || v.overlay.is_none()) {
                        let (p, v) = (shown(&p), shown(&v));
                        if t > F {
                            assert!(step(&p, &v) < 0.27, "{speed} {power} {ev:?} jumps at {t}");
                            assert!(v.clock >= p.clock, "{speed} {power} {ev:?} flows back at {t}");
                        }
                    }
                    if v.overlay.is_some() {
                        gone = t;
                    }
                    prev = Some(v);
                });
                assert!(!e.moving(), "{speed} {power} {ev:?} stops");
                if transition {
                    let lead = if ev == Event::Unlock { HOLD } else { INTRO + PREVIEW_HOLD };
                    assert!((gone - lead - ANIM / speed).abs() < 2.0 * F);
                    assert_eq!(e.view().desktop, e.still());
                }
            }
        }
    }

    #[test]
    fn a_slider_moved_mid_way_waits_for_the_end() {
        let mut e = engine();
        e.on(Event::Unlock, 0.0);
        e.tick(1400.0);
        let v = e.view();
        e.on(Event::Motion(Motion { speed: 1.6, power: 0.0 }), 1400.0);
        assert_eq!(e.view(), v);
        e.tick(HOLD + ANIM);
        e.tick(HOLD + ANIM + 1.0);
        assert_eq!(e.motion.speed, 1.6);
    }

    #[test]
    fn switched_off_shows_nothing() {
        let mut e = engine();
        e.on(Event::Preview, 0.0);
        e.on(Event::Off(true), 300.0);
        for ev in [Event::Unlock, Event::Preview, Event::Charger(true)] {
            e.on(ev, 400.0);
            assert!(!e.playing() && !e.moving());
        }
        e.on(Event::Off(false), 500.0);
        e.on(Event::Preview, 500.0);
        assert!(e.playing());
    }

    #[test]
    fn no_watchdog_no_overlay() {
        let mut e = Engine::new(0.0, false, Daytime::Any);
        e.on(Event::Unlock, 0.0);
        assert_eq!(e.view().overlay, None);
        e.on(Event::Guarded(true), 1.0);
        e.on(Event::Preview, 1.0);
        assert!(e.playing());
        e.on(Event::Guarded(false), 2.0);
        assert_eq!(e.view().overlay, None);
    }

    #[test]
    fn pause_coasts_to_a_halt() {
        let mut e = engine();
        e.on(Event::Music { on: true, flow: true }, 0.0);
        run(&mut e, 0.0, 4000.0, |_, _| {});
        e.on(Event::TogglePause, 4000.0);
        assert!(e.moving(), "still slowing down");
        let mut last = 0.0;
        run(&mut e, 4000.0, 20_000.0, |_, v| {
            assert!(v.desktop.clock >= last, "never flows backwards");
            last = v.desktop.clock;
        });
        assert!(!e.moving());
        let c = e.view();
        e.on(Event::Charger(true), 21_000.0);
        assert!(!e.moving(), "no reactions while paused");
        e.on(Event::Lock, 99_001.0);
        assert_eq!(e.view(), c, "lock leaves a paused desktop alone");
        e.on(Event::Unlock, 99_002.0);
        assert_eq!(e.view(), c);
        e.on(Event::Preview, 99_003.0);
        assert!(e.playing(), "explicit preview still works");
        run(&mut e, 99_003.0, 110_000.0, |_, _| {});
        assert!(!e.moving(), "and comes to rest again");
    }

    #[test]
    fn sleep_and_display_off_are_idle() {
        let mut e = engine();
        e.on(Event::Preview, 0.0);
        e.on(Event::Display(false), 300.0);
        assert!(!e.moving() && e.view().overlay.is_none());
        e.on(Event::Suspend, 301.0);
        e.on(Event::Lock, 302.0);
        e.on(Event::Resume, 9e6);
        assert!(!e.moving(), "still locked");
        // Unlock arriving before the display-on message must still play.
        e.on(Event::Unlock, 9e6 + 10.0);
        assert_eq!(e.view().overlay, Some(FROZEN()));
    }

    #[test]
    fn covered_desktop_is_idle_and_picks_up_where_it_was() {
        let mut e = engine();
        e.on(Event::Charger(true), 0.0);
        run(&mut e, 0.0, 500.0, |_, _| {});
        let v = e.view();
        e.on(Event::Visible(false), 500.0);
        assert!(!e.moving());
        e.on(Event::Charger(false), 5000.0); // nobody saw it: no late replay
        e.on(Event::Visible(true), 60_000.0);
        assert_eq!(e.view(), v);
        assert!(e.moving());
        e.on(Event::Visible(false), 60_001.0);
        e.on(Event::Unlock, 60_002.0);
        assert!(e.moving(), "transitions run above the windows");
    }

    #[test]
    fn every_reaction_moves_a_little_and_then_stops() {
        let all = [
            Event::Charger(true),
            Event::Charger(false),
            Event::LowBattery(true),
            Event::Music { on: true, flow: false },
            Event::Time(Daytime::Dusk),
            Event::Restyle,
        ];
        for ev in all {
            let mut e = engine();
            assert!(!e.moving(), "at rest until something happens");
            e.on(ev, 0.0);
            assert!(e.moving(), "{ev:?}");
            let mut prev = e.view();
            run(&mut e, 0.0, 20_000.0, |t, v| {
                assert!(step(&prev.desktop, &v.desktop) < 0.09, "{ev:?} jumps at {t}");
                assert!(v.desktop.energy < 0.12, "{ev:?} is subtle");
                assert!((prev.swap - v.swap).abs() < 0.05 || prev.swap == 0.0);
                assert_eq!(v.overlay, None);
                prev = v;
            });
            assert!(!e.moving(), "{ev:?} ends");
        }
    }

    #[test]
    fn low_battery_and_time_of_day_change_the_tone_for_as_long_as_they_last() {
        let mut e = engine();
        let day = e.view().desktop.tone;
        e.on(Event::LowBattery(true), 0.0);
        run(&mut e, 0.0, 20_000.0, |_, _| {});
        let low = e.view().desktop.tone;
        assert!(low[3] < 0.6 * day[3] && low[4] < day[4]);
        e.on(Event::LowBattery(false), 20_000.0);
        run(&mut e, 20_000.0, 40_000.0, |_, _| {});
        assert_eq!(e.view().desktop.tone, day);
        assert_eq!(Daytime::at(0), (Daytime::Night, 300));
        assert_eq!(Daytime::at(5 * 60), (Daytime::Dawn, 180));
        assert_eq!(Daytime::at(12 * 60 + 30), (Daytime::Day, 270));
        assert_eq!(Daytime::at(19 * 60 + 59), (Daytime::Dusk, 1));
        assert_eq!(Daytime::at(23 * 60), (Daytime::Night, 360));
    }

    #[test]
    fn music_flows_until_it_stops() {
        let mut e = engine();
        e.on(Event::Music { on: true, flow: true }, 0.0);
        run(&mut e, 0.0, 60_000.0, |_, _| {});
        assert!(e.listening());
        e.on(Event::Loudness(0.8), 60_000.0);
        run(&mut e, 60_000.0, 61_000.0, |_, _| {});
        assert!(e.view().desktop.beat > 0.7);
        e.on(Event::Music { on: false, flow: false }, 61_000.0);
        run(&mut e, 61_000.0, 80_000.0, |_, _| {});
        assert!(!e.moving());
        assert_eq!(e.view().desktop.beat, 0.0);
    }

    /// The user's own picture on the desktop.
    fn pictured() -> Engine {
        let mut e = engine();
        e.on(Event::Pictures(true), 0.0);
        e.settle();
        assert!(!e.moving());
        e
    }

    #[test]
    fn reactions_wait_until_the_picture_has_arrived() {
        let mut e = pictured();
        e.on(Event::Lock, 0.0);
        e.on(Event::Unlock, 1000.0);
        e.on(Event::Music { on: true, flow: true }, 1300.0);
        let mut first = None;
        for t in (1000..15_000).step_by(10).map(f64::from) {
            e.tick(t);
            e.on(Event::Tones([1.0, 0.8, 0.8]), t);
            if t == 1500.0 {
                e.on(Event::Moment(Moment::Song), t);
            }
            let (v, d) = (e.view(), e.view().desktop);
            if v.overlay.is_some() || d.pose != 1.0 {
                assert!([d.beat, d.mid, d.high, d.stir, d.glide] == [0.0; 5] && v.overlay.is_none_or(|o| !o.stirred()), "the last frame of an unlock is exactly the picture, at {t}");
            } else if first.is_none() && d.stirred() {
                first = Some(t);
                assert!(d.stir < 0.1 && d.beat * d.stir < 0.1, "and from there music sets in softly: {d:?}");
            }
        }
        assert!(first.is_some() && e.view().desktop.stir > 0.5, "music goes on");
        // A new unlock in the middle of it begins with the lock picture, as always.
        e.on(Event::Lock, 15_000.0);
        e.on(Event::Unlock, 16_000.0);
        assert!(!e.view().overlay.unwrap().stirred() && !e.view().desktop.stirred());
    }

    #[test]
    fn nothing_reacts_where_nobody_sees_it() {
        let all = [Event::Charger(true), Event::Moment(Moment::Song), Event::Moment(Moment::Device), Event::Moment(Moment::Back), Event::Music { on: true, flow: true }];
        for why in [Event::Animations(false), Event::Display(false), Event::Fullscreen(true), Event::Lock, Event::Motion(Motion { speed: 1.0, power: 0.0 })] {
            for pictures in [false, true] {
                let mut e = if pictures { pictured() } else { engine() };
                e.on(why, 0.0);
                run(&mut e, 0.0, 10_000.0, |_, _| {});
                all.iter().for_each(|ev| e.on(*ev, 10_000.0));
                for t in (10_000..10_500).step_by(10).map(f64::from) {
                    e.on(Event::Loudness(1.0), t);
                    e.tick(t);
                    assert!(!e.view().desktop.stirred() && !e.moving(), "{why:?}, pictures: {pictures}");
                }
            }
        }
    }

    #[test]
    fn light_never_rises_more_than_about_twice_a_second() {
        for every in [500.0, 300.0, 120.0] {
            let mut e = pictured();
            e.on(Event::Music { on: true, flow: true }, 0.0);
            let (mut was, mut rising, mut rises) = (0.0, false, vec![]);
            for t in (0..20_000).step_by(10).map(f64::from) {
                e.tick(t);
                e.on(Event::Loudness((-(t % every) / 50.0).exp()), t);
                let g = e.view().desktop.glow;
                if g > was + 0.001 && !rising {
                    rises.push(t);
                }
                rising = g > was + 0.001;
                was = g;
            }
            assert!(rises.len() > 10, "every {every}: {}", rises.len());
            assert!(rises.windows(2).all(|w| w[1] - w[0] > 400.0), "every {every}: {rises:?}");
        }
    }

    #[test]
    fn a_beat_is_seen_at_once() {
        let mut e = engine();
        e.on(Event::Music { on: true, flow: true }, 0.0);
        run(&mut e, 0.0, 20_000.0, |_, _| {});
        let way = |e: &mut Engine, loud: f64, from: f64, ms: f64| {
            e.on(Event::Loudness(loud), from);
            let was = e.view().desktop.clock;
            run(e, from, from + ms, |_, _| {});
            (e.view().desktop.clock - was) as f64 / ms
        };
        let calm = way(&mut e, 0.0, 20_000.0, 1000.0);
        let hit = way(&mut e, 1.0, 21_000.0, 150.0);
        assert!(e.view().desktop.beat > 0.9, "{}", e.view().desktop.beat);
        assert!(hit > 2.0 * calm, "{hit} {calm}");
        way(&mut e, 0.0, 21_150.0, 350.0);
        assert!(e.view().desktop.beat < 0.35, "gone before the next: {}", e.view().desktop.beat);
    }

    #[test]
    fn animations_off_means_none_at_all() {
        let mut e = engine();
        e.on(Event::Preview, 0.0);
        e.on(Event::Animations(false), 500.0);
        assert!(!e.moving() && e.view().overlay.is_none());
        for ev in [Event::Preview, Event::Charger(true), Event::LowBattery(true), Event::Music { on: true, flow: true }, Event::Restyle, Event::Time(Daytime::Night), Event::Lock, Event::Unlock] {
            e.on(ev, 600.0);
            assert!(!e.moving(), "{ev:?}");
            assert_eq!(e.view().overlay, None);
        }
        assert_eq!(e.view().desktop.tone, e.still().tone, "colours still follow, in one step");
        e.on(Event::Animations(true), 700.0);
        e.on(Event::Preview, 700.0);
        assert!(e.playing());
    }

    #[test]
    fn safe_mode_is_still_and_ends() {
        let mut e = engine();
        e.on(Event::Preview, 0.0);
        e.on(Event::Safe(true), 500.0);
        assert!(!e.moving() && e.view().overlay.is_none());
        e.on(Event::Animations(true), 510.0);
        for ev in [Event::Preview, Event::Charger(true), Event::Music { on: true, flow: true }, Event::Lock, Event::Unlock] {
            e.on(ev, 600.0);
            assert!(!e.moving() && !e.view().prepare, "{ev:?}");
        }
        assert!(e.blocked().unwrap().contains("safe mode"));
        e.on(Event::Safe(false), 700.0);
        e.on(Event::Music { on: false, flow: false }, 700.0);
        e.on(Event::Preview, 700.0);
        assert!(e.playing());
        e.on(Event::Abort, 1500.0);
        assert_eq!(e.view().overlay, None);
    }

    #[test]
    fn dark_whenever_nobody_can_look() {
        let mut e = engine();
        assert!(!e.dark());
        for (off, on) in [(Event::Lock, Event::Unlock), (Event::Display(false), Event::Display(true)), (Event::Suspend, Event::Resume)] {
            e.on(off, 0.0);
            assert!(e.dark() && !e.moving(), "{off:?}");
            e.on(on, 1.0);
            assert!(!e.dark(), "{on:?}");
        }
    }

    #[test]
    fn detail_only_goes_while_it_rushes_and_comes_back_smoothly() {
        let mut e = engine();
        e.on(Event::Unlock, 0.0);
        assert_eq!(e.rush(), 0.0, "the lock frame has all of it");
        let (mut last, mut top) = (0.0, 0.0f64);
        run(&mut e, 0.0, HOLD - 1.0, |_, _| {});
        let mut t = HOLD;
        while t < 9000.0 {
            e.tick(t);
            // It may drop at once under the full blur, but once the picture is sharp the change has to be slow.
            assert!(t < HOLD + 0.32 * ANIM || (e.rush() - last).abs() < 0.06, "{t}: {} {last}", e.rush());
            last = e.rush();
            top = top.max(last);
            t += F;
        }
        assert_eq!((top, last), (1.0, 0.0));
    }

    #[test]
    fn without_a_live_layer_the_overlay_ends_on_the_still_picture() {
        let mut e = engine();
        e.on(Event::Layer(false), 0.0);
        e.on(Event::Charger(true), 1.0);
        assert!(!e.moving());
        e.on(Event::Lock, 2.0);
        e.on(Event::Unlock, 10.0);
        run(&mut e, 10.0, 10.0 + HOLD + ANIM - F, |_, _| {});
        let (v, s) = (e.view(), e.still());
        assert!((v.desktop.clock - s.clock).abs() < 0.07 && (v.desktop.pose - s.pose).abs() < 0.02, "{v:?}");
    }

    #[test]
    fn the_mouse_moves_near_and_far_and_they_come_back_without_a_jump() {
        for strength in [0.1, 0.6, 1.0] {
            let mut e = engine();
            e.on(Event::Pictures(true), 0.0);
            e.settle();
            e.on(Event::Mouse([0.5, 0.0]), 0.0);
            assert!(!e.looking() && !e.leaning(), "off until asked for");
            e.on(Event::Depth(strength), 0.0);
            assert!(e.looking() && !e.moving(), "the mouse is still, so nothing is drawn");
            let (mut was, mut most, mut steps) = ([0.0f32; 2], 0.0f32, 0.0f32);
            let mut watch = |e: &Engine| {
                let l = e.view().desktop.lean;
                steps = steps.max((l[0] - was[0]).hypot(l[1] - was[1]));
                most = most.max(l[0].hypot(l[1]));
                was = l;
                l
            };
            // From side to side as fast as anybody can, and then it is let go.
            let mut t = 0.0f64;
            while t < 2000.0 {
                e.on(Event::Mouse([0.12 * (t / 90.0).cos(), 0.08 * (t / 130.0).sin()]), t);
                t += F;
                e.tick(t);
                watch(&e);
            }
            let left = watch(&e);
            assert!(strength < 0.5 || e.rush() > 0.9, "{strength}: a smaller picture may help: {}", e.rush());
            assert!(e.moving() && most <= strength as f32 && steps < 0.16, "{strength}: {most} {steps}");
            assert!(left != [0.0; 2]);
            let (mut last, until) = (9.0f32, t + 5000.0);
            let (mut rush, mut gaps) = (1.0, vec![]);
            while e.moving() && t < until {
                let before = e.view().desktop.lean;
                rush = e.rush();
                gaps.push(e.view().gap);
                t += F;
                e.tick(t);
                let l = e.view().desktop.lean;
                last = (l[0] - before[0]).hypot(l[1] - before[1]);
            }
            // 1.0 is less than 3 % of the height, so this is a small part of a pixel on any screen.
            gaps.dedup();
            assert!(gaps.ends_with(&[30.0, 62.0]), "{strength}: less and less often: {gaps:?}");
            assert!(rush < 0.05, "{strength}: whole again before it rests: {rush}");
            assert!(!e.moving() && e.view().desktop == e.still() && last < 0.004, "{strength}: the last step is {last}");
        }
    }

    #[test]
    fn near_and_far_wait_while_nobody_may_see_them_move() {
        let on = || {
            let mut e = engine();
            e.on(Event::Pictures(true), 0.0);
            e.settle();
            e.on(Event::Depth(1.0), 0.0);
            e.on(Event::Mouse([0.3, 0.2]), 0.0);
            run(&mut e, 0.0, 200.0, |_, _| {});
            assert!(e.leaning());
            e
        };
        // Gentle, battery saver and safe mode set it to nothing. What has moved goes back softly.
        let mut e = on();
        let was = e.view().desktop.lean;
        e.on(Event::Depth(0.0), 200.0);
        assert!(!e.looking() && e.view().desktop.lean == was);
        run(&mut e, 200.0, 4000.0, |_, _| {});
        assert!(!e.leaning() && !e.moving());
        // An unlock begins and ends with the picture as it is.
        let mut e = on();
        e.on(Event::Lock, 200.0);
        assert!(!e.looking() && e.view().desktop == e.still() && !e.moving());
        e.on(Event::Mouse([0.3, 0.2]), 210.0);
        e.on(Event::Unlock, 300.0);
        e.on(Event::Mouse([0.3, 0.2]), 310.0);
        run(&mut e, 300.0, 300.0 + HOLD + 200.0, |_, v| assert!(v.desktop.lean == [0.0; 2] && v.overlay.is_none_or(|o| o.lean == [0.0; 2])));
    }

    #[test]
    fn a_stall_never_skips_far_ahead() {
        let mut e = engine();
        e.on(Event::Music { on: true, flow: true }, 0.0);
        run(&mut e, 0.0, 5000.0, |_, _| {});
        let c = e.view().desktop.clock;
        e.tick(60_000.0);
        assert!(e.view().desktop.clock - c < 0.06);
    }

    #[test]
    fn clock_wraps_seamlessly_and_ignores_the_frame_rate() {
        for k in 1..60 {
            let k = k as f64 / 100.0;
            assert!(((k * (1.234 + WRAP)).sin() - (k * 1.234).sin()).abs() < 1e-9);
        }
        let mut e = engine();
        e.clock.x = WRAP - 0.5;
        e.goal = WRAP + 1.0;
        run(&mut e, 0.0, 20_000.0, |_, v| assert!((0.0..=WRAP as f32).contains(&v.desktop.clock)));
        assert!((e.view().desktop.clock - 1.0).abs() < 1e-3);

        let clock = |f: f64| {
            let mut e = engine();
            e.on(Event::Unlock, 0.0);
            let mut t = 0.0f64;
            while t < 1500.0 {
                e.tick(t);
                t += f;
            }
            e.tick(1500.0);
            e.clock.x
        };
        assert!((clock(1000.0 / 60.0) - clock(1000.0 / 144.0)).abs() < 0.08);
    }
}
