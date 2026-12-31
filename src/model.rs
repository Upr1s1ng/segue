//! Finding the things in a photo with a small trained model (U-2-Net, `assets\model`), through the machine learning
//! that comes with Windows, on the processor. It needs about half a gigabyte for a moment, so it always runs in a short-lived
//! process of its own, and only while a pair is being prepared. Without the model, `things` does what it can.
use crate::log;
use crate::pair::{Img, Map};
use std::io::{Read, Write};
use std::path::Path;
use windows::core::*;
use windows::AI::MachineLearning::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;

/// What goes in and what comes out is a square of this many pixels a side.
const SIDE: usize = 320;
const PIXELS: usize = SIDE * SIDE;
const FILE: &str = "u2netp.onnx";
/// It takes about a second. After this long it hangs.
#[cfg(not(test))]
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

/// A picture as the model wants it: squeezed into the square, red, green and blue. Sharply (Lanczos), as it was trained:
/// after a plain mean it misses fine things such as leaves.
fn squeeze(i: &Img) -> Vec<u8> {
    // Which pixels of a line of `n` make up each of ours, and how much of each.
    let shares = |n: usize| -> Vec<(usize, Vec<f32>)> {
        let k = n as f32 / SIDE as f32;
        let wide = 3.0 * k.max(1.0);
        (0..SIDE).map(|t| {
            let mid = (t as f32 + 0.5) * k;
            let (from, to) = ((mid - wide).max(0.0) as usize, ((mid + wide).ceil() as usize).min(n));
            let sinc = |x: f32| if x.abs() < 1e-4 { 1.0 } else { (x * std::f32::consts::PI).sin() / (x * std::f32::consts::PI) };
            let v: Vec<f32> = (from..to).map(|x| (x as f32 + 0.5 - mid) / k.max(1.0)).map(|x| if x.abs() < 3.0 { sinc(x) * sinc(x / 3.0) } else { 0.0 }).collect();
            let all: f32 = v.iter().sum();
            (from, v.iter().map(|v| v / all).collect())
        }).collect()
    };
    let (across, down) = (shares(i.w as usize), shares(i.h as usize));
    let px = i.px.as_chunks::<4>().0;
    let lines: Vec<[f32; 3]> = px.chunks_exact(i.w as usize).flat_map(|l| across.iter().map(|(from, v)| {
        v.iter().zip(&l[*from..]).fold([0.0; 3], |s, (k, p)| [s[0] + k * p[2] as f32, s[1] + k * p[1] as f32, s[2] + k * p[0] as f32])
    })).collect();
    down.iter().flat_map(|(from, v)| {
        let mut l = vec![[0.0f32; 3]; SIDE];
        for (k, from) in v.iter().zip(lines[from * SIDE..].as_chunks::<SIDE>().0) {
            l.iter_mut().zip(from).for_each(|(s, p)| (0..3).for_each(|c| s[c] += k * p[c]));
        }
        l
    }).flatten().map(|v| v.round().clamp(0.0, 255.0) as u8).collect()
}

fn open(model: &Path) -> Result<LearningModelSession> {
    let m = LearningModel::LoadFromFilePath(&HSTRING::from(model))?;
    LearningModelSession::CreateFromModelOnDevice(&m, &LearningModelDevice::Create(LearningModelDeviceKind::Cpu)?)
}

/// How likely every spot is to be part of a thing, 0..255, for squares one after the other.
fn think(s: &LearningModelSession, squares: &[u8]) -> Result<Vec<u8>> {
    let m = s.Model()?;
    let (i, o) = (m.InputFeatures()?.GetAt(0)?.Name()?, m.OutputFeatures()?.GetAt(0)?.Name()?);
    let mut out = vec![];
    for q in squares.as_chunks::<{ PIXELS * 3 }>().0 {
        // As it was trained: the brightest is 1, then the usual mean and spread of each colour.
        let top = *q.iter().max().unwrap_or(&1).max(&1) as f32;
        let (mean, spread) = ([0.485, 0.456, 0.406], [0.229, 0.224, 0.225]);
        let v: Vec<f32> = (0..3).flat_map(|c| (0..PIXELS).map(move |n| (q[n * 3 + c] as f32 / top - mean[c]) / spread[c])).collect();
        let b = LearningModelBinding::CreateFromSession(s)?;
        b.Bind(&i, &TensorFloat::CreateFromArray(&windows_collections::IIterable::<i64>::from(vec![1, 3, SIDE as i64, SIDE as i64]), &v)?)?;
        let r = s.Evaluate(&b, h!(""))?;
        let r: TensorFloat = r.Outputs()?.Lookup(&o)?.cast()?;
        let mut v = vec![0.0f32; PIXELS];
        if r.GetAsVectorView()?.GetMany(0, &mut v)? as usize != PIXELS {
            return Err(E_UNEXPECTED.into());
        }
        out.extend(v.iter().map(|v| (v * 255.0).round() as u8));
    }
    Ok(out)
}

/// `segue --cut`: squares come in, masks go out.
pub fn work() -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let mut squares = vec![];
    std::io::stdin().read_to_end(&mut squares)?;
    let model = std::env::current_exe()?.with_file_name(FILE);
    std::io::stdout().write_all(&think(&open(&model)?, &squares)?)?;
    Ok(())
}

/// The same from a process that lives on.
#[cfg(not(test))]
fn ask(squares: Vec<u8>) -> std::io::Result<Vec<u8>> {
    use std::process::{Command, Stdio};
    let exe = std::env::current_exe()?;
    if !exe.with_file_name(FILE).exists() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "there is no model beside segue.exe"));
    }
    let mut c = Command::new(exe).arg("--cut").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let (to, from) = (c.stdin.take(), c.stdout.take());
    let (say, hear) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // It reads everything before it says anything, so neither waits for the other.
        let sent = to.map_or(Ok(()), |mut t| t.write_all(&squares));
        let mut v = vec![];
        let _ = say.send(sent.and_then(|_| from.map_or(Ok(0), |mut f| f.read_to_end(&mut v))).map(|_| v));
    });
    let r = hear.recv_timeout(PATIENCE).unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()));
    if r.is_err() {
        let _ = c.kill();
    }
    let end = c.wait()?;
    r.and_then(|v| if end.success() { Ok(v) } else { Err(std::io::Error::other(format!("it ended with {end}"))) })
}

/// Tests have no Segue to call. They share one model, and can be run without it.
#[cfg(test)]
fn ask(squares: Vec<u8>) -> std::io::Result<Vec<u8>> {
    if std::env::var_os("SEGUE_NO_MODEL").is_some() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    static ONE: std::sync::Mutex<Option<LearningModelSession>> = std::sync::Mutex::new(None);
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if one.is_none() {
        *one = Some(open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/model").join(FILE))?);
    }
    Ok(think(one.as_ref().unwrap(), &squares)?)
}

/// For each picture how likely every spot is to be part of a thing, 0..1. None = this has to go without the model.
pub fn masks(all: &[&Img]) -> Option<Vec<Map>> {
    let t = std::time::Instant::now();
    let v = ask(all.iter().flat_map(|i| squeeze(i)).collect()).inspect_err(|e| log!("pictures: going without the model: {e}")).ok()?;
    log!("pictures: the model took {} ms", t.elapsed().as_millis());
    (v.len() == all.len() * PIXELS).then(|| v.as_chunks::<PIXELS>().0.iter().map(|m| Map { w: SIDE, h: SIDE, v: m.iter().map(|v| *v as f32 / 255.0).collect() }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw((w, h): (u32, u32), f: impl Fn(f32, f32) -> [u8; 3]) -> Img {
        Img { w, h, px: (0..w * h).flat_map(|i| { let c = f((i % w) as f32 / w as f32, (i / w) as f32 / h as f32); [c[2], c[1], c[0], 255] }).collect() }
    }

    #[test]
    fn a_picture_is_squeezed_without_changing_its_colours() {
        for size in [(1920, 1080), (333, 777), (320, 320), (64, 36)] {
            let v = squeeze(&draw(size, |x, _| if x < 0.5 { [200, 90, 30] } else { [10, 120, 250] }));
            assert_eq!(v.len(), PIXELS * 3);
            for y in [0, 160, 319] {
                assert_eq!((&v[(y * SIDE + 40) * 3..][..3], &v[(y * SIDE + 280) * 3..][..3]), (&[200u8, 90, 30][..], &[10u8, 120, 250][..]), "{size:?}");
            }
        }
    }

    #[test]
    fn the_model_sees_a_thing_and_not_what_is_around_it() {
        let on = |x: f32, y: f32| ((x - 0.4) / 0.10).powi(2) + ((y - 0.55) / 0.3).powi(2) < 1.0;
        let i = draw((960, 540), |x, y| if on(x, y) { [170, (60.0 + 30.0 * (y * 60.0).sin()) as u8, 40] } else { [150, (180.0 + 30.0 * y) as u8, 225] });
        let Some(m) = masks(&[&i, &i]) else {
            // Some Windows Servers come without it. There Segue goes without the model too.
            assert!(std::env::var_os("CI").is_some() || std::env::var_os("SEGUE_NO_MODEL").is_some(), "the model did not run");
            return;
        };
        assert!(m.len() == 2 && m[0].v == m[1].v);
        let wrong = (0..PIXELS).filter(|n| (m[0].v[*n] > 0.5) != on((n % SIDE) as f32 / SIDE as f32, (n / SIDE) as f32 / SIDE as f32)).count();
        assert!(wrong < PIXELS / 100, "{wrong} spots wrong");
    }
}
