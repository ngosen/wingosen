//! The V button in the taskbar's input indicator. Windows switches between
//! Vietnamese and English with its own keyboards (ENG/VIE), so the button
//! only shows Ngó Sen is on; either click opens a small menu. Listed under
//! English, it shows and switches Ngó Sen's own V / E.
use windows::Win32::Foundation::{E_INVALIDARG, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Ole::{CONNECT_E_ADVISELIMIT, CONNECT_E_CANNOTCONNECT, CONNECT_E_NOCONNECTION};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, GetFocus};
use windows::Win32::UI::TextServices::{
    GUID_LBI_INPUTMODE, ITfLangBarItem_Impl, ITfLangBarItemButton, ITfLangBarItemButton_Impl, ITfLangBarItemSink,
    ITfMenu, ITfSource_Impl, TF_LANGBARITEMINFO, TF_LBI_CLK_LEFT, TF_LBI_CLK_RIGHT, TF_LBI_ICON, TF_LBI_TEXT, TF_LBI_TOOLTIP,
    TF_LBI_STYLE_BTN_BUTTON, TF_LBI_STYLE_BTN_MENU, TF_LBI_STYLE_SHOWNINTRAY,
    TF_LBMENUF_CHECKED, TF_LBMENUF_RADIOCHECKED, TF_LBMENUF_SEPARATOR, TF_LBMENUF_SUBMENU, TfLBIClick,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuRadioItem, CreateIcon, CreateIconFromResourceEx, GA_PARENT, GetAncestor, GetDesktopWindow, GetWindowThreadProcessId, CreatePopupMenu, DestroyMenu, GetSystemMetrics, HICON,
    KillTimer, LR_DEFAULTCOLOR, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MESSAGEBOX_STYLE, MF_BYCOMMAND, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MessageBoxW, PostMessageW, SM_CXSMICON, SetForegroundWindow, SetTimer, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_NULL,
};
use windows_core::{BSTR, GUID, HSTRING, IUnknown, Interface, PCWSTR, Ref, Result, implement, w};

use crate::sta::Sta;
use crate::tray::Command;
use crate::{CLSID_WINGOSEN, config, guard};

const MENU_ABOUT: u32 = 2;
const MENU_SETTINGS: u32 = 3;
const MENU_MACROS: u32 = 4;
const MENU_CAPITALS: u32 = 5;
const MENU_CAP_MACROS: u32 = 6;
const MENU_RESTORE: u32 = 8;
const MENU_DICTIONARY: u32 = 9;
const MENU_SAVE_LOG: u32 = 7;
const MENU_EXIT: u32 = 10;
const MENU_UPDATE: u32 = 11;
/// "Kiểu gõ" items: this plus the input method's place in the list.
const MENU_METHOD: u32 = 100;
/// After the input methods, which run from MENU_METHOD.
const MENU_CHARSET: u32 = 200;

/// Cookie handed out for the one sink TSF advises.
const SINK_COOKIE: u32 = 1;

const SIZES: [i32; 6] = [16, 20, 24, 32, 40, 48];

/// CreateIconFromResourceEx wants its buffer DWORD-aligned; include_bytes!
/// promises no alignment.
#[repr(C, align(4))]
struct Aligned<B: ?Sized>(B);

macro_rules! aligned {
    ($path:expr) => {{
        static A: &Aligned<[u8]> = &Aligned(*include_bytes!($path));
        &A.0
    }};
}

macro_rules! icon_set {
    ($name:literal) => {
        [
            aligned!(concat!("../icons/", $name, "-16.png")),
            aligned!(concat!("../icons/", $name, "-20.png")),
            aligned!(concat!("../icons/", $name, "-24.png")),
            aligned!(concat!("../icons/", $name, "-32.png")),
            aligned!(concat!("../icons/", $name, "-40.png")),
            aligned!(concat!("../icons/", $name, "-48.png")),
        ]
    };
}

// Ngo Sen's colour logos, the default.
static V_COLOUR: [&[u8]; 6] = icon_set!("v");
// Plain letters (TrayIcon=letters), one colour as Windows draws its own.
static V_WHITE: [&[u8]; 6] = icon_set!("v-white");
static V_BLACK: [&[u8]; 6] = icon_set!("v-black");
// The UniKey style's own mode is English.
static E_COLOUR: [&[u8]; 6] = icon_set!("e");
static E_WHITE: [&[u8]; 6] = icon_set!("e-white");
static E_BLACK: [&[u8]; 6] = icon_set!("e-black");
// With an orange dot while a legacy output charset is on.
static V_COLOUR_LEGACY: [&[u8]; 6] = icon_set!("v-legacy");
static V_WHITE_LEGACY: [&[u8]; 6] = icon_set!("v-white-legacy");
static V_BLACK_LEGACY: [&[u8]; 6] = icon_set!("v-black-legacy");

thread_local! {
    static ENGLISH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What the button shows in this thread.
pub fn set_english(english: bool) {
    ENGLISH.set(english);
}

#[implement(ITfLangBarItemButton, windows::Win32::UI::TextServices::ITfSource, Agile = false)]
pub struct ModeButton {
    state: Sta<State>,
}

struct State {
    sink: Option<ITfLangBarItemSink>,
    /// The window of the field being typed in, to hold the menu; cleared
    /// when the text service stops so the two do not keep each other alive.
    window: Option<Box<dyn Fn() -> Option<HWND>>>,
    /// Switches V / E without the background program; cleared as well.
    switch: Option<std::rc::Rc<dyn Fn()>>,
    detached: bool,
    /// Drawn empty: the tray icon shows V / E.
    blank: bool,
}

impl ModeButton {
    pub fn new(window: Box<dyn Fn() -> Option<HWND>>, switch: std::rc::Rc<dyn Fn()>, blank: bool) -> Self {
        let state = State { sink: None, window: Some(window), switch: Some(switch), detached: false, blank };
        Self { state: Sta::new(state) }
    }

    pub fn set_blank(&self, blank: bool) {
        if std::mem::replace(&mut self.state.borrow_mut().blank, blank) != blank {
            self.redraw_icon();
        }
    }

    /// Asks the taskbar for the icon again, after TrayIcon changed.
    pub fn redraw_icon(&self) {
        let sink = self.state.borrow().sink.clone();
        let updated = sink.map(|sink| unsafe { sink.OnUpdate(TF_LBI_ICON | TF_LBI_TEXT | TF_LBI_TOOLTIP) });
        config::detail(&format!("button: icon redrawn, update {updated:?}"));
    }

    pub fn detach(&self) {
        let mut st = self.state.borrow_mut();
        st.window = None;
        st.switch = None;
        st.sink = None;
        st.detached = true;
    }

    fn select(&self, id: u32) {
        match id {
            MENU_ABOUT => show_about_later(),
            MENU_SETTINGS => run_settings(&[]),
            // The settings app flips it: two quick clicks give two flips.
            MENU_MACROS => run_settings(&["--menu-toggle", "Macros"]),
            MENU_CAPITALS => run_settings(&["--menu-toggle", "BothCapitals"]),
            MENU_CAP_MACROS => run_settings(&["--menu-toggle", "CapitalizeMacros"]),
            MENU_RESTORE => run_settings(&["--menu-toggle", "AutoNonVnRestore"]),
            MENU_DICTIONARY => run_settings(&["--menu-toggle", "EnableDictionary"]),
            MENU_SAVE_LOG => save_log(),
            MENU_EXIT => crate::tray::tell_command(Command::Exit),
            MENU_UPDATE => crate::tray::tell_command(Command::Update),
            id if id >= MENU_CHARSET => {
                if let Some(name) = wingosen_typing::OUTPUT_CHARSETS.get((id - MENU_CHARSET) as usize) {
                    run_settings(&["--menu-set", "OutputCharset", name]);
                }
            }
            id if id >= MENU_METHOD => {
                if let Some(name) = wingosen_typing::offered_input_methods(config::input_method()).nth((id - MENU_METHOD) as usize) {
                    run_settings(&["--menu-set", "InputMethod", name]);
                }
            }
            _ => {}
        }
    }

    /// Windows 11 no longer asks for the menu (InitMenu); a click shows it
    /// here instead.
    fn popup_menu(&self, pt: &POINT) {
        // The taskbar has the focus now, so this thread's active window is
        // gone; the focused field's window is still known to TSF.
        let window = self.state.borrow_mut().window.take();
        let found = window.as_ref().and_then(|f| f());
        {
            let mut st = self.state.borrow_mut();
            if !st.detached {
                st.window = window;
            }
        }
        let me = unsafe { GetCurrentThreadId() };
        let own = |w: HWND| !w.0.is_null() && unsafe { GetWindowThreadProcessId(w, None) } == me;
        let owner = [found, Some(unsafe { GetActiveWindow() }), Some(unsafe { GetFocus() })]
            .into_iter()
            .flatten()
            .find(|&w| own(w))
            .map(highest_own_window);
        let Some(owner) = owner else {
            config::log("menu: no window to hold it");
            return;
        };
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
        unsafe {
            let items = crate::tray::menu_items().filter(|_| crate::tray::under_english() && !sandboxed());
            if let Some(Some(newer)) = &items {
                let _ = AppendMenuW(menu, MF_STRING, MENU_UPDATE as usize, &HSTRING::from(format!("Đã có bản {newer}, tải về…")));
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            // An app container can neither save a setting nor start the window.
            if !sandboxed() {
                if let Ok(methods) = CreatePopupMenu() {
                    let current = config::input_method();
                    let mut checked = None;
                    for (i, name) in wingosen_typing::offered_input_methods(current).enumerate() {
                        let id = MENU_METHOD + i as u32;
                        let _ = AppendMenuW(methods, MF_STRING, id as usize, &HSTRING::from(name));
                        if name == current {
                            checked = Some(id);
                        }
                    }
                    if let Some(id) = checked {
                        let _ = CheckMenuRadioItem(methods, MENU_METHOD, id, id, MF_BYCOMMAND.0);
                    }
                    // Once attached, DestroyMenu below takes the submenu with it.
                    if AppendMenuW(menu, MF_POPUP, methods.0 as usize, &HSTRING::from(method_label())).is_err() {
                        let _ = DestroyMenu(methods);
                    }
                }
                if let Ok(charsets) = CreatePopupMenu() {
                    let current = config::output_charset();
                    for (i, name) in wingosen_typing::OUTPUT_CHARSETS.iter().enumerate() {
                        let id = MENU_CHARSET + i as u32;
                        let _ = AppendMenuW(charsets, MF_STRING, id as usize, &HSTRING::from(*name));
                        if *name == current {
                            let _ = CheckMenuRadioItem(charsets, MENU_CHARSET, id, id, MF_BYCOMMAND.0);
                        }
                    }
                    // The menu says which charset is on, as it is easy to forget.
                    let label = HSTRING::from(charset_label(current));
                    if AppendMenuW(menu, MF_POPUP, charsets.0 as usize, &label).is_err() {
                        let _ = DestroyMenu(charsets);
                    }
                }
                let macros = if config::macros_on() { MF_STRING | MF_CHECKED } else { MF_STRING };
                let _ = AppendMenuW(menu, macros, MENU_MACROS as usize, w!("Gõ tắt"));
                let cap_macros = if config::capitalize_macros_on() { MF_STRING | MF_CHECKED } else { MF_STRING };
                let _ = AppendMenuW(menu, cap_macros, MENU_CAP_MACROS as usize, w!("Viết hoa theo chữ tắt"));
                let capitals = if config::capital_options().any() { MF_STRING | MF_CHECKED } else { MF_STRING };
                let _ = AppendMenuW(menu, capitals, MENU_CAPITALS as usize, w!("Tự viết hoa"));
                let restore = if config::restore_on() { MF_STRING | MF_CHECKED } else { MF_STRING };
                let _ = AppendMenuW(menu, restore, MENU_RESTORE as usize, w!("Giữ nguyên từ không phải tiếng Việt"));
                let dictionary = if config::dictionary_on() { MF_STRING | MF_CHECKED } else { MF_STRING };
                let _ = AppendMenuW(menu, dictionary, MENU_DICTIONARY as usize, w!("Chữ của tôi"));
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = AppendMenuW(menu, MF_STRING, MENU_SETTINGS as usize, w!("Cài đặt…"));
            }
            let _ = AppendMenuW(menu, MF_STRING, MENU_SAVE_LOG as usize, w!("Lưu nhật ký gõ"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_ABOUT as usize, w!("Giới thiệu Ngó Sen"));
            if items.is_some() {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT as usize, w!("Thoát Ngó Sen"));
            }
            // Without it the menu stays open after a click elsewhere.
            let _ = SetForegroundWindow(owner);
            let id = TrackPopupMenuEx(
                menu,
                (TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON).0,
                pt.x,
                pt.y,
                owner,
                None,
            );
            let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
            let err = windows::Win32::Foundation::GetLastError();
            config::detail(&format!("menu: owner {:?}, closed with {} ({err:?})", owner.0, id.0));
            if id.0 > 0 {
                self.select(id.0 as u32);
            }
        }
    }
}

impl ITfLangBarItem_Impl for ModeButton_Impl {
    fn GetInfo(&self, info: *mut TF_LANGBARITEMINFO) -> Result<()> {
        guard("GetInfo", || {
            let Some(info) = (unsafe { info.as_mut() }) else { return Err(E_INVALIDARG.into()) };
            info.clsidService = CLSID_WINGOSEN;
            info.guidItem = GUID_LBI_INPUTMODE;
            info.dwStyle = TF_LBI_STYLE_BTN_BUTTON | TF_LBI_STYLE_BTN_MENU | TF_LBI_STYLE_SHOWNINTRAY;
            info.ulSort = 0;
            info.szDescription = [0; 32];
            for (d, s) in info.szDescription.iter_mut().zip("Ngó Sen".encode_utf16()) {
                *d = s;
            }
            Ok(())
        })
    }

    fn GetStatus(&self) -> Result<u32> {
        Ok(0)
    }

    fn Show(&self, _show: windows_core::BOOL) -> Result<()> {
        Ok(())
    }

    fn GetTooltipString(&self) -> Result<BSTR> {
        // Names a legacy charset too, for those who read the button's text.
        guard("GetTooltipString", || {
            if ENGLISH.get() {
                return Ok(BSTR::from("Ngó Sen, đang gõ tiếng Anh"));
            }
            if config::app_off() {
                return Ok(BSTR::from("Ngó Sen, luôn tắt ở app này"));
            }
            if let Some(own) = config::own_rule().and_then(|r| r.charset).filter(|_| !config::console_host()) {
                return Ok(BSTR::from(format!("Ngó Sen, bảng mã {own} ở app này")));
            }
            Ok(match config::output_charset() {
                "Unicode" => BSTR::from("Ngó Sen"),
                legacy if config::console_host() => BSTR::from(format!("Ngó Sen, Unicode ở dòng lệnh ({legacy} ở app khác)")),
                legacy => BSTR::from(format!("Ngó Sen, bảng mã {legacy}")),
            })
        })
    }
}

/// An icon with nothing in it. The caller owns and destroys it.
fn empty_icon() -> Result<HICON> {
    // One bit a pixel: a set mask bit over a zero colour bit leaves the taskbar as it is.
    let (mask, colour) = ([0xFFu8; 32], [0u8; 32]);
    unsafe { CreateIcon(None, 16, 16, 1, 1, mask.as_ptr(), colour.as_ptr()) }
}

impl ITfLangBarItemButton_Impl for ModeButton_Impl {
    fn OnClick(&self, click: TfLBIClick, pt: &POINT, _area: *const RECT) -> Result<()> {
        guard("OnClick", || {
            config::detail(&format!("button: click {} at {},{}", click.0, pt.x, pt.y));
            if click != TF_LBI_CLK_LEFT && click != TF_LBI_CLK_RIGHT {
                return Ok(());
            }
            // Under English the button stands in for the icon, and answers as it does. The menu
            // stays the app's own: Windows shows an X while the program is in front.
            if click == TF_LBI_CLK_LEFT && crate::tray::under_english() && !self.state.borrow().blank {
                if crate::tray::tell_click() {
                    return Ok(());
                }
                // An app container may not find a program that runs, and would leave it behind.
                let switch = self.state.borrow().switch.clone().filter(|_| !sandboxed());
                if let Some(switch) = switch {
                    switch();
                    return Ok(());
                }
            }
            self.popup_menu(pt);
            Ok(())
        })
    }

    fn InitMenu(&self, menu: Ref<ITfMenu>) -> Result<()> {
        guard("InitMenu", || {
            let Some(menu) = menu.as_ref() else { return Ok(()) };
            let add = |id: u32, flags: u32, text: &str| {
                let text: Vec<u16> = text.encode_utf16().collect();
                unsafe { menu.AddMenuItem(id, flags, HBITMAP::default(), HBITMAP::default(), &text, std::ptr::null_mut()) }
            };
            if !sandboxed() {
                let name: Vec<u16> = method_label().encode_utf16().collect();
                let mut sub = None;
                unsafe {
                    menu.AddMenuItem(0, TF_LBMENUF_SUBMENU, HBITMAP::default(), HBITMAP::default(), &name, &mut sub)?
                };
                if let Some(sub) = sub {
                    let current = config::input_method();
                    for (i, m) in wingosen_typing::offered_input_methods(current).enumerate() {
                        let flags = if m == current { TF_LBMENUF_RADIOCHECKED } else { 0 };
                        let text: Vec<u16> = m.encode_utf16().collect();
                        unsafe {
                            sub.AddMenuItem(
                                MENU_METHOD + i as u32,
                                flags,
                                HBITMAP::default(),
                                HBITMAP::default(),
                                &text,
                                std::ptr::null_mut(),
                            )?
                        };
                    }
                }
                let current = config::output_charset();
                let name: Vec<u16> = charset_label(current).encode_utf16().collect();
                let mut sub = None;
                unsafe {
                    menu.AddMenuItem(0, TF_LBMENUF_SUBMENU, HBITMAP::default(), HBITMAP::default(), &name, &mut sub)?
                };
                if let Some(sub) = sub {
                    for (i, c) in wingosen_typing::OUTPUT_CHARSETS.iter().enumerate() {
                        let flags = if *c == current { TF_LBMENUF_RADIOCHECKED } else { 0 };
                        let text: Vec<u16> = c.encode_utf16().collect();
                        unsafe {
                            sub.AddMenuItem(
                                MENU_CHARSET + i as u32,
                                flags,
                                HBITMAP::default(),
                                HBITMAP::default(),
                                &text,
                                std::ptr::null_mut(),
                            )?
                        };
                    }
                }
                add(MENU_MACROS, if config::macros_on() { TF_LBMENUF_CHECKED } else { 0 }, "Gõ tắt")?;
                add(MENU_CAP_MACROS, if config::capitalize_macros_on() { TF_LBMENUF_CHECKED } else { 0 }, "Viết hoa theo chữ tắt")?;
                add(MENU_CAPITALS, if config::capital_options().any() { TF_LBMENUF_CHECKED } else { 0 }, "Tự viết hoa")?;
                add(MENU_RESTORE, if config::restore_on() { TF_LBMENUF_CHECKED } else { 0 }, "Giữ nguyên từ không phải tiếng Việt")?;
                add(MENU_DICTIONARY, if config::dictionary_on() { TF_LBMENUF_CHECKED } else { 0 }, "Chữ của tôi")?;
                add(0, TF_LBMENUF_SEPARATOR, "")?;
                add(MENU_SETTINGS, 0, "Cài đặt…")?;
            }
            add(MENU_SAVE_LOG, 0, "Lưu nhật ký gõ")?;
            add(MENU_ABOUT, 0, "Giới thiệu Ngó Sen")?;
            Ok(())
        })
    }

    fn OnMenuSelect(&self, id: u32) -> Result<()> {
        guard("OnMenuSelect", || {
            self.select(id);
            Ok(())
        })
    }

    fn GetIcon(&self) -> Result<HICON> {
        guard("GetIcon", || {
            if self.state.borrow().blank {
                return empty_icon();
            }
            // The app's own charset, else the saved one, as the tray shows it, even in a console.
            let own = config::own_rule().and_then(|r| r.charset);
            let legacy = own.unwrap_or_else(config::output_charset) != "Unicode";
            let set = match (config::tray_letters(), light_taskbar(), legacy) {
                (false, ..) if ENGLISH.get() => &E_COLOUR,
                (true, false, _) if ENGLISH.get() => &E_WHITE,
                (true, true, _) if ENGLISH.get() => &E_BLACK,
                (false, _, false) => &V_COLOUR,
                (false, _, true) => &V_COLOUR_LEGACY,
                (true, false, false) => &V_WHITE,
                (true, false, true) => &V_WHITE_LEGACY,
                (true, true, false) => &V_BLACK,
                (true, true, true) => &V_BLACK_LEGACY,
            };
            let want = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
            let i = SIZES.iter().position(|&s| s >= want).unwrap_or(SIZES.len() - 1);
            let size = SIZES[i];
            // The caller owns and destroys the icon.
            let icon = unsafe { CreateIconFromResourceEx(set[i], true, 0x0003_0000, size, size, LR_DEFAULTCOLOR) };
            config::detail(&format!("button: icon {size}px: {}", icon.is_ok()));
            icon
        })
    }

    fn GetText(&self) -> Result<BSTR> {
        guard("GetText", || Ok(BSTR::from(if ENGLISH.get() { "Tiếng Anh" } else { "Tiếng Việt" })))
    }
}

impl ITfSource_Impl for ModeButton_Impl {
    fn AdviseSink(&self, riid: *const GUID, unknown: Ref<IUnknown>) -> Result<u32> {
        guard("AdviseSink", || {
            if unsafe { riid.as_ref() } != Some(&ITfLangBarItemSink::IID) {
                return Err(CONNECT_E_CANNOTCONNECT.into());
            }
            if self.state.borrow().sink.is_some() {
                return Err(CONNECT_E_ADVISELIMIT.into());
            }
            let sink: ITfLangBarItemSink = unknown.ok()?.cast()?;
            // QueryInterface may have re-entered and advised another sink.
            let mut st = self.state.borrow_mut();
            if st.sink.is_some() {
                return Err(CONNECT_E_ADVISELIMIT.into());
            }
            st.sink = Some(sink);
            drop(st);
            config::detail("button: sink advised");
            Ok(SINK_COOKIE)
        })
    }

    fn UnadviseSink(&self, cookie: u32) -> Result<()> {
        guard("UnadviseSink", || {
            if cookie != SINK_COOKIE {
                return Err(CONNECT_E_NOCONNECTION.into());
            }
            self.state.borrow_mut().sink = None;
            Ok(())
        })
    }
}

/// Whether the taskbar is light, so the icon must be black.
fn light_taskbar() -> bool {
    let mut value = 0u32;
    let mut size = 4u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    // Unset: Windows 10 before 1903, whose taskbar is dark.
    rc.is_ok() && value == 1
}

/// The menu closes on an outside click only when held by a top-level
/// window, but it must belong to this thread: Windows 11 Notepad runs its
/// frame and its text field on different threads (ERROR_INVALID_PARAMETER).
fn highest_own_window(mut hwnd: HWND) -> HWND {
    let me = unsafe { GetCurrentThreadId() };
    loop {
        let parent = unsafe { GetAncestor(hwnd, GA_PARENT) };
        if parent.0.is_null() || parent == unsafe { GetDesktopWindow() } {
            return hwnd;
        }
        if unsafe { GetWindowThreadProcessId(parent, None) } != me {
            return hwnd;
        }
        hwnd = parent;
    }
}

/// Whether this process runs in an app container (Start search): it may
/// not start another program, so the menu leaves the settings out there
/// (measured 2026-12-09).
pub(crate) fn sandboxed() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TokenIsAppContainer};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let mut value = 0u32;
    let mut len = 0u32;
    let ok = unsafe {
        GetTokenInformation(token, TokenIsAppContainer, Some((&mut value as *mut u32).cast()), 4, &mut len)
    }
    .is_ok();
    unsafe {
        let _ = CloseHandle(token);
    }
    ok && value != 0
}

/// Whether this process runs with administrator rights (an app opened with
/// "Run as administrator"): it then leaves the user's learned files alone,
/// as an elevated writer in a folder the user controls could be pointed at
/// other files.
pub(crate) fn elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TokenElevation};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        // Unknown: taken as elevated, so nothing is written.
        return true;
    }
    let mut value = 0u32;
    let mut len = 0u32;
    let ok = unsafe {
        GetTokenInformation(token, TokenElevation, Some((&mut value as *mut u32).cast()), 4, &mut len)
    }
    .is_ok();
    unsafe {
        let _ = CloseHandle(token);
    }
    !ok || value != 0
}

/// The 64-bit Program Files folder, from the machine's registry: a host's
/// environment may lack or replace ProgramW6432.
fn program_files_64() -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY, RegGetValueW};
    use windows_core::w;
    let mut buf = [0u16; 512];
    let mut size = std::mem::size_of_val(&buf) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion"),
            w!("ProgramFilesDir"),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if rc.is_err() {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Starts the settings window installed next to this DLL; a window already
/// open comes to the front instead (the window sees to that). With
/// "--menu-set <name> <value>" or "--menu-toggle <name>" it saves one
/// setting without a window, tells every app to read it, and says so when it
/// cannot. The menu saves through it rather than here: in a
/// packaged app (Notepad) Windows keeps registry writes in the package's own
/// copy, where they would hide later changes from that app, while the
/// window, started from it, runs outside the package (measured 2026-12-12).
fn run_settings(args: &[&str]) {
    match start_program("NgoSen.Settings.exe", args) {
        Ok(()) => {}
        Err(None) => {
            crate::config::log("settings window not found");
            show_message_later("Không tìm thấy chương trình Cài đặt của Ngó Sen. Hãy cài lại Ngó Sen.");
        }
        Err(Some(e)) => {
            config::log(&format!("menu: settings window did not start: {e:?}"));
            // Some hosts forbid child processes (Office can).
            show_message_later(if args.is_empty() {
                "Không mở được cửa sổ Cài đặt của Ngó Sen từ ứng dụng này."
            } else {
                "Không lưu được từ ứng dụng này. Hãy đổi trong cửa sổ Cài đặt của Ngó Sen."
            });
        }
    }
}

/// "Lưu nhật ký gõ": the background program gathers every app's log and
/// shows the file. When it is not running, it is started for this save only.
fn save_log() {
    if crate::tray::ask_to_save_log() {
        return;
    }
    // An app container may not find the program's window, nor start it.
    if sandboxed() {
        show_message_later("Không lưu được nhật ký gõ từ ứng dụng này. Hãy chọn Lưu nhật ký gõ ở biểu tượng Ngó Sen cạnh đồng hồ.");
        return;
    }
    if let Err(e) = start_program("ngosen-tray.exe", &["--save-log"]) {
        config::log(&format!("menu: typing log not saved, program did not start: {e:?}"));
        show_message_later("Không lưu được nhật ký gõ: chương trình nền của Ngó Sen không chạy. Hãy cài lại Ngó Sen.");
    }
}

/// Starts `name`, installed beside the 64-bit DLL, with `args`. Err(None)
/// when it is not found.
fn start_program(name: &str, args: &[&str]) -> std::result::Result<(), Option<windows_core::Error>> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
    use windows::Win32::System::Threading::{
        CreateProcessW, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW,
    };
    let mut buf = [0u16; 1024];
    let n = unsafe { GetModuleFileNameW(Some(crate::module().into()), &mut buf) } as usize;
    let dll = String::from_utf16_lossy(&buf[..n]);
    let Some(dir) = std::path::Path::new(&dll).parent() else { return Err(None) };
    let mut exe = dir.join(name);
    if !exe.exists()
        && let Some(pf64) = program_files_64()
    {
        exe = std::path::Path::new(&pf64).join("NgoSen").join(name);
    }
    if !exe.exists() {
        return Err(None);
    }
    let app: Vec<u16> = exe.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
    let mut line = format!("\"{}\"", exe.display());
    for arg in args {
        // Fixed names and values from this DLL: no quotes inside.
        line.push_str(&format!(" \"{arg}\""));
    }
    let mut cmd: Vec<u16> = line.encode_utf16().chain([0]).collect();
    let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    let started = unsafe {
        CreateProcessW(
            windows_core::PCWSTR(app.as_ptr()),
            Some(windows_core::PWSTR(cmd.as_mut_ptr())),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            None,
            &si,
            &mut pi,
        )
    };
    started.map_err(Some)?;
    unsafe {
        let _ = CloseHandle(pi.hProcess);
        let _ = CloseHandle(pi.hThread);
    }
    Ok(())
}

/// The click comes from the taskbar through a call that waits for it to
/// return; the box is shown once that call is done.
fn show_about_later() {
    show_later(
        format!("Ngó Sen {}\n\nBộ gõ tiếng Việt cho Windows.\nWin+Space: đổi Việt/Anh. Chọn phím khác trong Cài đặt.", env!("CARGO_PKG_VERSION")),
        MB_ICONINFORMATION,
    );
}

fn show_message_later(text: &str) {
    show_later(text.to_string(), MB_ICONWARNING);
}

/// Shows a message box once the menu has closed.
fn show_later(text: String, icon: MESSAGEBOX_STYLE) {
    thread_local!(static PENDING: std::cell::RefCell<Option<(String, MESSAGEBOX_STYLE)>> = const { std::cell::RefCell::new(None) });
    unsafe extern "system" fn fire(_hwnd: HWND, _msg: u32, id: usize, _time: u32) {
        unsafe {
            let _ = KillTimer(None, id);
        }
        let Some((text, icon)) = PENDING.with(|p| p.borrow_mut().take()) else { return };
        unsafe {
            MessageBoxW(None, &HSTRING::from(text), w!("Ngó Sen"), MB_OK | icon | MB_SETFOREGROUND);
        }
    }
    PENDING.with(|p| *p.borrow_mut() = Some((text, icon)));
    unsafe {
        SetTimer(None, 0, 10, Some(fire));
    }
}

/// The input method submenu's label. The check mark stays on the one for all
/// apps, which the menu changes; an app with its own says so here.
fn method_label() -> String {
    let saved = config::input_method();
    match config::own_rule().and_then(|r| r.method).filter(|own| *own != saved) {
        Some(own) => format!("Kiểu gõ: {own} ở app này ({saved} ở app khác)"),
        None => "Kiểu gõ".into(),
    }
}

/// The charset submenu's label: the charset this app types in. A console
/// types Unicode whatever is saved; the check mark stays on the saved one.
fn charset_label(saved: &str) -> String {
    let own = config::own_rule().and_then(|r| r.charset).filter(|own| *own != saved);
    if let Some(own) = own.filter(|_| !config::console_host()) {
        format!("Bảng mã: {own} ở app này ({saved} ở app khác)")
    } else if config::console_host() && saved != "Unicode" {
        format!("Bảng mã: Unicode ở dòng lệnh ({saved} ở app khác)")
    } else {
        format!("Bảng mã: {saved}")
    }
}
