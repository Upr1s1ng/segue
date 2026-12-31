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
}

impl Meter {
    pub fn new() -> Self {
        Self { dev: open().ok(), quiet: 0 }
    }

    pub fn level(&mut self) -> f64 {
        let v = self.dev.as_ref().and_then(|d| unsafe { d.GetPeakValue() }.ok()).unwrap_or(0.0) as f64;
        self.quiet = if v > 0.0 { 0 } else { self.quiet + 1 };
        if self.quiet >= 120 {
            *self = Self::new();
        }
        v.powf(0.7)
    }
}

fn open() -> Result<IAudioMeterInformation> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        e.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)
    }
}
