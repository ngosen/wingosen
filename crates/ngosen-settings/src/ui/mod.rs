//! The window: its state, what keys and the mouse do, and what a change saves.
mod about_page;
mod access;
mod apps_page;
mod backup_page;
mod check_page;
mod convert_page;
mod draw;
mod field;
mod layout;
mod lists;
mod macros_page;
mod popup;
mod templates_page;
mod typing;
mod welcome;

use crate::backup;
use crate::motion::{FADE, Knob, MOVE, eased};
use crate::pages::{
    ABOUT, APPS, BACKUP, CHECK as CHECK_PAGE, CONVERT, FIRST_GROUP, Id, MACRO_SCOPE, SCOPES, STARTUP, SWITCH_KEY, SWITCH_STYLE, State, TEMPLATE_SCOPE,
    VIETNAMESE,
};
use crate::registry::User;
use crate::store::{self, Change};
use crate::sys::{self, wide};
use crate::theme::{Colors, DARK, LIGHT};
use crate::words::{self, Icon, PAGES, REOPEN, list_of, row_buttons};
use crate::{apps, checks, keys, startup, tsf};
pub use access::start as start_com;
use draw::{Canvas, colorref};
use field::new_field;
use layout::{layout, push};
use popup::{close_popup, open_choice, open_popup, popup_key};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::{CreateMutexW, INFINITE, WaitForMultipleObjects};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::w;

/// Runs an action after the present message, as a screen reader's call must not wait on a file dialog.
const LATER: u32 = WM_APP + 1;
/// A save from the tray menu; a second start with --check.
const CHANGED: u32 = WM_APP + 2;
const CHECK: u32 = WM_APP + 3;
/// Work done aside (ui::lists), whose result waits there.
const DONE: u32 = WM_APP + 4;

const TIMER_TOAST: usize = 1;
const TIMER_ASK: usize = 2;
const TIMER_SETTLE: usize = 3;
const TIMER_LEAVE: usize = 4;
const TIMER_FIX: usize = 5;
const TIMER_GLIDE: usize = 6;
const TIMER_MOVE: usize = 7;

const CLASS: windows_sys::core::PCWSTR = w!("NgoSenSettings");

/// High contrast: the user's own colours, nothing of ours.
fn contrast() -> Colors {
    let c = |i| colorref(unsafe { GetSysColor(i) });
    let (paper, ink, on, on_ink) = (c(COLOR_WINDOW), c(COLOR_WINDOWTEXT), c(COLOR_HIGHLIGHT), c(COLOR_HIGHLIGHTTEXT));
    Colors {
        dark: false,
        pane: paper,
        pane_ink: ink,
        pane_on: on,
        pane_on_ink: on_ink,
        pane_soft: ink,
        paper,
        ink,
        soft: ink,
        hair: ink,
        edge: ink,
        field: paper,
        tint: paper,
        accent: ink,
        on,
        on_ink,
        act: on,
        act_ink: on_ink,
        bad: ink,
        btn: paper,
        btn_edge: ink,
        off: c(COLOR_GRAYTEXT),
        off_fill: c(COLOR_GRAYTEXT),
        off_ink: paper,
    }
}
fn high_contrast() -> bool {
    unsafe {
        let mut h: HIGHCONTRASTW = std::mem::zeroed();
        h.cbSize = size_of::<HIGHCONTRASTW>() as u32;
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, h.cbSize, &mut h as *mut _ as _, 0) != 0
            && h.dwFlags & HCF_HIGHCONTRASTON != 0
    }
}
fn system_dark() -> bool {
    let (mut v, mut n) = (1u32, 4u32);
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut v as *mut _ as _,
            &mut n,
        )
    };
    v == 0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Page,
    Toggle,
    Choice,
    Option,
    Group,
    Push,
    Edit,
    Check,
    /// One of the first install's two choices.
    Radio,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Act {
    kind: Kind,
    id: Id,
    row: u32,
}
/// A place in the window as a screen reader walks it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Node {
    Root,
    Nav,
    Body,
    Dialog,
    Text(u32),
    Item(Act),
    List(Id),
    Row(Id, u32),
}

/// Something to click: where it is and the part of the window it is seen in.
struct Hit {
    rect: RECT,
    clip: RECT,
    act: Act,
    name: String,
    help: String,
}
struct Place {
    id: Id,
    rect: RECT,
    clip: RECT,
    multi: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum Bar {
    Page,
    List(Id),
    Field(Id),
}
#[derive(Clone, Copy)]
struct ScrollBar {
    of: Bar,
    thumb: RECT,
    area: RECT,
    all: i32,
    seen: i32,
}
struct ListBox {
    id: Id,
    rect: RECT,
    scroll: i32,
    tops: Vec<i32>,
    shown: Vec<usize>,
}
struct Popup {
    hwnd: HWND,
    act: Option<Act>,
    field: HWND,
    items: Vec<(String, u32, bool)>,
    at: Option<usize>,
    now: Option<usize>,
    /// The first row in sight, and how many are: a long list on a small screen scrolls.
    top: usize,
    seen: usize,
    /// Turns of the wheel too small for a row yet.
    turned: i32,
    /// The bar is held, this far down it.
    drag: Option<i32>,
    /// The button went down on this list, not on the box that opened it.
    pressed: bool,
    /// When it began to come into sight.
    since: Option<Instant>,
}
impl Popup {
    fn scroll(&mut self, to: usize) -> bool {
        let to = to.min(self.items.len() - self.seen);
        std::mem::replace(&mut self.top, to) != to
    }
    /// By the mouse: the highlighted row stays in sight, or Enter would pick one unseen.
    fn turn(&mut self, to: usize) -> bool {
        let moved = self.scroll(to);
        self.at = self.at.map(|n| n.clamp(self.top, self.top + self.seen - 1));
        moved
    }
    fn show(&mut self, row: usize) {
        self.scroll(self.top.clamp((row + 1).saturating_sub(self.seen), row));
    }
}
/// The message over the bottom of the page.
#[derive(Clone)]
struct Toast {
    text: String,
    undo: bool,
    stays: bool,
    /// When it began to come up, on the clock of `App::now`.
    since: Option<Duration>,
}
struct Fonts {
    wordmark: HFONT,
    title: HFONT,
    name: HFONT,
    group: HFONT,
    label: HFONT,
    body: HFONT,
    help: HFONT,
    typed: HFONT,
    field: HFONT,
    key: HFONT,
    icon: HFONT,
}
impl Drop for Fonts {
    fn drop(&mut self) {
        draw::forget_measures();
        for f in [
            self.wordmark,
            self.title,
            self.name,
            self.group,
            self.label,
            self.body,
            self.help,
            self.typed,
            self.field,
            self.key,
            self.icon,
        ] {
            unsafe { DeleteObject(f as _) };
        }
    }
}
/// A turn of the wheel on its way.
struct Glide {
    of: Bar,
    from: i32,
    to: i32,
    /// Where it was last put; anywhere else, something else has scrolled since.
    at: i32,
    start: Instant,
}

/// A list's width and the entries in it, which its rows were measured for.
type Rows = (i32, Vec<usize>);

struct App {
    state: State,
    /// The window asks the first install's question, and shows nothing else.
    welcome: Option<welcome::Welcome>,
    typing: typing::Typing,
    look: Colors,
    hc: bool,
    scale: f32,
    page: usize,
    sub: Option<Id>,
    scroll: i32,
    /// Where the page was scrolled to when the text fields were last placed.
    placed: i32,
    glide: Option<Glide>,
    height: i32,
    view: RECT,
    /// The last read of the learned words asked for.
    reading: u32,
    forgetting_word: bool,
    /// What a screen reader asked for with LATER, and what its row held then.
    later: Vec<(Act, String)>,
    hits: Vec<Hit>,
    places: Vec<Place>,
    bars: Vec<ScrollBar>,
    texts: Vec<(RECT, String, RECT)>,
    flow: Vec<Node>,
    dflow: Vec<Node>,
    lists: Vec<ListBox>,
    lists_at: BTreeMap<Id, i32>,
    rows_at: BTreeMap<Id, u32>,
    measured: BTreeMap<Id, (Rows, Vec<i32>)>,
    hover: Option<Act>,
    focus: Option<Act>,
    ring: bool,
    drag: Option<(Bar, i32, i32)>,
    fonts: Fonts,
    fields: Vec<(Id, HWND)>,
    brush: HBRUSH,
    icons: [HICON; 3],
    popup: Option<Popup>,
    dialog: Option<Id>,
    dialog_laying: bool,
    dialog_at: RECT,
    toast: Option<Toast>,
    /// How far the message bar has come up, 0 to 1; the same for all of a picture.
    risen: f32,
    /// The switches last painted, and the page and app they belong to.
    knobs: BTreeMap<Id, Knob>,
    knobs_of: (usize, Option<Id>, Option<String>),
    /// Those of the picture before, taken over as they are painted again.
    knobs_before: BTreeMap<Id, Knob>,
    /// `TIMER_MOVE` runs. Set again at each painting, it might never come.
    moves: bool,
    born: Instant,
    undo: Option<Vec<Change>>,
    /// What the last restore changed, while it can be undone; then `undo` is None.
    restored: Option<Vec<backup::Step>>,
    /// A file waiting for the answer on its learned words, with its name.
    to_restore: Option<(String, backup::Backup)>,
    restores: u32,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });
/// Window calls that send messages back must be made outside.
fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

impl App {
    fn now(&self) -> Duration {
        self.born.elapsed()
    }
    /// Where the knob of a switch is as it is painted, 0 to 1.
    fn knob(&mut self, id: Id, on: bool) -> f32 {
        let now = self.now();
        let before = self.knobs_before.remove(&id);
        let knob = self.knobs.entry(id).or_insert_with(|| before.unwrap_or_else(|| Knob::new(on)));
        knob.turn(on, now, glides());
        knob.at(now)
    }
    fn entry(&self, list: &str, i: usize) -> (String, String) {
        let wingosen_typing::Macro(key, text, _) = self.state.entries(list).get(i).cloned().unwrap_or_default();
        let macros = matches!(list, "macros" | templates_page::LIST);
        (key, if macros { crate::macros::in_row(&text) } else { text })
    }
    /// What a list says of an entry that does not always expand; empty for the others.
    fn entry_note(&self, list: &str, i: usize) -> &'static str {
        self.state.entries(list).get(i).map_or("", |e| crate::pages::scope_note(e.2))
    }
    fn can_undo(&self) -> bool {
        self.undo.is_some() || self.restored.is_some()
    }
    /// What the row of a list is about.
    fn row_key(&self, list: &str, row: u32) -> String {
        self.state.shown(list).get(row as usize).map(|&i| self.entry(list, i).0).unwrap_or_default()
    }
    /// What an action's row is about; empty for one outside the lists.
    fn key_of(&self, act: Act) -> String {
        list_of(act.id).map(|l| self.row_key(l, act.row)).unwrap_or_default()
    }
    fn field(&self, id: &str) -> Option<HWND> {
        self.fields.iter().find(|f| f.0 == id).map(|f| f.1)
    }
    fn field_text(&self, id: &str) -> String {
        let Some(h) = self.field(id) else { return String::new() };
        let mut s = vec![0u16; unsafe { GetWindowTextLengthW(h) } as usize + 1];
        let n = unsafe { GetWindowTextW(h, s.as_mut_ptr(), s.len() as i32) };
        String::from_utf16_lossy(&s[..n as usize])
    }
    /// How many lines a field has and the first one in sight.
    fn field_lines(&self, id: &str) -> (i32, i32) {
        let Some(h) = self.field(id) else { return (0, 0) };
        unsafe { (SendMessageW(h, EM_GETLINECOUNT, 0, 0) as i32, SendMessageW(h, EM_GETFIRSTVISIBLELINE, 0, 0) as i32) }
    }
    fn draw_choice_icon(&self, c: &Canvas, icon: Icon, x: i32, y: i32, size: i32, ink: u32) {
        let green = |c: u32| c >> 8 & 0xff;
        let n = match icon {
            Icon::Colour => 0,
            Icon::Letter if green(ink) < 128 => 1,
            Icon::Letter => 2,
        };
        unsafe { DrawIconEx(c.dc, x, y, self.icons[n], size, size, 0, null_mut(), DI_NORMAL) };
    }
    /// Ngó Sen's own icon.
    fn draw_mark(&self, c: &Canvas, x: i32, y: i32, size: i32) {
        unsafe {
            let icon = LoadImageW(GetModuleHandleW(null()) as _, 1 as _, IMAGE_ICON, size, size, 0) as HICON;
            DrawIconEx(c.dc, x, y, icon, size, size, 0, null_mut(), DI_NORMAL);
            DestroyIcon(icon);
        }
    }
    fn list_with(&self, act: Act) -> Option<&ListBox> {
        let id = list_of(act.id)?;
        self.lists.iter().find(|l| l.id == id)
    }
    /// Whether a group, or an app's row, shows what is in it.
    fn is_open(&self, act: Act) -> bool {
        if act.id == apps::ROW {
            let rule = self.state.rules.get(act.row as usize);
            return rule.is_some_and(|r| Some(&r.exe) == self.state.open_app.as_ref());
        }
        self.state.open.contains(act.id)
    }
    /// Whether the control can be used now.
    fn works(&self, act: Act) -> bool {
        match &self.welcome {
            Some(w) => w.works(),
            None => act.kind == Kind::Page || self.state.enabled(act.id),
        }
    }
    fn choose_look(&mut self) {
        self.hc = high_contrast();
        self.look = if self.hc {
            contrast()
        } else if system_dark() {
            DARK
        } else {
            LIGHT
        };
        unsafe {
            DeleteObject(self.brush as _);
            self.brush = CreateSolidBrush(colorref(self.look.field));
        }
    }
}

/// The taskbar's icons for the choice of one, near `scale`: colour, black, white.
fn choice_icons(scale: f32) -> [HICON; 3] {
    macro_rules! sizes {
        ($name:literal) => {
            [sizes!($name, "20"), sizes!($name, "24"), sizes!($name, "32"), sizes!($name, "40"), sizes!($name, "48")]
        };
        ($name:literal, $size:literal) => {
            include_bytes!(concat!("../../../wingosen-tsf/icons/", $name, "-", $size, ".png")).as_slice()
        };
    }
    let at = [20, 24, 32, 40, 48].iter().position(|s| *s as f32 >= 20.0 * scale - 0.5).unwrap_or(4);
    [sizes!("v")[at], sizes!("v-black")[at], sizes!("v-white")[at]].map(|png| unsafe {
        CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x30000, 0, 0, LR_DEFAULTCOLOR)
    })
}

fn fonts(scale: f32) -> Fonts {
    let f = |px: f32, weight: i32, name| unsafe {
        CreateFontW(
            -(px * scale).round() as i32,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            OUT_DEFAULT_PRECIS as _,
            CLIP_DEFAULT_PRECIS as _,
            CLEARTYPE_QUALITY as _,
            0,
            name,
        )
    };
    let ui = w!("Segoe UI");
    Fonts {
        wordmark: f(28.0, 400, ui),
        title: f(28.0, 600, ui),
        name: f(22.0, 600, ui),
        group: f(16.0, 600, ui),
        label: f(15.0, 600, ui),
        body: f(15.0, 400, ui),
        help: f(13.0, 400, ui),
        typed: f(16.0, 400, ui),
        field: f(17.0, 400, ui),
        key: f(13.0, 600, ui),
        icon: f(16.0, 400, w!("Segoe MDL2 Assets")),
    }
}

/// Lays out again after a change: scroll range, the text fields' places, and a repaint.
fn refresh(hwnd: HWND) {
    unsafe {
        let mut client: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut client);
        let dc = GetDC(hwnd);
        let place = with(|app| {
            let mut c = Canvas::new(dc, 1, 1)?;
            (c.w, c.h) = (client.right, client.bottom);
            layout(app, &mut c, false);
            let max = (app.height - app.view.bottom).max(0);
            if app.scroll > max || app.scroll < 0 {
                app.scroll = app.scroll.clamp(0, max);
                layout(app, &mut c, false);
            }
            let scrolled = std::mem::replace(&mut app.placed, app.scroll) != app.scroll;
            Some((
                app.places.iter().map(|p| (p.id, p.rect, p.clip, p.multi, app.field(p.id))).collect::<Vec<_>>(),
                app.fields.clone(),
                app.dialog.is_some(),
                scrolled,
            ))
        })
        .flatten();
        ReleaseDC(hwnd, dc);
        let Some((places, fields, covered, scrolled)) = place else { return };
        for (id, h) in &fields {
            if covered || !places.iter().any(|p| p.0 == *id) {
                ShowWindow(*h, SW_HIDE);
            }
        }
        for (id, r, clip, multi, field) in places {
            if covered {
                break;
            }
            let h = field.unwrap_or_else(|| new_field(hwnd, id, multi));
            let (w, tall) = (r.right - r.left, r.bottom - r.top);
            // A child window paints over the message bar below unless it is cut there.
            // Cut to nothing it would show whole, so then it goes below the window;
            // hiding it would take the focus from it.
            let gone = r.top >= clip.bottom;
            let cut = r.bottom > clip.bottom && !gone;
            let region = if cut { CreateRectRgn(0, 0, w, clip.bottom - r.top) } else { null_mut() };
            SetWindowRgn(h, region, !scrolled as i32);
            let top = if gone { r.top.max(client.bottom) } else { r.top };
            let still = if scrolled { SWP_NOREDRAW | SWP_NOCOPYBITS } else { 0 };
            SetWindowPos(h, null_mut(), r.left, top, w, tall, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW | still);
        }
        if !scrolled || !show_whole(hwnd) {
            RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | if scrolled { RDW_ALLCHILDREN } else { 0 });
        }
    }
}

/// Puts the page and its text fields on the screen in one go. Each painting on
/// its own, a scrolled page showed the fields at both the old and the new place.
fn show_whole(hwnd: HWND) -> bool {
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut r);
        if r.right <= 0 || r.bottom <= 0 {
            return false;
        }
        // Without USESTYLE the fields are not cut out of it.
        let dc = GetDCEx(hwnd, null_mut(), DCX_CACHE);
        if dc.is_null() {
            return false;
        }
        let drawn = with(|app| {
            let mut c = Canvas::new(dc, r.right, r.bottom)?;
            layout(app, &mut c, true);
            let shown = app.dialog.is_none();
            let fields: Vec<_> =
                app.places.iter().filter(|_| shown).filter_map(|p| Some((p.rect, p.clip, app.field(p.id)?))).collect();
            Some((c, fields))
        })
        .flatten();
        let Some((c, fields)) = drawn else {
            ReleaseDC(hwnd, dc);
            return false;
        };
        c.clip_none();
        // Outside `with`: a field asks this window for its colours.
        for (at, clip, h) in &fields {
            if at.bottom <= clip.top || at.top >= clip.bottom {
                continue;
            }
            let saved = SaveDC(c.dc);
            IntersectClipRect(
                c.dc,
                at.left.max(clip.left),
                at.top.max(clip.top),
                at.right.min(clip.right),
                at.bottom.min(clip.bottom),
            );
            SetViewportOrgEx(c.dc, at.left, at.top, null_mut());
            SendMessageW(*h, WM_PRINTCLIENT, c.dc as _, (PRF_CLIENT | PRF_ERASEBKGND) as _);
            RestoreDC(c.dc, saved);
        }
        BitBlt(dc, 0, 0, r.right, r.bottom, c.dc, 0, 0, SRCCOPY);
        ReleaseDC(hwnd, dc);
        ValidateRect(hwnd, null());
        // The same again from the fields themselves, for the caret.
        for (_, _, h) in fields {
            RedrawWindow(h, null(), null_mut(), RDW_INVALIDATE | RDW_UPDATENOW);
        }
        follow_knobs(hwnd);
        true
    }
}

/// Scrolls the page, a list or a field so that `act` is in sight.
fn reveal(act: Act) {
    with(|a| {
        if act.kind == Kind::Page || a.dialog.is_some() {
            return;
        }
        // It could carry `act` out of sight again.
        a.glide = None;
        let r = if let Some(l) = a.list_with(act) {
            let (id, n) = (l.id, act.row as usize);
            if n + 1 >= l.tops.len() {
                return;
            }
            let view = l.rect.bottom - l.rect.top;
            let to = if l.tops[n] < l.scroll {
                l.tops[n]
            } else if l.tops[n + 1] > l.scroll + view {
                l.tops[n + 1] - view
            } else {
                l.scroll
            };
            let r = RECT { top: l.rect.top + l.tops[n] - to, bottom: l.rect.top + l.tops[n + 1] - to, ..l.rect };
            a.lists_at.insert(id, to);
            a.rows_at.insert(id, act.row);
            r
        } else {
            let Some(h) = a.hits.iter().find(|h| h.act == act) else { return };
            h.rect
        };
        let m = (40.0 * a.scale) as i32;
        if r.top < m {
            a.scroll = (a.scroll + r.top - m).max(0)
        } else if r.bottom > a.view.bottom - m {
            a.scroll += r.bottom - a.view.bottom + m
        }
    });
}

fn focus(hwnd: HWND, act: Act, ring: bool) {
    let field = with(|a| {
        a.focus = Some(act);
        a.ring = ring;
        if act.kind == Kind::Edit { a.field(act.id) } else { None }
    })
    .flatten();
    if ring {
        reveal(act);
    }
    refresh(hwnd);
    unsafe { SetFocus(field.unwrap_or(hwnd)) };
    if field.is_none() {
        access::focused(hwnd, Node::Item(act));
    }
}

/// Reads the stored settings and shows them.
fn reload(hwnd: HWND) {
    let values: BTreeMap<Id, &'static str> = keys::ALL.iter().map(|s| (s.name, store::get(&User, s.name))).collect();
    let was = with(|a| std::mem::replace(&mut a.state.values, values.clone()));
    lists::read_mine();
    // Learning is on where one app alone fixes typos.
    apps_page::read_rules();
    match with(|a| a.page) {
        Some(0) => {
            typing::read_switching();
            // Task Manager may have switched it since.
            let starts = startup::read();
            with(|a| a.state.starts = starts);
        }
        Some(1) => macros_page::read(),
        // Where the keyboard is listed is chosen there.
        Some(2) => typing::read_switching(),
        Some(APPS) => apps_page::read(),
        Some(CONVERT) => convert_page::run(),
        Some(CHECK_PAGE) => check_page::read(),
        Some(ABOUT) => about_page::read(),
        _ => {}
    }
    refresh(hwnd);
    // A switch or a box on the page may have moved with it.
    let shown: Vec<Act> = with(|a| a.hits.iter().map(|h| h.act).collect()).unwrap_or_default();
    for act in shown {
        let before = was.as_ref().and_then(|w| w.get(act.id)).copied();
        if before.is_none() || before == values.get(act.id).copied() {
            continue;
        }
        match act.kind {
            Kind::Toggle => access::toggled(hwnd, act, before != Some("0")),
            Kind::Choice => access::value_changed(hwnd, act),
            _ => {}
        }
    }
}

/// Shows the stored values, and drops an Undo that would put a value back over a newer one.
fn show_stored(hwnd: HWND) {
    let stale = with(|a| a.undo.as_ref().is_some_and(|u| !store::still_saved(&User, u)));
    if stale == Some(true) {
        with(|a| {
            a.undo = None;
            if a.toast.as_ref().is_some_and(|t| t.undo) {
                a.toast = None;
            }
        });
        lost_focus(hwnd);
    }
    reload(hwnd);
    if with(|a| a.sub == Some("learned")) == Some(true) {
        lists::read_learned(hwnd, false);
    }
}

/// The button that had the focus went away with the message: back to the page's name.
fn lost_focus(hwnd: HWND) {
    let page = with(|a| a.focus.is_some_and(|f| f.id == "undo" || f.id == "close-message").then_some(a.page)).flatten();
    if let Some(page) = page {
        focus(hwnd, Act { kind: Kind::Page, id: "page", row: page as u32 }, false);
    }
}

/// Does it while no save from the tray menu runs.
fn in_turn<T>(work: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
    sys::in_turn(2000, work).unwrap_or_else(|| Err(std::io::ErrorKind::TimedOut.into()))
}

/// Switches the tray program's start at sign-in, and says so.
fn start_at_sign_in(hwnd: HWND, act: Act, on: bool) {
    let done = startup::write(on).is_ok();
    with(|a| a.state.starts = startup::read());
    let text = match (done, on) {
        (false, _) => "Không đổi được “Khởi động cùng Windows”: Windows không cho ghi.",
        (_, true) => "Ngó Sen sẽ tự bật khi mở máy.",
        (_, false) => "Ngó Sen sẽ không tự bật khi mở máy. Mở Ngó Sen từ menu Start khi cần.",
    };
    message(hwnd, text, false);
    if done {
        access::toggled(hwnd, act, !on);
    }
}

/// Saves a change and says so with Undo, or why not.
fn change(hwnd: HWND, name: &str, value: &str) {
    let label = words::label(name);
    let saved = in_turn(|| store::save(&mut User, &[(name, value)]));
    let refused = format!("Không lưu được “{label}”: Windows không cho ghi cài đặt.");
    show_saved(hwnd, saved, &format!("Đã lưu “{label}”."), &refused);
}

/// Tells apps of what was saved and shows it with Undo; or says it was refused. True when saved.
fn show_saved(hwnd: HWND, saved: std::io::Result<Vec<Change>>, done: &str, refused: &str) -> bool {
    let ok = saved.is_ok();
    match saved {
        Ok(changes) if changes.is_empty() => {}
        Ok(changes) => {
            let told = tsf::settings_changed();
            with(|a| {
                (a.undo, a.restored) = (Some(changes), None);
                a.state.template.undoable = false;
            });
            message(hwnd, &format!("{done}{}", if told { "" } else { REOPEN }), true);
        }
        Err(_) => {
            let undo = with(|a| a.can_undo()) == Some(true);
            message(hwnd, refused, undo);
        }
    }
    reload(hwnd);
    ok
}

/// Says something over the bottom of the page for a while; `undo`: with the button for it.
fn message(hwnd: HWND, text: &str, undo: bool) {
    let rises = with(|a| {
        let since = match &a.toast {
            Some(t) => t.since,
            None => glides().then(|| a.now()),
        };
        if a.toast.is_none() {
            a.risen = if since.is_some() { 0.0 } else { 1.0 };
        }
        a.toast = Some(Toast { text: text.into(), undo, stays: false, since });
        since.is_some()
    });
    unsafe { SetTimer(hwnd, TIMER_TOAST, 5000, None) };
    refresh(hwnd);
    if rises == Some(true) && !start_moving(hwnd) {
        with(|a| {
            a.risen = 1.0;
            a.toast.as_mut().map(|t| t.since = None)
        });
        refresh(hwnd);
    }
    access::announce(hwnd, text);
}

fn close_message(hwnd: HWND) {
    unsafe { KillTimer(hwnd, TIMER_TOAST) };
    with(|a| a.toast = None);
    lost_focus(hwnd);
    refresh(hwnd);
}

/// The message goes, unless the pointer or the keyboard is on it.
fn message_time(hwnd: HWND) {
    let mut p = POINT { x: 0, y: 0 };
    let over = unsafe {
        GetCursorPos(&mut p);
        let on_us = WindowFromPoint(p) == hwnd;
        ScreenToClient(hwnd, &mut p);
        on_us
    };
    let used = with(|a| {
        over && p.x >= a.view.left && p.y >= a.view.bottom || a.focus.is_some_and(|f| f.id == "undo") && a.ring
    });
    if used != Some(true) {
        close_message(hwnd);
    }
}

fn undo(hwnd: HWND) {
    if with(|a| a.restored.is_some()) == Some(true) {
        return backup_page::undo(hwnd);
    }
    show_stored(hwnd);
    let Some(changes) = with(|a| a.undo.clone()).flatten() else { return };
    // Checked again in the turn: a save from the tray menu may have come in between.
    let done = in_turn(|| {
        let stale = !store::still_saved(&User, &changes);
        if stale { Ok(false) } else { store::undo(&mut User, &changes).map(|()| true) }
    });
    if matches!(done, Ok(false)) {
        return show_stored(hwnd);
    }
    if done.is_err() {
        message(hwnd, "Không hoàn tác được: Windows không cho ghi cài đặt.", true);
        reload(hwnd);
        return;
    }
    let told = tsf::settings_changed();
    let from_button = with(|a| {
        a.undo = None;
        a.state.template.undoable = false;
        a.focus.is_some_and(|f| f.id == "undo")
    }) == Some(true);
    reload(hwnd);
    // From the message's button to what changed, when it is on this page.
    let back = with(|a| a.hits.iter().map(|h| h.act).find(|h| changes.iter().any(|c| c.name == h.id))).flatten();
    if let Some(act) = back.filter(|_| from_button) {
        let ring = with(|a| a.ring).unwrap_or(false);
        focus(hwnd, act, ring);
    }
    if told { close_message(hwnd) } else { message(hwnd, &format!("Đã hoàn tác.{REOPEN}"), false) }
}

fn open_page(hwnd: HWND, page: usize, sub: Option<Id>) {
    // What cannot be saved waits there, and says so.
    if with(|a| a.sub == Some(templates_page::LIST)) == Some(true) {
        templates_page::commit(hwnd, true);
    }
    // What had the focus goes with its page: a key must not reach it any more.
    let from_field = with(|a| {
        (a.page, a.sub, a.scroll, a.hover, a.glide) = (page, sub, 0, None, None);
        // Asked for each time: the words can show what was typed.
        a.state.with_learned = false;
        (a.state.open_app, a.state.added_app) = (None, None);
        a.state.capture = None;
        let was = a.focus.replace(Act { kind: Kind::Page, id: "page", row: page as u32 });
        was.is_some_and(|f| f.kind == Kind::Edit)
    });
    if from_field == Some(true) {
        unsafe { SetFocus(hwnd) };
    }
    if sub == Some("learned") {
        lists::read_learned(hwnd, false);
    }
    reload(hwnd);
    access::changed(hwnd);
    typing::follow(hwnd, page == 0 && sub.is_none());
}

fn act(hwnd: HWND, act: Act) {
    if with(|a| a.works(act)) != Some(true) {
        return;
    }
    match act.kind {
        Kind::Page => open_page(hwnd, act.row as usize, None),
        Kind::Toggle => {
            let on = with(|a| a.state.is_on(act.id)).unwrap_or(false);
            if act.id == VIETNAMESE {
                typing::switch(hwnd, !on);
                refresh(hwnd);
                access::toggled(hwnd, act, on);
            } else if act.id == STARTUP {
                start_at_sign_in(hwnd, act, !on);
            } else if act.id == "Log" {
                check_page::log(hwnd, !on);
            } else {
                change(hwnd, act.id, if on { "0" } else { "1" });
            }
        }
        Kind::Group if act.id == apps::ROW => apps_page::toggle(hwnd, act),
        Kind::Group => {
            with(|a| {
                if !a.state.open.remove(act.id) {
                    a.state.open.insert(act.id);
                }
            });
            refresh(hwnd);
            access::expanded(hwnd, act);
            access::changed(hwnd);
        }
        Kind::Choice => open_choice(hwnd, act),
        Kind::Option => {
            close_popup();
            if act.id == apps::APP {
                return apps_page::add(hwnd, act.row as usize);
            }
            let value = with(|a| a.state.values_of(act.id).get(act.row as usize).copied()).flatten();
            if apps::is_box(act.id) {
                apps_page::pick(hwnd, act.id, act.row as usize);
            } else if matches!(act.id, SWITCH_KEY | SWITCH_STYLE) {
                typing::pick_switching(hwnd, act.id, act.row as usize);
            } else if act.id == MACRO_SCOPE {
                with(|a| a.state.scope = SCOPES[act.row as usize]);
                refresh(hwnd);
            } else if act.id == TEMPLATE_SCOPE {
                templates_page::pick_scope(hwnd, SCOPES[act.row as usize]);
            } else if let Some(value) = value {
                change(hwnd, act.id, value);
            }
            access::picked(hwnd, Act { kind: Kind::Choice, row: 0, ..act });
        }
        Kind::Edit => focus(hwnd, act, false),
        Kind::Radio => welcome::pick(hwnd, act),
        Kind::Push if with(|a| a.welcome.is_some()) == Some(true) => welcome::pushed(hwnd, act.id),
        Kind::Push => pushed(hwnd, act),
        Kind::Check => {
            let was = with(|a| {
                a.state.with_learned = !a.state.with_learned;
                !a.state.with_learned
            }) == Some(true);
            refresh(hwnd);
            access::toggled(hwnd, act, was);
        }
    }
}

fn pushed(hwnd: HWND, act: Act) {
    match act.id {
        "learned" => open_sub(hwnd, 0, "learned"),
        "mine" => open_sub(hwnd, 2, "mine"),
        "back" => back(hwnd),
        "undo" => undo(hwnd),
        "close-message" => close_message(hwnd),
        "hotkey-cancel" => typing::cancel_capture(hwnd),
        "hotkey-use" => typing::use_own(hwnd),
        "word-forget" => lists::forget_word(hwnd, act.row),
        "mine-delete" => lists::delete_mine(hwnd, act.row),
        "mine-add" => lists::add_mine(hwnd),
        "macro-add" => macros_page::save(hwnd),
        "macro-cancel" => macros_page::stop(hwnd),
        "macro-edit" => macros_page::edit(hwnd, act.row),
        "templates" | "template-add" => templates_page::add(hwnd),
        "template-open" => templates_page::pick(hwnd, act.row),
        "template-delete" => templates_page::delete(hwnd),
        "template-drop" => templates_page::drop_changes(hwnd),
        "macro-delete" => macros_page::delete(hwnd, act.row),
        "app-delete" => apps_page::delete(hwnd),
        "import" => macros_page::import(hwnd),
        "export" => macros_page::export(hwnd, None),
        "take-file" => macros_page::take_from_file(hwnd),
        "chat-view" => macros_page::toggle_chat(hwnd),
        "chat-keep" => macros_page::keep_or_expand(hwnd, act.row),
        "backup-file" => backup_page::save(hwnd),
        "restore-file" => backup_page::open(hwnd),
        "recheck" => check_page::recheck(hwnd),
        "keyboard-add" => check_page::add(hwnd),
        "keyboard-remove" => check_page::remove(hwnd),
        "save-log" => check_page::save_log(hwnd),
        "open-folder" => check_page::open_folder(hwnd),
        "copy-info" => check_page::copy_report(hwnd),
        "swap" => convert_page::swap(hwnd),
        "paste" => convert_page::paste(hwnd),
        "clear" => convert_page::clear(hwnd),
        "copy-result" => convert_page::copy(hwnd),
        "download" | "website" | "messenger" | "github" => about_page::open(hwnd, act.id),
        "forget" => ask(hwnd, Some("forget")),
        "dialog-ok" | "dialog-second" => {
            let what = with(|a| a.dialog).flatten();
            ask(hwnd, None);
            match what {
                Some("template-close") => unsafe {
                    DestroyWindow(hwnd);
                },
                Some("forget") => lists::forget_all(hwnd),
                Some("restore-file") => backup_page::restore(hwnd, act.id == "dialog-ok"),
                Some("export") => macros_page::export(hwnd, Some(act.id == "dialog-ok")),
                _ => {}
            }
        }
        "dialog-cancel" => {
            let closing = with(|a| a.dialog == Some("template-close")) == Some(true);
            ask(hwnd, None);
            if closing {
                templates_page::add(hwnd);
            }
        }
        _ => {}
    }
}

fn open_sub(hwnd: HWND, page: usize, sub: Id) {
    // Empty fields each time, as a page newly opened.
    lists::clear_field("find-word");
    lists::clear_field("mine-word");
    open_page(hwnd, page, Some(sub));
    focus(hwnd, push("back"), true);
}

/// Opens the question a button asks first, on Huỷ; or closes it, back to that button.
fn ask(hwnd: HWND, about: Option<Id>) {
    let was = with(|a| std::mem::replace(&mut a.dialog, about)).flatten();
    refresh(hwnd);
    access::changed(hwnd);
    if let Some(button) = about.map(|_| "dialog-cancel").or(was) {
        focus(hwnd, push(button), true);
    }
}

fn back(hwnd: HWND) {
    let Some(Some(sub)) = with(|a| a.sub) else { return };
    let page = with(|a| a.page).unwrap_or(0);
    open_page(hwnd, page, None);
    focus(hwnd, push(sub), true);
}

fn hit(x: i32, y: i32) -> Option<Act> {
    let inside = |r: &RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
    with(|a| a.hits.iter().rev().find(|h| inside(&h.rect) && inside(&h.clip)).map(|h| h.act))?
}

/// Tab and Shift+Tab: the page's name, then the page from top to bottom. A long list is one stop.
fn next(hwnd: HWND, back: bool) {
    let to = with(|a| {
        let mut order = vec![];
        if a.dialog.is_none() && a.welcome.is_none() {
            order.push(Act { kind: Kind::Page, id: "page", row: a.page as u32 });
        }
        for n in if a.dialog.is_some() { &a.dflow } else { &a.flow } {
            match *n {
                // The two choices are one stop, moved in with the arrows.
                Node::Item(act)
                    if act.kind == Kind::Radio && a.welcome.as_ref().is_some_and(|w| w.picked() != act.row) => {}
                Node::Item(act) if a.works(act) => order.push(act),
                Node::List(id) => {
                    if let Some(l) = a.lists.iter().find(|l| l.id == id && !l.shown.is_empty()) {
                        order.push(Act {
                            kind: Kind::Push,
                            id: row_buttons(id)[0].0,
                            row: a.rows_at.get(id).copied().unwrap_or(0).min(l.shown.len() as u32 - 1),
                        });
                    }
                }
                _ => {}
            }
        }
        let same = |x: &Act, f: Act| {
            *x == f
                || list_of(f.id).is_some() && list_of(x.id) == list_of(f.id)
                || x.kind == Kind::Page && f.kind == Kind::Page
        };
        let n = order.len();
        if n == 0 {
            return None;
        }
        let at = a.focus.and_then(|f| order.iter().position(|x| same(x, f)));
        Some(
            order[match at {
                None => 0,
                Some(i) if back => (i + n - 1) % n,
                Some(i) => (i + 1) % n,
            }],
        )
    })
    .flatten();
    if let Some(act) = to {
        focus(hwnd, act, true);
    }
}

fn scroll_bar(hwnd: HWND, of: Bar, to: i32) {
    with(|a| a.glide = None);
    scroll_to(hwnd, of, to);
}

fn scroll_to(hwnd: HWND, of: Bar, to: i32) {
    match of {
        Bar::Page => {
            with(|a| a.scroll = to);
        }
        Bar::List(id) => {
            with(|a| a.lists_at.insert(id, to));
        }
        Bar::Field(id) => {
            if let Some((Some(h), (_, first))) = with(|a| (a.field(id), a.field_lines(id))) {
                unsafe { SendMessageW(h, EM_LINESCROLL, 0, (to - first) as isize) };
            }
        }
    }
    refresh(hwnd);
}

const GLIDE_MS: f32 = 140.0;

/// Whether anything may be seen moving: not when animations are turned off in
/// Windows, nor over Remote Desktop, where each step is sent as a picture.
fn glides() -> bool {
    let mut on = 0i32;
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut _ as _, 0) != 0
            && on != 0
            && GetSystemMetrics(SM_REMOTESESSION) == 0
    }
}

impl App {
    fn scrolled(&self, of: Bar) -> i32 {
        match of {
            Bar::List(id) => self.lists_at.get(id).copied().unwrap_or(0),
            _ => self.scroll,
        }
    }
    /// Where `of` is, or is on its way to.
    fn heading(&self, of: Bar) -> i32 {
        let now = self.scrolled(of);
        self.glide.as_ref().filter(|g| g.of == of && g.at == now).map_or(now, |g| g.to)
    }
}

/// Ends the glide there is; one left for another than `of` arrives at once.
fn end_glide(hwnd: HWND, of: Bar) -> bool {
    let old = with(|a| a.glide.take()).flatten();
    let any = old.is_some();
    if let Some(g) = old.filter(|g| g.of != of && with(|a| a.scrolled(g.of)) == Some(g.at)) {
        scroll_to(hwnd, g.of, g.to);
    }
    any
}

fn glide(hwnd: HWND, of: Bar, to: i32) {
    let timed = end_glide(hwnd, of);
    with(|a| {
        let now = a.scrolled(of);
        a.glide = Some(Glide { of, from: now, to, at: now, start: Instant::now() });
    });
    // Set again at every notch of a fast wheel, it would never come.
    if !timed && unsafe { SetTimer(hwnd, TIMER_GLIDE, USER_TIMER_MINIMUM, None) } == 0 {
        scroll_bar(hwnd, of, to);
    }
}

fn glide_on(hwnd: HWND) {
    let step = with(|a| {
        let g = a.glide.take()?;
        if a.dialog.is_some() || a.scrolled(g.of) != g.at {
            return None;
        }
        let left = 1.0 - (g.start.elapsed().as_secs_f32() * 1000.0 / GLIDE_MS).min(1.0);
        let at = g.to - ((g.to - g.from) as f32 * left.powi(3)).round() as i32;
        let (of, moved) = (g.of, at != g.at);
        if left > 0.0 {
            a.glide = Some(Glide { at, ..g });
        }
        moved.then_some((of, at))
    })
    .flatten();
    if let Some((of, at)) = step {
        scroll_to(hwnd, of, at);
    }
    if with(|a| a.glide.is_some()) != Some(true) {
        unsafe { KillTimer(hwnd, TIMER_GLIDE) };
    }
}

fn start_moving(hwnd: HWND) -> bool {
    if with(|a| a.moves) != Some(true) {
        let set = unsafe { SetTimer(hwnd, TIMER_MOVE, USER_TIMER_MINIMUM, None) } != 0;
        with(|a| a.moves = set);
        return set;
    }
    true
}

/// After a painting, which is where a switch is seen to be turned.
fn follow_knobs(hwnd: HWND) {
    let moving = with(|a| a.knobs.values().any(Knob::moving)) == Some(true);
    if moving && !start_moving(hwnd) {
        with(|a| a.knobs.clear());
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }
}

/// The next picture of what is moving besides a scroll.
fn move_on(hwnd: HWND) {
    let (moving, rises) = with(|a| {
        let now = a.now();
        a.knobs.values_mut().for_each(|k| k.settle(now));
        let since = a.toast.as_ref().and_then(|t| t.since);
        if let (Some(since), Some(t)) = (since, &mut a.toast) {
            // From the first picture on: saving may have taken a while.
            let since = if a.risen == 0.0 { *t.since.insert(now) } else { since };
            a.risen = eased(now.saturating_sub(since), MOVE).max(0.01);
            t.since = t.since.filter(|_| a.risen < 1.0);
            // The fields the bar covers are cut with it, in one picture.
            a.placed = i32::MIN;
        }
        (a.risen < 1.0 && since.is_some() || a.knobs.values().any(Knob::moving), since.is_some())
    })
    .unwrap_or_default();
    if !moving {
        unsafe { KillTimer(hwnd, TIMER_MOVE) };
        with(|a| a.moves = false);
    }
    if rises {
        refresh(hwnd);
    } else {
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }
}

/// The wheel moves the list under the pointer first, then the page.
fn wheel(hwnd: HWND, x: i32, y: i32, step: i32) {
    if popup::popup_wheel(step) {
        return;
    }
    let of = with(|a| {
        if a.dialog.is_some() {
            return None;
        }
        let by = (step as f32 * a.scale * 0.8) as i32;
        let b = a
            .bars
            .iter()
            .rev()
            .find(|b| b.of != Bar::Page && x >= b.area.left && x < b.area.right && y >= b.area.top && y < b.area.bottom)
            .copied();
        match b.map(|b| (b, b.of)) {
            Some((b, Bar::List(id))) => {
                let now = a.heading(Bar::List(id));
                let to = (now - by).clamp(0, b.all - b.seen);
                if to != now {
                    return Some((b.of, to));
                }
            }
            Some((b, Bar::Field(id))) => {
                let now = a.field_lines(id).1;
                let to = (now - step.signum() * 3).clamp(0, b.all - b.seen);
                if to != now {
                    return Some((b.of, to));
                }
            }
            _ => {}
        }
        let to = (a.heading(Bar::Page) - by).clamp(0, (a.height - a.view.bottom).max(0));
        Some((Bar::Page, to))
    });
    if let Some(Some((of, to))) = of {
        close_popup();
        // A touchpad sends small steps, which are smooth as they are.
        if step.abs() >= 120 && !matches!(of, Bar::Field(_)) && glides() {
            glide(hwnd, of, to);
        } else {
            end_glide(hwnd, of);
            scroll_to(hwnd, of, to);
        }
    }
}

fn key(hwnd: HWND, vk: u16) {
    let Some((focus_, page, view, scroll, height)) = with(|a| (a.focus, a.page, a.view.bottom, a.scroll, a.height))
    else {
        return;
    };
    let to_scroll = match vk {
        VK_PRIOR => Some(scroll - view * 9 / 10),
        VK_NEXT => Some(scroll + view * 9 / 10),
        VK_HOME => Some(0),
        VK_END => Some(height),
        _ => None,
    };
    if vk == VK_ESCAPE && with(|a| a.welcome.is_some()) == Some(true) {
        unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        return;
    }
    if vk == VK_ESCAPE {
        return if with(|a| a.dialog.is_some()) == Some(true) { act(hwnd, push("dialog-cancel")) } else { back(hwnd) };
    }
    let Some(f) = focus_ else {
        if let Some(to) = to_scroll {
            scroll_bar(hwnd, Bar::Page, to);
        }
        return;
    };
    if let Some((id, n)) = with(|a| a.list_with(f).map(|l| (l.id, l.shown.len() as u32))).flatten() {
        let row = match vk {
            VK_DOWN => f.row + 1,
            VK_UP => f.row.saturating_sub(1),
            VK_NEXT => f.row + 6,
            VK_PRIOR => f.row.saturating_sub(6),
            VK_HOME => 0,
            VK_END => n,
            _ => f.row,
        };
        let b = row_buttons(id);
        let at = b.iter().position(|b| b.0 == f.id).unwrap_or(0);
        let col = match vk {
            VK_LEFT => at.saturating_sub(1),
            VK_RIGHT => (at + 1).min(b.len() - 1),
            _ => at,
        };
        let to = Act { id: b[col].0, row: row.min(n - 1), ..f };
        if to != f && id == templates_page::LIST {
            with(|a| a.ring = true);
            return templates_page::pick(hwnd, to.row);
        }
        if to != f {
            return focus(hwnd, to, true);
        }
    }
    match (vk, f.kind) {
        // Enter answers, as in any dialog.
        (VK_RETURN, Kind::Radio) => act(hwnd, push(welcome::DONE_BUTTON)),
        (VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT, Kind::Radio) => {
            if with(|a| a.works(f)) == Some(true) {
                welcome::other(hwnd, f)
            }
        }
        (VK_SPACE | VK_RETURN, _) => {
            with(|a| a.ring = true);
            act(hwnd, f)
        }
        (VK_UP | VK_DOWN, Kind::Page) => {
            let to = if vk == VK_UP { page.saturating_sub(1) } else { (page + 1).min(PAGES.len() - 1) };
            open_page(hwnd, to, None);
            focus(hwnd, Act { row: to as u32, ..f }, true);
        }
        (VK_UP | VK_DOWN, Kind::Choice) if f.id == apps::APP => act(hwnd, f),
        (VK_UP | VK_DOWN, Kind::Choice) if with(|a| a.works(f)) == Some(true) => {
            let (now, items) = with(|a| (a.state.picked(f.id), a.state.choices(f.id).len())).unwrap_or((0, 1));
            let to = if vk == VK_UP { now.saturating_sub(1) } else { (now + 1).min(items - 1) };
            if to != now {
                act(hwnd, Act { kind: Kind::Option, id: f.id, row: to as u32 });
            }
        }
        _ => {
            if let Some(to) = to_scroll {
                scroll_bar(hwnd, Bar::Page, to)
            }
        }
    }
}

fn dress(hwnd: HWND) {
    if let Some((dark, fields)) = with(|a| {
        a.choose_look();
        (a.look.dark, a.fields.clone())
    }) {
        unsafe {
            let on = dark as i32;
            // 20 since Windows 10 2004, 19 before.
            if DwmSetWindowAttribute(hwnd, 20, &on as *const _ as _, 4) < 0 {
                DwmSetWindowAttribute(hwnd, 19, &on as *const _ as _, 4);
            }
            for (_, h) in fields {
                InvalidateRect(h, null(), 1);
            }
        }
    }
    close_popup();
    refresh(hwnd);
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut r: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut r);
                if r.right > 0 && r.bottom > 0 {
                    with(|app| {
                        // Made for this paint only, so the window keeps no picture of itself.
                        let Some(mut c) = Canvas::new(dc, r.right, r.bottom) else { return };
                        layout(app, &mut c, true);
                        BitBlt(dc, 0, 0, r.right, r.bottom, c.dc, 0, 0, SRCCOPY);
                    });
                }
                EndPaint(hwnd, &ps);
                follow_knobs(hwnd);
                0
            }
            WM_ERASEBKGND => 1,
            WM_GETOBJECT => access::answer(hwnd, wp, lp).unwrap_or_else(|| DefWindowProcW(hwnd, msg, wp, lp)),
            LATER => {
                // Only what was asked for here, and not when its row holds something else by now.
                let a = with(|a| {
                    let (act, key) = (!a.later.is_empty()).then(|| a.later.remove(0))?;
                    let there = a.hits.iter().any(|h| h.act == act);
                    (there && a.key_of(act) == key).then_some(act)
                })
                .flatten();
                if let Some(a) = a {
                    focus(hwnd, a, false);
                    act(hwnd, a);
                }
                0
            }
            WM_SIZE => {
                close_popup();
                refresh(hwnd);
                0
            }
            WM_ENTERSIZEMOVE | WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN => {
                close_popup();
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_ACTIVATE => {
                if wp & 0xffff == 0 {
                    close_popup();
                    return 0;
                }
                // Back to the field that had the focus, which Windows does not do for a plain window.
                let field = with(|a| a.focus.filter(|f| f.kind == Kind::Edit).and_then(|f| a.field(f.id))).flatten();
                SetFocus(field.unwrap_or(hwnd));
                // The tray menu may have changed a setting: it says so when it saves, and this covers
                // a save from before this window.
                show_stored(hwnd);
                typing::refresh_state(hwnd);
                0
            }
            CHANGED => {
                show_stored(hwnd);
                0
            }
            DONE => {
                lists::done(hwnd);
                0
            }
            CHECK => {
                open_page(hwnd, CHECK_PAGE, None);
                0
            }
            typing::STATE => {
                typing::told(hwnd, wp != 0, lp);
                0
            }
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                dress(hwnd);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_GETMINMAXINFO if with(|a| a.welcome.is_none()) == Some(true) => {
                let s = GetDpiForWindow(hwnd).max(96) as i32;
                // At large scaling a small screen's work area is below the least size.
                let work = work_area(hwnd);
                let least = POINT {
                    x: (640 * s / 96).min(work.right - work.left),
                    y: (480 * s / 96).min(work.bottom - work.top),
                };
                (*(lp as *mut MINMAXINFO)).ptMinTrackSize = least;
                0
            }
            WM_DPICHANGED => {
                let scale = (wp & 0xffff) as f32 / 96.0;
                // The old fonts go only once no field uses them.
                let old = with(|a| {
                    a.scale = scale;
                    a.measured.clear();
                    for i in std::mem::replace(&mut a.icons, choice_icons(scale)) {
                        DestroyIcon(i);
                    }
                    std::mem::replace(&mut a.fonts, fonts(scale))
                });
                let set = with(|a| {
                    a.fields
                        .iter()
                        .map(|f| (f.1, if f.0 == "try" { a.fonts.field } else { a.fonts.body }))
                        .collect::<Vec<_>>()
                });
                for (h, f) in set.unwrap_or_default() {
                    SendMessageW(h, WM_SETFONT, f as _, 1);
                }
                drop(old);
                let r = &*(lp as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                refresh(hwnd);
                0
            }
            WM_TIMER => {
                if wp == TIMER_TOAST {
                    message_time(hwnd)
                } else if wp == TIMER_GLIDE {
                    glide_on(hwnd)
                } else if wp == TIMER_MOVE {
                    move_on(hwnd)
                } else if wp == TIMER_FIX {
                    check_page::slow(hwnd)
                } else {
                    typing::timer(hwnd, wp)
                }
                0
            }
            WM_MOUSEWHEEL => {
                let mut p = POINT { x, y };
                ScreenToClient(hwnd, &mut p);
                wheel(hwnd, p.x, p.y, (wp >> 16) as i16 as i32);
                0
            }
            WM_MOUSEMOVE => {
                let drag = with(|a| {
                    a.drag.and_then(|(of, from, at)| a.bars.iter().find(|b| b.of == of).map(|b| (*b, from, at)))
                })
                .flatten();
                if let Some((b, from, at)) = drag {
                    let room = b.area.bottom - b.area.top - (b.thumb.bottom - b.thumb.top);
                    let to = (at + (y - from) * (b.all - b.seen) / room.max(1)).clamp(0, b.all - b.seen);
                    scroll_bar(hwnd, b.of, to);
                    return 0;
                }
                let h = hit(x, y);
                if with(|a| std::mem::replace(&mut a.hover, h) != h) == Some(true) {
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_SETCURSOR if (lp & 0xffff) as u32 == HTCLIENT && wp as HWND == hwnd => {
                let hand = with(|a| a.hover.is_some_and(|h| h.kind != Kind::Edit && a.works(h))) == Some(true);
                SetCursor(LoadCursorW(null_mut(), if hand { IDC_HAND } else { IDC_ARROW }));
                1
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                if with(|a| a.drag.take().is_some()) == Some(true) {
                    ReleaseCapture();
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_XBUTTONUP => {
                if (wp >> 16) as u16 == XBUTTON1 {
                    back(hwnd);
                }
                1
            }
            WM_LBUTTONDBLCLK if lists::open_row(hwnd, x, y) => 0,
            // The second click of two is one more on a button or a switch.
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                with(|a| a.glide = None);
                if close_popup() {
                    return 0;
                }
                let on_bar = with(|a| {
                    let b = a
                        .bars
                        .iter()
                        .rev()
                        .find(|b| {
                            x >= b.thumb.left - 4 && x < b.thumb.right + 4 && y >= b.thumb.top && y < b.thumb.bottom
                        })?
                        .of;
                    let at = match b {
                        Bar::Page => a.scroll,
                        Bar::List(id) => a.lists_at.get(id).copied().unwrap_or(0),
                        Bar::Field(id) => a.field_lines(id).1,
                    };
                    a.drag = Some((b, y, at));
                    Some(b)
                });
                if on_bar.flatten().is_some() {
                    SetCapture(hwnd);
                    return 0;
                }
                if let Some(h) = hit(x, y).filter(|h| with(|a| a.works(*h)) == Some(true)) {
                    focus(hwnd, h, false);
                    if h.kind != Kind::Edit {
                        act(hwnd, h);
                    }
                }
                0
            }
            // Whoever gives the window the focus means the field that had it.
            WM_SETFOCUS => {
                if let Some(f) =
                    with(|a| a.focus.filter(|f| f.kind == Kind::Edit).and_then(|f| a.field(f.id))).flatten()
                {
                    SetFocus(f);
                }
                0
            }
            // Held down, the key that answers would go on to close what the window says next.
            WM_KEYDOWN
                if lp >> 30 & 1 == 1
                    && matches!(wp as u16, VK_RETURN | VK_SPACE | VK_ESCAPE)
                    && with(|a| a.welcome.is_some()) == Some(true) =>
            {
                0
            }
            WM_KEYDOWN => {
                key(hwnd, wp as u16);
                0
            }
            WM_SYSKEYDOWN if wp as u16 == VK_DOWN => {
                if let Some(Some(f)) = with(|a| a.focus.filter(|f| f.kind == Kind::Choice)) {
                    act(hwnd, f);
                }
                0
            }
            WM_COMMAND => {
                let (code, h) = ((wp >> 16) as u32, lp as HWND);
                let id = with(|a| a.fields.iter().find(|f| f.1 == h).map(|f| f.0)).flatten();
                if let Some(id) = id {
                    let act = Act { kind: Kind::Edit, id, row: 0 };
                    match code {
                        EN_SETFOCUS => {
                            with(|a| a.focus = Some(act));
                            InvalidateRect(hwnd, null(), 0);
                        }
                        EN_KILLFOCUS => {
                            if matches!(id, "template-key" | "template-text") {
                                templates_page::commit(hwnd, false);
                            }
                            InvalidateRect(hwnd, null(), 0);
                        }
                        EN_CHANGE => {
                            lists::typed(id);
                            if id == "source" {
                                convert_page::run();
                            }
                            refresh(hwnd);
                        }
                        EN_VSCROLL => refresh(hwnd),
                        _ => {}
                    }
                }
                0
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                let Some((k, brush)) = with(|a| (a.look, a.brush)) else { return DefWindowProcW(hwnd, msg, wp, lp) };
                SetTextColor(wp as HDC, colorref(k.ink));
                SetBkColor(wp as HDC, colorref(k.field));
                brush as LRESULT
            }
            // Signing out: what can be saved is.
            WM_QUERYENDSESSION => {
                templates_page::commit(hwnd, false);
                1
            }
            WM_CLOSE if with(|a| a.welcome.is_some()) == Some(true) => {
                if welcome::may_close(hwnd) {
                    DefWindowProcW(hwnd, msg, wp, lp)
                } else {
                    0
                }
            }
            WM_CLOSE => {
                let asked = with(|a| a.dialog == Some("template-close")) == Some(true);
                if asked || templates_page::commit(hwnd, false) {
                    return DefWindowProcW(hwnd, msg, wp, lp);
                }
                ask(hwnd, Some("template-close"));
                0
            }
            WM_DESTROY => {
                access::gone(hwnd);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn work_area(hwnd: HWND) -> RECT {
    unsafe {
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
        info.rcWork
    }
}

/// Turns the signals of other processes into messages for the window.
fn listen(hwnd: HWND) {
    let signals = [(sys::changed_name(), CHANGED), (sys::check_name(), CHECK)];
    let (events, messages): (Vec<_>, Vec<_>) =
        signals.iter().filter_map(|(name, m)| Some((sys::event(name)?, *m))).unzip();
    // Without them the window still shows new values when activated.
    if events.is_empty() {
        return;
    }
    let handles: Vec<usize> = events.iter().map(|e| e.0 as usize).collect();
    // Held for as long as the window lives: the process ends with it.
    std::mem::forget(events);
    let hwnd = hwnd as usize;
    let _ = std::thread::Builder::new().stack_size(64 * 1024).spawn(move || {
        let handles: Vec<HANDLE> = handles.into_iter().map(|h| h as HANDLE).collect();
        loop {
            let n = unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE) } as usize;
            let Some(message) = messages.get(n) else { return };
            unsafe { PostMessageW(hwnd as HWND, *message, 0, 0) };
        }
    });
}

/// Brings the window already open to the front; the one of a version before this has only its title.
fn show_other() {
    unsafe {
        let mut other = FindWindowW(CLASS, null());
        if other.is_null() {
            other = FindWindowW(null(), wide(words::TITLE).as_ptr());
        }
        if other.is_null() {
            return;
        }
        if IsIconic(other) != 0 {
            ShowWindow(other, SW_RESTORE);
        }
        SetForegroundWindow(other);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Open {
    Settings,
    /// On the page that checks the machine.
    Check,
    /// Only the question of a first install.
    Welcome,
}

pub fn open(what: Open) {
    let check = what == Open::Check;
    // Also when the user is first to open the settings: setup counts on the question being asked.
    let asks = !check && checks::to_ask();
    if what == Open::Welcome && !asks {
        return;
    }

    sys::start_tray();
    unsafe {
        let single = CreateMutexW(null(), 1, wide(&sys::single_name()).as_ptr());
        if !single.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            if check {
                sys::signal(&sys::check_name());
            }
            show_other();
            return;
        }
        sys::ensure_folder();
        start_com();
        let instance = GetModuleHandleW(null());
        let small =
            |m| LoadImageW(instance as _, 1 as _, IMAGE_ICON, GetSystemMetrics(m), GetSystemMetrics(m), 0) as HICON;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(proc),
            hInstance: instance as _,
            lpszClassName: CLASS,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: small(SM_CXICON),
            hIconSm: small(SM_CXSMICON),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&class);
        let list = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(popup::popup_proc),
            hInstance: instance as _,
            lpszClassName: w!("NgoSenSettingsList"),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&list);
        let hwnd = CreateWindowExW(
            0,
            CLASS,
            wide(words::TITLE).as_ptr(),
            if asks { WS_CAPTION | WS_SYSMENU } else { WS_OVERLAPPEDWINDOW } | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            800,
            600,
            null_mut(),
            null_mut(),
            instance as _,
            null(),
        );
        assert!(!hwnd.is_null(), "no window");
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let zero: RECT = std::mem::zeroed();
        let state = State { open: [FIRST_GROUP].into(), windows10: sys::windows10(), vietnamese_windows: crate::checks::vietnamese_windows(), ..State::default() };
        APP.with(|a| {
            *a.borrow_mut() = Some(App {
                state,
                welcome: asks.then(welcome::Welcome::new),
                typing: Default::default(),
                look: LIGHT,
                hc: false,
                scale,
                page: 0,
                sub: None,
                scroll: 0,
                placed: 0,
                glide: None,
                height: 0,
                view: zero,
                reading: 0,
                forgetting_word: false,
                later: vec![],
                hits: vec![],
                places: vec![],
                bars: vec![],
                texts: vec![],
                flow: vec![],
                dflow: vec![],
                lists: vec![],
                lists_at: BTreeMap::new(),
                rows_at: BTreeMap::new(),
                measured: BTreeMap::new(),
                hover: None,
                focus: None,
                ring: false,
                drag: None,
                fonts: fonts(scale),
                fields: vec![],
                brush: null_mut(),
                icons: choice_icons(scale),
                popup: None,
                dialog: None,
                dialog_laying: false,
                dialog_at: zero,
                toast: None,
                risen: 1.0,
                knobs: BTreeMap::new(),
                knobs_of: Default::default(),
                knobs_before: BTreeMap::new(),
                moves: false,
                born: Instant::now(),
                undo: None,
                restored: None,
                to_restore: None,
                restores: 0,
            })
        });
        typing::allow(hwnd);
        let work = work_area(hwnd);
        let fit = |v: i32, room: i32| ((v as f32 * scale) as i32).min(room);
        let (w, h) = (fit(1056, work.right - work.left), fit(800, work.bottom - work.top));
        let (x, y) = ((work.left + work.right - w) / 2, (work.top + work.bottom - h) / 2);
        SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER);
        dress(hwnd);
        if asks {
            welcome::fit(hwnd);
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            focus(hwnd, welcome::first_focus(), false);
        } else {
            open_page(hwnd, if check { CHECK_PAGE } else { 0 }, None);
            ShowWindow(hwnd, SW_SHOW);
            listen(hwnd);
        }
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            if matches!(m.message, WM_KEYDOWN | WM_SYSKEYDOWN) && with(|a| a.popup.is_some()) == Some(true) {
                popup_key(hwnd, m.wParam as u16);
                continue;
            }
            if with(|a| a.state.capture.is_some()) == Some(true) && typing::capture_key(hwnd, &m) {
                continue;
            }
            if m.message == WM_KEYDOWN && m.wParam == VK_TAB as usize {
                next(hwnd, GetKeyState(VK_SHIFT as _) < 0);
                continue;
            }
            // Ctrl+Z undoes the last saved change even after its message is gone. A text field with
            // typing to undo keeps the key.
            let down = |k: u16| GetKeyState(k as _) < 0;
            if m.message == WM_KEYDOWN
                && m.wParam == 'Z' as usize
                && down(VK_CONTROL)
                && !down(VK_SHIFT)
                && !down(VK_MENU)
                && with(|a| a.can_undo()) == Some(true)
                && !templates_page::holds_undo(m.hwnd)
                && (m.hwnd == hwnd || SendMessageW(m.hwnd, EM_CANUNDO, 0, 0) == 0)
            {
                undo(hwnd);
                continue;
            }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}
