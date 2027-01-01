//! Is music playing, and how loud is it right now. Also whether headphones were connected, which Windows tells the same way.
use crate::engine::Event;
use crate::{log, win};
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Media::MediaPlaybackType;
use windows::Win32::Foundation::{HWND, PROPERTYKEY};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

type Manager = GlobalSystemMediaTransportControlsSessionManager;
type Session = GlobalSystemMediaTransportControlsSession;

/// Windows tells us when any player starts, stops or goes on to another song. Sends `Msg::Music` and `Msg::Song`.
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

/// What a player has to say: false = it started, stopped, came or went, true = what it plays is described differently.
fn follow(main: HWND, tx: Sender<bool>, rx: Receiver<bool>) -> Result<()> {
    let m = Manager::RequestAsync()?.join()?;
    let t = tx.clone();
    m.SessionsChanged(&TypedEventHandler::new(move |_, _| {
        let _ = t.send(false);
        Ok(())
    }))?;
    let mut heard: Vec<(Session, i64, i64)> = vec![];
    let mut last = false;
    let mut since = std::time::Instant::now();
    let mut song = false;
    loop {
        for (s, state, title) in heard.drain(..) {
            let _ = s.RemovePlaybackInfoChanged(state);
            let _ = s.RemoveMediaPropertiesChanged(title);
        }
        let mut on = false;
        for s in m.GetSessions()? {
            let (t, u) = (tx.clone(), tx.clone());
            let state = s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                let _ = t.send(false);
                Ok(())
            }))?;
            let here = playing(&s).unwrap_or(false);
            // Only that there is another song, never which: title and artist are not read.
            let title = s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = u.send(here);
                Ok(())
            }))
            .unwrap_or_default(); // a player that does not tell is still music
            on |= here;
            heard.push((s, state, title));
        }
        if on != last {
            (last, since) = (on, std::time::Instant::now());
            win::post(main, win::WM_MUSIC, on as usize);
        } else if on && song && since.elapsed() > SONG {
            // The first description comes when music starts, and a picture of the cover a moment after the title.
            since = std::time::Instant::now();
            win::post(main, win::WM_SONG, 0);
        }
        let Ok(first) = rx.recv() else { return Ok(()) };
        song = first;
        // Players report a change several times in a row, and flicker between tracks.
        std::thread::sleep(std::time::Duration::from_millis(400));
        while let Ok(more) = rx.try_recv() {
            song |= more;
        }
    }
}

fn playing(s: &Session) -> Result<bool> {
    let i = s.GetPlaybackInfo()?;
    let film = i.PlaybackType().and_then(|t| t.Value()).is_ok_and(|t| t == MediaPlaybackType::Video);
    Ok(i.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing && !film)
}

/// No song is shorter than this.
const SONG: std::time::Duration = std::time::Duration::from_secs(5);

/// Sends `Msg::Device` when headphones or speakers are connected, until it is dropped.
pub struct Plugs(IMMDeviceEnumerator, IMMNotificationClient);

#[implement(IMMNotificationClient)]
struct Plugged(usize);

impl IMMNotificationClient_Impl for Plugged_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, state: DEVICE_STATE) -> Result<()> {
        // Names of outputs begin like this, those of microphones with {0.0.1.
        let out = unsafe { id.to_string() }.is_ok_and(|s| s.starts_with("{0.0.0."));
        if out && state == DEVICE_STATE_ACTIVE {
            win::post(HWND(self.0 as _), win::WM_DEVICE, 0);
        }
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

impl Plugs {
    pub fn new(main: HWND) -> Result<Self> {
        unsafe {
            let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let c: IMMNotificationClient = Plugged(main.0 as usize).into();
            e.RegisterEndpointNotificationCallback(&c)?;
            Ok(Self(e, c))
        }
    }
}

impl Drop for Plugs {
    fn drop(&mut self) {
        let _ = unsafe { self.0.UnregisterEndpointNotificationCallback(&self.1) };
    }
}

/// Loudness of whatever the default speakers play. Reads one number, never the sound itself. Only if the user asks for
/// the tones apart does it look at the sound as it passes.
pub struct Meter {
    dev: Option<IAudioMeterInformation>,
    /// Asked to tell the tones apart. Without `tones` it cannot.
    pub apart: bool,
    tones: Option<Tones>,
    /// One for each of the tones.
    ears: [Ear; 3],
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
    pub fn new(apart: bool) -> Self {
        let tones = if apart { Tones::open().inspect_err(|e| log!("cannot tell the tones apart: {e}")).ok() } else { None };
        Self { dev: open().ok(), apart, tones, ears: Default::default(), quiet: 0, ear: Ear::default(), last: 0.0 }
    }

    /// What is heard now, for the engine.
    pub fn level(&mut self, now: f64) -> Event {
        let v = self.dev.as_ref().and_then(|d| unsafe { d.GetPeakValue() }.ok()).unwrap_or(0.0) as f64;
        self.quiet = if v > 0.0 { 0 } else { self.quiet + 1 };
        if self.quiet >= 120 {
            *self = Self::new(self.apart);
        }
        let dt = (now - std::mem::replace(&mut self.last, now)).clamp(0.0, 200.0);
        let all = self.ear.hear(v, dt);
        match self.tones.as_mut().map(Tones::read) {
            // Some speakers hand over silence while they are muted. The loudness is still there.
            Some(Ok(t)) if t == [0.0; 3] && v > 0.0 => Event::Loudness(all),
            Some(Ok(t)) => Event::Tones(std::array::from_fn(|i| self.ears[i].hear(t[i], dt))),
            Some(Err(_)) => {
                self.tones = None; // the speakers are gone; the next ones are found by `quiet`, or when music starts again
                Event::Loudness(all)
            }
            None => Event::Loudness(all),
        }
    }
}

/// Low, middle and high tones of what the default speakers play. Windows hands over the sound in small pieces. Each is
/// reduced to three numbers on the spot and given back: none of it is kept, written anywhere or sent.
struct Tones {
    client: IAudioClient,
    get: IAudioCaptureClient,
    channels: usize,
    split: Split,
}

/// Two soft filters each way, which is as much as a picture needs.
struct Split {
    low: f32,
    high: f32,
    a: [f32; 2],
    b: [f32; 2],
}

impl Split {
    fn new(rate: f32) -> Self {
        let near = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / rate).exp();
        Self { low: near(160.0), high: near(3200.0), a: [0.0; 2], b: [0.0; 2] }
    }

    fn hear(&mut self, v: f32) -> [f32; 3] {
        let step = |s: &mut [f32; 2], k: f32| {
            s[0] += (v - s[0]) * k;
            s[1] += (s[0] - s[1]) * k;
            s[1]
        };
        let (low, body) = (step(&mut self.a, self.low), step(&mut self.b, self.high));
        [low, body - low, v - body]
    }
}

impl Tones {
    fn open() -> Result<Self> {
        unsafe {
            let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IAudioClient = e.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)?;
            let f = client.GetMixFormat()?;
            let (tag, bits, channels, rate) = ((*f).wFormatTag, (*f).wBitsPerSample, (*f).nChannels as usize, (*f).nSamplesPerSec);
            let floats = bits == 32 && match tag as u32 {
                3 => true, // WAVE_FORMAT_IEEE_FLOAT
                0xFFFE => (&raw const (*(f as *const WAVEFORMATEXTENSIBLE)).SubFormat).read_unaligned() == FLOATS,
                _ => false,
            };
            // A fifth of a second, in units of 100 ns: twice the longest pause between two frames.
            let ok = if floats && channels > 0 { client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, f, None) } else { Err(AUDCLNT_E_UNSUPPORTED_FORMAT.into()) };
            CoTaskMemFree(Some(f as _));
            ok?;
            let get = client.GetService()?;
            client.Start()?;
            Ok(Self { client, get, channels, split: Split::new(rate as f32) })
        }
    }

    /// The loudest of each since the last time.
    fn read(&mut self) -> Result<[f64; 3]> {
        let mut top = [0.0f32; 3];
        unsafe {
            while self.get.GetNextPacketSize()? > 0 {
                let (mut p, mut n, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.get.GetBuffer(&mut p, &mut n, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 && !p.is_null() {
                    for v in std::slice::from_raw_parts(p as *const f32, n as usize * self.channels).chunks_exact(self.channels) {
                        let now = self.split.hear(v.iter().sum::<f32>() / self.channels as f32);
                        (0..3).for_each(|i| top[i] = top[i].max(now[i].abs()));
                    }
                }
                self.get.ReleaseBuffer(n)?;
            }
        }
        Ok(top.map(|v| if v.is_finite() { v as f64 } else { 0.0 }))
    }
}

impl Drop for Tones {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

/// KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
const FLOATS: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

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

    #[test]
    fn low_middle_and_high_tones_are_told_apart() {
        let loudest = |hz: f32| {
            let mut s = Split::new(48_000.0);
            let all: Vec<[f32; 3]> = (0..24_000).map(|i| s.hear((i as f32 * hz * std::f32::consts::TAU / 48_000.0).sin())).collect();
            let top: [f32; 3] = std::array::from_fn(|k| all[12_000..].iter().map(|v| v[k].abs()).fold(0.0, f32::max));
            (0..3).max_by(|a, b| top[*a].total_cmp(&top[*b])).unwrap()
        };
        assert_eq!([50.0, 80.0, 600.0, 1200.0, 7000.0, 12_000.0].map(loudest), [0, 0, 1, 1, 2, 2]);
    }

    /// The real thing, as far as it goes without somebody plugging something in.
    #[test]
    fn windows_lets_us_listen_for_devices_and_songs() {
        use windows::Win32::UI::WindowsAndMessaging::*;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_POPUP, 0, 0, 0, 0, None, None, None, None).unwrap();
            drop(win::UsbWatch::new(h).unwrap());
            match Plugs::new(h) {
                Ok(p) => {
                    let id = HSTRING::from("{0.0.0.00000000}.{speakers}");
                    p.1.OnDeviceStateChanged(&id, DEVICE_STATE_ACTIVE).unwrap();
                    let mut m = MSG::default();
                    assert!(PeekMessageW(&mut m, Some(h), win::WM_DEVICE, win::WM_DEVICE, PM_REMOVE).as_bool(), "headphones");
                    p.1.OnDeviceStateChanged(&id, DEVICE_STATE_UNPLUGGED).unwrap();
                    p.1.OnDeviceStateChanged(&HSTRING::from("{0.0.1.00000000}.{microphone}"), DEVICE_STATE_ACTIVE).unwrap();
                    assert!(!PeekMessageW(&mut m, Some(h), win::WM_DEVICE, win::WM_DEVICE, PM_REMOVE).as_bool(), "nothing else");
                }
                Err(e) => println!("no sound service here: {e}"),
            }
            let (tx, rx) = channel();
            let (stop, h2) = (tx.clone(), h.0 as usize);
            let t = std::thread::spawn(move || {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                follow(HWND(h2 as _), tx, rx)
            });
            stop.send(true).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1500));
            if t.is_finished() {
                println!("no players can be watched here: {:?}", t.join().unwrap());
            }
            DestroyWindow(h).unwrap();
        }
    }

    /// Plays tones far too quiet to hear and looks where they arrive. Needs speakers and nothing else playing.
    #[test]
    #[ignore = "needs speakers and silence"]
    fn real_tones_arrive_apart() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let c: IAudioClient = e.GetDefaultAudioEndpoint(eRender, eMultimedia).unwrap().Activate(CLSCTX_ALL, None).unwrap();
            let volume: windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume = e.GetDefaultAudioEndpoint(eRender, eMultimedia).unwrap().Activate(CLSCTX_ALL, None).unwrap();
            if volume.GetMute().unwrap().as_bool() || volume.GetMasterVolumeLevelScalar().unwrap() < 0.05 {
                return println!("skipped: the speakers are muted, so there is nothing to hear");
            }
            let f = c.GetMixFormat().unwrap();
            let (rate, channels) = ((*f).nSamplesPerSec as f32, (*f).nChannels as usize);
            c.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, f, None).unwrap();
            let out: IAudioRenderClient = c.GetService().unwrap();
            let mut t = Tones::open().unwrap();
            c.Start().unwrap();
            let (mut n, size) = (0u32, c.GetBufferSize().unwrap());
            for (i, hz) in [70.0f32, 900.0, 9000.0].into_iter().enumerate() {
                let mut top = [0.0f64; 3];
                for round in 0..25 {
                    let free = size - c.GetCurrentPadding().unwrap();
                    let p = out.GetBuffer(free).unwrap() as *mut f32;
                    for k in 0..free as usize * channels {
                        let at = (n + (k / channels) as u32) as f32 / rate;
                        *p.add(k) = 0.0005 * (at * hz * std::f32::consts::TAU).sin();
                    }
                    n += free;
                    out.ReleaseBuffer(free, 0).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(30));
                    let now = t.read().unwrap();
                    if round > 12 {
                        (0..3).for_each(|k| top[k] = top[k].max(now[k]));
                    }
                }
                println!("{hz} Hz: {top:.5?}");
                assert!((0..3).all(|k| top[i] >= top[k]) && top[i] > 0.0001, "{hz} Hz: {top:?}");
            }
            c.Stop().unwrap();
        }
    }

    /// What this PC plays right now. Reads the loudness, nothing else.
    #[test]
    #[ignore = "needs music"]
    fn listen() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
        let (mut m, mut e) = (Meter::new(true), Ear::default());
        for _ in 0..240 {
            std::thread::sleep(std::time::Duration::from_millis(33));
            let v = m.dev.as_ref().map_or(0.0, |d| unsafe { d.GetPeakValue() }.unwrap_or(0.0)) as f64;
            println!("{v:.3} {:40} {:.2?}", "#".repeat((40.0 * e.hear(v, 33.0)) as usize), m.tones.as_mut().map(Tones::read));
        }
        m.quiet = 0;
    }
}
