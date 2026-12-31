//! Four colours from a photo: a quiet background and three that stand apart from each other.
use crate::settings::{Colors, Rgb};
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;

type Lab = [f32; 3];

pub fn linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn encode(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round() as u8
}

/// OKLab: distances here match what the eye sees.
fn lab(c: Rgb) -> Lab {
    let [r, g, b] = c.map(linear);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn rgb(c: Lab) -> Rgb {
    let l = (c[0] + 0.396_337_78 * c[1] + 0.215_803_76 * c[2]).powi(3);
    let m = (c[0] - 0.105_561_346 * c[1] - 0.063_854_17 * c[2]).powi(3);
    let s = (c[0] - 0.089_484_18 * c[1] - 1.291_485_5 * c[2]).powi(3);
    [
        encode(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
        encode(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s),
        encode(-0.004_196_086 * l - 0.703_418_6 * m + 1.707_614_7 * s),
    ]
}

fn dist(a: Lab, b: Lab) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum()
}

fn chroma(c: Lab) -> f32 {
    c[1].hypot(c[2])
}

/// Group the pixels (k-means), biggest group first.
fn groups(px: &[Lab]) -> Vec<(Lab, f32)> {
    let mean = |v: &mut dyn Iterator<Item = &Lab>| {
        let (mut s, mut n) = ([0.0f32; 3], 0.0f32);
        for p in v {
            (0..3).for_each(|i| s[i] += p[i]);
            n += 1.0;
        }
        (s.map(|x| x / n.max(1.0)), n)
    };
    // Start from pixels far apart, so small but striking colours get a group too.
    let mut mid = vec![mean(&mut px.iter()).0];
    while mid.len() < 8 {
        let far = |p: &Lab| mid.iter().map(|m| dist(*p, *m)).fold(f32::MAX, f32::min);
        match px.iter().max_by(|a, b| far(a).total_cmp(&far(b))) {
            Some(p) if far(p) > 1e-4 => mid.push(*p),
            _ => break,
        }
    }
    let nearest = |p: &Lab, mid: &[Lab]| (0..mid.len()).min_by(|a, b| dist(*p, mid[*a]).total_cmp(&dist(*p, mid[*b]))).unwrap_or(0);
    let mut out = vec![];
    for _ in 0..12 {
        let own: Vec<usize> = px.iter().map(|p| nearest(p, &mid)).collect();
        out = (0..mid.len()).map(|k| mean(&mut px.iter().zip(&own).filter(|(_, o)| **o == k).map(|(p, _)| p))).collect();
        out.iter().enumerate().filter(|(_, g)| g.1 > 0.0).for_each(|(k, g)| mid[k] = g.0);
    }
    out.retain(|g| g.1 > 0.0);
    out.iter_mut().for_each(|g| g.1 /= px.len() as f32);
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

pub fn pick(px: &[Rgb]) -> Colors {
    let px: Vec<Lab> = px.iter().map(|c| lab(*c)).collect();
    let g = groups(&px);
    // Background: common and not colourful. Kept away from mid grey, where neither light nor dark ink reads.
    let mut back = g.iter().max_by(|a, b| (a.1.sqrt() - 1.5 * chroma(a.0)).total_cmp(&(b.1.sqrt() - 1.5 * chroma(b.0)))).map_or([0.2, 0.0, 0.0], |g| g.0);
    let average = px.iter().map(|p| p[0]).sum::<f32>() / px.len().max(1) as f32;
    back[0] = if average > 0.72 && back[0] > 0.7 { back[0].max(0.90) } else { back[0].clamp(0.17, 0.27) };
    let mut fluid: Vec<Lab> = vec![];
    while fluid.len() < 3 {
        let score = |c: &(Lab, f32)| {
            let apart = fluid.iter().chain([&back]).map(|o| dist(c.0, *o).sqrt()).fold(f32::MAX, f32::min);
            (chroma(c.0) + 0.04) * c.1.powf(0.25) * apart.min(0.25)
        };
        match g.iter().filter(|c| fluid.iter().all(|f| dist(c.0, *f) > 0.003)).max_by(|a, b| score(a).total_cmp(&score(b))) {
            Some(c) => fluid.push(c.0),
            None => break,
        }
    }
    // Bright enough to be seen on a dark ground, dark enough on a light one.
    let (dark, bright) = if back[0] > 0.6 { (0.30, 0.62) } else { (0.50, 0.86) };
    fluid.iter_mut().for_each(|c| c[0] = c[0].clamp(dark, bright));
    let mut kept: Vec<Lab> = vec![];
    for c in fluid {
        if kept.iter().all(|k| dist(c, *k) > 0.003) {
            kept.push(c);
        }
    }
    let mut fluid = kept;
    // A photo with fewer colours than we need: lighter and darker versions of what is there.
    let base = fluid.first().copied().unwrap_or([0.6, 0.0, 0.0]);
    for l in [dark, bright, (dark + bright) / 2.0] {
        let c = [l, base[1], base[2]];
        if fluid.len() < 3 && fluid.iter().all(|f| dist(c, *f) > 0.003) {
            fluid.push(c);
        }
    }
    [rgb(back), rgb(fluid[0]), rgb(fluid[1]), rgb(fluid[2])]
}

pub fn from_photo(path: &Path) -> Result<Colors> {
    const N: u32 = 96;
    let wide = HSTRING::from(path);
    let mut b = vec![0u8; (N * N * 4) as usize];
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let frame = f.CreateDecoderFromFilename(&wide, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        // Scaling straight from the decoder keeps big photos from ever being held at full size.
        let small = f.CreateBitmapScaler()?;
        small.Initialize(&frame, N, N, WICBitmapInterpolationModeFant)?;
        let bgr = f.CreateFormatConverter()?;
        bgr.Initialize(&small, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        bgr.CopyPixels(std::ptr::null(), N * 4, &mut b)?;
    }
    Ok(pick(&b.as_chunks::<4>().0.iter().map(|p| [p[2], p[1], p[0]]).collect::<Vec<_>>()))
}

/// Write BGRA pixels as a PNG.
pub fn save_png(path: &Path, w: u32, h: u32, bgra: &[u8]) -> Result<()> {
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let s = f.CreateStream()?;
        s.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        e.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(|| Error::from_hresult(E_POINTER))?;
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        let mut fmt = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut fmt)?;
        let rgb: Vec<u8> = bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        frame.WritePixels(h, w * 3, &rgb)?;
        frame.Commit()?;
        e.Commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_the_round_trip() {
        for c in [[0, 0, 0], [255, 255, 255], [232, 93, 74], [16, 22, 43], [0, 255, 0]] {
            let r = rgb(lab(c));
            assert!((0..3).all(|i| r[i].abs_diff(c[i]) <= 1), "{c:?} {r:?}");
        }
    }

    #[test]
    fn finds_the_colours_of_a_photo() {
        // Mostly dark blue, some orange, a little green and pink.
        let mut px = vec![[18, 24, 52]; 7000];
        px.extend(vec![[240, 140, 40]; 1500]);
        px.extend(vec![[60, 170, 90]; 400]);
        px.extend(vec![[230, 90, 160]; 300]);
        let c = pick(&px);
        assert!(c[0][2] > c[0][0] && c[0].iter().all(|v| *v < 80), "dark blue ground: {c:?}");
        for want in [[240, 140, 40], [60, 170, 90], [230, 90, 160]] {
            assert!(c[1..].iter().any(|g| dist(lab(*g), lab(want)) < 0.01), "{want:?} in {c:?}");
        }
    }

    #[test]
    fn plain_and_grey_photos_still_give_four_different_colours() {
        for px in [vec![[128, 128, 128]; 500], vec![[255, 255, 255]; 500], vec![[0, 0, 0]; 500], vec![[200, 30, 30]; 500]] {
            let c = pick(&px);
            for i in 0..4 {
                for j in 0..i {
                    assert_ne!(c[i], c[j], "{:?} gives {c:?}", px[0]);
                }
            }
        }
    }
}
