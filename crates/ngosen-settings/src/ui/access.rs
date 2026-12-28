#![allow(non_upper_case_globals)]
//! What screen readers and the test scripts see: UI Automation over the drawn controls.
//! The text fields are real Windows fields and answer for themselves.
use super::*;
use crate::words::{TITLE, button_name, list_name, list_of, question, row_buttons, sub_title};
use windows::Win32::Foundation::{HWND as Wnd, LPARAM as L, WPARAM as W};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, SAFEARRAY,
};
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows_core::{BOOL, BSTR, Error, GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, Result, implement};

const NAME: GUID = GUID::from_u128(0x608d3df8_8128_4aa7_a428_f55e49267291);

fn wnd(h: HWND) -> Wnd {
    Wnd(h as _)
}

pub fn start() {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

/// Gives a Windows text field the name its label shows.
pub fn name_field(h: HWND, name: &str) {
    unsafe {
        let Ok(s) = CoCreateInstance::<_, IAccPropServices>(&CAccPropServices, None, CLSCTX_INPROC_SERVER) else {
            return;
        };
        let name = HSTRING::from(name);
        let _ = s.SetHwndPropStr(wnd(h), 0xffff_fffc, 0, NAME, &name);
    }
}

/// A number that stays with a node for as long as it means the same thing.
pub fn number(n: Node) -> i32 {
    let mix = |h: u32, s: &str| s.bytes().fold(h, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    let end = |h: u32, r: u32| ((h ^ r.wrapping_mul(2654435761)) & 0x7fff_ffff) as i32;
    match n {
        Node::Root => 0,
        Node::Nav => 1,
        Node::Body => 2,
        Node::Dialog => 3,
        Node::Text(i) => 100 + i as i32,
        Node::Item(a) => end(mix(7 + a.kind as u32 * 31, a.id), a.row),
        Node::List(id) => end(mix(5, id), 0),
        Node::Row(id, r) => end(mix(6, id), r + 1),
    }
}

fn parent(a: &App, n: Node) -> Node {
    match n {
        Node::Item(Act { kind: Kind::Page, .. }) => Node::Nav,
        Node::Item(Act { kind: Kind::Option, id, .. }) => Node::Item(Act { kind: Kind::Choice, id, row: 0 }),
        Node::Item(x) if list_of(x.id).is_some() => Node::Row(list_of(x.id).unwrap(), x.row),
        Node::Row(id, _) => Node::List(id),
        Node::Item(_) | Node::Text(_) | Node::List(_) => {
            if a.dialog.is_some() {
                Node::Dialog
            } else {
                Node::Body
            }
        }
        _ => Node::Root,
    }
}
fn children(a: &App, n: Node) -> Vec<Node> {
    // Text fields are windows of their own and come before all this. Placing them here gives a second,
    // nameless one; IRawElementProviderHwndOverride sent readers round in circles (Windows 11).
    let seen =
        |v: &[Node]| v.iter().copied().filter(|n| !matches!(n, Node::Item(Act { kind: Kind::Edit, .. }))).collect();
    match n {
        Node::Root if a.dialog.is_some() => vec![Node::Dialog],
        Node::Root if a.welcome.is_some() => vec![Node::Body],
        Node::Root => vec![Node::Nav, Node::Body],
        Node::Nav => (0..PAGES.len() as u32).map(|row| Node::Item(Act { kind: Kind::Page, id: "page", row })).collect(),
        Node::Body => seen(&a.flow),
        Node::Dialog => seen(&a.dflow),
        Node::List(id) => (0..rows(a, id)).map(|r| Node::Row(id, r)).collect(),
        Node::Row(id, row) => {
            row_buttons(id).iter().map(|b| Node::Item(Act { kind: Kind::Push, id: b.0, row })).collect()
        }
        Node::Item(Act { kind: Kind::Choice, id, .. })
            if a.popup.as_ref().is_some_and(|p| p.act.is_some_and(|c| c.id == id)) =>
        {
            (0..a.state.choices(id).len() as u32).map(|row| Node::Item(Act { kind: Kind::Option, id, row })).collect()
        }
        _ => vec![],
    }
}
fn list<'a>(a: &'a App, id: &str) -> Option<&'a ListBox> {
    a.lists.iter().find(|l| l.id == id)
}
fn rows(a: &App, id: &str) -> u32 {
    list(a, id).map_or(0, |l| l.shown.len() as u32)
}
fn hit(a: &App, x: Act) -> Option<&Hit> {
    a.hits.iter().find(|h| h.act == x)
}

fn row_name(a: &App, id: &str, r: u32) -> (String, String) {
    list(a, id).and_then(|l| l.shown.get(r as usize)).map(|&i| a.entry(id, i)).unwrap_or_default()
}
fn name(a: &App, n: Node) -> String {
    match n {
        Node::Root => TITLE.into(),
        Node::Nav => "Các trang".into(),
        Node::Body => match &a.welcome {
            Some(w) => w.title().into(),
            None => a.sub.map_or(PAGES[a.page], sub_title).into(),
        },
        Node::Dialog => a.dialog.map_or("", |d| question(d, 0).title).into(),
        Node::Text(i) => a.texts.get(i as usize).map(|t| t.1.clone()).unwrap_or_default(),
        Node::List(id) => list_name(id).into(),
        Node::Row(id, r) => {
            let (k, v) = row_name(a, id, r);
            let note = a.state.shown(id).get(r as usize).map_or("", |&i| a.entry_note(id, i));
            [k.as_str(), &v, note].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
        }
        Node::Item(x) if x.kind == Kind::Option => {
            a.state.choices(x.id).into_iter().nth(x.row as usize).unwrap_or_default()
        }
        Node::Item(x) if x.kind == Kind::Page => PAGES[x.row as usize].into(),
        Node::Item(x) => match list_of(x.id) {
            Some(l) => {
                let key = row_name(a, l, x.row).0;
                button_name(x.id, &key, a.state.is_kept(&key))
            }
            None => hit(a, x).map(|h| h.name.clone()).unwrap_or_default(),
        },
    }
}
/// In the window's own coordinates, and the part of the window it can be seen in.
fn place(a: &App, n: Node) -> Option<(RECT, RECT)> {
    match n {
        Node::Text(i) => a.texts.get(i as usize).map(|t| (t.0, t.2)),
        Node::Body => Some((a.view, a.view)),
        Node::Dialog => Some((a.dialog_at, a.dialog_at)),
        Node::Nav => {
            let r = RECT { left: 0, top: 0, right: a.view.left, bottom: a.view.bottom };
            Some((r, r))
        }
        Node::List(id) => list(a, id).map(|l| (l.rect, a.view)),
        Node::Row(id, r) => list(a, id).and_then(|l| {
            Some((
                RECT {
                    top: l.rect.top + l.tops.get(r as usize)? - l.scroll,
                    bottom: l.rect.top + l.tops.get(r as usize + 1)? - l.scroll,
                    ..l.rect
                },
                l.rect,
            ))
        }),
        Node::Item(x) => match hit(a, x) {
            Some(h) => Some((h.rect, h.clip)),
            None => list_of(x.id).and_then(|l| place(a, Node::Row(l, x.row))),
        },
        Node::Root => None,
    }
}
fn out_of_sight(a: &App, n: Node) -> bool {
    if let Node::Item(Act { kind: Kind::Option, row, .. }) = n {
        return a.popup.as_ref().is_some_and(|p| !(p.top..p.top + p.seen).contains(&(row as usize)));
    }
    place(a, n).is_some_and(|(r, clip)| r.bottom <= clip.top || r.top >= clip.bottom)
}

fn rect(h: HWND, n: Node) -> UiaRect {
    let zero = UiaRect::default();
    if let Node::Item(Act { kind: Kind::Option, row, .. }) = n {
        let Some(Some((pop, scale, top))) = with(|a| a.popup.as_ref().map(|p| (p.hwnd, a.scale, p.top))) else {
            return zero;
        };
        let mut r: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetWindowRect(pop, &mut r) };
        return UiaRect {
            left: r.left as f64,
            top: r.top as f64 + ((4 + 36 * (row as i32 - top as i32)) as f32 * scale) as f64,
            width: (r.right - r.left) as f64,
            height: (36.0 * scale) as f64,
        };
    }
    let Some(Some((r, _))) = with(|a| place(a, n)) else { return zero };
    let mut p = POINT { x: r.left, y: r.top };
    unsafe { ClientToScreen(h, &mut p) };
    UiaRect { left: p.x as f64, top: p.y as f64, width: (r.right - r.left) as f64, height: (r.bottom - r.top) as f64 }
}

fn control(n: Node) -> UIA_CONTROLTYPE_ID {
    match n {
        Node::Root | Node::Dialog => UIA_WindowControlTypeId,
        Node::Nav => UIA_TabControlTypeId,
        Node::Body => UIA_PaneControlTypeId,
        Node::Text(_) => UIA_TextControlTypeId,
        Node::List(_) => UIA_ListControlTypeId,
        Node::Row(..) => UIA_ListItemControlTypeId,
        Node::Item(a) => match a.kind {
            Kind::Page => UIA_TabItemControlTypeId,
            Kind::Choice if a.id == crate::apps::APP => UIA_ButtonControlTypeId,
            Kind::Choice => UIA_ComboBoxControlTypeId,
            Kind::Option => UIA_ListItemControlTypeId,
            Kind::Check => UIA_CheckBoxControlTypeId,
            Kind::Radio => UIA_RadioButtonControlTypeId,
            Kind::Edit => UIA_EditControlTypeId,
            _ => UIA_ButtonControlTypeId,
        },
    }
}

/// While a list is open its highlighted option has the focus: a reader stays silent on one that says otherwise.
fn focus_now(a: &App) -> Option<Act> {
    match a.popup.as_ref() {
        Some(Popup { act: Some(c), at: Some(n), .. }) => Some(Act { kind: Kind::Option, id: c.id, row: *n as u32 }),
        _ => a.focus,
    }
}

fn property(n: Node, id: UIA_PROPERTY_ID) -> VARIANT {
    let text = |s: String| VARIANT::from(BSTR::from(s));
    let item = if let Node::Item(a) = n { Some(a) } else { None };
    with(|a| match id {
        UIA_ControlTypePropertyId => VARIANT::from(control(n).0 as i32),
        UIA_NamePropertyId => text(name(a, n)),
        UIA_HelpTextPropertyId => item.and_then(|x| hit(a, x)).map(|h| text(h.help.clone())).unwrap_or_default(),
        UIA_AutomationIdPropertyId => item.map(|x| text(x.id.into())).unwrap_or_default(),
        UIA_IsKeyboardFocusablePropertyId => VARIANT::from(item.is_some()),
        UIA_HasKeyboardFocusPropertyId => VARIANT::from(item.is_some() && focus_now(a) == item),
        UIA_IsEnabledPropertyId => VARIANT::from(item.is_none_or(|x| a.works(x))),
        UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => VARIANT::from(true),
        UIA_IsOffscreenPropertyId => VARIANT::from(out_of_sight(a, n)),
        UIA_IsDialogPropertyId => VARIANT::from(n == Node::Dialog),
        UIA_PositionInSetPropertyId => match n {
            Node::Row(_, r) => VARIANT::from(r as i32 + 1),
            Node::Item(x) if matches!(x.kind, Kind::Page | Kind::Option | Kind::Radio) => {
                VARIANT::from(x.row as i32 + 1)
            }
            _ => VARIANT::default(),
        },
        UIA_SizeOfSetPropertyId => match n {
            Node::Row(l, _) => VARIANT::from(rows(a, l) as i32),
            Node::Item(x) if x.kind == Kind::Page => VARIANT::from(PAGES.len() as i32),
            Node::Item(x) if x.kind == Kind::Radio => VARIANT::from(2),
            Node::Item(x) if x.kind == Kind::Option => VARIANT::from(a.state.choices(x.id).len() as i32),
            _ => VARIANT::default(),
        },
        _ => VARIANT::default(),
    })
    .unwrap_or_default()
}

fn walk(n: Node, to: NavigateDirection) -> Option<Node> {
    with(|a| match to {
        NavigateDirection_Parent => (n != Node::Root).then(|| parent(a, n)),
        NavigateDirection_FirstChild => children(a, n).first().copied(),
        NavigateDirection_LastChild => children(a, n).last().copied(),
        _ => {
            let step: i64 = if to == NavigateDirection_NextSibling { 1 } else { -1 };
            if let Node::Row(id, r) = n {
                return u32::try_from(r as i64 + step).ok().filter(|r| *r < rows(a, id)).map(|r| Node::Row(id, r));
            }
            if n == Node::Root {
                return None;
            }
            let all = children(a, parent(a, n));
            let at = all.iter().position(|x| *x == n)? as i64 + step;
            usize::try_from(at).ok().and_then(|i| all.get(i).copied())
        }
    })
    .flatten()
}

fn numbers(v: &[i32]) -> *mut SAFEARRAY {
    unsafe {
        let s = SafeArrayCreateVector(VT_I4, 0, v.len() as u32);
        for (i, x) in v.iter().enumerate() {
            let _ = SafeArrayPutElement(s, &(i as i32), x as *const _ as _);
        }
        s
    }
}
fn none<T>() -> Result<T> {
    Err(Error::empty())
}
fn options() -> ProviderOptions {
    ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading
}

fn fragment(h: HWND, n: Node) -> IRawElementProviderFragment {
    if n == Node::Root { Root { h: h as isize }.into() } else { El { h: h as isize, n }.into() }
}
pub fn simple(h: HWND, n: Node) -> IRawElementProviderSimple {
    if n == Node::Root { Root { h: h as isize }.into() } else { El { h: h as isize, n }.into() }
}

/// Not agile: it reads the window's state, which only the window's thread has.
#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot, Agile = false)]
struct Root {
    h: isize,
}
impl Root {
    fn hwnd(&self) -> HWND {
        self.h as HWND
    }
}

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }
    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        none()
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        // The rest comes from the window itself.
        Ok(if id == UIA_ControlTypePropertyId || id == UIA_NamePropertyId {
            property(Node::Root, id)
        } else {
            VARIANT::default()
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        unsafe { UiaHostProviderFromHwnd(wnd(self.hwnd())) }
    }
}
impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        walk(Node::Root, to).map_or_else(none, |n| Ok(fragment(self.hwnd(), n)))
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(null_mut())
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(UiaRect::default())
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Root { h: self.h }.into())
    }
}
impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let mut p = POINT { x: x as i32, y: y as i32 };
        unsafe { ScreenToClient(self.hwnd(), &mut p) };
        let inside = |r: &RECT| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom;
        let n = super::hit(p.x, p.y).filter(|a| a.kind != Kind::Edit).map(Node::Item).or_else(|| {
            with(|a| {
                a.lists
                    .iter()
                    .find(|l| inside(&l.rect))
                    .and_then(|l| {
                        (0..l.shown.len() as u32)
                            .map(|r| Node::Row(l.id, r))
                            .find(|n| place(a, *n).is_some_and(|p| inside(&p.0)))
                    })
                    .or_else(|| a.texts.iter().rposition(|t| inside(&t.0)).map(|i| Node::Text(i as u32)))
            })
            .flatten()
        });
        n.map_or_else(none, |n| Ok(fragment(self.hwnd(), n)))
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        with(|a| focus_now(a))
            .flatten()
            .filter(|f| f.kind != Kind::Edit)
            .map_or_else(none, |f| Ok(fragment(self.hwnd(), Node::Item(f))))
    }
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IToggleProvider,
    IInvokeProvider,
    IExpandCollapseProvider,
    ISelectionItemProvider,
    IScrollProvider,
    IScrollItemProvider,
    IValueProvider,
    Agile = false
)]
struct El {
    h: isize,
    n: Node,
}

impl El {
    fn hwnd(&self) -> HWND {
        self.h as HWND
    }
    fn item(&self) -> Result<Act> {
        match self.n {
            Node::Item(a) => Ok(a),
            _ => none(),
        }
    }
    /// The control, to act on it.
    fn usable(&self) -> Result<Act> {
        let i = self.item()?;
        if with(|a| a.works(i)) == Some(true) {
            Ok(i)
        } else {
            Err(Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTENABLED as i32)))
        }
    }
}

impl IRawElementProviderSimple_Impl for El_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }
    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown> {
        let kind = match self.n {
            Node::Item(a) => Some(a.kind),
            _ => None,
        };
        let has = match id {
            UIA_TogglePatternId => matches!(kind, Some(Kind::Toggle | Kind::Check)),
            UIA_InvokePatternId => kind == Some(Kind::Push),
            UIA_ExpandCollapsePatternId => matches!(kind, Some(Kind::Choice | Kind::Group)),
            UIA_SelectionItemPatternId => matches!(kind, Some(Kind::Page | Kind::Option | Kind::Radio)),
            UIA_ValuePatternId => kind == Some(Kind::Choice),
            UIA_ScrollPatternId => self.n == Node::Body,
            UIA_ScrollItemPatternId => matches!(self.n, Node::Item(_) | Node::Row(..)),
            _ => false,
        };
        if !has {
            return none();
        }
        let me: IRawElementProviderSimple = El { h: self.h, n: self.n }.into();
        match id {
            UIA_TogglePatternId => me.cast::<IToggleProvider>()?.cast(),
            UIA_InvokePatternId => me.cast::<IInvokeProvider>()?.cast(),
            UIA_ExpandCollapsePatternId => me.cast::<IExpandCollapseProvider>()?.cast(),
            UIA_SelectionItemPatternId => me.cast::<ISelectionItemProvider>()?.cast(),
            UIA_ValuePatternId => me.cast::<IValueProvider>()?.cast(),
            UIA_ScrollPatternId => me.cast::<IScrollProvider>()?.cast(),
            _ => me.cast::<IScrollItemProvider>()?.cast(),
        }
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(property(self.n, id))
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        none()
    }
}
impl IRawElementProviderFragment_Impl for El_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        walk(self.n, to).map_or_else(none, |n| Ok(fragment(self.hwnd(), n)))
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(numbers(&[UiaAppendRuntimeId as i32, number(self.n)]))
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(rect(self.hwnd(), self.n))
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        if let Node::Item(a) = self.n {
            focus(self.hwnd(), a, true);
        }
        Ok(())
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Root { h: self.h }.into())
    }
}
impl IToggleProvider_Impl for El_Impl {
    fn Toggle(&self) -> Result<()> {
        act(self.hwnd(), self.usable()?);
        Ok(())
    }
    fn ToggleState(&self) -> Result<ToggleState> {
        let i = self.item()?;
        Ok(if with(|a| a.state.is_on(i.id)) == Some(true) { ToggleState_On } else { ToggleState_Off })
    }
}
impl IInvokeProvider_Impl for El_Impl {
    fn Invoke(&self) -> Result<()> {
        let i = self.usable()?;
        reveal(i);
        refresh(self.hwnd());
        with(|a| {
            let key = a.key_of(i);
            a.later.push((i, key));
        });
        unsafe { PostMessageW(self.hwnd(), LATER, 0, 0) };
        Ok(())
    }
}
impl IExpandCollapseProvider_Impl for El_Impl {
    fn Expand(&self) -> Result<()> {
        if self.ExpandCollapseState()? == ExpandCollapseState_Collapsed {
            let i = self.usable()?;
            reveal(i);
            refresh(self.hwnd());
            act(self.hwnd(), i);
        }
        Ok(())
    }
    fn Collapse(&self) -> Result<()> {
        if self.ExpandCollapseState()? == ExpandCollapseState_Collapsed {
            return Ok(());
        }
        if self.item()?.kind == Kind::Choice {
            close_popup();
        } else {
            act(self.hwnd(), self.item()?);
        }
        Ok(())
    }
    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
        let i = self.item()?;
        let open = with(|a| {
            if i.kind == Kind::Choice { a.popup.as_ref().is_some_and(|p| p.act == Some(i)) } else { a.is_open(i) }
        });
        Ok(if open == Some(true) { ExpandCollapseState_Expanded } else { ExpandCollapseState_Collapsed })
    }
}
impl ISelectionItemProvider_Impl for El_Impl {
    fn Select(&self) -> Result<()> {
        act(self.hwnd(), self.usable()?);
        Ok(())
    }
    fn AddToSelection(&self) -> Result<()> {
        self.Select()
    }
    fn RemoveFromSelection(&self) -> Result<()> {
        none()
    }
    fn IsSelected(&self) -> Result<BOOL> {
        let i = self.item()?;
        Ok(BOOL::from(
            with(|a| match (i.kind, &a.welcome) {
                (Kind::Radio, Some(w)) => w.picked() as usize,
                (Kind::Page, _) => a.page,
                _ => a.state.picked(i.id),
            }) == Some(i.row as usize),
        ))
    }
    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        let n = self.n;
        with(|a| parent(a, n)).map_or_else(none, |p| Ok(simple(self.hwnd(), p)))
    }
}
impl IScrollItemProvider_Impl for El_Impl {
    fn ScrollIntoView(&self) -> Result<()> {
        if let Node::Item(Act { kind: Kind::Option, row, .. }) = self.n {
            popup::show_row(row as usize);
            return Ok(());
        }
        let to = match self.n {
            Node::Row(l, row) => Act { kind: Kind::Push, id: row_buttons(l)[0].0, row },
            _ => self.item()?,
        };
        reveal(to);
        refresh(self.hwnd());
        Ok(())
    }
}
impl IScrollProvider_Impl for El_Impl {
    fn Scroll(&self, _: ScrollAmount, by: ScrollAmount) -> Result<()> {
        let Some((at, view)) = with(|a| (a.scroll, a.view.bottom)) else { return Ok(()) };
        let step = match by {
            ScrollAmount_LargeDecrement => -view * 9 / 10,
            ScrollAmount_SmallDecrement => -48,
            ScrollAmount_LargeIncrement => view * 9 / 10,
            ScrollAmount_SmallIncrement => 48,
            _ => 0,
        };
        scroll_bar(self.hwnd(), Bar::Page, at + step);
        Ok(())
    }
    fn SetScrollPercent(&self, _: f64, to: f64) -> Result<()> {
        if to >= 0.0 {
            let at = with(|a| ((a.height - a.view.bottom).max(0) as f64 * to / 100.0) as i32).unwrap_or(0);
            scroll_bar(self.hwnd(), Bar::Page, at);
        }
        Ok(())
    }
    fn HorizontalScrollPercent(&self) -> Result<f64> {
        Ok(-1.0)
    }
    fn VerticalScrollPercent(&self) -> Result<f64> {
        Ok(with(|a| {
            let m = a.height - a.view.bottom;
            if m > 0 { a.scroll as f64 * 100.0 / m as f64 } else { -1.0 }
        })
        .unwrap_or(-1.0))
    }
    fn HorizontalViewSize(&self) -> Result<f64> {
        Ok(100.0)
    }
    fn VerticalViewSize(&self) -> Result<f64> {
        Ok(with(|a| (a.view.bottom as f64 * 100.0 / a.height.max(1) as f64).min(100.0)).unwrap_or(100.0))
    }
    fn HorizontallyScrollable(&self) -> Result<BOOL> {
        Ok(false.into())
    }
    fn VerticallyScrollable(&self) -> Result<BOOL> {
        Ok(BOOL::from(with(|a| a.height > a.view.bottom) == Some(true)))
    }
}
impl IValueProvider_Impl for El_Impl {
    fn SetValue(&self, _: &PCWSTR) -> Result<()> {
        none()
    }
    fn Value(&self) -> Result<BSTR> {
        let i = self.item()?;
        Ok(BSTR::from(with(|a| a.state.choice(i.id)).unwrap_or_default()))
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(true.into())
    }
}

pub fn answer(h: HWND, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    (lp as i32 == UiaRootObjectId).then(|| unsafe {
        UiaReturnRawElementProvider(wnd(h), W(wp as _), L(lp as _), &simple(h, Node::Root)).0 as LRESULT
    })
}
pub fn gone(_: HWND) {
    let _ = unsafe { UiaDisconnectAllProviders() };
}

fn heard() -> bool {
    unsafe { UiaClientsAreListening().as_bool() }
}
pub fn focused(h: HWND, n: Node) {
    if heard() {
        let _ = unsafe { UiaRaiseAutomationEvent(&simple(h, n), UIA_AutomationFocusChangedEventId) };
    }
}
pub fn toggled(h: HWND, a: Act, was: bool) {
    if heard() {
        let _ = unsafe {
            UiaRaiseAutomationPropertyChangedEvent(
                &simple(h, Node::Item(a)),
                UIA_ToggleToggleStatePropertyId,
                &VARIANT::from(was as i32),
                &VARIANT::from(!was as i32),
            )
        };
    }
}
pub fn opened(h: HWND, of: Act, at: Act) {
    if !heard() {
        return;
    }
    let _ = unsafe {
        UiaRaiseAutomationPropertyChangedEvent(
            &simple(h, Node::Item(of)),
            UIA_ExpandCollapseExpandCollapseStatePropertyId,
            &VARIANT::from(0),
            &VARIANT::from(1),
        )
    };
    focused(h, Node::Item(at));
}
/// One of the first install's choices was picked.
pub fn selected(h: HWND, a: Act) {
    if heard() {
        let _ = unsafe { UiaRaiseAutomationEvent(&simple(h, Node::Item(a)), UIA_SelectionItem_ElementSelectedEventId) };
    }
}
pub fn picked(h: HWND, of: Act) {
    if !heard() {
        return;
    }
    let now = with(|a| a.state.choice(of.id)).unwrap_or_default();
    let me = simple(h, Node::Item(of));
    unsafe {
        let _ = UiaRaiseAutomationPropertyChangedEvent(
            &me,
            UIA_ExpandCollapseExpandCollapseStatePropertyId,
            &VARIANT::from(1),
            &VARIANT::from(0),
        );
        let _ = UiaRaiseAutomationPropertyChangedEvent(
            &me,
            UIA_ValueValuePropertyId,
            &VARIANT::default(),
            &VARIANT::from(BSTR::from(now)),
        );
    }
    focused(h, Node::Item(of));
}
pub fn value_changed(h: HWND, of: Act) {
    if !heard() {
        return;
    }
    let now = with(|a| a.state.choice(of.id)).unwrap_or_default();
    let _ = unsafe {
        UiaRaiseAutomationPropertyChangedEvent(
            &simple(h, Node::Item(of)),
            UIA_ValueValuePropertyId,
            &VARIANT::default(),
            &VARIANT::from(BSTR::from(now)),
        )
    };
}
pub fn expanded(h: HWND, group: Act) {
    if !heard() {
        return;
    }
    let open = with(|a| a.is_open(group)) == Some(true);
    let _ = unsafe {
        UiaRaiseAutomationPropertyChangedEvent(
            &simple(h, Node::Item(group)),
            UIA_ExpandCollapseExpandCollapseStatePropertyId,
            &VARIANT::from(!open as i32),
            &VARIANT::from(open as i32),
        )
    };
}
pub fn changed(h: HWND) {
    if heard() {
        let _ = unsafe {
            UiaRaiseStructureChangedEvent(
                &simple(h, Node::Root),
                StructureChangeType_ChildrenInvalidated,
                null_mut(),
                0,
            )
        };
    }
}
pub fn announce(h: HWND, s: &str) {
    if heard() {
        let _ = unsafe {
            UiaRaiseNotificationEvent(
                &simple(h, Node::Body),
                NotificationKind_ActionCompleted,
                NotificationProcessing_MostRecent,
                &BSTR::from(s),
                &BSTR::from("saved"),
            )
        };
    }
}
