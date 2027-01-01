//! One Direct3D 11 device and the fluid shaders, drawing to any number of surfaces.
use crate::alive::{self, Alive};
use crate::blend::{Blend, Kind};
use crate::depth;
use crate::engine::Look;
use crate::log;
use crate::pair::{Img, Maps, Pics, Turn};
use crate::palette::linear;
use crate::settings::{Paint, Style};
use crate::travel::{self, Path};
use std::cell::{Cell, RefCell};
use std::mem::size_of;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

/// Blur radius on a 1080 px high screen.
const BLUR_PX: f32 = 60.0;

#[repr(C)]
#[derive(Default)]
struct Params {
    res: [f32; 2],
    clock: f32,
    pose: f32,
    energy: f32,
    beat: f32,
    wave: [f32; 2],
    colors: [[f32; 4]; 4],
    /// red, green, blue, saturation, light
    tone: [f32; 5],
    blur: f32,
    alpha: f32,
    taps: f32,
    /// Share of the source texture that holds the picture.
    part: [f32; 2],
    lod: f32,
    /// 1 = a picture that reacts writes its depth into alpha.
    carry: f32,
    /// Light of the beat, middle tones, high tones, how much music stirs a picture.
    sound: [f32; 4],
    /// A glance aside, coming back, a glint and its strength.
    turn: [f32; 4],
    /// Seen from one side: x and y, -1..1.
    lean: [f32; 4],
}

/// What the shader gets that moves near and far against each other.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Lean {
    /// How far they move apart, what stays where it is, whether the depth is in the picture's alpha.
    eye: [f32; 4],
    /// Size of the picture and of its depth.
    span: [f32; 4],
}

/// What an overlay pass reads and how. The default is a plain, sharp copy.
struct From<'a> {
    tex: Option<&'a ID3D11ShaderResourceView>,
    /// Radius as a share of `BLUR_PX`.
    blur: f32,
    taps: f32,
    lod: f32,
    part: [f32; 2],
}

impl<'a> From<'a> {
    fn sharp(tex: &'a ID3D11ShaderResourceView, lod: f32, part: [f32; 2]) -> Self {
        Self { tex: Some(tex), blur: 0.0, taps: 0.0, lod, part }
    }
}

/// How much work a frame may be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quality {
    /// Share of the full width and height that is really drawn, up to 1.
    pub scale: f32,
    /// Fewer samples for the blur.
    pub light: bool,
    /// Every pixel at full size, for the frame that takes over from the lock screen.
    pub exact: bool,
}

impl Quality {
    #[cfg(test)]
    pub const EXACT: Self = Self { scale: 1.0, light: false, exact: true };
    pub const FULL: Self = Self { scale: 1.0, light: false, exact: false };
}

pub struct Gfx {
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    factory: IDXGIFactory2,
    dcomp: IDCompositionDevice,
    vs: ID3D11VertexShader,
    cells: ID3D11ShaderResourceView,
    /// In the order of `Style::ALL`. Made when first drawn, and `shed` lets go of those no longer in use.
    styles: RefCell<[Option<Program>; Style::COUNT]>,
    /// What scenes made of triangles are drawn with. Only while one of them is drawn.
    solid: RefCell<Option<Solid>>,
    ps_overlay: ID3D11PixelShader,
    cb: ID3D11Buffer,
    /// Where everything is in this frame, for `Turn::Travel` and those after it.
    stage: ID3D11Buffer,
    smp: ID3D11SamplerState,
    blend: ID3D11BlendState,
    clock: Clock,
    /// Only while something moves: at rest the pictures are where they are shown and nowhere else.
    pairs: RefCell<Vec<Pair>>,
    /// Only while the desktop reacts to something.
    alive: RefCell<Vec<Live>>,
}

/// What draws one style.
#[derive(Clone)]
struct Program {
    ps: ID3D11PixelShader,
    /// Only for a style that works something out once per frame.
    vs: Option<ID3D11VertexShader>,
    /// Triangles in front of what `ps` draws.
    mesh: Option<Mesh>,
}

#[derive(Clone)]
struct Mesh {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    /// Corners. The shader works out where each one is, so there is nothing to load.
    n: u32,
}

/// Triangles need to know what is in front, and four samples per pixel for clean edges.
struct Solid {
    ps_merge: ID3D11PixelShader,
    /// Nearer is larger, the far end is 0.
    depth: ID3D11DepthStencilState,
    flat: ID3D11DepthStencilState,
    target: ID3D11RenderTargetView,
    seen: ID3D11ShaderResourceView,
    front: ID3D11DepthStencilView,
    size: (u32, u32),
}

macro_rules! code {
    ($($name:literal)*) => { [$(include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso"))),*] };
}

/// In the order of `Style`
static STYLES: [&[u8]; Style::COUNT] = code!("ribbons" "blobs" "ink" "aurora" "paper" "chrome" "glass" "dunes" "threads" "contours" "stars" "dots" "planet" "valley" "crystal" "island" "city" "diorama");

/// In the order of `Turn::ALL`
static TURNS: [&[u8]; Turn::ALL.len()] = code!("melt" "bleed" "silk" "rings" "depth" "match" "travel" "flight" "shape" "glow" "grains");

/// Shaders of the scenes made of triangles, and how many corners they have.
fn mesh_code(s: Style) -> Option<(&'static [u8], &'static [u8], u32)> {
    macro_rules! mesh {
        ($n:literal) => { (include_bytes!(concat!(env!("OUT_DIR"), "/vs_", $n, ".cso")).as_slice(), include_bytes!(concat!(env!("OUT_DIR"), "/solid_", $n, ".cso")).as_slice(), corners(s)) };
    }
    Some(match s {
        Style::Valley => mesh!("valley"),
        Style::City => mesh!("city"),
        _ => return None,
    })
}

/// Must agree with the numbers at the top of each of those shaders.
fn corners(s: Style) -> u32 {
    match s {
        Style::Valley => 150_768,
        Style::City => 138_240,
        _ => 0,
    }
}

/// The user's two pictures on the GPU for one size of screen, and the maps that lead one into the other.
struct Pair {
    pics: Pics,
    size: (u32, u32),
    turn: Turn,
    a: ID3D11ShaderResourceView,
    /// From slot 2 on, whatever the shader of this turn reads.
    rest: Vec<Option<ID3D11ShaderResourceView>>,
    stage: Stage,
    ps: ID3D11PixelShader,
    /// Only for `Turn::Grains`: what draws the strokes, and how many there are.
    strokes: Option<(Program, u32)>,
}

/// Picture B taken apart on the GPU, so that it can react.
struct Live {
    pics: Pics,
    size: (u32, u32),
    b: ID3D11ShaderResourceView,
    /// Its things, what is behind them, how near everything is, what is behind near things, and the picture once more.
    rest: [Option<ID3D11ShaderResourceView>; 5],
    what: Alive,
    /// How much of `depth::MOST` it can take. 0 = nothing is known about near and far.
    room: f32,
    ps: ID3D11PixelShader,
    lean: ID3D11PixelShader,
    /// The picture while it reacts, seen from straight ahead. Only when both happen at once.
    front: RefCell<Option<Front>>,
}

/// A texture to draw into and read from, and its size.
type Front = (ID3D11RenderTargetView, ID3D11ShaderResourceView, (u32, u32));

/// What works out where everything is in a frame.
enum Stage {
    Fixed,
    Travel(Path),
    Blend(Box<Blend>),
}

/// Slots for textures that a turn may use, from 2 on.
const SLOTS: usize = 9;

/// Times one frame on the GPU itself, and tells when the GPU is through with it.
struct Clock {
    span: ID3D11Query,
    from: ID3D11Query,
    to: ID3D11Query,
    open: Cell<bool>,
    ms: Cell<Option<f64>>,
}

impl Clock {
    fn new(dev: &ID3D11Device) -> Result<Self> {
        let query = |q| {
            let mut out = None;
            unsafe { dev.CreateQuery(&D3D11_QUERY_DESC { Query: q, MiscFlags: 0 }, Some(&mut out))? };
            made(out)
        };
        Ok(Self { span: query(D3D11_QUERY_TIMESTAMP_DISJOINT)?, from: query(D3D11_QUERY_TIMESTAMP)?, to: query(D3D11_QUERY_TIMESTAMP)?, open: Cell::new(false), ms: Cell::new(None) })
    }
}

#[cfg(not(test))]
fn turn_code(t: Turn) -> &'static [u8] {
    TURNS[t as usize]
}

/// What draws the picture while it reacts, and what shows it from one side.
#[cfg(not(test))]
fn alive_code() -> [&'static [u8]; 2] {
    [include_bytes!(concat!(env!("OUT_DIR"), "/alive.cso")), include_bytes!(concat!(env!("OUT_DIR"), "/lean.cso"))]
}

#[cfg(test)]
fn alive_code() -> [&'static [u8]; 2] {
    let built: [&'static [u8]; 2] = [include_bytes!(concat!(env!("OUT_DIR"), "/alive.cso")), include_bytes!(concat!(env!("OUT_DIR"), "/lean.cso"))];
    [0, 1].map(|n| tests::fresh(&["alive", "lean"], ["ps_alive", "ps_lean"][n]).map_or(built[n], |v| v.leak()))
}

#[cfg(not(test))]
fn blend_code(entry: &str) -> &'static [u8] {
    if entry == "vs_strokes" { include_bytes!(concat!(env!("OUT_DIR"), "/vs_strokes.cso")) } else { include_bytes!(concat!(env!("OUT_DIR"), "/strokes.cso")) }
}

/// With `FRESH=1` the tests compile the shaders as they are on disk now, without a build.
#[cfg(test)]
fn turn_code(t: Turn) -> &'static [u8] {
    let more: &[&str] = match t {
        Turn::Travel => &["travel"],
        t if t as usize > Turn::Travel as usize => &["pictures", "blend"],
        _ => &["pictures"],
    };
    tests::fresh(more, &format!("ps_{}", t.name())).map_or(TURNS[t as usize], |v| v.leak())
}

#[cfg(test)]
fn blend_code(entry: &str) -> &'static [u8] {
    let built: &'static [u8] = if entry == "vs_strokes" { include_bytes!(concat!(env!("OUT_DIR"), "/vs_strokes.cso")) } else { include_bytes!(concat!(env!("OUT_DIR"), "/strokes.cso")) };
    tests::fresh(&["pictures", "blend"], entry).map_or(built, |v| v.leak())
}

/// A window's swap chain. Dropping it detaches it from the window.
pub struct Surface {
    swap: IDXGISwapChain1,
    back: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    size: (u32, u32),
    /// Smaller pictures are drawn here first. Only while something moves.
    work: RefCell<Option<(ID3D11RenderTargetView, ID3D11ShaderResourceView)>>,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
}

/// The scene as a texture, so it can be blurred. What a blur is going to wipe out anyway is never drawn:
/// the wider the blur, the smaller the scene, straight into a lower mip level.
struct Film {
    picture: ID3D11Texture2D,
    scene: ID3D11ShaderResourceView,
    /// Every mip level on its own: to draw into, and to read from.
    steps: Vec<(ID3D11RenderTargetView, ID3D11ShaderResourceView)>,
    /// Finished blur at half and at a quarter of the size. A wide blur has no detail to lose.
    soft: [ID3D11RenderTargetView; 2],
    softs: ID3D11ShaderResourceView,
    size: (u32, u32),
    /// What it holds now, so a picture that stands still is drawn only once.
    holds: Cell<Option<Held>>,
}

#[derive(Clone, Copy, PartialEq)]
struct Held {
    paint: Paint,
    look: Look,
    step: usize,
    soft: Option<usize>,
    part: [f32; 2],
    light: bool,
    exact: bool,
}

pub struct Overlay {
    surface: Surface,
    film: Film,
}

/// The fluid as a picture inside the settings window.
pub struct Pane {
    film: Film,
    rtv: ID3D11RenderTargetView,
    pub picture: ID3D11Texture2D,
}

impl Surface {
    pub fn back(&self) -> &ID3D11Texture2D {
        &self.back
    }

    /// Nothing moves any more.
    pub fn rest(&self) {
        self.work.take();
    }
}

impl Overlay {
    /// The scene is in there sharp, not only as much of it as the blur needs.
    pub fn sharp(&self) -> bool {
        self.film.holds.get().is_some_and(|h| h.step == 0)
    }
}

/// How to blur what the film holds.
fn blurred<'a>(f: &'a Film, h: &Held) -> From<'a> {
    let px = h.look.blur * BLUR_PX * f.size.1 as f32 / 1080.0;
    // A small circle is full with fewer samples, which counts where every pixel is worked out. Where they are further
    // apart they read a smaller copy, so none of the picture is skipped.
    let taps = match h {
        _ if h.exact || (h.step > 0 && !h.light) => 48.0,
        _ => (4.0f32 * px).clamp(10.0, if h.light { 16.0 } else { 48.0 }),
    };
    let lod = if px < 0.12 { 0.0 } else { (px * (std::f32::consts::PI / taps.floor()).sqrt()).log2().max(h.step as f32) };
    From { tex: Some(&f.scene), blur: h.look.blur, taps, lod, part: h.part }
}

fn bytes<T: Copy>(v: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as _, size_of_val(v)) }
}

fn made<T>(v: Option<T>) -> Result<T> {
    v.ok_or_else(|| Error::from_hresult(E_POINTER))
}

/// 256 x 256 noise cells, each with the random values of its four corners. One read instead of four hashes.
fn cells(dev: &ID3D11Device) -> Result<ID3D11ShaderResourceView> {
    let hash = |x: u32, y: u32| {
        let mut h = (x & 255).wrapping_mul(0x9E37_79B1) ^ (y & 255).wrapping_mul(0x85EB_CA77);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h ^= h >> 13;
        ((h & 0xFF_FFFF) >> 16) as u8
    };
    let px: Vec<[u8; 4]> = (0..256 * 256).map(|i| (i % 256, i / 256)).map(|(x, y)| [hash(x, y), hash(x + 1, y), hash(x, y + 1), hash(x + 1, y + 1)]).collect();
    let desc = D3D11_TEXTURE2D_DESC {
        Width: 256,
        Height: 256,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    let data = D3D11_SUBRESOURCE_DATA { pSysMem: px.as_ptr() as _, SysMemPitch: 1024, SysMemSlicePitch: 0 };
    let (mut t, mut s) = (None, None);
    unsafe {
        dev.CreateTexture2D(&desc, Some(&data), Some(&mut t))?;
        dev.CreateShaderResourceView(&made(t)?, None, Some(&mut s))?;
    }
    made(s)
}

impl Gfx {
    /// `lost` is signalled when Windows takes the GPU away, even while we are idle.
    /// `soft`: the processor does all the work and the GPU is left alone.
    pub fn new(lost: HANDLE, soft: bool) -> Result<Self> {
        // `SEGUE_SOFT=1` runs the tests where there is no graphics card, as on GitHub.
        #[cfg(test)]
        let soft = soft || std::env::var_os("SEGUE_SOFT").is_some();
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(
                None,
                if soft { D3D_DRIVER_TYPE_WARP } else { D3D_DRIVER_TYPE_HARDWARE },
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )?;
            let (dev, ctx) = (made(dev)?, made(ctx)?);
            dev.cast::<ID3D11Device4>()?.RegisterDeviceRemovedEvent(lost)?;
            let dxgi: IDXGIDevice1 = dev.cast()?;
            dxgi.SetMaximumFrameLatency(1)?; // Windows would let three pile up
            let factory = dxgi.GetAdapter()?.GetParent()?;
            let dcomp = DCompositionCreateDevice(&dxgi.cast::<IDXGIDevice>()?)?;

            let (mut vs, mut over, mut cb, mut stage, mut smp, mut blend) = (None, None, None, None, None, None);
            dev.CreateVertexShader(include_bytes!(concat!(env!("OUT_DIR"), "/vs.cso")), None, Some(&mut vs))?;
            dev.CreatePixelShader(include_bytes!(concat!(env!("OUT_DIR"), "/overlay.cso")), None, Some(&mut over))?;
            let bd = D3D11_BUFFER_DESC {
                ByteWidth: size_of::<Params>() as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            dev.CreateBuffer(&bd, None, Some(&mut cb))?;
            dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: size_of::<travel::Frame>() as u32, ..bd }, None, Some(&mut stage))?;
            let sd = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_MIRROR,
                AddressV: D3D11_TEXTURE_ADDRESS_MIRROR,
                AddressW: D3D11_TEXTURE_ADDRESS_MIRROR,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            dev.CreateSamplerState(&sd, Some(&mut smp))?;
            // Premultiplied "over", for fading one style into another.
            let mut bs = D3D11_BLEND_DESC::default();
            bs.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            dev.CreateBlendState(&bs, Some(&mut blend))?;
            Ok(Self {
                factory,
                dcomp,
                vs: made(vs)?,
                cells: cells(&dev)?,
                styles: Default::default(),
                solid: RefCell::new(None),
                pairs: RefCell::new(vec![]),
                alive: RefCell::new(vec![]),
                ps_overlay: made(over)?,
                cb: made(cb)?,
                stage: made(stage)?,
                smp: made(smp)?,
                blend: made(blend)?,
                clock: Clock::new(&dev)?,
                dev,
                ctx,
            })
        }
    }

    fn program(&self, s: Style) -> Result<Program> {
        if let Some(p) = &self.styles.borrow()[s as usize] {
            return Ok(p.clone());
        }
        let (mut ps, mut vs, mut mesh) = (None, None, None);
        unsafe {
            self.dev.CreatePixelShader(STYLES[s as usize], None, Some(&mut ps))?;
            if let Some((vsc, psc, n)) = mesh_code(s) {
                let (mut v, mut p) = (None, None);
                self.dev.CreateVertexShader(vsc, None, Some(&mut v))?;
                self.dev.CreatePixelShader(psc, None, Some(&mut p))?;
                mesh = Some(Mesh { vs: made(v)?, ps: made(p)?, n });
            }
            if s == Style::Blobs {
                self.dev.CreateVertexShader(include_bytes!(concat!(env!("OUT_DIR"), "/vs_blobs.cso")), None, Some(&mut vs))?;
            }
        }
        let p = Program { ps: made(ps)?, vs, mesh };
        self.styles.borrow_mut()[s as usize] = Some(p.clone());
        Ok(p)
    }

    /// Free the shaders of all styles but these.
    pub fn shed(&self, used: &[Style]) {
        self.styles.borrow_mut().iter_mut().zip(Style::every()).filter(|(_, s)| !used.contains(s)).for_each(|(p, _)| *p = None);
        *self.solid.borrow_mut() = None; // large, and made again in no time
    }

    /// Hand over the two pictures for screens of this size.
    pub fn load(&self, pics: &Pics, a: &Img, b: &Img, m: &Maps) -> Result<()> {
        let mut all = self.pairs.borrow_mut();
        // Two monitors of different shape may suit different turns, but they play the same one.
        let turn = all.iter().find(|p| p.pics == *pics).map_or(m.play(pics.turn), |p| p.turn);
        let desk = self.picture(b)?;
        let scene = m.scene.as_ref().filter(|_| turn == Turn::Travel);
        // On a screen of another shape the things may not have been found again.
        let turn = if turn == Turn::Travel && scene.is_none() { m.plain } else { turn };
        let grid = |v: &[u8], f| self.fixed(m.w, m.h, f, &[v]);
        let maps = || -> Result<_> { Ok([grid(bytes(&m.arrive), DXGI_FORMAT_R16G16B16A16_UNORM)?, grid(bytes(&m.relief), DXGI_FORMAT_R16G16B16A16_UNORM)?]) };
        let blend = &m.blend;
        let mut rest: Vec<Option<ID3D11ShaderResourceView>> = vec![];
        let mut strokes = None;
        let stage = match (turn, scene) {
            (_, Some(s)) => {
                rest.extend([self.cutout(&s.a)?, self.cutout(&s.b)?, self.picture(&s.a.back)?, self.picture(&s.b.back)?, desk].map(Some));
                rest.extend(maps()?.map(Some));
                Stage::Travel(s.path.clone())
            }
            (Turn::Flight | Turn::Shape | Turn::Glow | Turn::Grains, _) => {
                rest.push(Some(desk));
                rest.extend(maps()?.map(Some));
                rest.resize(SLOTS, None);
                if let Some(l) = blend.layers.as_ref().filter(|_| turn == Turn::Flight || turn == Turn::Shape && blend.shapes[0].kind != Kind::Line) {
                    for (n, l) in l.iter().enumerate() {
                        let near: Vec<[u8; 4]> = l.near.iter().zip(l.back.px.as_chunks::<4>().0).map(|(n, p)| [*n, p[3], 0, 255]).collect();
                        rest[4 + n] = Some(self.picture(&l.back)?);
                        if turn == Turn::Shape {
                            // How deep inside it, from 0.5 height outside to as much inside.
                            let d = crate::blend::depth(l);
                            let px: Vec<u16> = d.v.iter().map(|v| ((v + 0.5).clamp(0.0, 1.0) * 65535.0).round() as u16).collect();
                            rest[1 + n] = Some(self.fixed(d.w as u32, d.h as u32, DXGI_FORMAT_R16_UNORM, &[bytes(&px)])?);
                        }
                        rest[6 + n] = Some(self.mipped(l.back.w, l.back.h, DXGI_FORMAT_R8G8B8A8_UNORM, bytes(&near))?);
                    }
                }
                if turn == Turn::Grains {
                    rest[8] = Some(self.fixed(blend.grid[0], blend.grid[1], DXGI_FORMAT_R16G16B16A16_UNORM, &[bytes(&blend.moves)])?);
                    let mut vs = None;
                    unsafe { self.dev.CreateVertexShader(blend_code("vs_strokes"), None, Some(&mut vs))? };
                    strokes = Some((Program { ps: self.pixel(blend_code("ps_strokes"))?, vs, mesh: None }, blend.grid[0] * blend.grid[1]));
                }
                Stage::Blend(Box::new(Blend { moves: vec![], layers: None, ..Blend::clone(blend) }))
            }
            _ => {
                rest.push(Some(desk));
                rest.extend(maps()?.map(Some));
                rest.push(Some(grid(bytes(&m.shift), DXGI_FORMAT_R16G16B16A16_SNORM)?));
                Stage::Fixed
            }
        };
        let layered = matches!(&stage, Stage::Blend(_)) && rest[4].is_some();
        let stage = match stage {
            Stage::Blend(b) => Stage::Blend(Box::new(Blend { near: layered, ..*b })),
            s => s,
        };
        all.push(Pair { pics: *pics, size: (a.w, a.h), turn, a: self.picture(a)?, rest, stage, ps: self.pixel(turn_code(turn))?, strokes });
        Ok(())
    }

    /// Hand over what the desktop picture needs to react on screens of this size.
    pub fn enliven(&self, pics: &Pics, b: &Img, a: &Alive) -> Result<()> {
        let pic = self.picture(b)?;
        let (cut, back) = match &a.back {
            Some(back) => (Some(self.mipped(back.w, back.h, DXGI_FORMAT_R8G8B8A8_UNORM, bytes(&a.cut))?), Some(self.picture(back)?)),
            None => (None, None),
        };
        let (near, behind) = match &a.deep {
            Some(d) => (self.grey(d.w, d.h, &d.near)?, Some(self.fixed(d.w, d.h, DXGI_FORMAT_B8G8R8A8_UNORM, &[bytes(&d.fill)])?)),
            None => (self.grey(1, 1, &[128])?, None),
        };
        let room = a.deep.as_ref().map_or(0.0, |d| d.room);
        let what = Alive { things: a.things.clone(), loose: a.loose.clone(), close: a.close.clone(), cut: vec![], back: None, deep: None, light: a.light, mean: a.mean };
        let [ps, lean] = alive_code();
        self.alive.borrow_mut().push(Live { pics: *pics, size: (b.w, b.h), rest: [cut, back, Some(near), behind, Some(pic.clone())], b: pic, what, room, ps: self.pixel(ps)?, lean: self.pixel(lean)?, front: RefCell::new(None) });
        Ok(())
    }

    pub fn lively(&self, pics: &Pics, size: (u32, u32)) -> bool {
        self.alive.borrow().iter().any(|p| p.pics == *pics && p.size == size)
    }

    fn pixel(&self, code: &[u8]) -> Result<ID3D11PixelShader> {
        let mut p = None;
        unsafe { self.dev.CreatePixelShader(code, None, Some(&mut p))? };
        made(p)
    }

    pub fn has(&self, pics: &Pics, size: (u32, u32)) -> bool {
        self.pairs.borrow().iter().any(|p| p.pics == *pics && p.size == size)
    }

    /// Free all pictures but these.
    pub fn keep(&self, pics: &[Pics]) {
        self.pairs.borrow_mut().retain(|p| pics.contains(&p.pics));
        self.alive.borrow_mut().retain(|p| pics.contains(&p.pics));
    }

    fn cutout(&self, s: &travel::Side) -> Result<ID3D11ShaderResourceView> {
        self.mipped(s.w, s.h, DXGI_FORMAT_R8G8B8A8_UNORM, bytes(&s.cut))
    }

    fn picture(&self, i: &Img) -> Result<ID3D11ShaderResourceView> {
        self.mipped(i.w, i.h, DXGI_FORMAT_B8G8R8A8_UNORM, &i.px)
    }

    /// One channel, with smaller copies.
    fn grey(&self, w: u32, h: u32, px: &[u8]) -> Result<ID3D11ShaderResourceView> {
        let mut levels = vec![px.to_vec()];
        let (mut w_, mut h_) = (w as usize, h as usize);
        while w_ > 1 || h_ > 1 {
            let (nw, nh) = ((w_ / 2).max(1), (h_ / 2).max(1));
            let big = &levels[levels.len() - 1];
            let at = |x: usize, y: usize| big[y.min(h_ - 1) * w_ + x.min(w_ - 1)] as u32;
            let px = (0..nw * nh).map(|n| (n % nw * 2, n / nw * 2)).map(|(x, y)| ((at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1) + 2) / 4) as u8).collect();
            levels.push(px);
            (w_, h_) = (nw, nh);
        }
        self.fixed(w, h, DXGI_FORMAT_R8_UNORM, &levels.iter().map(|l| l.as_slice()).collect::<Vec<_>>())
    }

    /// With smaller copies made on the processor: see `shoot` for why never by the driver.
    fn mipped(&self, pw: u32, ph: u32, format: DXGI_FORMAT, px: &[u8]) -> Result<ID3D11ShaderResourceView> {
        let mut levels = vec![px.to_vec()];
        let (mut w, mut h) = (pw as usize, ph as usize);
        while w > 1 || h > 1 {
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let big = &levels[levels.len() - 1];
            let mut px = Vec::with_capacity(nw * nh * 4);
            for y in 0..nh {
                for x in 0..nw {
                    for c in 0..4 {
                        let at = |dx: usize, dy: usize| big[((y * 2 + dy).min(h - 1) * w + (x * 2 + dx).min(w - 1)) * 4 + c] as u32;
                        px.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8);
                    }
                }
            }
            levels.push(px);
            (w, h) = (nw, nh);
        }
        self.fixed(pw, ph, format, &levels.iter().map(|l| l.as_slice()).collect::<Vec<_>>())
    }

    /// A texture that never changes, one slice of bytes per mip level.
    fn fixed(&self, w: u32, h: u32, format: DXGI_FORMAT, levels: &[&[u8]]) -> Result<ID3D11ShaderResourceView> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: levels.len() as u32,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let data: Vec<_> = levels
            .iter()
            .enumerate()
            .map(|(n, l)| D3D11_SUBRESOURCE_DATA { pSysMem: l.as_ptr() as _, SysMemPitch: l.len() as u32 / (h >> n).max(1), SysMemSlicePitch: 0 })
            .collect();
        let (mut t, mut s) = (None, None);
        unsafe {
            self.dev.CreateTexture2D(&desc, Some(data.as_ptr()), Some(&mut t))?;
            self.dev.CreateShaderResourceView(&made(t)?, None, Some(&mut s))?;
        }
        made(s)
    }

    pub fn lost(&self) -> bool {
        unsafe { self.dev.GetDeviceRemovedReason().is_err() }
    }

    /// Everything between `start` and `stop` is one frame. Only start one when the GPU is not `busy`.
    pub fn start(&self) {
        unsafe {
            self.ctx.Begin(&self.clock.span);
            self.ctx.End(&self.clock.from);
        }
    }

    pub fn stop(&self) {
        unsafe {
            self.ctx.End(&self.clock.to);
            self.ctx.End(&self.clock.span);
        }
        self.clock.open.set(true);
    }

    /// Whether the GPU still has a frame of ours to finish. Never waits.
    pub fn busy(&self) -> bool {
        let c = &self.clock;
        if !c.open.get() {
            return false;
        }
        // "Not yet" is a success code too, so look at whether anything was written.
        let mut d = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
        let (mut a, mut b) = (0u64, 0u64);
        let got = unsafe {
            self.ctx
                .GetData(&c.span, Some(&mut d as *mut _ as _), size_of_val(&d) as u32, 0)
                .and_then(|_| self.ctx.GetData(&c.from, Some(&mut a as *mut _ as _), 8, 0))
                .and_then(|_| self.ctx.GetData(&c.to, Some(&mut b as *mut _ as _), 8, 0))
        };
        if got.is_ok() && (d.Frequency == 0 || a == 0 || b == 0) {
            return true; // an error means the GPU is gone, and then nothing is left to wait for
        }
        c.open.set(false);
        c.ms.set((!d.Disjoint.as_bool() && d.Frequency > 0 && b >= a).then(|| (b - a) as f64 * 1000.0 / d.Frequency as f64));
        false
    }

    /// What the last finished frame cost, once.
    pub fn cost(&self) -> Option<f64> {
        self.clock.ms.take()
    }

    /// What Windows says about the loss.
    pub fn reason(&self) -> String {
        unsafe { self.dev.GetDeviceRemovedReason() }.map_or_else(|e| e.to_string(), |_| "only pretended".into())
    }

    pub fn surface(&self, hwnd: HWND, w: u32, h: u32) -> Result<Surface> {
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swap = self.factory.CreateSwapChainForComposition(&self.dev, &desc, None)?;
            let target = self.dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual = self.dcomp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            self.dcomp.Commit()?;
            let back: ID3D11Texture2D = swap.GetBuffer(0)?;
            let mut rtv = None;
            self.dev.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
            Ok(Surface { swap, back, rtv: made(rtv)?, size: (w, h), work: RefCell::new(None), _target: target, _visual: visual })
        }
    }

    /// Something to draw into. With all mip `levels` (0) it can be blurred cheaply.
    fn texture(&self, w: u32, h: u32, levels: u32) -> Result<(ID3D11Texture2D, ID3D11RenderTargetView)> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: levels,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            ..Default::default()
        };
        let (mut t, mut r) = (None, None);
        unsafe {
            self.dev.CreateTexture2D(&desc, None, Some(&mut t))?;
            let t = made(t)?;
            self.dev.CreateRenderTargetView(&t, None, Some(&mut r))?;
            Ok((t, made(r)?))
        }
    }

    pub fn device(&self) -> &ID3D11Device {
        &self.dev
    }

    /// Something to draw into that is not a window.
    pub fn canvas(&self, w: u32, h: u32) -> Result<ID3D11Texture2D> {
        Ok(self.texture(w, h, 1)?.0)
    }

    fn film(&self, w: u32, h: u32) -> Result<Film> {
        let target = |t: &ID3D11Texture2D, level: u32| {
            let mut r = None;
            let d = D3D11_RENDER_TARGET_VIEW_DESC {
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_RENDER_TARGET_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_RTV { MipSlice: level } },
            };
            unsafe { self.dev.CreateRenderTargetView(t, Some(&d), Some(&mut r))? };
            made(r)
        };
        let view = |t: &ID3D11Texture2D, level: u32, levels: u32| {
            let mut v = None;
            let d = D3D11_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: level, MipLevels: levels } },
            };
            unsafe { self.dev.CreateShaderResourceView(t, Some(&d), Some(&mut v))? };
            made(v)
        };
        let (w, h) = (w.max(8), h.max(8));
        let (picture, _) = self.texture(w, h, 0)?;
        let (blurred, _) = self.texture(w / 2, h / 2, 2)?;
        let levels = w.max(h).ilog2() + 1;
        let step = |i| -> Result<_> { Ok((target(&picture, i)?, view(&picture, i, 1)?)) };
        Ok(Film {
            scene: view(&picture, 0, u32::MAX)?,
            steps: (0..levels).map(step).collect::<Result<_>>()?,
            soft: [target(&blurred, 0)?, target(&blurred, 1)?],
            softs: view(&blurred, 0, u32::MAX)?,
            size: (w, h),
            holds: Cell::new(None),
            picture,
        })
    }

    pub fn pane(&self, w: u32, h: u32) -> Result<Pane> {
        let (picture, rtv) = self.texture(w, h, 1)?;
        Ok(Pane { film: self.film(w, h)?, rtv, picture })
    }

    pub fn draw_pane(&self, p: &Pane, paint: &Paint, old: Option<(&Paint, f32)>, l: &Look, q: Quality) {
        unsafe { self.ctx.ClearState() }; // Direct2D shares this context
        self.shoot(&p.film, paint, old, l, q);
        self.develop(&p.film, &p.rtv, 1.0);
        unsafe { self.ctx.ClearState() };
    }

    /// The same, but into a picture of its own.
    pub fn snap(&self, p: &Pane, paint: &Paint, l: &Look) -> Result<ID3D11Texture2D> {
        let (picture, rtv) = self.texture(p.film.size.0, p.film.size.1, 1)?;
        unsafe { self.ctx.ClearState() };
        self.shoot(&p.film, paint, None, l, Quality::FULL);
        self.develop(&p.film, &rtv, 1.0);
        unsafe { self.ctx.ClearState() };
        Ok(picture)
    }

    pub fn overlay(&self, hwnd: HWND, w: u32, h: u32) -> Result<Overlay> {
        Ok(Overlay { surface: self.surface(hwnd, w, h)?, film: self.film(w, h)? })
    }

    /// Bring the film up to date, with as few pixels as this look and quality need.
    fn shoot(&self, f: &Film, paint: &Paint, old: Option<(&Paint, f32)>, l: &Look, q: Quality) {
        let px = l.blur * BLUR_PX * f.size.1 as f32 / 1080.0;
        let old = old.filter(|(_, share)| *share > 0.0);
        let (step, soft) = match px {
            _ if q.exact => (0, None),
            _ if px >= 32.0 => (2, Some(1)),
            _ if px >= 16.0 => (2, Some(0)),
            _ if px >= 7.0 => (1, Some(0)),
            _ => (0, None),
        };
        // Thin lines come out at another strength when drawn small, so those styles stay one size larger.
        let (step, scale) = if paint.fine() { (step.max(1) - 1, 1.0) } else { (step, q.scale) };
        let level = (f.size.0 >> step, f.size.1 >> step);
        // Even numbers, so the picture does not shiver sideways while its size changes.
        let cut = |n: u32| if step > 0 || q.exact { n } else { ((n as f32 * scale / 2.0).ceil() as u32 * 2).clamp(2, n) };
        let size = (cut(level.0), cut(level.1));
        let part = if step > 0 { [1.0; 2] } else { [size.0 as f32 / level.0 as f32, size.1 as f32 / level.1 as f32] };
        let want = Held { paint: *paint, look: Look { alpha: 1.0, ..*l }, step, soft, part, light: q.light, exact: q.exact };
        if old.is_none() && f.holds.get() == Some(want) {
            return;
        }
        self.scene(&f.steps[step].0, size, paint, old, l);
        // The smaller copies that the blur reads, each half of the one before. Never `GenerateMips`: AMD's driver
        // 31.0.21925.1001 crashes in it (atidxx64.dll + 9ddd21) when it starts from a lower level.
        let last = (blurred(f, &want).lod.ceil() as usize).min(f.steps.len() - 1);
        for i in step + 1..=last {
            let size = ((f.size.0 >> i).max(1), (f.size.1 >> i).max(1));
            self.over(&f.steps[i].0, size, From::sharp(&f.steps[i - 1].1, 0.0, [1.0; 2]), 1.0);
        }
        if let Some(i) = soft {
            let size = ((f.size.0 / 2) >> i, (f.size.1 / 2) >> i);
            self.over(&f.soft[i], size, blurred(f, &want), 1.0);
        }
        f.holds.set(old.is_none().then_some(want));
        if old.is_some() {
            // Not to be reused, but `develop` still has to know how to read it.
            f.holds.set(Some(Held { look: Look { clock: f32::NAN, ..want.look }, ..want }));
        }
    }

    /// Put what the film holds on `to`.
    fn develop(&self, f: &Film, to: &ID3D11RenderTargetView, alpha: f32) {
        let Some(h) = f.holds.get() else { return };
        let from = match h.soft {
            Some(i) => From::sharp(&f.softs, i as f32, [1.0; 2]),
            None => blurred(f, &h),
        };
        self.over(to, f.size, from, alpha);
    }

    fn over(&self, to: &ID3D11RenderTargetView, size: (u32, u32), from: From, alpha: f32) {
        let p = Params { blur: from.blur * BLUR_PX * size.1 as f32 / 1080.0, taps: from.taps, lod: from.lod, part: from.part, alpha, ..Params::default() };
        self.pass(to, size, (&self.vs, &self.ps_overlay), from.tex, p);
    }

    fn pass(&self, to: &ID3D11RenderTargetView, size: (u32, u32), (vs, ps): (&ID3D11VertexShader, &ID3D11PixelShader), from: Option<&ID3D11ShaderResourceView>, p: Params) {
        let (w, h) = (size.0 as f32, size.1 as f32);
        let p = Params { res: [w, h], ..p };
        unsafe {
            let c = &self.ctx;
            c.UpdateSubresource(&self.cb, 0, None, &p as *const _ as _, 0, 0);
            c.PSSetShaderResources(0, Some(&[None]));
            c.OMSetRenderTargets(Some(&[Some(to.clone())]), None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w, Height: h, MaxDepth: 1.0, ..Default::default() }]));
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(vs, None);
            c.VSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            c.PSSetShader(ps, None);
            c.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.smp.clone())]));
            c.PSSetShaderResources(0, Some(&[from.cloned(), Some(self.cells.clone())]));
            c.Draw(3, 0);
        }
    }

    /// Triangles, then `sky` wherever there are none, then the four samples of each pixel become one.
    fn solid(&self, to: &ID3D11RenderTargetView, size: (u32, u32), m: &Mesh, sky: &ID3D11PixelShader, p: Params, blending: bool) -> Result<()> {
        // Sizes change while it rushes, so this is as large as what it ends up on.
        let mut full = D3D11_TEXTURE2D_DESC::default();
        unsafe { to.GetResource()?.cast::<ID3D11Texture2D>()?.GetDesc(&mut full) };
        let mut held = self.solid.borrow_mut();
        let had = held.as_ref().map_or((0, 0), |s| s.size);
        let need = (had.0.max(full.Width).max(size.0), had.1.max(full.Height).max(size.1));
        if had != need {
            *held = None;
            *held = Some(self.solid_at(need)?);
        }
        let s = held.as_ref().unwrap();
        let (w, h) = (size.0 as f32, size.1 as f32);
        let alpha = p.alpha;
        let p = Params { res: [w, h], alpha: 1.0, ..p };
        unsafe {
            let c = &self.ctx;
            c.UpdateSubresource(&self.cb, 0, None, &p as *const _ as _, 0, 0);
            c.PSSetShaderResources(0, Some(&[None, Some(self.cells.clone())]));
            c.VSSetShaderResources(1, Some(&[Some(self.cells.clone())]));
            c.OMSetBlendState(None, None, u32::MAX);
            c.OMSetRenderTargets(Some(&[Some(s.target.clone())]), &s.front);
            c.OMSetDepthStencilState(&s.depth, 0);
            c.ClearDepthStencilView(&s.front, D3D11_CLEAR_DEPTH.0, 0.0, 0);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w, Height: h, MaxDepth: 1.0, ..Default::default() }]));
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            c.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.smp.clone())]));
            c.VSSetShader(&m.vs, None);
            c.PSSetShader(&m.ps, None);
            c.Draw(m.n, 0);
            c.VSSetShader(&self.vs, None); // lies at the far end
            c.PSSetShader(sky, None);
            c.Draw(3, 0);
            c.VSSetShaderResources(1, Some(&[None]));
            c.OMSetRenderTargets(None, None);
            c.OMSetDepthStencilState(&s.flat, 0);
            if blending {
                c.OMSetBlendState(&self.blend, None, u32::MAX);
            }
        }
        unsafe { self.ctx.PSSetShaderResources(12, Some(&[Some(s.seen.clone())])) };
        self.pass(to, size, (&self.vs, &s.ps_merge), None, Params { alpha, ..Params::default() });
        unsafe { self.ctx.PSSetShaderResources(12, Some(&[None])) };
        Ok(())
    }

    fn solid_at(&self, size: (u32, u32)) -> Result<Solid> {
        unsafe {
            let (mut ps, mut depth, mut flat) = (None, None, None);
            self.dev.CreatePixelShader(include_bytes!(concat!(env!("OUT_DIR"), "/merge.cso")), None, Some(&mut ps))?;
            let d = D3D11_DEPTH_STENCIL_DESC { DepthEnable: true.into(), DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ALL, DepthFunc: D3D11_COMPARISON_GREATER_EQUAL, ..Default::default() };
            self.dev.CreateDepthStencilState(&d, Some(&mut depth))?;
            self.dev.CreateDepthStencilState(&D3D11_DEPTH_STENCIL_DESC { DepthEnable: false.into(), ..d }, Some(&mut flat))?;
            let t = D3D11_TEXTURE2D_DESC {
                Width: size.0,
                Height: size.1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 4, Quality: 0 },
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                ..Default::default()
            };
            let (mut color, mut front) = (None, None);
            self.dev.CreateTexture2D(&t, None, Some(&mut color))?;
            self.dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Format: DXGI_FORMAT_D32_FLOAT, BindFlags: D3D11_BIND_DEPTH_STENCIL.0 as u32, ..t }, None, Some(&mut front))?;
            let (color, front) = (made(color)?, made(front)?);
            let (mut target, mut seen, mut dsv) = (None, None, None);
            self.dev.CreateRenderTargetView(&color, None, Some(&mut target))?;
            self.dev.CreateShaderResourceView(&color, None, Some(&mut seen))?;
            self.dev.CreateDepthStencilView(&front, None, Some(&mut dsv))?;
            Ok(Solid { ps_merge: made(ps)?, depth: made(depth)?, flat: made(flat)?, target: made(target)?, seen: made(seen)?, front: made(dsv)?, size })
        }
    }

    /// Many small quads over what `pass` has just drawn, with everything still set as it left it.
    fn strokes(&self, p: &Program, n: u32, moves: &Option<ID3D11ShaderResourceView>, blending: bool) {
        unsafe {
            let c = &self.ctx;
            c.VSSetShader(p.vs.as_ref(), None);
            c.VSSetConstantBuffers(0, Some(&[Some(self.cb.clone()), Some(self.stage.clone())]));
            c.VSSetShaderResources(10, Some(std::slice::from_ref(moves)));
            c.PSSetShader(&p.ps, None);
            c.OMSetBlendState(&self.blend, None, u32::MAX);
            c.DrawInstanced(6, n, 0, 0);
            if !blending {
                c.OMSetBlendState(None, None, u32::MAX);
            }
            c.VSSetShaderResources(10, Some(&[None]));
        }
    }

    /// Where a picture that reacts and is seen from one side is drawn first.
    fn front(&self, a: &Live, size: (u32, u32)) -> Option<Front> {
        let mut f = a.front.borrow_mut();
        if f.as_ref().is_none_or(|f| f.2 != size) {
            let (t, rtv) = self.texture(size.0, size.1, 1).ok()?;
            let mut v = None;
            unsafe { self.dev.CreateShaderResourceView(&t, None, Some(&mut v)).ok()? };
            *f = Some((rtv, v?, size));
        }
        f.clone()
    }

    /// The fluid itself. `old` is a style on its way out and how much of it still shows.
    fn scene(&self, to: &ID3D11RenderTargetView, size: (u32, u32), paint: &Paint, old: Option<(&Paint, f32)>, l: &Look) {
        let one = |p: &Paint, alpha: f32| {
            let params = Params {
                clock: l.clock,
                pose: l.pose,
                energy: l.energy,
                beat: l.beat,
                wave: l.wave.into(),
                colors: p.colors.map(|c| [linear(c[0]), linear(c[1]), linear(c[2]), 1.0]),
                tone: l.tone,
                sound: [l.glow, l.mid, l.high, l.stir],
                turn: [l.glide, l.wake, l.glint.0, l.glint.1],
                lean: [l.lean[0], l.lean[1], 0.0, 0.0],
                alpha,
                ..Params::default()
            };
            // Meant for a screen of this shape, and as near in size as there is.
            let shape = |s: (u32, u32)| (s.0 as f32 / s.1 as f32).ln();
            let near = |q: (u32, u32)| (((shape(q) - shape(size)).abs() * 25.0).round() as u32, q.0.abs_diff(size.0));
            let fit = |q: &&Pair| near(q.size);
            // Where the desktop has arrived, B is by itself.
            let alive = self.alive.borrow();
            if let Some(a) = p.pics.filter(|_| l.pose == 1.0).and_then(|p| alive.iter().filter(|q| q.pics == p).min_by_key(|q| near(q.size))) {
                let stage = |f: &travel::Frame| unsafe {
                    self.ctx.PSSetShaderResources(2, Some(&a.rest));
                    self.ctx.UpdateSubresource(&self.stage, 0, None, f as *const _ as _, 0, 0);
                    self.ctx.PSSetConstantBuffers(1, Some(&[Some(self.stage.clone())]));
                };
                let react = travel::Frame::carrying::<alive::Frame>(&a.what.frame(l, a.size));
                let leans = l.lean != [0.0; 2] && a.room > 0.0;
                let front = (leans && l.reacts()).then(|| self.front(a, size)).flatten();
                if !leans || (l.reacts() && front.is_none()) {
                    stage(&react);
                    self.pass(to, size, (&self.vs, &a.ps), Some(&a.b), params);
                } else {
                    let far = l.lean.map(|v| v * a.room * depth::MOST);
                    let carried = front.is_some() as i32 as f32;
                    if let Some((rtv, _, _)) = &front {
                        stage(&react);
                        unsafe { self.ctx.OMSetBlendState(None, None, u32::MAX) };
                        self.pass(rtv, size, (&self.vs, &a.ps), Some(&a.b), Params { alpha: 1.0, carry: 1.0, ..params });
                        if alpha < 1.0 {
                            unsafe { self.ctx.OMSetBlendState(&self.blend, None, u32::MAX) };
                        }
                    }
                    let span = if front.is_some() { size } else { a.size };
                    stage(&travel::Frame::carrying(&Lean { eye: [far[0], far[1], depth::PIVOT, carried], span: [span.0 as f32, span.1 as f32, (a.size.0 / 2) as f32, (a.size.1 / 2) as f32] }));
                    self.pass(to, size, (&self.vs, &a.lean), Some(front.as_ref().map_or(&a.b, |f| &f.1)), params);
                }
                unsafe { self.ctx.PSSetShaderResources(2, Some(&[const { None }; SLOTS])) };
                return;
            }
            let all = self.pairs.borrow();
            match p.pics.and_then(|p| all.iter().filter(|q| q.pics == p).min_by_key(fit)) {
                Some(pair) => {
                    unsafe {
                        self.ctx.PSSetShaderResources(2, Some(&pair.rest));
                        let f = match &pair.stage {
                            Stage::Fixed => None,
                            Stage::Travel(p) => Some(p.frame(l.pose, pair.size)),
                            Stage::Blend(b) => Some(travel::Frame::carrying(&b.frame(l.pose, pair.size))),
                        };
                        if let Some(f) = f {
                            self.ctx.UpdateSubresource(&self.stage, 0, None, &f as *const _ as _, 0, 0);
                            self.ctx.PSSetConstantBuffers(1, Some(&[Some(self.stage.clone())]));
                        }
                    }
                    self.pass(to, size, (&self.vs, &pair.ps), Some(&pair.a), params);
                    if let Some((p, n)) = pair.strokes.as_ref().filter(|_| l.pose > 0.0 && l.pose < 1.0) {
                        self.strokes(p, *n, &pair.rest[8], alpha < 1.0);
                    }
                    unsafe { self.ctx.PSSetShaderResources(2, Some(&[const { None }; SLOTS])) };
                }
                None => match self.program(p.style) {
                    Ok(Program { ps, mesh: Some(m), .. }) => {
                        if let Err(e) = self.solid(to, size, &m, &ps, params, alpha < 1.0) {
                            log!("cannot draw {}: {e}", p.style.name());
                        }
                    }
                    Ok(s) => self.pass(to, size, (s.vs.as_ref().unwrap_or(&self.vs), &s.ps), None, params),
                    Err(e) => log!("cannot load {}: {e}", p.style.name()), // only when the GPU is gone, and `lost` says so
                },
            }
        };
        one(paint, 1.0);
        if let Some((p, share)) = old.filter(|(_, share)| *share > 0.0) {
            unsafe { self.ctx.OMSetBlendState(&self.blend, None, u32::MAX) };
            one(p, share);
            unsafe { self.ctx.OMSetBlendState(None, None, u32::MAX) };
        }
    }

    /// Never waits for the screen; the caller paces frames.
    pub fn present(&self, s: &Surface) -> Result<()> {
        unsafe { s.swap.Present(0, DXGI_PRESENT(0)).ok() }
    }

    /// `scale` below 1 draws fewer pixels and stretches them. At 1 every pixel is the shader's own.
    pub fn draw_desktop(&self, s: &Surface, paint: &Paint, old: Option<(&Paint, f32)>, l: &Look, scale: f32) -> Result<()> {
        let scale = if paint.fine() { 1.0 } else { scale };
        let cut = |n: u32| ((n as f32 * scale / 2.0).ceil() as u32 * 2).clamp(2, n.max(2));
        let small = (cut(s.size.0), cut(s.size.1));
        if small.0 >= s.size.0 || small.1 >= s.size.1 {
            self.scene(&s.rtv, s.size, paint, old, l);
            return Ok(());
        }
        let mut work = s.work.borrow_mut();
        if work.is_none() {
            let (t, rtv) = self.texture(s.size.0, s.size.1, 1)?;
            let mut v = None;
            unsafe { self.dev.CreateShaderResourceView(&t, None, Some(&mut v))? };
            *work = Some((rtv, made(v)?));
        }
        if let Some((rtv, view)) = work.as_ref() {
            self.scene(rtv, small, paint, old, l);
            let part = [small.0 as f32 / s.size.0 as f32, small.1 as f32 / s.size.1 as f32];
            self.over(&s.rtv, s.size, From::sharp(view, 0.0, part), 1.0);
        }
        Ok(())
    }

    pub fn draw_overlay(&self, o: &Overlay, paint: &Paint, l: &Look, q: Quality) {
        self.shoot(&o.film, paint, None, l, q);
        self.develop(&o.film, &o.surface.rtv, l.alpha);
    }

    pub fn present_overlay(&self, o: &Overlay) -> Result<()> {
        self.present(&o.surface)
    }

    /// Nothing at all. A hidden window keeps its last frame and shows it for a moment when it comes back.
    pub fn blank_overlay(&self, o: &Overlay) -> Result<()> {
        unsafe { self.ctx.ClearRenderTargetView(&o.surface.rtv, &[0.0; 4]) };
        self.present(&o.surface)
    }

    /// Give the desktop the very pixels the overlay is showing, instead of working them out twice.
    pub fn copy_overlay(&self, o: &Overlay, s: &Surface) {
        let Some(h) = o.film.holds.get() else { return };
        if h.part != [1.0; 2] {
            return self.over(&s.rtv, s.size, From::sharp(&o.film.scene, 0.0, h.part), 1.0);
        }
        unsafe {
            self.ctx.OMSetRenderTargets(None, None);
            self.ctx.CopySubresourceRegion(&s.back, 0, 0, 0, 0, &o.film.picture, 0, None);
        }
    }

    /// One frame as BGRA pixels, from the same shader that draws the screen.
    pub fn capture(&self, size: (u32, u32), paint: &Paint, l: &Look) -> Result<Vec<u8>> {
        let (t, rtv) = self.texture(size.0, size.1, 1)?;
        self.scene(&rtv, size, paint, None, l);
        self.read(&t, size)
    }

    pub fn read(&self, t: &ID3D11Texture2D, size: (u32, u32)) -> Result<Vec<u8>> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut cpu = None;
        unsafe {
            self.dev.CreateTexture2D(&desc, None, Some(&mut cpu))?;
            let cpu = made(cpu)?;
            self.ctx.CopySubresourceRegion(&cpu, 0, 0, 0, 0, t, 0, None);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&cpu, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let row = size.0 as usize * 4;
            let mut out = Vec::with_capacity(row * size.1 as usize);
            for y in 0..size.1 as usize {
                out.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), row));
            }
            self.ctx.Unmap(&cpu, 0);
            Ok(out)
        }
    }

    /// Push dropped resources out and hand back driver scratch memory before a long idle.
    pub fn trim(&self) {
        unsafe {
            self.ctx.ClearState();
            self.ctx.Flush();
            if let Ok(d) = self.dev.cast::<IDXGIDevice3>() {
                d.Trim();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Daytime, Engine, Event, Moment};
    use crate::palette::save_png;
    use windows::Win32::System::Com::*;

    fn gfx() -> Gfx {
        make(false)
    }

    fn make(soft: bool) -> Gfx {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            Gfx::new(windows::Win32::System::Threading::CreateEventW(None, false, false, None).unwrap(), soft).unwrap()
        }
    }

    /// What an overlay would put on the screen.
    fn through(g: &Gfx, size: (u32, u32), p: &Paint, l: &Look, q: Quality) -> Vec<u8> {
        let (film, (out, rtv)) = (g.film(size.0, size.1).unwrap(), g.texture(size.0, size.1, 1).unwrap());
        g.shoot(&film, p, None, l, q);
        g.develop(&film, &rtv, l.alpha);
        g.read(&out, size).unwrap()
    }

    /// See `turn_code`.
    pub fn fresh(files: &[&str], entry: &str) -> Option<Vec<u8>> {
        use windows::Win32::Graphics::Direct3D::Fxc::*;
        std::env::var_os("FRESH")?;
        static DONE: std::sync::Mutex<Vec<(String, Vec<u8>)>> = std::sync::Mutex::new(vec![]);
        let mut done = DONE.lock().unwrap();
        if let Some((_, c)) = done.iter().find(|(n, _)| n == entry) {
            return Some(c.clone());
        }
        let src = ["scene"].iter().chain(files).map(|f| std::fs::read_to_string(format!("src/{f}.hlsl")).unwrap()).collect::<String>();
        let name = std::ffi::CString::new(entry).unwrap();
        let (mut blob, mut err) = (None, None);
        let bytes = |b: &ID3DBlob| unsafe { std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec() };
        let target = if entry.starts_with("vs") { s!("vs_5_0") } else { s!("ps_5_0") };
        let r = unsafe { D3DCompile(src.as_ptr() as _, src.len(), None, None, None, PCSTR(name.as_ptr() as _), target, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut blob, Some(&mut err)) };
        assert!(r.is_ok(), "{entry}: {}", String::from_utf8_lossy(&bytes(&err.unwrap())));
        let code = bytes(&blob.unwrap());
        done.push((entry.into(), code.clone()));
        Some(code)
    }

    fn worst(a: &[u8], b: &[u8]) -> u8 {
        a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
    }

    fn own(style: Style) -> Paint {
        Paint::style(style, None)
    }

    fn unlocked(from: Daytime, to: Daytime) -> Engine {
        let mut e = Engine::new(0.0, false, from);
        e.on(Event::Guarded(true), 0.0);
        e.on(Event::Lock, 0.0);
        e.on(Event::Time(to), 0.0);
        e.on(Event::Unlock, 0.0);
        e
    }

    /// All, or `STYLES=glass,dots`.
    fn styles() -> impl Iterator<Item = Style> {
        let only = std::env::var("STYLES").unwrap_or_default();
        Style::every().filter(move |s| only.is_empty() || only.split(',').any(|n| n == s.name()))
    }

    fn settled(d: Daytime) -> Engine {
        Engine::new(0.0, false, d)
    }

    fn run(e: &mut Engine, from: u32, to: u32) {
        (from..=to).step_by(10).for_each(|t| e.tick(t as f64));
    }

    fn difference(a: &[u8], b: &[u8]) -> f64 {
        a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / a.len() as f64
    }

    #[test]
    fn the_first_overlay_frame_is_the_lock_image_pixel_for_pixel() {
        let g = gfx();
        let size = (640, 360);
        for s in styles() {
            let lock = g.capture(size, &own(s), &Look::lock(Daytime::Dusk)).unwrap();
            assert_eq!(lock, g.capture(size, &own(s), &unlocked(Daytime::Dusk, Daytime::Night).view().desktop).unwrap());
            // Through the overlay's own shader, once it is sharp and solid.
            assert_eq!(lock, through(&g, size, &own(s), &Look::lock(Daytime::Dusk), Quality::EXACT), "{s:?}");
            assert_eq!(lock, through(&g, size, &own(s), &Look::lock(Daytime::Dusk), Quality::FULL), "{s:?}");
        }
    }

    /// The filter for light and dark goes by the colours. It has to agree with what one sees.
    #[test]
    fn light_looks_are_light() {
        let g = make(true);
        let mut bad = vec![];
        for l in crate::library::looks() {
            // A place may start in the dark, under water for one. It counts as what one has on the desktop.
            let view = if Style::SCENES.contains(&l.style) { settled(Daytime::Any).still() } else { Look::lock(Daytime::Any) };
            let px = g.capture((160, 90), &l.paint(), &view).unwrap();
            let mean = px.chunks(4).map(|p| 0.114 * p[0] as f64 + 0.587 * p[1] as f64 + 0.299 * p[2] as f64).sum::<f64>() / px.len() as f64 * 4.0 / 255.0;
            if (mean > 0.5) != l.light() && (mean - 0.5).abs() > 0.06 {
                bad.push(format!("{} {mean:.2}", l.name));
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn shaders_not_in_use_are_let_go() {
        let g = make(true);
        let held = |g: &Gfx| g.styles.borrow().iter().filter(|p| p.is_some()).count();
        assert_eq!(held(&g), 0, "none before the first picture");
        for s in Style::every() {
            g.capture((64, 36), &own(s), &Look::lock(Daytime::Any)).unwrap();
        }
        assert_eq!(held(&g), Style::COUNT);
        assert!(g.solid.borrow().is_some(), "the last place was made of triangles");
        g.shed(&[Style::Glass]);
        assert!(held(&g) == 1 && g.solid.borrow().is_none() && g.styles.borrow()[Style::Glass as usize].is_some());
    }

    /// Blurred frames are drawn small. That must not show, neither in itself nor where one size takes over from another.
    #[test]
    fn shortcuts_under_the_blur_cannot_be_seen() {
        let g = gfx();
        let mut bad = vec![];
        for s in styles() {
            // The blur is half as wide in the small size, so all sizes come up. The windows of the city need the real one.
            let size = if s == Style::City { (1920, 1080) } else { (960, 540) };
            let mut e = unlocked(Daytime::Day, Daytime::Day);
            run(&mut e, 0, 700);
            let look = |blur: f32| Look { blur, ..e.view().desktop };
            for light in [false, true] {
                let q = Quality { light, ..Quality::FULL };
                let (mut mean, mut top, mut stray) = (0.0f64, 0, 0.0f64);
                let limit = if light { 28 } else { 16 };
                for px in [30.0, 24.0, 17.0, 15.0, 9.0, 7.0, 6.9, 3.5, 2.0, 1.0] {
                    let l = look(px / 30.0);
                    let (a, b) = (through(&g, size, &own(s), &l, Quality::EXACT), through(&g, size, &own(s), &l, q));
                    mean = mean.max(difference(&a, &b));
                    top = top.max(worst(&a, &b));
                    stray = stray.max(a.iter().zip(&b).filter(|(a, b)| a.abs_diff(**b) > limit).count() as f64 / a.len() as f64);
                }
                // Right at the seams: the step must be no bigger than the blur's own change over that distance, plus rounding.
                let mut seam = (0.0f64, 0.0);
                for at in [16.0f32, 7.0, 2.75, 0.12] {
                    let (above, below) = (look((at + 0.05) / 30.0), look((at - 0.05) / 30.0));
                    let d = difference(&through(&g, size, &own(s), &above, q), &through(&g, size, &own(s), &below, q));
                    seam = if d > seam.0 { (d, at) } else { seam };
                }
                println!("{:<8} light {light:<5} differs by {mean:.2} on average, {top} at most, {:.3} % over {limit}; seam {:.2} at {} px (of 255)", s.name(), stray * 100.0, seam.0, seam.1);
                // Fewer samples leave a few single pixels further off, in the middle of a blurred movement.
                // So do the stars and lit windows of the places with a camera.
                let fits = top <= limit || Style::SCENES.contains(&s) && stray < 0.002 && top <= 40;
                if !(mean < 1.5 && fits && seam.0 < 1.0) {
                    bad.push((s, light));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// Smaller pictures only while it rushes, the full one at rest, and no step on the way there.
    #[test]
    fn a_smaller_picture_comes_back_without_a_step() {
        let g = gfx();
        let size = (960, 540);
        let mut bad = vec![];
        for s in styles() {
            let mut e = unlocked(Daytime::Day, Daytime::Day);
            let mut b = crate::budget::Budget::default();
            b.gentle = true;
            let (mut most, mut last_scale) = (0.0f64, 1.0);
            let (surface, rtv) = g.texture(size.0, size.1, 1).unwrap();
            let film = g.film(size.0, size.1).unwrap();
            for t in (900..9000).step_by(200) {
                run(&mut e, t - 190, t);
                let l = e.view().desktop;
                let scale = b.scale(e.rush(), 33.0) as f32;
                g.shoot(&film, &own(s), None, &l, Quality { scale, light: true, exact: false });
                g.develop(&film, &rtv, 1.0);
                let d = difference(&g.capture(size, &own(s), &l).unwrap(), &g.read(&surface, size).unwrap());
                most = most.max(d);
                last_scale = if own(s).fine() { 1.0 } else { scale };
            }
            println!("{:<8} smaller pictures differ by {most:.2} of 255 at most, last scale {last_scale}", s.name());
            assert!(last_scale == 1.0);
            if most >= 1.5 {
                bad.push(s);
            }
            run(&mut e, 9000, 20_000);
            assert_eq!(g.capture(size, &own(s), &e.still()).unwrap(), through(&g, size, &own(s), &e.view().desktop, Quality { scale: b.scale(e.rush(), 33.0) as f32, light: true, exact: false }), "at rest every pixel is there");
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// Music can keep the clock running for hours, and it starts over at 200 pi.
    #[test]
    fn the_clock_starts_over_without_a_jump() {
        let g = gfx();
        let size = (640, 360);
        for s in styles() {
            let look = |clock| Look { clock, pose: 0.6, energy: 0.3, ..Look::lock(Daytime::Day) };
            let at = |clock| g.capture(size, &own(s), &look(clock)).unwrap();
            let d = difference(&at(0.0), &at(200.0 * std::f32::consts::PI));
            println!("{:<8} differs by {d:.3} on average", s.name());
            assert!(d < 0.1, "{s:?}");
        }
    }

    /// Safe mode: made by the processor, but the same picture.
    #[test]
    fn stills_without_the_gpu_look_the_same() {
        if std::env::var_os("SEGUE_SOFT").is_some() {
            println!("SKIPPED: comparing the processor with the graphics card needs a graphics card");
            return;
        }
        let (hard, soft) = (gfx(), make(true));
        let size = (640, 360);
        let mut bad = vec![];
        for s in styles() {
            let l = settled(Daytime::Day).still();
            let t = std::time::Instant::now();
            let b = soft.capture(size, &own(s), &l).unwrap();
            let ms = t.elapsed().as_millis();
            let a = hard.capture(size, &own(s), &l).unwrap();
            println!("{:<8} {ms} ms on the processor, differs by {:.3} on average, {} at most", s.name(), difference(&a, &b), worst(&a, &b));
            // A place with a camera has hard edges and stars, where the two may disagree about a pixel here and there.
            let stray = a.iter().zip(&b).filter(|(a, b)| a.abs_diff(**b) > 3).count() as f64 / a.len() as f64;
            if !(difference(&a, &b) < 0.5 && stray <= if Style::SCENES.contains(&s) { 0.004 } else { 0.0 }) {
                bad.push(s);
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// Looks at real pixels: no frame of an unlock may differ from its neighbour much more than the ones around it.
    #[test]
    fn no_visible_jump_from_lock_frame_to_rest() {
        let g = gfx();
        let size = (320, 180);
        let mut bad = vec![];
        for s in styles() {
            let mut e = unlocked(Daytime::Night, Daytime::Day);
            let (mut last, mut d) = (vec![], vec![]);
            for f in 0..480 {
                e.tick(f as f64 * 1000.0 / 60.0);
                let px = g.capture(size, &own(s), &e.view().desktop).unwrap();
                if f > 0 {
                    d.push(difference(&last, &px));
                }
                last = px;
            }
            let top = d.iter().cloned().fold(0.0, f64::max);
            let jerk = d.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
            println!("{s:?}: fastest frame {top:.2} of 255, largest change between frames {jerk:.2}");
            if jerk >= 0.25 * top {
                println!("{:.2?}", &d[20..110]);
                let at = (1..d.len()).max_by(|a, b| (d[*a] - d[a - 1]).abs().total_cmp(&(d[*b] - d[b - 1]).abs())).unwrap();
                println!("at frame {at}: {:.2?}", &d[at.saturating_sub(4)..(at + 5).min(d.len())]);
                bad.push(s);
            }
            run(&mut e, 8000, 20_000);
            assert!(!e.moving(), "{s:?} comes to a full stop");
            last = g.capture(size, &own(s), &e.view().desktop).unwrap();
            assert_eq!(last, g.capture(size, &own(s), &e.still()).unwrap(), "{s:?} rests on the still picture");
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// Milliseconds on the GPU for what `f` draws, middle and worst of `n` frames at the pace of a 60 Hz screen.
    fn timed(g: &Gfx, n: usize, mut f: impl FnMut()) -> (f64, f64) {
        let mut v = vec![];
        for _ in 0..n {
            let t = std::time::Instant::now();
            g.start();
            f();
            g.stop();
            while g.busy() {
                std::thread::sleep(std::time::Duration::from_micros(500));
            }
            v.extend(g.cost());
            std::thread::sleep(std::time::Duration::from_micros(16_600).saturating_sub(t.elapsed()));
        }
        v.sort_by(f64::total_cmp);
        (v[v.len() / 2], v[v.len() - 1])
    }

    /// The first two and a half seconds of an unlock at 1080p and 60 fps, every frame as the app draws it: the average,
    /// and the highest average over 16 frames, which is what the budget looks at. The GPU slows its clock down between
    /// lone frames, up to five times, so these follow each other without a pause.
    fn cost_of_an_unlock(g: &Gfx, film: &Film, desk: &ID3D11RenderTargetView, size: (u32, u32), p: &Paint, q: Quality) -> (f64, f64, usize) {
        let mut e = unlocked(Daytime::Day, Daytime::Day);
        let mut v = vec![];
        for i in 0..166 {
            // The first ones only wake the GPU up.
            e.tick((i as f64 - 16.0).max(0.0) * 1000.0 / 60.0);
            let view = e.view();
            film.holds.set(None);
            g.start();
            match view.overlay {
                Some(l) => {
                    g.shoot(film, p, None, &l, q);
                    g.develop(film, desk, l.alpha);
                }
                None => g.scene(desk, size, p, None, &view.desktop),
            }
            g.stop();
            while g.busy() {
                std::hint::spin_loop();
            }
            if i >= 16 {
                v.extend(g.cost());
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        (mean(&v), v.windows(16).map(mean).fold(0.0, f64::max), v.len())
    }

    #[test]
    #[ignore = "measures, about 10 s"]
    fn cost_of_styles() {
        let g = gfx();
        let size = (1920, 1080);
        let (_t, desk) = g.texture(size.0, size.1, 1).unwrap();
        let film = g.film(size.0, size.1).unwrap();
        for s in styles() {
            // The second size is where the budget goes when frames cost twice as much, as on battery.
            for (what, q) in [("", Quality::FULL), (" at 0.65", Quality { scale: 0.65, ..Quality::FULL })] {
                let (mean, top, n) = cost_of_an_unlock(&g, &film, &desk, size, &own(s), q);
                println!("\n{:<9}{what:<8} {mean:5.2} ms on average, {top:5.2} at most over 16 frames ({n} frames)", s.name());
            }
        }
    }

    #[test]
    #[ignore = "measures, about 20 s"]
    fn cost_per_frame() {
        let g = gfx();
        let size = (1920, 1080);
        let (_t, desk) = g.texture(size.0, size.1, 1).unwrap();
        let film = g.film(size.0, size.1).unwrap();
        timed(&g, 20, || g.scene(&desk, size, &own(Style::Ink), None, &Look::lock(Daytime::Day))); // wakes the GPU's clocks
        for s in styles() {
            let mut e = unlocked(Daytime::Day, Daytime::Day);
            run(&mut e, 0, 800);
            let l = e.view().desktop;
            let p = own(s);
            let show = |name: &str, (mid, top): (f64, f64)| println!("{:<9}{name:<28}{mid:6.2} ms, worst {top:6.2}", s.name());
            let gentle = Quality { scale: 0.6, light: true, exact: false };
            for (name, q) in [("", Quality::FULL), (", gentle", gentle)] {
                for (what, blur) in [("sharp", 0.0), ("blur 1", 1.0), ("blur 0.4", 0.4), ("blur 0.1", 0.1)] {
                    let l = Look { blur, ..l };
                    show(&format!("overlay, {what}{name}"), timed(&g, 10, || {
                        film.holds.set(None); // as if it moved
                        g.shoot(&film, &p, None, &l, q);
                        g.develop(&film, &desk, 1.0);
                    }));
                }
            }
            show("scene", timed(&g, 10, || g.scene(&desk, size, &p, None, &l)));
        }
    }

    /// Two made-up pictures with sky, hills and shapes, in very different light.
    fn two(size: (u32, u32)) -> (Img, Img, Maps) {
        let draw = |f: &dyn Fn(f32, f32) -> [f32; 3]| Img {
            w: size.0,
            h: size.1,
            px: (0..size.0 * size.1).flat_map(|i| {
                let c = f((i % size.0) as f32 / size.0 as f32, (i / size.0) as f32 / size.1 as f32).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
                [c[2], c[1], c[0], 255]
            }).collect(),
        };
        let a = draw(&|x, y| if y > 0.55 + 0.1 * (x * 9.0).sin() { [0.1, 0.3 + 0.3 * x, 0.2] } else { [0.6 + 0.3 * y, 0.8, 0.9 - 0.2 * x] });
        let b = draw(&|x, y| if (x - 0.6).hypot(y - 0.4) < 0.25 { [0.95, 0.5 * y, 0.2] } else { [0.05, 0.04 + 0.1 * y, 0.15] });
        let m = crate::pair::maps(&a, &b).with(travel::scene(&a, &b, &[]));
        (a, b, m)
    }

    fn pictures(t: Turn) -> Paint {
        let pic = crate::pair::Pic { id: 1, pos: 50 };
        Paint::pictures(Pics { a: pic, b: pic, turn: Some(t), marks: Default::default() })
    }

    /// Every turn, also where the maps advise against it.
    fn load(g: &Gfx, a: &Img, b: &Img, m: &mut Maps) {
        for t in Turn::ALL {
            m.turn = t;
            g.load(&pictures(t).pics.unwrap(), a, b, m).unwrap();
        }
    }

    #[test]
    fn pictures_start_as_the_first_and_end_as_the_second_to_the_last_bit() {
        for soft in [false, true] {
            let g = make(soft);
            let size = (640, 360);
            let (a, b, mut m) = two(size);
            load(&g, &a, &b, &mut m);
            for t in Turn::ALL {
                let p = pictures(t);
                let mut e = unlocked(Daytime::Any, Daytime::Any);
                e.on(Event::Pictures(true), 0.0);
                assert!(a.px == g.capture(size, &p, &Look::lock(Daytime::Any)).unwrap(), "{t:?}: the lock picture");
                assert!(a.px == g.capture(size, &p, &e.view().desktop).unwrap(), "{t:?}: first frame");
                assert!(a.px == through(&g, size, &p, &Look { blur: 0.0, ..e.view().overlay.unwrap() }, Quality::EXACT), "{t:?}: through the overlay");
                run(&mut e, 0, 20_000);
                assert!(!e.moving());
                assert!(b.px == g.capture(size, &p, &e.view().desktop).unwrap(), "{t:?}: last frame");
                assert!(b.px == g.capture(size, &p, &e.still()).unwrap(), "{t:?}: still picture");
            }
        }
    }

    /// No frame may differ from its neighbour much more than the ones around it.
    #[test]
    fn pictures_change_without_a_jump() {
        let g = gfx();
        let size = (320, 180);
        let (a, b, mut m) = two(size);
        load(&g, &a, &b, &mut m);
        let mut bad = vec![];
        for t in Turn::ALL {
            let mut e = unlocked(Daytime::Any, Daytime::Any);
            let (mut last, mut d) = (vec![], vec![]);
            for f in 0..400 {
                e.tick(f as f64 * 1000.0 / 60.0);
                let px = g.capture(size, &pictures(t), &e.view().desktop).unwrap();
                if f > 0 {
                    d.push(difference(&last, &px));
                }
                last = px;
            }
            let top = d.iter().cloned().fold(0.0, f64::max);
            let jerk = d.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
            println!("{t:?}: fastest frame {top:.2} of 255, largest change between frames {jerk:.2}");
            if jerk >= 0.35 * top {
                bad.push(format!("{t:?}: {:.2?}", &d[20..90]));
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// Lock and unlock again at any moment: what is on the screen goes on from where it was, and the ends stay exact.
    #[test]
    fn pictures_can_be_interrupted_at_any_moment() {
        let g = gfx();
        let size = (320, 180);
        let (a, b, mut m) = two(size);
        load(&g, &a, &b, &mut m);
        let ends = Turn::ALL.map(|t| g.capture(size, &pictures(t), &Look { pose: 0.0, ..Look::lock(Daytime::Any) }).unwrap());
        assert!(ends.iter().all(|e| *e == a.px));
        for t in Turn::ALL {
            for stop in [420, 560, 700, 840, 1000, 1300, 1900] {
                let mut e = unlocked(Daytime::Any, Daytime::Any);
                run(&mut e, 0, stop);
                let before = e.view().desktop;
                e.on(Event::Lock, stop as f64 + 8.0);
                e.on(Event::Unlock, stop as f64 + 16.0);
                e.tick(stop as f64 + 16.0);
                let after = e.view();
                // Either the same picture goes on, or it starts over under a lock picture that hides the change.
                let l = after.overlay.unwrap_or(after.desktop);
                let whole = g.capture(size, &pictures(t), &l).unwrap();
                if l.pose > 0.0 {
                    let d = difference(&whole, &g.capture(size, &pictures(t), &before).unwrap());
                    assert!(d < 12.0, "{t:?} at {stop} ms: {d:.1}");
                } else {
                    assert!(whole == a.px, "{t:?} at {stop} ms");
                }
                run(&mut e, stop + 16, stop + 20_000);
                assert!(g.capture(size, &pictures(t), &e.view().desktop).unwrap() == b.px, "{t:?}: the end after {stop} ms");
            }
        }
    }

    /// Wide, tall and tiny screens: exact ends, and in between no black or torn frame.
    #[test]
    fn pictures_fit_any_screen() {
        let g = gfx();
        for size in [(860, 360), (270, 480), (400, 300), (96, 64), (513, 287)] {
            let (a, b, mut m) = two(size);
            g.keep(&[]);
            load(&g, &a, &b, &mut m);
            let light = |px: &[u8]| px.iter().map(|v| *v as f64).sum::<f64>() / px.len() as f64;
            let (la, lb) = (light(&a.px), light(&b.px));
            for t in Turn::ALL {
                let shot = |pose: f32| g.capture(size, &pictures(t), &Look { pose, energy: 4.0 * pose * (1.0 - pose), ..Look::lock(Daytime::Any) }).unwrap();
                assert!(shot(0.0) == a.px && shot(1.0) == b.px, "{t:?} {size:?}");
                for pose in [0.25, 0.5, 0.75] {
                    let l = light(&shot(pose));
                    assert!(l > la.min(lb) * 0.55 && l < la.max(lb) * 1.25, "{t:?} {size:?} at {pose}: {l:.0} between {la:.0} and {lb:.0}");
                }
            }
        }
    }

    #[test]
    #[ignore = "measures, about 5 s"]
    fn cost_of_pictures() {
        let g = gfx();
        let size = (1920, 1080);
        let (a, b, mut m) = two(size);
        load(&g, &a, &b, &mut m);
        let (_t, desk) = g.texture(size.0, size.1, 1).unwrap();
        let film = g.film(size.0, size.1).unwrap();
        for t in Turn::ALL {
            for (how, q) in [("full", Quality::FULL), ("Gentle", Quality { scale: 0.6, light: true, exact: false })] {
                let (mean, top, _) = cost_of_an_unlock(&g, &film, &desk, size, &pictures(t), q);
                println!("{:<7}{how:<7}{mean:5.2} ms on average, {top:5.2} at most over 16 frames", t.name());
            }
        }
    }

    /// Travel as the app draws it, in full and Gentle, with two large discs and with the parts of an ordinary picture.
    #[test]
    #[ignore = "measures, about 5 s"]
    fn cost_of_travel() {
        let g = gfx();
        let size = (1920, 1080);
        let [a, b] = moon_and_earth(size);
        let sky = crate::pair::maps(&a, &b).with(travel::scene(&a, &b, &[]));
        let (c, d, land) = two(size);
        let (_t, desk) = g.texture(size.0, size.1, 1).unwrap();
        let film = g.film(size.0, size.1).unwrap();
        timed(&g, 15, || g.scene(&desk, size, &own(Style::Ink), None, &Look::lock(Daytime::Day)));
        for (name, a, b, m) in [("Moon", &a, &b, sky), ("hills", &c, &d, land)] {
            g.keep(&[]);
            g.load(&pictures(Turn::Travel).pics.unwrap(), a, b, &Maps { turn: Turn::Travel, ..m }).unwrap();
            for (how, q) in [("full", Quality::FULL), ("Gentle", Quality { scale: 0.6, light: true, exact: false })] {
                let (mut e, mut at, mut line) = (unlocked(Daytime::Any, Daytime::Any), 0, String::new());
                for ms in [400, 550, 700, 900, 1100, 1400] {
                    run(&mut e, at, ms);
                    at = ms;
                    let v = e.view();
                    let l = v.overlay.unwrap_or(v.desktop);
                    let (mid, top) = timed(&g, 10, || {
                        film.holds.set(None);
                        g.shoot(&film, &pictures(Turn::Travel), None, &l, q);
                        g.develop(&film, &desk, 1.0);
                    });
                    line += &format!("  {mid:5.2} ({top:5.2})");
                }
                println!("{name:<6} {how:<7} ms at 400, 550, 700, 900, 1100, 1400 ms, worst in brackets:{line}");
            }
        }
    }

    /// A grey Moon with a blue crescent Earth behind it, and the same two from elsewhere: larger, moved and rolled.
    fn moon_and_earth(size: (u32, u32)) -> [Img; 2] {
        // Middle and radius in heights, and how far it is rolled.
        let draw = |moon: [f32; 3], earth: [f32; 3], roll: f32| {
            let px = (0..size.0 * size.1).flat_map(|i| {
                let (x, y) = (((i % size.0) as f32 + 0.5) / size.1 as f32, ((i / size.0) as f32 + 0.5) / size.1 as f32);
                let on = |[cx, cy, r]: [f32; 3]| {
                    let (dx, dy) = ((x - cx) / r, (y - cy) / r);
                    let edge = ((1.0 - dx.hypot(dy)) * r * size.1 as f32 + 0.5).clamp(0.0, 1.0);
                    (dx * roll.cos() + dy * roll.sin(), dy * roll.cos() - dx * roll.sin(), edge)
                };
                let (u, v, m) = on(moon);
                let spots = (u * 23.0).sin() * (v * 19.0 + 2.0 * (u * 7.0).cos()).sin() + 0.6 * (u * 51.0 + v * 13.0).sin() * (v * 47.0).cos();
                let grey = 0.36 + 0.09 * spots;
                let (u, v, e) = on(earth);
                // Lit from one side.
                let lit = ((u * 0.3 - v * 0.95 - 0.25) * 6.0).clamp(0.0, 1.0) * e;
                let blue = [0.25, 0.5, 0.95].map(|c| c * lit * (0.85 + 0.15 * (u * 9.0 + v * 4.0).sin()));
                let c: [f32; 3] = std::array::from_fn(|k| blue[k] * (1.0 - m) + grey * m);
                [c[2], c[1], c[0], 1.0].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
            }).collect();
            Img { w: size.0, h: size.1, px }
        };
        [draw([0.89, 1.06, 0.86], [0.51, 0.284, 0.063], 0.0), draw([-1.241, 1.784, 2.202], [1.194, 0.506, 0.161], 1.536)]
    }

    /// Sizes of the separate patches of pixels that pass, largest first, without specks.
    fn patches(px: &[u8], w: usize, is: impl Fn(&[u8]) -> bool) -> Vec<usize> {
        let mut todo: Vec<bool> = px.chunks(4).map(is).collect();
        let mut v = vec![];
        for n in 0..todo.len() {
            let (mut list, mut size) = (vec![n], 0);
            while let Some(i) = list.pop() {
                if std::mem::take(&mut todo[i]) {
                    size += 1;
                    let x = i % w;
                    list.extend([(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (i >= w, i.wrapping_sub(w)), (i + w < todo.len(), i + w)].iter().filter(|(ok, _)| *ok).map(|(_, i)| *i));
                }
            }
            if size > 12 {
                v.push(size);
            }
        }
        v.sort_by(|a, b| b.cmp(a));
        v
    }

    /// Every frame of a slow unlock, by how far it is.
    fn frames(g: &Gfx, size: (u32, u32), n: usize) -> Vec<Vec<u8>> {
        (0..=n).map(|i| g.capture(size, &pictures(Turn::Travel), &Look { pose: i as f32 / n as f32, ..unlocked(Daytime::Any, Daytime::Any).view().desktop }).unwrap()).collect()
    }

    #[test]
    fn there_is_one_moon_and_one_earth_in_every_frame() {
        let size = (960, 540);
        let [a, b] = moon_and_earth(size);
        let m = crate::pair::maps(&a, &b).with(travel::scene(&a, &b, &[]));
        let s = m.scene.as_ref().unwrap();
        assert!(m.turn == Turn::Travel && s.ties.len() == 2, "Auto trusts it: {:.2}, {:?}", s.trust, s.found);
        for soft in [false, true] {
            let g = make(soft);
            g.load(&pictures(Turn::Travel).pics.unwrap(), &a, &b, &m).unwrap();
            let all = frames(&g, size, if soft { 12 } else { 60 });
            let mut last = 0;
            for (i, px) in all.iter().enumerate() {
                let earth = patches(px, size.0 as usize, |p| p[0] as i32 > p[2] as i32 + 40);
                let moon = patches(px, size.0 as usize, |p| p[2] > 45 && (p[0] as i32) < p[2] as i32 + 25);
                assert_eq!((earth.len(), moon.len()), (1, 1), "frame {i}: Earths {earth:?}, Moons {moon:?}");
                assert!(earth[0] * 10 >= last * 9, "frame {i}: Earth only grows, {last} {}", earth[0]);
                last = earth[0];
            }
        }
    }

    /// Over a bright background a hole would be dark, and a badly cut thing would have an edge harder than any in the pictures.
    #[test]
    fn nothing_is_torn_open() {
        let size = (960, 540);
        let draw = |ball: [f32; 3], light: f32| {
            let px = (0..size.0 * size.1).flat_map(|i| {
                let (x, y) = ((i % size.0) as f32 / size.1 as f32, (i / size.0) as f32 / size.1 as f32);
                let (u, v) = ((x - ball[0]) / ball[2], (y - ball[1]) / ball[2]);
                let on = ((1.0 - u.hypot(v)) * ball[2] * size.1 as f32 / 2.0 + 0.5).clamp(0.0, 1.0);
                let back = [0.62 + 0.2 * y, 0.78 + 0.1 * y, 0.95 - 0.1 * y].map(|c| c * light);
                let red = [0.9, 0.5 + 0.1 * (u * 8.0).sin(), 0.42 + 0.08 * (v * 9.0).cos()];
                let c: [f32; 3] = std::array::from_fn(|k| back[k] + (red[k] - back[k]) * on);
                [c[2], c[1], c[0], 1.0].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
            }).collect();
            Img { w: size.0, h: size.1, px }
        };
        let (a, b) = (draw([0.5, 0.6, 0.16], 1.0), draw([1.2, 0.45, 0.27], 0.9));
        let s = travel::scene(&a, &b, &[]);
        assert_eq!(s.ties.len(), 1, "{:?}", s.found);
        let m = crate::pair::maps(&a, &b).with(s);
        let g = gfx();
        g.load(&pictures(Turn::Travel).pics.unwrap(), &a, &b, &m).unwrap();
        let dark = |px: &[u8]| px.chunks(4).map(|p| p[0].min(p[1]).min(p[2])).min().unwrap();
        let hard = |px: &[u8]| {
            let w = size.0 as usize * 4;
            (0..px.len() - w - 4).filter(|i| i % 4 < 3 && i % w < w - 4).map(|i| px[i].abs_diff(px[i + 4]).max(px[i].abs_diff(px[i + w]))).max().unwrap()
        };
        let floor = dark(&a.px).min(dark(&b.px));
        let all = frames(&g, size, 40);
        for (i, px) in all.iter().enumerate() {
            assert!(dark(px) as i32 >= floor as i32 - 8, "frame {i}: a hole, {} below {floor}", dark(px));
            // From the ball straight to the sky is up to 131.
            assert!(hard(px) < 118, "frame {i}: an edge of {} without anything in between", hard(px));
        }
    }

    /// A post in a coat of stripes and spots that stands on the lower edge, before the sky. `coat`: which one.
    fn post(size: (u32, u32), [mid, top, wide]: [f32; 3], coat: f32, light: f32) -> Img {
        let px = (0..size.0 * size.1).flat_map(|i| {
            let (x, y) = (((i % size.0) as f32 + 0.5) / size.1 as f32, ((i / size.0) as f32 + 0.5) / size.1 as f32);
            let (u, v) = ((x - mid) / wide, (y - top) / wide);
            // Round at the top, straight below.
            let deep = if v < 1.0 { 1.0 - u.hypot(v - 1.0) } else { 1.0 - u.abs() };
            let on = (deep * wide * size.1 as f32 / 2.0 + 0.5).clamp(0.0, 1.0);
            let mark = (v * (4.0 + coat) + coat * 2.0 + (u * 3.0 * coat).sin()).sin() * (u * (7.0 - coat) + coat).cos();
            let red = [0.62, 0.22, 0.16].map(|c| c * (1.0 + 0.45 * mark));
            let sky = [0.55 + 0.1 * y, 0.72, 0.92 - 0.1 * y].map(|c| c * light);
            let c: [f32; 3] = std::array::from_fn(|k| sky[k] + (red[k] - sky[k]) * on);
            [c[2], c[1], c[0], 1.0].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
        }).collect();
        Img { w: size.0, h: size.1, px }
    }

    /// The same outline and the same colours are not enough: two people in dark coats are still two.
    #[test]
    fn two_of_a_kind_are_not_taken_for_one() {
        let size = (960, 540);
        let lock = post(size, [0.6, 0.35, 0.14], 1.0, 1.0);
        for (coat, same) in [(1.0, true), (3.0, false), (4.5, false)] {
            let s = travel::scene(&lock, &post(size, [1.1, 0.2, 0.2], coat, 0.92), &[]);
            assert_eq!(s.found.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1], "each has one thing");
            assert_eq!((s.ties.len() == 1, s.trust >= travel::TRUSTED), (same, same), "coat {coat}: trust {:.2}", s.trust);
        }
    }

    /// Neither picture shows more of the post than its frame does. Where one ends the other has to take over.
    #[test]
    fn what_the_frame_cuts_off_has_no_gaps() {
        let size = (960, 540);
        let (small, large) = (post(size, [0.6, 0.35, 0.14], 1.0, 1.0), post(size, [1.1, 0.2, 0.2], 1.0, 0.92));
        for (a, b) in [(&small, &large), (&large, &small)] {
            let m = crate::pair::maps(a, b).with(travel::scene(a, b, &[]));
            let k = m.scene.as_ref().unwrap().path.cast[0];
            assert!(k.a == 0 && k.b == 0);
            let g = gfx();
            g.load(&pictures(Turn::Travel).pics.unwrap(), a, b, &m).unwrap();
            for (i, px) in frames(&g, size, if std::env::var_os("SEGUE_SOFT").is_some() { 10 } else { 40 }).iter().enumerate() {
                // From the middle of the picture down to its edge there is one stretch of post in every line, about as wide.
                let wide = |y: u32| px[(y * size.0 * 4) as usize..][..size.0 as usize * 4].chunks(4).filter(|p| p[2] as i32 > p[0] as i32 + 25).count();
                let first = wide(size.1 * 6 / 10);
                assert!(first > 100, "frame {i}: {first}");
                for y in size.1 * 6 / 10..size.1 {
                    assert!(wide(y).abs_diff(first) < 14, "frame {i}, line {y}: {} wide instead of {first}", wide(y));
                }
            }
        }
    }

    /// Travel on pairs of pictures, one sheet each: `PAIRS=a|b;a|b`, `NAMES=x;y`, `SHEETS=dir`, `COLS=n`, `AT=ms,ms`.
    #[test]
    #[ignore = "writes pictures"]
    fn travel_sheets() {
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
        let g = gfx();
        let size = (1920u32, 1080u32);
        let out = std::path::PathBuf::from(env("SHEETS", "out/travel"));
        let (_keep, rtv) = g.texture(size.0, size.1, 1).unwrap();
        let film = g.film(size.0, size.1).unwrap();
        let names = env("NAMES", "");
        for (n, pair) in env("PAIRS", "design/moon-earth/lock.jpg|design/moon-earth/desktop.jpg").split(';').enumerate() {
            let (a, b) = pair.split_once('|').unwrap();
            let read = |p: &str| crate::pair::load(std::path::Path::new(p), size, (0.5, 0.5)).unwrap();
            let (a, b) = (read(a), read(b));
            let t = std::time::Instant::now();
            let marks: Vec<[f32; 4]> = env("MARKS", "").split(';').nth(n).unwrap_or("").split('+').filter(|s| !s.is_empty()).map(|m| { let v: Vec<f32> = m.split(',').map(|v| v.parse().unwrap()).collect(); [v[0], v[1], v[2], v[3]] }).collect();
            let s = travel::scene(&a, &b, &marks);
            println!("pair {n}: taken apart in {} ms, trust {:.2}, sure {:.2?} {:.2?}", t.elapsed().as_millis(), s.trust, s.a.sure, s.b.sure);
            for (w, t) in [("a", &s.a), ("b", &s.b)] {
                println!("  {w}: {:?}", t.things);
                if !env("PARTS", "").is_empty() {
                    let opaque: Vec<u8> = t.back.px.chunks(4).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
                    crate::palette::save_png(&out.join(format!("{n}-{w}-back.png")), t.back.w, t.back.h, &opaque).unwrap();
                    let i = if w == "a" { &a } else { &b };
                    // Each thing in a colour of its own over the dimmed picture.
                    let tint = [[80.0, 80.0, 255.0], [80.0, 255.0, 80.0], [255.0, 120.0, 60.0], [60.0, 220.0, 255.0]];
                    let cut: Vec<u8> = i.px.chunks(4).zip(&t.cut).flat_map(|(p, c)| {
                        let q: [f32; 3] = std::array::from_fn(|k| p[k] as f32 * 0.55 + (0..4).map(|t| c[t] as f32 / 255.0 * 0.45 * tint[t][k]).sum::<f32>());
                        [q[0] as u8, q[1] as u8, q[2] as u8, 255]
                    }).collect();
                    crate::palette::save_png(&out.join(format!("{n}-{w}-cut.png")), i.w, i.h, &cut).unwrap();
                }
            }
            s.path.cast.iter().for_each(|k| println!("  {k:?}"));
            let mut m = crate::pair::maps(&a, &b);
            println!("pair {n}: alike {:.2}, else {}", m.alike, m.turn.name());
            m.scene = Some(Box::new(s));
            m.turn = Turn::Travel;
            g.keep(&[]);
            g.load(&pictures(Turn::Travel).pics.unwrap(), &a, &b, &m).unwrap();
            let paint = pictures(Turn::Travel);
            let at: Vec<u32> = env("AT", "340,480,560,640,720,800,880,960,1050,1150,1300,1500,1750,2100,5500").split(',').map(|v| v.parse().unwrap()).collect();
            let cols: usize = env("COLS", "3").parse().unwrap();
            let k = env("K", "3").parse::<usize>().unwrap();
            let (sw, sh) = (size.0 as usize / k, size.1 as usize / k);
            let rows = at.len().div_ceil(cols);
            let mut sheet = vec![255u8; sw * cols * sh * rows * 4];
            let (mut e, mut last) = (unlocked(Daytime::Any, Daytime::Any), 0);
            for (j, ms) in at.iter().enumerate() {
                run(&mut e, last, *ms);
                last = *ms;
                let v = e.view();
                let l = Look { alpha: 1.0, ..v.overlay.unwrap_or(v.desktop) };
                g.shoot(&film, &paint, None, &l, Quality::FULL);
                g.develop(&film, &rtv, 1.0);
                let px = g.read(&_keep, size).unwrap();
                for y in 0..sh {
                    for x in 0..sw {
                        for c in 0..3 {
                            let s: u32 = (0..k * k).map(|q| px[((y * k + q / k) * size.0 as usize + x * k + q % k) * 4 + c] as u32).sum();
                            sheet[((j / cols * sh + y) * sw * cols + j % cols * sw + x) * 4 + c] = (s / (k * k) as u32) as u8;
                        }
                    }
                }
                print!(" {ms}:{:.2}", l.pose);
            }
            println!();
            let name = names.split(';').nth(n).filter(|s| !s.is_empty()).map_or(format!("pair{n}"), |s| s.to_string());
            crate::palette::save_png(&out.join(format!("{name}.png")), (sw * cols) as u32, (sh * rows) as u32, &sheet).unwrap();
        }
    }

    /// Every turn on many pairs, as small frames for `tools\\blend_sheet.py`: `PAIRS=name|a|b;..`, `TURNS=a,b`, `AT=ms,ms`,
    /// `SHEETS=dir`, `SIZE=w`. With `FRESH=1` the shaders on disk are used.
    #[test]
    #[ignore = "writes pictures"]
    fn blend_sheets() {
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
        let g = gfx();
        let w: u32 = env("SIZE", "960").parse().unwrap();
        let size = (w, w * 9 / 16);
        let out = std::path::PathBuf::from(env("SHEETS", "out/blend/raw"));
        std::fs::create_dir_all(&out).unwrap();
        let (keep, rtv) = g.texture(size.0, size.1, 1).unwrap();
        let film = g.film(size.0, size.1).unwrap();
        let turns = env("TURNS", "");
        for pair in env("PAIRS", "").split(';') {
            let v: Vec<&str> = pair.split('|').collect();
            let read = |p: &str| crate::pair::load(std::path::Path::new(p), size, (0.5, 0.5)).unwrap();
            let (a, b) = (read(v[1]), read(v[2]));
            let t = std::time::Instant::now();
            let m = crate::pair::maps(&a, &b);
            let plain = t.elapsed().as_millis();
            let mut m = m.with(travel::scene(&a, &b, &[]));
            println!("{}: {plain} ms, with things {} ms\n  {}\n  {:.2?}\n  {:.2?} fit {:.2} lamps {:.2?}", v[0], t.elapsed().as_millis(), m.told(None), m.traits, m.blend.shapes, m.blend.fit, m.blend.lamps);
            let best = m.turn;
            g.keep(&[]);
            load(&g, &a, &b, &mut m);
            std::fs::write(out.join(format!("{}.txt", v[0])), format!("{}\n{}", best.name(), m.why.text())).unwrap();
            for turn in Turn::ALL.into_iter().filter(|t| turns.is_empty() || turns.split(',').any(|n| n == t.name())) {
                let (mut e, mut raw, mut at) = (unlocked(Daytime::Any, Daytime::Any), vec![], 0);
                let paint = pictures(turn);
                for ms in env("AT", "340,560,680,800,900,1000,1120,1280,1500,1900,5500").split(',').map(|m| m.parse::<u32>().unwrap()) {
                    run(&mut e, at, ms);
                    at = ms;
                    let v = e.view();
                    let l = Look { alpha: 1.0, ..v.overlay.unwrap_or(v.desktop) };
                    g.shoot(&film, &paint, None, &l, Quality::FULL);
                    g.develop(&film, &rtv, 1.0);
                    raw.extend(g.read(&keep, size).unwrap());
                }
                std::fs::write(out.join(format!("{}-{}.raw", v[0], turn.name())), raw).unwrap();
            }
        }
    }

    /// Film strips of the user's pictures. `PAIRS=a|b;a|b`, `TURNS=melt,silk`; raw frames go to `STRIPS`.
    #[test]
    #[ignore = "writes pictures"]
    fn strips() {
        let g = gfx();
        let size = (1280, 720);
        let out = std::path::PathBuf::from(std::env::var("STRIPS").unwrap());
        let turns = std::env::var("TURNS").unwrap_or_default();
        let (_keep, rtv) = g.texture(size.0, size.1, 1).unwrap();
        for (n, pair) in std::env::var("PAIRS").unwrap().split(';').enumerate() {
            let (a, b) = pair.split_once('|').unwrap();
            let read = |p: &str| crate::pair::load(std::path::Path::new(p), size, (0.5, 0.5)).unwrap();
            let t = std::time::Instant::now();
            let (a, b) = (read(a), read(b));
            let read = t.elapsed().as_millis();
            let mut m = crate::pair::maps(&a, &b);
            println!("pair {n}: read in {read} ms, worked out in {} ms, alike {:.2}, suggests {}", t.elapsed().as_millis() - read, m.alike, m.turn.name());
            let best = m.turn;
            g.keep(&[]);
            load(&g, &a, &b, &mut m);
            m.turn = best;
            for turn in Turn::ALL.into_iter().filter(|t| if turns.is_empty() { *t != Turn::Match || m.turn == Turn::Match } else if turns == "auto" { *t == m.turn } else { turns.split(',').any(|n| n == t.name()) }) {
                let mut e = unlocked(Daytime::Any, Daytime::Any);
                let film = g.film(size.0, size.1).unwrap();
                let (mut raw, mut at) = (vec![], 0);
                let paint = pictures(turn);
                for ms in [340, 550, 700, 850, 1000, 1150, 1300, 1450, 1650, 1900, 2300, 5500] {
                    run(&mut e, at, ms);
                    at = ms;
                    let v = e.view();
                    let l = Look { alpha: 1.0, ..v.overlay.unwrap_or(v.desktop) };
                    g.shoot(&film, &paint, None, &l, Quality::FULL);
                    g.develop(&film, &rtv, 1.0);
                    raw.extend(g.read(&_keep, size).unwrap());
                }
                std::fs::write(out.join(format!("{n}-{}.raw", turn.name())), raw).unwrap();
            }
        }
    }

    /// For designing: `DRAFT=aurora,paper` compiles the shaders and reads the looks as they are on disk now, without a
    /// build, and draws on the processor. `SIZE=w`, `LOOKS=n|all`, `MS=0,700,8000`. One PNG per frame in `OUT`.
    #[test]
    #[ignore = "writes pictures"]
    fn draft() {
        use windows::Win32::Graphics::Direct3D::Fxc::*;
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
        let g = make(env("GPU", "").is_empty());
        let w: u32 = env("SIZE", "960").parse().unwrap();
        let size = (w, w * 9 / 16);
        let out = std::path::PathBuf::from(env("OUT", "out/draft"));
        std::fs::create_dir_all(&out).unwrap();
        let text = std::fs::read_to_string("src/looks.txt").unwrap() + &std::fs::read_to_string("src/scenes.txt").unwrap();
        for s in Style::every().filter(|s| env("DRAFT", "").split(',').any(|n| n == s.name() || n == "all")) {
            if s as usize > 2 {
                let read = |f: String| std::fs::read_to_string(f).unwrap();
                let own = if Style::SCENES.contains(&s) { read("src/space.hlsl".into()) + &read(format!("src/scenes/{}.hlsl", s.name())) } else { read(format!("src/styles/{}.hlsl", s.name())) };
                let src = read("src/scene.hlsl".into()) + &own;
                let code = |entry: PCSTR, target: PCSTR| unsafe {
                    let (mut blob, mut err) = (None, None);
                    let bytes = |b: &ID3DBlob| std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec();
                    let r = D3DCompile(src.as_ptr() as _, src.len(), None, None, None, entry, target, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut blob, Some(&mut err));
                    if r.is_err() {
                        println!("{}: {}", s.name(), String::from_utf8_lossy(&bytes(&err.unwrap())));
                        return None;
                    }
                    Some(bytes(&blob.unwrap()))
                };
                let Some(ps) = code(s!("ps_style"), s!("ps_5_0")).and_then(|c| g.pixel(&c).ok()) else { continue };
                let mesh = if src.contains("vs_solid(") {
                    let (Some(v), Some(p)) = (code(s!("vs_solid"), s!("vs_5_0")), code(s!("ps_solid"), s!("ps_5_0"))) else { continue };
                    let mut vs = None;
                    unsafe { g.dev.CreateVertexShader(&v, None, Some(&mut vs)).unwrap() };
                    // `// corners: n` in the file, so this needs no build either.
                    let n = src.split("// corners: ").nth(1).and_then(|t| t.split_whitespace().next()?.parse().ok()).unwrap();
                    Some(Mesh { vs: vs.unwrap(), ps: g.pixel(&p).unwrap(), n })
                } else {
                    None
                };
                g.styles.borrow_mut()[s as usize] = Some(Program { ps, vs: None, mesh });
            }
            let looks: Vec<_> = crate::library::parse(&text).filter(|l| l.style == s).collect();
            let which = env("LOOKS", "0");
            for (i, l) in looks.iter().enumerate().filter(|(i, _)| which == "all" || which.split(',').any(|n| n.parse() == Ok(*i))) {
                let mut e = unlocked(Daytime::Any, Daytime::Any);
                let mut at = 0;
                for ms in env("MS", "0,650,800,950,1200,9000").split(',').map(|m| m.parse::<u32>().unwrap()) {
                    run(&mut e, at, ms);
                    at = ms;
                    let px = g.capture(size, &Paint::style(s, Some(l.colors)), &e.view().desktop).unwrap();
                    save_png(&out.join(format!("{}-{i:02}-{ms:05}.png", s.name())), size.0, size.1, &px).unwrap();
                }
            }
        }
    }

    /// Unlocks as they look on the screen, blur included: raw 960 x 540 BGRA frames at 60 fps in out\\samples\\unlock.raw.
    /// 25 frames of lock screen first, 210 per look. All styles, or `FILM=Harbour,Neon tide`. See tools\\readme_pictures.py.
    #[test]
    #[ignore = "writes a film"]
    fn film() {
        use std::io::Write;
        let g = gfx();
        std::fs::create_dir_all("out/samples").unwrap();
        let mut f = std::io::BufWriter::new(std::fs::File::create("out/samples/unlock.raw").unwrap());
        let only = std::env::var("FILM").unwrap_or_default();
        let paints: Vec<Paint> = if only.is_empty() {
            styles().map(own).collect()
        } else {
            only.split(',').map(|n| crate::library::looks().find(|l| l.name == n).unwrap_or_else(|| panic!("no look called {n}")).paint()).collect()
        };
        for p in paints {
            let mut e = unlocked(Daytime::Day, Daytime::Day);
            for i in 0..210 {
                e.tick((i as f64 - 25.0).max(0.0) * 1000.0 / 60.0);
                let v = e.view();
                let l = if i < 25 { Look::lock(Daytime::Day) } else { Look { alpha: 1.0, ..v.overlay.unwrap_or(v.desktop) } };
                f.write_all(&through(&g, (960, 540), &p, &l, Quality::FULL)).unwrap();
            }
        }
    }

    /// `cargo test --profile quick samples -- --ignored`: stills into out\\samples.
    /// A full beat has to be seen in every style, and must not be a flash.
    #[test]
    fn every_style_shows_the_beat() {
        let g = gfx();
        for s in styles() {
            let still = settled(Daytime::Any).view().desktop;
            let shot = |beat: f32| g.capture((480, 270), &own(s), &Look { beat, ..still }).unwrap();
            let (a, b) = (shot(0.0), shot(1.0));
            let far = |x: &[u8], y: &[u8]| x.iter().zip(y).map(|(x, y)| x.abs_diff(*y) as f64).sum::<f64>() / x.len() as f64;
            let sum = |v: &[u8]| v.iter().map(|v| *v as f64).sum::<f64>() / v.len() as f64;
            let (d, light) = (far(&a, &b), sum(&b) - sum(&a));
            println!("{}: {d:.1} different, {light:.1} lighter", s.name());
            assert!(d > 2.0 && light.abs() < 25.0, "{}: {d} {light}", s.name());
            if std::env::var_os("BEATS").is_some() {
                for (i, v) in [&a, &b].into_iter().enumerate() {
                    save_png(std::path::Path::new(&format!("out/t/beat-{}-{i}.png", s.name())), 480, 270, v).unwrap();
                }
            }
        }
    }

    /// Without a graphics card everything takes long, so some tests look at fewer cases.
    fn slow() -> bool {
        std::env::var_os("SEGUE_SOFT").is_some()
    }

    /// The second of `two` standing on the desktop, ready to react.
    fn standing(soft: bool, size: (u32, u32)) -> (Gfx, Img, Paint) {
        let g = make(soft);
        let (_, b, m) = two(size);
        let p = pictures(Turn::Melt);
        assert!(!m.alive.things.is_empty(), "the disc is a thing of its own");
        g.enliven(&p.pics.unwrap(), &b, &m.alive).unwrap();
        (g, b, p)
    }

    #[test]
    fn a_picture_is_exactly_itself_again_after_every_reaction() {
        let music = |on| Event::Music { on, flow: on };
        let all: Vec<(&str, Vec<(u32, Event)>)> = vec![
            ("plugged in", vec![(0, Event::Charger(true))]),
            ("unplugged", vec![(0, Event::Charger(false))]),
            ("in and out and in", vec![(0, Event::Charger(true)), (300, Event::Charger(false)), (900, Event::Charger(true))]),
            ("low battery", vec![(0, Event::LowBattery(true)), (3000, Event::LowBattery(false))]),
            ("dusk", vec![(0, Event::Time(Daytime::Dusk)), (12_000, Event::Time(Daytime::Any))]),
            ("night, then day", vec![(0, Event::Time(Daytime::Night)), (900, Event::Time(Daytime::Day))]),
            ("next song", vec![(0, Event::Moment(Moment::Song))]),
            ("device", vec![(0, Event::Moment(Moment::Device))]),
            ("back", vec![(0, Event::Moment(Moment::Back))]),
            ("one swell", vec![(0, Event::Music { on: true, flow: false }), (3000, music(false))]),
            ("music", vec![(0, music(true)), (100, Event::Tones([0.9, 0.6, 0.8])), (400, Event::Tones([0.1, 0.2, 0.0])), (600, Event::Tones([1.0, 0.5, 0.3])), (3000, music(false))]),
            ("all at once", vec![
                (0, music(true)), (50, Event::Tones([1.0, 1.0, 1.0])), (200, Event::Charger(false)), (250, Event::LowBattery(true)), (300, Event::Moment(Moment::Song)),
                (400, Event::Moment(Moment::Device)), (600, Event::Charger(true)), (700, Event::Time(Daytime::Night)), (900, Event::Moment(Moment::Back)),
                (2500, Event::LowBattery(false)), (2600, Event::Time(Daytime::Any)), (3000, music(false)),
            ]),
        ];
        for soft in [false, true].into_iter().skip(slow() as usize) {
            let size = if soft { (320, 180) } else { (640, 360) };
            let (g, b, p) = standing(soft, size);
            for (name, evs) in &all {
                let mut e = at_ease(Daytime::Any);
                assert!(!e.moving() && b.px == g.capture(size, &p, &e.view().desktop).unwrap(), "{name}: before");
                let (mut evs, mut top, mut last) = (evs.iter().peekable(), 0, b.px.clone());
                for t in (0..40_000).step_by(10) {
                    while let Some((_, ev)) = evs.next_if(|(at, _)| *at <= t) {
                        e.on(*ev, t as f64);
                    }
                    e.tick(t as f64);
                    if t % if t < 4000 && !soft { 40 } else { 400 } == 0 && e.moving() && t < 14_000 {
                        let now = g.capture(size, &p, &e.view().desktop).unwrap();
                        assert!(soft || difference(&now, &last) < 9.0, "{name}: no jump at {t} ms");
                        top = top.max(now.iter().zip(&b.px).map(|(a, b)| a.abs_diff(*b)).max().unwrap());
                        last = now;
                    }
                }
                assert!(top > 5, "{name} can be seen: {top}");
                assert!(!e.moving(), "{name} comes to rest, and then nothing is drawn");
                let end = e.view().desktop;
                assert!(!end.stirred() && end.tone == Look::lock(Daytime::Any).tone, "{name}");
                assert!(b.px == g.capture(size, &p, &end).unwrap(), "{name}: exactly the picture again, soft: {soft}");
            }
        }
    }

    /// Flashes as the accessibility guidelines count them: there and back by a tenth of full brightness or more, unless
    /// both are very bright. Above three a second over a quarter of the view can harm. We stay below that by far, at
    /// full intensity and with music faster than nearly all there is.
    #[test]
    fn nothing_ever_flashes() {
        let size = (256u32, 144u32);
        let (g, _, p) = standing(false, size);
        let day = two(size).0;
        let bright = Paint::pictures(Pics { b: crate::pair::Pic { id: 2, pos: 50 }, ..p.pics.unwrap() });
        g.enliven(&bright.pics.unwrap(), &day, &travel::scene(&day, &day, &[]).alive).unwrap();
        let linear = |v: u8| if v < 11 { v as f32 / 3294.6 } else { ((v as f32 / 255.0 + 0.055) / 1.055).powf(2.4) };
        let seen = |p: &Paint, l: &Look| -> Vec<f32> {
            let px = g.capture(size, p, l).unwrap();
            let mut v = vec![0.0; 16 * 9];
            for (i, c) in px.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (i as u32 % size.0, i as u32 / size.0);
                v[(y / 16 * 16 + x / 16) as usize] += (0.0722 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.2126 * linear(c[2])) / 256.0;
            }
            v
        };
        let mut worst = vec![];
        for (paint, name) in styles().map(|s| (own(s), s.name())).chain([(p, "pictures"), (bright, "light picture")]) {
            for every in [340u32, 500, 230].into_iter().take(if slow() { 1 } else { 3 }) {
                let mut e = if paint.pics.is_some() { at_ease(Daytime::Any) } else { settled(Daytime::Any) };
                e.on(Event::Motion(crate::engine::Motion { speed: 1.0, power: 2.0 }), 0.0);
                e.on(Event::Music { on: true, flow: true }, 0.0);
                // The last highest or lowest, and whether it was on its way up.
                let mut ends = [(0.0f32, false); 16 * 9];
                let mut turns = vec![vec![]; 16 * 9];
                for t in (0..5000u32).step_by(10) {
                    let hit = (-((t % every) as f64) / 60.0).exp();
                    e.on(Event::Tones([hit, hit, hit]), t as f64);
                    match t {
                        1500 => e.on(Event::Charger(true), t as f64),
                        2500 => e.on(Event::Moment(Moment::Device), t as f64),
                        3000 => e.on(Event::Charger(false), t as f64),
                        _ => {}
                    }
                    if t % 30 != 0 {
                        continue;
                    }
                    for (k, v) in seen(&paint, &e.view().desktop).into_iter().enumerate() {
                        let (end, up) = &mut ends[k];
                        if t == 0 {
                            *end = v;
                        }
                        let back = if *up { *end - v } else { v - *end };
                        if back >= 0.1 && v.min(*end) < 0.8 {
                            (*end, *up) = (v, !*up);
                            turns[k].push(t);
                        } else {
                            *end = if *up { end.max(v) } else { end.min(v) };
                        }
                    }
                }
                // There and back is two turns. More than two flashes a second is already too much for us.
                let bad = turns.iter().filter(|v| v.iter().enumerate().any(|(i, t)| v.get(i + 5).is_some_and(|u| u - t <= 1000))).count();
                println!("{name:<9} every {every} ms: {bad} of 144 places, at most {} turns", turns.iter().map(Vec::len).max().unwrap());
                if bad >= 15 {
                    worst.push(format!("{name}, a beat every {every} ms: {bad} of 144 places"));
                }
            }
        }
        assert!(worst.is_empty(), "flashes: {worst:#?}");
    }

    /// Every reaction next to the picture at rest, one row per style: `cargo test --profile quick reaction_sheet -- --ignored`.
    #[test]
    #[ignore = "writes a picture"]
    fn reaction_sheet() {
        let g = gfx();
        let size = (288u32, 162u32);
        let mut rows = vec![];
        for s in styles() {
            let mut row = vec![settled(Daytime::Day).view().desktop];
            let mut shots = |evs: &[Event], at: &[u32]| {
                let mut e = settled(Daytime::Day);
                evs.iter().for_each(|ev| e.on(*ev, 0.0));
                let mut t = 0;
                for ms in at {
                    run(&mut e, t, *ms);
                    t = *ms;
                    row.push(e.view().desktop);
                }
            };
            let mut e = settled(Daytime::Day);
            e.on(Event::Music { on: true, flow: true }, 0.0);
            dance(&mut e, 0, 2050);
            let up = e.view().desktop;
            shots(&[Event::Charger(true)], &[450, 800, 1300]);
            shots(&[Event::Charger(false)], &[450, 800, 1300]);
            shots(&[Event::LowBattery(true)], &[9000]);
            shots(&[Event::Time(Daytime::Night)], &[9000]);
            shots(&[Event::Moment(Moment::Song)], &[700]);
            shots(&[Event::Moment(Moment::Device)], &[800]);
            shots(&[Event::Moment(Moment::Back)], &[500]);
            row.insert(1, up);
            rows.push(row.iter().map(|l| g.capture(size, &own(s), l).unwrap()).collect::<Vec<_>>());
        }
        save_grid(&std::env::var("SHEET").unwrap_or("out/react/styles.png".into()), size, &rows);
    }

    /// The desktop with two beats a second going on, up to `ms`.
    fn dance(e: &mut Engine, from: u32, to: u32) {
        for t in (from..=to).step_by(10) {
            let hit = |every: u32, tau: f64| (-((t % every) as f64) / tau).exp();
            e.on(Event::Tones([hit(500, 110.0), 0.3 + 0.5 * hit(1000, 400.0), 0.9 * hit(250, 50.0)]), t as f64);
        }
    }

    fn at_ease(time: Daytime) -> Engine {
        let mut e = settled(time);
        e.on(Event::Pictures(true), 0.0);
        e
    }

    /// The user's pictures with every reaction, one sheet per pair: `PAIRS=name|a|b;..`, `SHEETS=dir`, `SIZE=w`.
    #[test]
    #[ignore = "writes pictures"]
    fn alive_sheets() {
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
        let g = gfx();
        let w: u32 = env("SIZE", "480").parse().unwrap();
        let size = (w, w * 9 / 16);
        for pair in env("PAIRS", "moon|design/moon-earth/lock.jpg|design/moon-earth/desktop.jpg").split(';') {
            let v: Vec<&str> = pair.split('|').collect();
            let big = (1920, 1080);
            let b = crate::pair::load(std::path::Path::new(v[2]), big, (0.5, 0.5)).unwrap();
            let a = *travel::scene(&b, &b, &[]).alive;
            println!("{}: light {:.2?}, mean {:.3}, things {:.2?}", v[0], a.light, a.mean, a.things);
            g.keep(&[]);
            let paint = pictures(Turn::Melt);
            g.enliven(&paint.pics.unwrap(), &b, &a).unwrap();
            let shot = |e: &Engine| g.capture(size, &paint, &e.view().desktop).unwrap();
            let mut e = at_ease(Daytime::Any);
            let rest = shot(&e);
            e.on(Event::Music { on: true, flow: true }, 0.0);
            dance(&mut e, 0, 8050);
            let up = shot(&e);
            dance(&mut e, 8060, 8460);
            let down = shot(&e);
            let diff = up.iter().zip(&rest).map(|(a, b)| (128 + (*a as i32 - *b as i32) * 4).clamp(0, 255) as u8).collect();
            let mut rows = vec![vec![rest, up, down, diff]];
            let shots = |ev: Event, at: [u32; 4]| {
                let (mut e, mut t) = (at_ease(Daytime::Any), 0);
                e.on(ev, 0.0);
                at.map(|ms| {
                    run(&mut e, t, ms);
                    t = ms;
                    shot(&e)
                }).to_vec()
            };
            rows.push(shots(Event::Charger(true), [450, 750, 1100, 1700]));
            rows.push(shots(Event::Charger(false), [450, 750, 1100, 1700]));
            rows.push(vec![shots(Event::LowBattery(true), [9000; 4]).remove(0), shots(Event::Time(Daytime::Dusk), [9000; 4]).remove(0), shots(Event::Time(Daytime::Night), [9000; 4]).remove(0), shots(Event::Moment(Moment::Back), [520; 4]).remove(0)]);
            rows.push(shots(Event::Moment(Moment::Device), [350, 650, 950, 1250]));
            rows.push(shots(Event::Moment(Moment::Song), [300, 750, 1300, 1900]));
            save_grid(&format!("{}/{}.png", env("SHEETS", "out/react"), v[0]), size, &rows);
        }
    }

    /// The user's picture seen from all sides, one sheet each: `PICS=a;b;..`, `SHEETS=dir`. First the picture, how near
    /// everything is and what lies behind, then from the left, from the right and from above. Full size in `SHEETS/big`.
    #[test]
    #[ignore = "writes pictures"]
    fn lean_sheets() {
        let dir = std::env::var("SHEETS").unwrap_or("out/depth".into());
        let g = gfx();
        for f in std::env::var("PICS").unwrap().split(';') {
            let path = std::path::Path::new(f);
            let name = path.file_stem().unwrap().to_str().unwrap().to_string();
            let b = crate::pair::load(path, (1920, 1080), (0.5, 0.5)).unwrap();
            let t = std::time::Instant::now();
            let side = travel::side_of(&b);
            let (near, by_model) = depth::of([(&b, &side), (&b, &side)]);
            let t1 = t.elapsed().as_millis();
            let d = depth::Deep::new(&b, &near[1], by_model);
            println!("{name}: model {by_model}, {t1} ms and {} ms, room {:.2}", t.elapsed().as_millis() - t1, d.room);
            let (w, h) = (d.w, d.h);
            let grey: Vec<u8> = d.near.iter().flat_map(|v| [*v, *v, *v, 255]).collect();
            let fill: Vec<u8> = d.fill.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect();
            let a = Alive { deep: Some(d), ..Default::default() };
            g.keep(&[]);
            let paint = pictures(Turn::Melt);
            g.enliven(&paint.pics.unwrap(), &b, &a).unwrap();
            let full = std::env::var_os("FULL").is_some();
            let big = (1920, 1080);
            let shot = |x: f32, y: f32| g.capture(big, &paint, &Look { lean: [x, y], ..Look::still(0.0, 1.0, Daytime::Any) }).unwrap();
            let small = |v: Vec<u8>| -> Vec<u8> {
                (0..w * h).flat_map(|n| (0..4).map(|c| { let (x, y) = (n % w * 2, n / w * 2); ([(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|(i, j)| v[(((y + j) * 1920 + x + i) * 4 + c) as usize] as u32).sum::<u32>() / 4) as u8 }).collect::<Vec<_>>()).collect()
            };
            let (l, r, u) = (shot(-1.0, 0.0), shot(1.0, 0.0), shot(0.0, 1.0));
            if full {
                for (n, v) in [("l", &l), ("r", &r), ("u", &u)] {
                    save_png(std::path::Path::new(&format!("{dir}/{name}-{n}.png")), 1920, 1080, v).unwrap();
                }
            }
            save_grid(&format!("{dir}/{name}.png"), (w, h), &[vec![small(b.px.clone()), grey, fill], vec![small(l), small(r), small(u)]]);
        }
    }

    /// A red post in front of a light sky, and where it is.
    fn deep_post(size: (u32, u32)) -> (Img, Alive) {
        let b = post(size, [0.9, 0.25, 0.3], 0.5, 1.0);
        let (w, h) = ((size.0 / 2) as usize, (size.1 / 2) as usize);
        let near = crate::pair::Map::new(w, h, |x, y| {
            let c = &b.px[(y * 2 * size.0 as usize + x * 2) * 4..];
            (c[2] > c[0]) as i32 as f32
        });
        let deep = depth::Deep::new(&b, &near, true);
        (b, Alive { deep: Some(deep), ..Default::default() })
    }

    #[test]
    fn leaning_rests_on_the_picture_itself_and_never_leaves_a_gap() {
        let g = gfx();
        let size = (960, 540);
        let (b, a) = deep_post(size);
        let p = pictures(Turn::Melt);
        g.enliven(&p.pics.unwrap(), &b, &a).unwrap();
        let shot = |x: f32, y: f32| g.capture(size, &p, &Look { lean: [x, y], ..Look::still(0.0, 1.0, Daytime::Any) }).unwrap();
        assert!(shot(0.0, 0.0) == b.px, "at rest it is the picture, bit for bit");
        // The smallest step the engine ends with.
        let tiny = shot(0.004, 0.0);
        let worst = tiny.iter().zip(&b.px).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(difference(&tiny, &b.px) < 0.25 && worst < 24, "{} {worst}", difference(&tiny, &b.px));
        // When frames cost too much it is drawn smaller, by itself and with music: softer, but the same.
        let l = Look { lean: [0.8, -0.5], ..Look::still(0.0, 1.0, Daytime::Any) };
        for l in [l, Look { stir: 1.0, glow: 0.6, mid: 0.4, ..l }] {
            let full = g.capture(size, &p, &l).unwrap();
            let half = through(&g, size, &p, &l, Quality { scale: 0.5, light: false, exact: false });
            assert!(half.as_chunks::<4>().0.iter().all(|c| c[3] == 255) && difference(&full, &half) < 1.5, "{}", difference(&full, &half));
        }
        let line = size.0 as usize * 4;
        let blue = b.px.as_chunks::<4>().0.iter().map(|c| c[0]).min().unwrap();
        for (x, y) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0), (0.7, 0.7), (-0.7, 0.7)] {
            let v = shot(x, y);
            assert!(difference(&v, &b.px) > 0.3, "{x} {y}: it does move");
            for (n, (c, was)) in v.as_chunks::<4>().0.iter().zip(b.px.as_chunks::<4>().0).enumerate() {
                let (i, j) = (n % size.0 as usize, n / size.0 as usize);
                assert!(c[3] == 255 && c[0] as i32 > blue as i32 - 8, "{x} {y}: nothing at {i} {j}: {c:?}");
                // Nothing comes in from outside: at the frame it may only slide along it.
                if (y == 0.0 && (i == 0 || i + 1 == size.0 as usize)) || (x == 0.0 && (j == 0 || j + 1 == size.1 as usize)) {
                    let (l, r, u, d) = (i.max(1) - 1, (i + 1).min(size.0 as usize - 1), j.max(1) - 1, (j + 1).min(size.1 as usize - 1));
                    let beside = [(i, j), (l, j), (r, j), (i, u), (i, d)].map(|(x, y)| &b.px[y * line + x * 4..][..4]);
                    let (lo, hi) = ([0, 1, 2].map(|k| beside.iter().map(|c| c[k]).min().unwrap() as i32), [0, 1, 2].map(|k| beside.iter().map(|c| c[k]).max().unwrap() as i32));
                    assert!((0..3).all(|k| (lo[k] - 12..=hi[k] + 12).contains(&(c[k] as i32))), "{x} {y}: {i} {j}: {c:?} {was:?}");
                }
            }
            // The post stays as wide as it is: nothing of it is stretched or torn.
            let red = |px: &[u8], j: usize| px[j * line..][..line].as_chunks::<4>().0.iter().filter(|c| c[2] as i32 > c[0] as i32).count() as i32;
            for j in [280, 340, 400] {
                assert!((red(&v, j) - red(&b.px, j)).abs() <= 6, "{x} {y}: {} instead of {} wide at {j}", red(&v, j), red(&b.px, j));
            }
        }
    }

    /// What the desktop costs while the mouse moves near and far, by itself and with music.
    #[test]
    #[ignore = "measures, about 3 s"]
    fn cost_of_lean() {
        let g = gfx();
        for size in [(1920, 1080), (3840, 2160)] {
            let (b, a) = deep_post(size);
            let p = pictures(Turn::Melt);
            g.keep(&[]);
            g.enliven(&p.pics.unwrap(), &b, &a).unwrap();
            let (_t, desk) = g.texture(size.0, size.1, 1).unwrap();
            let rest = Look::still(0.0, 1.0, Daytime::Any);
            let sound = Look { stir: 1.0, glow: 0.8, mid: 0.5, high: 0.5, ..rest };
            timed(&g, 15, || g.scene(&desk, size, &own(Style::Ink), None, &Look::lock(Daytime::Day)));
            for (what, l) in [("at rest", rest), ("mouse", Look { lean: [0.7, 0.7], ..rest }), ("music", sound), ("both", Look { lean: [0.7, 0.7], ..sound })] {
                let (mid, top) = timed(&g, 15, || g.scene(&desk, size, &p, None, &l));
                println!("{}x{} {what:<8}{mid:5.2} ms, worst {top:5.2}", size.0, size.1);
            }
        }
    }

    /// A picture made of layers, seen from four sides, in `out/depth/layers.png`.
    #[test]
    #[ignore = "writes pictures"]
    fn lean_layers() {
        let _one = crate::log::ONE.lock().unwrap_or_else(|e| e.into_inner());
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let files = ["layer 1.png", "layer 2.png", "layer 10.png"].map(|n| std::path::PathBuf::from("tests/pictures").join(n));
        let size = (960, 540);
        let id = crate::album::import_layers(&files, &[size]).unwrap().id;
        let pic = crate::pair::Pic { id, pos: 50 };
        let pics = Pics { a: pic, b: pic, turn: None, marks: Default::default() };
        let r = crate::album::prepare(&pics, size).unwrap();
        let g = gfx();
        g.enliven(&pics, &r.b, &r.maps.alive).unwrap();
        let shot = |x: f32, y: f32| g.capture(size, &Paint::pictures(pics), &Look { lean: [x, y], ..Look::still(0.0, 1.0, Daytime::Any) }).unwrap();
        assert!(shot(0.0, 0.0) == r.b.px);
        save_grid("out/depth/layers.png", size, &[vec![shot(-1.0, 0.0), shot(1.0, 0.0)], vec![shot(0.0, -1.0), shot(0.0, 1.0)]]);
    }

    /// Every style from the left, at rest and from the right, in `out/depth/styles`.
    #[test]
    #[ignore = "writes pictures"]
    fn lean_styles() {
        let g = gfx();
        for s in styles() {
            let shot = |x: f32| g.capture((960, 540), &Paint::style(s, None), &Look { lean: [x, 0.4 * x], ..Look::still(0.0, 1.0, Daytime::Any) }).unwrap();
            save_grid(&format!("out/depth/styles/{}.png", s.name()), (960, 540), &[vec![shot(-1.0), shot(1.0)]]);
        }
    }

    /// From the side every style looks different, all over and not by more than it should, and without a side it is what it was.
    #[test]
    fn styles_have_near_and_far() {
        let g = gfx();
        for s in styles() {
            let p = Paint::style(s, None);
            for pose in [0.0, 1.0] {
                let still = Look::still(3.0, pose, Daytime::Any);
                let shot = |x: f32, y: f32| g.capture((480, 270), &p, &Look { lean: [x, y], ..still }).unwrap();
                let rest = shot(0.0, 0.0);
                let far = |v: &[u8]| v.iter().zip(&rest).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / v.len() as f64;
                let (little, l, r, u) = (far(&shot(0.02, 0.0)), far(&shot(-1.0, 0.0)), far(&shot(1.0, 0.0)), far(&shot(0.0, 1.0)));
                println!("{} {pose}: differ by {little:.2} {l:.2} {r:.2} {u:.2}", s.name());
                assert!(little < 0.6 && [l, r, u].iter().all(|v| (0.15..14.0).contains(v)), "{} {pose}: {little:.2} {l:.2} {r:.2} {u:.2}", s.name());
            }
        }
    }

    /// Pictures of one size in rows, as one file.
    fn save_grid(to: &str, size: (u32, u32), rows: &[Vec<Vec<u8>>]) {
        let n = rows.iter().map(Vec::len).max().unwrap();
        let line = size.0 as usize * 4;
        let mut px = vec![];
        for row in rows {
            for y in 0..size.1 as usize {
                for i in 0..n {
                    match row.get(i) {
                        Some(v) => px.extend_from_slice(&v[y * line..(y + 1) * line]),
                        None => px.extend(std::iter::repeat_n(0, line)),
                    }
                }
            }
        }
        std::fs::create_dir_all(std::path::Path::new(to).parent().unwrap()).unwrap();
        save_png(std::path::Path::new(to), size.0 * n as u32, size.1 * rows.len() as u32, &px).unwrap();
    }

    #[test]
    #[ignore = "writes pictures"]
    fn samples() {
        let g = gfx();
        let dir = std::path::Path::new("out/samples");
        std::fs::create_dir_all(dir).unwrap();
        let save = |name: String, p: &Paint, l: &Look| save_png(&dir.join(name + ".png"), 1920, 1080, &g.capture((1920, 1080), p, l).unwrap()).unwrap();
        for s in styles() {
            let n = s.name();
            let mut e = unlocked(Daytime::Day, Daytime::Day);
            let mut at = 0;
            for (i, ms) in [0, 600, 850, 1200, 1700, 8000].into_iter().enumerate() {
                run(&mut e, at, ms);
                at = ms;
                save(format!("{n}-{i}"), &own(s), &e.view().desktop);
            }
            for (i, d) in [Daytime::Dawn, Daytime::Day, Daytime::Dusk, Daytime::Night].into_iter().enumerate() {
                save(format!("{n}-time-{i}"), &own(s), &settled(d).view().desktop);
            }
            for (i, ev) in [Event::Charger(true), Event::Charger(false), Event::LowBattery(true), Event::Music { on: true, flow: true }].into_iter().enumerate() {
                let mut e = settled(Daytime::Day);
                e.on(ev, 0.0);
                e.on(Event::Loudness(0.9), 0.0);
                run(&mut e, 0, [700, 900, 9000, 3000][i]);
                save(format!("{n}-event-{i}"), &own(s), &e.view().desktop);
            }
        }
        if let Ok(photo) = std::env::var("PHOTO") {
            let c = crate::palette::from_photo(std::path::Path::new(&photo)).unwrap();
            println!("{c:?}");
            Style::ALL.iter().enumerate().for_each(|(i, s)| save(format!("photo-{i}"), &Paint::style(*s, Some(c)), &settled(Daytime::Day).view().desktop));
        }
    }
}
