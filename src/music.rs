//! Is music playing, and how loud is it right now.
use crate::{log, win};
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Media::MediaPlaybackType;
use windows::Win32::Foundation::HWND;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

type Manager = GlobalSystemMediaTransportControlsSessionManager;
type Session = GlobalSystemMediaTransportControlsSession;

/// Windows tells us when any player starts or stops. Sends `Msg::Music` on every change.
pub fn watch(main: HWND) {
    let main = main.0 as usize;
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let (tx, rx) = channel();
        if let Err(e) = follow(HWND(main as _), tx, rx) {
            log!("music: {e}");
        }
    });
}

fn follow(main: HWND, tx: Sender<()>, rx: Receiver<()>) -> Result<()> {
    let m = Manager::RequestAsync()?.join()?;
    let t = tx.clone();
    m.SessionsChanged(&TypedEventHandler::new(move |_, _| {
        let _ = t.send(());
        Ok(())
    }))?;
    let mut heard: Vec<(Session, i64)> = vec![];
    let mut last = false;
    loop {
        for (s, token) in heard.drain(..) {
            let _ = s.RemovePlaybackInfoChanged(token);
        }
        let mut on = false;
        for s in m.GetSessions()? {
            let t = tx.clone();
            let token = s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                let _ = t.send(());
                Ok(())
            }))?;
            on |= playing(&s).unwrap_or(false);
            heard.push((s, token));
        }
        if on != last {
            last = on;
            win::post(main, win::WM_MUSIC, on as usize);
        }
        if rx.recv().is_err() {
            return Ok(());
        }
        // Players report a change several times in a row, and flicker between tracks.
        std::thread::sleep(std::time::Duration::from_millis(400));
        while rx.try_recv().is_ok() {}
    }
}

fn playing(s: &Session) -> Result<bool> {
    let i = s.GetPlaybackInfo()?;
    let film = i.PlaybackType().and_then(|t| t.Value()).is_ok_and(|t| t == MediaPlaybackType::Video);
    Ok(i.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing && !film)
}

/// Loudness of whatever the default speakers play. Reads one number, never the sound itself.
pub struct Meter {
    dev: Option<IAudioMeterInformation>,
    /// Silent for this many readings. The default speakers may have changed.
    quiet: u32,
    ear: Ear,
    last: f64,
}

/// Turns loudness into beats. Recorded music is loud nearly all the time, so what counts is how far a moment stands
/// out from the ones around it, whatever the volume.
#[derive(Default)]
struct Ear {
    /// Loudest lately, slowly forgotten.
    top: f64,
    mean: f64,
}

impl Ear {
    /// 0 to 1. `dt`: ms since the last one.
    fn hear(&mut self, v: f64, dt: f64) -> f64 {
        let near = |tau: f64| 1.0 - (-dt / tau).exp();
        self.top = v.max(self.top + (v - self.top) * near(6000.0));
        self.mean += (v - self.mean) * near(700.0);
        if self.top < 0.002 {
            return 0.0;
        }
        let beat = (v - self.mean) / (self.top - self.mean).max(0.1 * self.top);
        0.25 * v / self.top + 0.75 * beat.clamp(0.0, 1.0)
    }
}

impl Meter {
    pub fn new() -> Self {
        Self { dev: open().ok(), quiet: 0, ear: Ear::default(), last: 0.0 }
    }

    pub fn level(&mut self, now: f64) -> f64 {
        let v = self.dev.as_ref().and_then(|d| unsafe { d.GetPeakValue() }.ok()).unwrap_or(0.0) as f64;
        self.quiet = if v > 0.0 { 0 } else { self.quiet + 1 };
        if self.quiet >= 120 {
            *self = Self::new();
        }
        let dt = (now - std::mem::replace(&mut self.last, now)).clamp(0.0, 200.0);
        self.ear.hear(v, dt)
    }
}

fn open() -> Result<IAudioMeterInformation> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        e.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two beats a second on top of a carpet of sound, for ten seconds. What is made of the last four.
    fn song(volume: f64, carpet: f64) -> (f64, f64) {
        let mut e = Ear::default();
        let v: Vec<f64> = (0..300)
            .map(|i| {
                let t = i as f64 * 33.0;
                e.hear(volume * (carpet + (1.0 - carpet) * (-(t % 500.0) / 90.0).exp()), 33.0)
            })
            .collect();
        v[180..].iter().fold((1.0, 0.0), |(lo, hi): (f64, f64), v| (lo.min(*v), hi.max(*v)))
    }

    #[test]
    fn beats_stand_out_at_any_volume() {
        for (volume, carpet) in [(1.0, 0.2), (0.05, 0.2), (0.9, 0.75), (0.02, 0.6)] {
            let (lo, hi) = song(volume, carpet);
            assert!(lo < 0.3 && hi > 0.8, "{volume} {carpet}: {lo} to {hi}");
        }
        let mut e = Ear::default();
        assert!((0..100).all(|_| e.hear(0.0, 33.0) == 0.0), "silence");
    }

    /// What this PC plays right now. Reads the loudness, nothing else.
    #[test]
    #[ignore = "needs music"]
    fn listen() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
        let (mut m, mut e) = (Meter::new(), Ear::default());
        for _ in 0..240 {
            std::thread::sleep(std::time::Duration::from_millis(33));
            let v = m.dev.as_ref().map_or(0.0, |d| unsafe { d.GetPeakValue() }.unwrap_or(0.0)) as f64;
            println!("{v:.3} {}", "#".repeat((40.0 * e.hear(v, 33.0)) as usize));
        }
        m.quiet = 0;
    }
}
