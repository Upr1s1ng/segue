//! What screen readers see of the settings window. Windows calls in from threads of its own, so this works on
//! a copy of the item list, and everything asked for goes back through the window's queue.
#![allow(non_upper_case_globals)] // Windows' own names
use crate::controls::{Id, Item, Kind, R};
use crate::panel::{push, In};
use crate::win;
use std::mem::ManuallyDrop;
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct Snap {
    hwnd: isize,
    items: Vec<Item>,
    focus: Option<Id>,
    scale: f32,
    typed: Option<String>,
    hex: String,
    find: String,
    /// What Gentle does right now.
    gentle: &'static str,
}

static SNAP: Mutex<Snap> = Mutex::new(Snap { hwnd: 0, items: Vec::new(), focus: None, scale: 1.0, typed: None, hex: String::new(), find: String::new(), gentle: "" });

fn snap<T>(f: impl FnOnce(&mut Snap) -> T) -> T {
    f(&mut SNAP.lock().unwrap_or_else(|e| e.into_inner()))
}

fn hwnd() -> HWND {
    HWND(snap(|s| s.hwnd) as _)
}

fn send(i: In) -> Result<()> {
    push(i);
    unsafe { PostMessageW(Some(hwnd()), WM_NULL, WPARAM(0), LPARAM(0)) }
}

pub fn start(h: HWND) {
    snap(|s| s.hwnd = h.0 as isize);
}

pub fn stop(h: HWND) {
    // Tells Windows to forget our providers.
    if let Ok(f) = ReturnProvider::get() {
        unsafe { (f.0)(h, WPARAM(0), LPARAM(0), None) };
    }
}

pub fn update(items: &[Item], focus: Option<Id>, scale: f32, typed: Option<String>, hex: &str, find: &str, gentle: &'static str) {
    snap(|s| {
        s.items = items.to_vec();
        s.focus = focus;
        s.scale = scale;
        s.typed = typed;
        s.hex = hex.into();
        s.find = find.into();
        s.gentle = gentle;
    });
}

// UIAutomationCore.dll only loads once a screen reader asks for us.
#[derive(Clone, Copy)]
struct ReturnProvider(unsafe extern "system" fn(HWND, WPARAM, LPARAM, Option<InterfaceRef<IRawElementProviderSimple>>) -> LRESULT);

impl ReturnProvider {
    fn get() -> Result<Self> {
        core(s!("UiaReturnRawElementProvider")).map(Self)
    }
}

fn core<F: Copy>(name: PCSTR) -> Result<F> {
    win::system_fn(w!("UIAutomationCore.dll"), name)
}

/// Reply to WM_GETOBJECT. None = not a question for us.
pub fn answer(h: HWND, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if l.0 as i32 != UiaRootObjectId {
        return None;
    }
    let p: IRawElementProviderSimple = Root.into();
    ASKED.store(true, std::sync::atomic::Ordering::Relaxed);
    ReturnProvider::get().ok().map(|f| unsafe { (f.0)(h, w, l, Some((&p).into())) })
}

/// Nobody has asked, so nobody needs telling.
static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn asked() -> bool {
    ASKED.load(std::sync::atomic::Ordering::Relaxed)
}

type Raise = unsafe extern "system" fn(InterfaceRef<IRawElementProviderSimple>, UIA_EVENT_ID) -> HRESULT;
type RaiseChange = unsafe extern "system" fn(InterfaceRef<IRawElementProviderSimple>, UIA_PROPERTY_ID, ManuallyDrop<VARIANT>, ManuallyDrop<VARIANT>) -> HRESULT;
type RaiseNote = unsafe extern "system" fn(InterfaceRef<IRawElementProviderSimple>, NotificationKind, NotificationProcessing, ManuallyDrop<BSTR>, ManuallyDrop<BSTR>) -> HRESULT;

pub fn focused(id: Id) {
    if asked() {
        // The list must already know, because the reader asks straight away.
        snap(|s| s.focus = Some(id));
        if let Ok(f) = core::<Raise>(s!("UiaRaiseAutomationEvent")) {
            let p: IRawElementProviderSimple = Node(id).into();
            let _ = unsafe { f((&p).into(), UIA_AutomationFocusChangedEventId) };
        }
    }
}

pub fn toggled(id: Id, on: bool) {
    if asked() {
        if let Ok(f) = core::<RaiseChange>(s!("UiaRaiseAutomationPropertyChangedEvent")) {
            let p: IRawElementProviderSimple = Node(id).into();
            let v = |on: bool| ManuallyDrop::new(VARIANT::from(on as i32));
            let _ = unsafe { f((&p).into(), UIA_ToggleToggleStatePropertyId, v(!on), v(on)) };
        }
    }
}

/// Read this out, wherever the focus is.
pub fn announce(text: &str) {
    if asked() {
        if let Ok(f) = core::<RaiseNote>(s!("UiaRaiseNotificationEvent")) {
            let p: IRawElementProviderSimple = Root.into();
            let (t, a) = (BSTR::from(text), BSTR::from("info"));
            let _ = unsafe { f((&p).into(), NotificationKind_Other, NotificationProcessing_ImportantMostRecent, ManuallyDrop::new(t.clone()), ManuallyDrop::new(a.clone())) };
        }
    }
}

fn none<T>() -> Result<T> {
    Err(Error::empty()) // S_OK with nothing in it
}

fn on_screen(r: R) -> UiaRect {
    let s = snap(|s| s.scale);
    let mut p = POINT { x: (r.x * s) as i32, y: (r.y * s) as i32 };
    let _ = unsafe { ClientToScreen(hwnd(), &mut p) };
    UiaRect { left: p.x as f64, top: p.y as f64, width: (r.w * s) as f64, height: (r.h * s) as f64 }
}

/// The window itself.
#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot)]
struct Root;

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }
    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        none()
    }
    fn GetPropertyValue(&self, _: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(VARIANT::default()) // the window's own answers are fine
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        type Host = unsafe extern "system" fn(HWND, *mut *mut std::ffi::c_void) -> HRESULT;
        let mut p = std::ptr::null_mut();
        unsafe {
            core::<Host>(s!("UiaHostProviderFromHwnd"))?(hwnd(), &mut p).ok()?;
            Ok(IRawElementProviderSimple::from_raw(p))
        }
    }
}

impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, d: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let id = snap(|s| match d {
            NavigateDirection_FirstChild => s.items.first().map(|i| i.id),
            NavigateDirection_LastChild => s.items.last().map(|i| i.id),
            _ => None,
        });
        id.map_or_else(none, |id| Ok(Node(id).into()))
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut()) // the window has one already
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(on_screen(R::new(0.0, 0.0, crate::controls::W, crate::controls::H)))
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Root.into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let mut p = POINT { x: x as i32, y: y as i32 };
        let _ = unsafe { ScreenToClient(hwnd(), &mut p) };
        let id = snap(|s| s.items.iter().rev().find(|i| crate::controls::seen(i).has(p.x as f32 / s.scale, p.y as f32 / s.scale)).map(|i| i.id));
        id.map_or_else(none, |id| Ok(Node(id).into()))
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        snap(|s| s.focus).map_or_else(none, |id| Ok(Node(id).into()))
    }
}

/// One item in the window.
#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IInvokeProvider, IToggleProvider, IRangeValueProvider, IValueProvider, ISelectionItemProvider)]
struct Node(Id);

impl Node {
    fn item(&self) -> Result<Item> {
        snap(|s| s.items.iter().find(|i| i.id == self.0).cloned()).ok_or_else(|| HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into())
    }
    fn beside(&self, step: isize) -> Option<Id> {
        snap(|s| {
            let at = s.items.iter().position(|i| i.id == self.0)?;
            s.items.get(at.checked_add_signed(step)?).map(|i| i.id)
        })
    }
}

impl IRawElementProviderSimple_Impl for Node_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }
    fn GetPatternProvider(&self, p: UIA_PATTERN_ID) -> Result<IUnknown> {
        let fits = match self.item()?.kind {
            Kind::Button { .. } | Kind::Icon(_) | Kind::Swatch(_) | Kind::Slot | Kind::Ground | Kind::Spot(_) => p == UIA_InvokePatternId,
            Kind::Tile { .. } if matches!(self.0, Id::Save | Id::Library) => p == UIA_InvokePatternId,
            Kind::Tile { .. } => p == UIA_SelectionItemPatternId || p == UIA_InvokePatternId,
            Kind::Choice(_) => p == UIA_SelectionItemPatternId || p == UIA_InvokePatternId,
            Kind::Toggle(_) | Kind::Tint(..) | Kind::Heart(_) => p == UIA_TogglePatternId,
            Kind::Slider(..) | Kind::Hue(_) | Kind::Scroll(_) => p == UIA_RangeValuePatternId,
            Kind::Edit | Kind::Shade(..) => p == UIA_ValuePatternId,
        };
        if fits { Ok(self.to_interface()) } else { none() }
    }
    fn GetPropertyValue(&self, p: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let i = self.item()?;
        Ok(match p {
            // On its own "Auto" says nothing.
            UIA_NamePropertyId if matches!(i.id, Id::Gentle(_)) => VARIANT::from(BSTR::from(format!("Gentle on the graphics chip: {}", i.name))),
            UIA_NamePropertyId if matches!(i.id, Id::Turn(_)) => VARIANT::from(BSTR::from(format!("Transition: {}", i.name))),
            UIA_NamePropertyId if matches!(i.id, Id::Look) => VARIANT::from(BSTR::from(format!("Built-in look: {}", i.name))),
            UIA_NamePropertyId if matches!(i.id, Id::Only(_)) => VARIANT::from(BSTR::from(format!("Style: {}", i.name))),
            UIA_NamePropertyId if matches!(i.id, Id::Tone(_)) => VARIANT::from(BSTR::from(format!("Light or dark: {}", i.name))),
            UIA_NamePropertyId if matches!(i.id, Id::Tint(_)) => VARIANT::from(BSTR::from(format!("Colour: {}", i.name))),
            UIA_NamePropertyId if matches!(i.id, Id::Loved) => VARIANT::from(BSTR::from("Only favourites")),
            UIA_NamePropertyId => VARIANT::from(BSTR::from(i.name)),
            UIA_HelpTextPropertyId if matches!(i.id, Id::Gentle(_)) => VARIANT::from(BSTR::from(snap(|s| s.gentle))),
            UIA_HelpTextPropertyId if matches!(i.id, Id::Shelf(_)) => {
                let Id::Shelf(n) = i.id else { return none() };
                crate::library::looks().nth(n).map_or_else(VARIANT::default, |l| VARIANT::from(BSTR::from(l.words())))
            }
            UIA_IsOffscreenPropertyId => {
                let r = crate::controls::seen(&i);
                VARIANT::from(r.w <= 0.0 || r.h <= 0.0)
            }
            UIA_HelpTextPropertyId => crate::controls::note(i.id).map_or_else(VARIANT::default, |n| VARIANT::from(BSTR::from(n))),
            UIA_AutomationIdPropertyId => VARIANT::from(BSTR::from(format!("{:?}", self.0))),
            UIA_IsEnabledPropertyId => VARIANT::from(i.enabled),
            UIA_IsKeyboardFocusablePropertyId => VARIANT::from(i.enabled),
            UIA_HasKeyboardFocusPropertyId => VARIANT::from(snap(|s| s.focus) == Some(self.0)),
            UIA_ControlTypePropertyId => VARIANT::from(
                match (i.kind, self.0) {
                    (_, Id::Look | Id::Mine | Id::Gentle(_) | Id::Turn(_) | Id::Only(_) | Id::Tone(_)) => UIA_RadioButtonControlTypeId,
                    (_, Id::Preset(_) | Id::Shelf(_)) => UIA_ListItemControlTypeId,
                    (Kind::Slider(..) | Kind::Hue(_), _) => UIA_SliderControlTypeId,
                    (Kind::Scroll(_), _) => UIA_ScrollBarControlTypeId,
                    (Kind::Edit, _) => UIA_EditControlTypeId,
                    (Kind::Shade(..), _) => UIA_CustomControlTypeId,
                    _ => UIA_ButtonControlTypeId,
                }
                .0,
            ),
            UIA_LocalizedControlTypePropertyId if matches!(i.kind, Kind::Shade(..)) => VARIANT::from(BSTR::from("colour area")),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        none()
    }
}

impl IRawElementProviderFragment_Impl for Node_Impl {
    fn Navigate(&self, d: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let id = match d {
            NavigateDirection_Parent => return Ok(Root.into()),
            NavigateDirection_NextSibling => self.beside(1),
            NavigateDirection_PreviousSibling => self.beside(-1),
            _ => None,
        };
        id.map_or_else(none, |id| Ok(Node(id).into()))
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        // The kind of item and, for those that come in rows, which one.
        let n = match self.0 {
            Id::Preset(i) => 1000 + i as i32,
            Id::Delete(i) => 2000 + i as i32,
            Id::Only(i) => 3000 + i as i32,
            Id::Tone(i) => 3100 + i as i32,
            Id::Tint(i) => 3200 + i as i32,
            Id::Shelf(i) => 6000 + i as i32,
            Id::Heart(i) => 7000 + i as i32,
            Id::Color(i) => 4000 + i as i32,
            Id::Gentle(i) => 4500 + i as i32,
            Id::Page(i) => 4600 + i as i32,
            other => format!("{other:?}").bytes().fold(5000, |h: i32, b| h.wrapping_mul(31).wrapping_add(b as i32) & 0xFF_FFFF | 0x100_0000),
        };
        unsafe {
            let a = SafeArrayCreateVector(VT_I4, 0, 2);
            for (i, v) in [UiaAppendRuntimeId as i32, n].iter().enumerate() {
                SafeArrayPutElement(a, &(i as i32), v as *const i32 as _)?;
            }
            Ok(a)
        }
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(on_screen(crate::controls::seen(&self.item()?)))
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        send(In::Focus(self.0))
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Root.into())
    }
}

impl IInvokeProvider_Impl for Node_Impl {
    fn Invoke(&self) -> Result<()> {
        send(In::Press(self.0))
    }
}

impl IToggleProvider_Impl for Node_Impl {
    fn Toggle(&self) -> Result<()> {
        send(In::Press(self.0))
    }
    fn ToggleState(&self) -> Result<ToggleState> {
        Ok(if matches!(self.item()?.kind, Kind::Toggle(true) | Kind::Tint(_, true) | Kind::Heart(true)) { ToggleState_On } else { ToggleState_Off })
    }
}

impl ISelectionItemProvider_Impl for Node_Impl {
    fn Select(&self) -> Result<()> {
        send(In::Press(self.0))
    }
    fn AddToSelection(&self) -> Result<()> {
        self.Select()
    }
    fn RemoveFromSelection(&self) -> Result<()> {
        Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into())
    }
    fn IsSelected(&self) -> Result<BOOL> {
        Ok(matches!(self.item()?.kind, Kind::Tile { on: true } | Kind::Choice(true)).into())
    }
    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        none()
    }
}

impl Node {
    fn range(&self) -> Result<[f64; 3]> {
        Ok(match self.item()?.kind {
            Kind::Slider(v, lo, hi) => [v as f64, lo as f64, hi as f64],
            Kind::Hue(h) => [h.round() as f64, 0.0, 360.0],
            Kind::Scroll(v) => [v as f64, 0.0, 100.0],
            _ => [0.0; 3],
        })
    }
}

impl IRangeValueProvider_Impl for Node_Impl {
    fn SetValue(&self, v: f64) -> Result<()> {
        send(In::Value(self.0, v))
    }
    fn Value(&self) -> Result<f64> {
        Ok(self.range()?[0])
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(false.into())
    }
    fn Maximum(&self) -> Result<f64> {
        Ok(self.range()?[2])
    }
    fn Minimum(&self) -> Result<f64> {
        Ok(self.range()?[1])
    }
    fn LargeChange(&self) -> Result<f64> {
        Ok(10.0)
    }
    fn SmallChange(&self) -> Result<f64> {
        Ok(10.0)
    }
}

impl IValueProvider_Impl for Node_Impl {
    fn SetValue(&self, v: &PCWSTR) -> Result<()> {
        let s = unsafe { v.to_string() }.unwrap_or_default();
        send(In::Text(self.0, s))
    }
    fn Value(&self) -> Result<BSTR> {
        let i = self.item()?;
        Ok(match i.kind {
            Kind::Shade(s, v) => format!("Saturation {:.0}%, brightness {:.0}%", s * 100.0, v * 100.0).into(),
            _ => snap(|s| s.typed.clone().filter(|_| s.focus == Some(self.0)).unwrap_or_else(|| if self.0 == Id::Find { s.find.clone() } else { s.hex.clone() })).into(),
        })
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok((!matches!(self.item()?.kind, Kind::Edit)).into())
    }
}
