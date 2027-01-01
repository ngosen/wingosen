//! Reaching the text of apps that only speak IMM32 (Notepad++, Electron).
//! TSF gives those apps a transitory context: a stand-in that holds only what
//! the input method is composing, never the document. The app's window still
//! answers IMM requests, and messages sent to it edit its text.

use std::mem::size_of;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetFocus, GetKeyState, KEYEVENTF_EXTENDEDKEY, MAPVK_VK_TO_VSC, MapVirtualKeyW, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_CAPITAL, VK_LBUTTON, VK_LEFT, VK_LWIN, VK_MBUTTON, VK_MENU, VK_PACKET, VK_RBUTTON, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT,
    VK_SPACE,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::core::{BOOL, PCWSTR, w};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSOR_SUPPRESSED, CURSORINFO, EnumChildWindows, EnumThreadWindows, GA_ROOT, GUITHREADINFO, GetAncestor, GetParent, GetWindowRect, GetCursorInfo, GetGUIThreadInfo, InternalGetWindowText,
    IsWindowVisible, GW_OWNER, GetMessageExtraInfo, GetPropW, GetWindow, IsWindowUnicode,
    GWL_STYLE, GetClassNameW, GetWindowLongW, PostMessageW, SendMessageW, WM_CHAR, WM_CLEAR, WM_GETTEXT, WM_GETTEXTLENGTH, WM_KEYDOWN,
    WM_KEYUP,
};

const WM_IME_REQUEST: u32 = 0x0288;
const IMR_CONFIRMRECONVERTSTRING: usize = 0x0005;
const IMR_DOCUMENTFEED: usize = 0x0007;
const EM_GETSEL: u32 = 0x00B0;
const EM_SETSEL: u32 = 0x00B1;
const EM_REPLACESEL: u32 = 0x00C2;
const EM_GETLIMITTEXT: u32 = 0x00D5;
const ES_PASSWORD: i32 = 0x0020;
const ES_READONLY: i32 = 0x0800;
const ES_UPPERCASE: i32 = 0x0008;
const ES_LOWERCASE: i32 = 0x0010;
const ES_NUMBER: i32 = 0x2000;
const ES_AUTOVSCROLL: i32 = 0x0040;
const WS_VSCROLL_BIT: i32 = 0x0020_0000;
const ES_MULTILINE: i32 = 0x0004;

/// RECONVERTSTRING from imm.h. Offsets of the composition and target are in
/// bytes from the start of the string; lengths are in UTF-16 units.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ReconvertString {
    size: u32,
    version: u32,
    str_len: u32,
    str_offset: u32,
    comp_str_len: u32,
    comp_str_offset: u32,
    target_str_len: u32,
    target_str_offset: u32,
}

const HEADER: usize = size_of::<ReconvertString>();

/// The text an app reports around its caret (usually the current line).
pub struct Feed {
    text: Vec<u16>,
    /// The start of the selection, where there is one.
    caret: usize,
    /// UTF-16 units selected after the caret, which typing replaces. Only
    /// Edit controls report them.
    selected: usize,
    /// Read from a standard Edit control rather than a document feed.
    edit_control: bool,
}

impl Feed {
    pub fn before(&self) -> String {
        String::from_utf16_lossy(&self.text[..self.caret])
    }

    /// The same text with `before` in front of the caret.
    pub fn with_before(mut self, before: &str) -> Self {
        let caret = before.encode_utf16().count();
        self.text.splice(..self.caret, before.encode_utf16());
        self.caret = caret;
        self
    }

    pub fn is_edit_control(&self) -> bool {
        self.edit_control
    }

    /// The caret, in UTF-16 units into `text`.
    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The text after the caret; good only from an Edit control, see `char_after`.
    pub fn after(&self) -> String {
        String::from_utf16_lossy(&self.text[self.caret + self.selected..])
    }

    /// The character after the caret. Some feeds keep stale text there
    /// (VS Code), so it is only good for leaving a word alone.
    pub fn char_after(&self) -> Option<char> {
        char::decode_utf16(self.text[self.caret + self.selected..].iter().copied()).next()?.ok()
    }

    pub fn has_selection(&self) -> bool {
        self.selected > 0
    }
}

/// The window with the keyboard focus on this (the app's UI) thread.
pub fn focus() -> Option<HWND> {
    let hwnd = unsafe { GetFocus() };
    (!hwnd.is_invalid()).then_some(hwnd)
}

/// Whether this thread's app has hidden the mouse pointer and has no text
/// caret, as a game being played.
pub fn plays() -> bool {
    pointer_hidden() && no_caret()
}

fn pointer_hidden() -> bool {
    let mut pointer = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
    if unsafe { GetCursorInfo(&mut pointer) }.is_err()
        // Hidden while a finger or a pen is used, by Windows.
        || pointer.flags == CURSOR_SUPPRESSED
        || (pointer.flags == CURSOR_SHOWING && !pointer.hCursor.is_invalid())
    {
        return false;
    }
    true
}

/// Whether this thread's app shows no text caret of Windows'.
pub fn no_caret() -> bool {
    let mut thread = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(GetCurrentThreadId(), &mut thread) }.is_ok() && thread.hwndCaret.is_invalid()
}

/// Whether Windows shows the composition in a box of its own, as it does for
/// a window that draws none itself.
pub fn composition_box_shown() -> bool {
    unsafe extern "system" fn look(hwnd: HWND, found: LPARAM) -> BOOL {
        let mut class = [0u16; 32];
        let n = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        let shown = matches!(class.as_str(), "CiceroUIWndFrame" | "MSCTFIME Composition")
            && unsafe { IsWindowVisible(hwnd) }.as_bool();
        if shown {
            unsafe { *(found.0 as *mut bool) = true };
        }
        (!shown).into()
    }
    let mut found = false;
    let _ = unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(look), LPARAM(&raw mut found as isize)) };
    found
}

/// Whether the window belongs to Java (AWT and Swing: SunAwtFrame and kin).
pub fn is_java(hwnd: HWND) -> bool {
    let mut class = [0u16; 16];
    let n = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
    String::from_utf16_lossy(&class[..n]).starts_with("SunAwt")
}

/// Whether the window belongs to Chromium: Chrome, Edge and other browsers,
/// Electron apps and WebView2 hosts (Chrome_WidgetWin_1,
/// Chrome_RenderWidgetHostHWND).
pub fn is_chromium(hwnd: HWND) -> bool {
    let mut class = [0u16; 32];
    let n = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
    String::from_utf16_lossy(&class[..n]).starts_with("Chrome_")
}

/// Whether the window belongs to Firefox or an app built on it (Thunderbird,
/// LibreWolf, Zen): MozillaWindowClass and kin.
pub fn is_mozilla(hwnd: HWND) -> bool {
    let mut class = [0u16; 32];
    let n = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
    String::from_utf16_lossy(&class[..n]).starts_with("Mozilla")
}

/// Whether a screen point is outside the web pages in the browser window
/// `hwnd` is part of. Chromium keeps a child window over each page (Chrome
/// 159). False when there is none to go by.
pub fn outside_web_pages(hwnd: HWND, at: POINT) -> bool {
    struct Look {
        at: POINT,
        pages: usize,
        inside: bool,
    }
    unsafe extern "system" fn look(hwnd: HWND, l: LPARAM) -> BOOL {
        let look = unsafe { &mut *(l.0 as *mut Look) };
        let mut class = [0u16; 32];
        let n = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
        let mut page = RECT::default();
        if String::from_utf16_lossy(&class[..n]) == "Chrome_RenderWidgetHostHWND"
            && unsafe { IsWindowVisible(hwnd) }.as_bool()
            && unsafe { GetWindowRect(hwnd, &mut page) }.is_ok()
        {
            look.pages += 1;
            look.inside |= (page.left..page.right).contains(&look.at.x) && (page.top..page.bottom).contains(&look.at.y);
        }
        true.into()
    }
    let mut found = Look { at, pages: 0, inside: false };
    let _ = unsafe { EnumChildWindows(Some(GetAncestor(hwnd, GA_ROOT)), Some(look), LPARAM(&raw mut found as isize)) };
    found.pages > 0 && !found.inside
}

/// Whether the window is a popup owned by another: in a browser, a bar of
/// its own such as Edge's find bar (style 0x96000000, owned by the browser
/// window; measured on Windows 11), not the window pages and the address
/// bar are in.
pub fn is_owned_popup(hwnd: HWND) -> bool {
    const WS_POPUP: u32 = 0x8000_0000;
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    style & WS_POPUP != 0 && unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok_and(|o| !o.is_invalid())
}

const SCI_BEGINUNDOACTION: u32 = 2078;
const SCI_ENDUNDOACTION: u32 = 2079;
const SCI_GETOVERTYPE: u32 = 2187;
const SCI_GETSELECTIONS: u32 = 2570;
const SCI_GETSELECTIONEMPTY: u32 = 2650;
const SCI_AUTOCACTIVE: u32 = 2102;
const SCI_GETCODEPAGE: u32 = 2137;
const SCI_REPLACESEL: u32 = 2170;
const SCI_DELETEBACKNOTLINE: u32 = 2344;
const SCI_GETDOCPOINTER: u32 = 2357;
const SCI_GETSELECTIONNCARETVIRTUALSPACE: u32 = 2581;
const SCI_GETCURRENTPOS: u32 = 2008;
const SCI_LINEFROMPOSITION: u32 = 2166;
const SCI_GETSTYLEAT: u32 = 2010;
const SCI_GETSELECTIONMODE: u32 = 2423;
const SC_SEL_STREAM: isize = 0;
const SCI_STYLEGETCHANGEABLE: u32 = 2492;
const SCI_STYLEGETVISIBLE: u32 = 2491;
const SCI_POSITIONBEFORE: u32 = 2417;
const SCI_GETREADONLY: u32 = 2140;
const SC_CP_UTF8: isize = 65001;

/// Whether the window is a Scintilla editor (Notepad++ and others).
pub fn is_scintilla(hwnd: HWND) -> bool {
    let mut class = [0u16; 16];
    let n = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
    String::from_utf16_lossy(&class[..n]) == "Scintilla"
}

/// For a Scintilla editor: one caret, nothing selected, not in virtual
/// space (past the line end, where deleting eats spaces, not letters), not
/// overtyping, no completion list open (the separator may pick from it), a
/// UTF-8 document. Its document feed shows none of these; characters sent
/// otherwise would go to every caret or overwrite text on the right, and
/// `scintilla_replace_before` sends UTF-8.
pub fn scintilla_plain_caret(hwnd: HWND) -> bool {
    let ask = |msg: u32| unsafe { SendMessageW(hwnd, msg, None, None) }.0;
    is_scintilla(hwnd)
        && ask(SCI_GETCODEPAGE) == SC_CP_UTF8
        && ask(SCI_AUTOCACTIVE) == 0
        && ask(SCI_GETOVERTYPE) == 0
        && ask(SCI_GETSELECTIONS) == 1
        && ask(SCI_GETSELECTIONEMPTY) != 0
        // REPLACESEL would leave column selection mode, typing would not.
        && ask(SCI_GETSELECTIONMODE) == SC_SEL_STREAM
        && unsafe { SendMessageW(hwnd, SCI_GETSELECTIONNCARETVIRTUALSPACE, Some(WPARAM(0)), None) }.0 == 0
}

/// Where a Scintilla editor's caret is: its document (Notepad++ swaps
/// documents in one window when its tab changes) and line (the document
/// feed shows only the caret's line). None for other windows.
pub fn scintilla_place(hwnd: HWND) -> Option<(isize, isize)> {
    if !is_scintilla(hwnd) {
        return None;
    }
    unsafe {
        let document = SendMessageW(hwnd, SCI_GETDOCPOINTER, None, None).0;
        let pos = SendMessageW(hwnd, SCI_GETCURRENTPOS, None, None).0;
        let line = SendMessageW(hwnd, SCI_LINEFROMPOSITION, Some(WPARAM(pos as usize)), None).0;
        Some((document, line))
    }
}

/// A Scintilla editor's document and exact caret position. None for other
/// windows.
pub fn scintilla_caret(hwnd: HWND) -> Option<(isize, isize)> {
    if !is_scintilla(hwnd) {
        return None;
    }
    unsafe {
        let document = SendMessageW(hwnd, SCI_GETDOCPOINTER, None, None).0;
        let pos = SendMessageW(hwnd, SCI_GETCURRENTPOS, None, None).0;
        Some((document, pos))
    }
}

/// Where the caret is, exactly: a Scintilla editor's document and position,
/// or an Edit control's UTF-16 offset (document 0). None with a selection in
/// an Edit control, and in other windows.
pub fn window_caret(hwnd: HWND) -> Option<(isize, isize)> {
    if let Some(caret) = scintilla_caret(hwnd) {
        return Some(caret);
    }
    if !is_edit_class(hwnd) {
        return None;
    }
    let (mut start, mut end) = (0u32, 0u32);
    unsafe {
        SendMessageW(
            hwnd,
            EM_GETSEL,
            Some(WPARAM(&mut start as *mut u32 as usize)),
            Some(LPARAM(&mut end as *mut u32 as isize)),
        )
    };
    (start == end).then_some((0, end as isize))
}

/// Deletes `chars` characters before a Scintilla editor's caret and inserts
/// `text` there, as editor commands rather than keys: Backspace runs
/// whatever the editor binds to it (Shift+Backspace), and both commands are
/// recorded into a macro relative to the caret.
pub fn scintilla_replace_before(hwnd: HWND, chars: usize, text: &str) {
    let mut utf8 = text.as_bytes().to_vec();
    utf8.push(0);
    unsafe {
        for _ in 0..chars {
            SendMessageW(hwnd, SCI_DELETEBACKNOTLINE, None, None);
        }
        SendMessageW(hwnd, SCI_REPLACESEL, None, Some(LPARAM(utf8.as_ptr() as isize)));
    }
}

/// Whether the `chars` characters before a Scintilla editor's caret can be
/// deleted: the document is writable and none is styled as not changeable
/// or invisible (deletion skips both).
pub fn scintilla_changeable(hwnd: HWND, chars: usize) -> bool {
    let send = |msg: u32, w: usize| unsafe { SendMessageW(hwnd, msg, Some(WPARAM(w)), None) }.0;
    if send(SCI_GETREADONLY, 0) != 0 {
        return false;
    }
    let end = send(SCI_GETCURRENTPOS, 0).max(0) as usize;
    let mut start = end;
    for _ in 0..chars {
        start = send(SCI_POSITIONBEFORE, start).max(0) as usize;
    }
    (start..end).all(|pos| {
        // GETSTYLEAT, not GETSTYLEINDEXAT: Notepad++ 8.4's Scintilla lacks
        // the latter. It returns a signed char.
        let style = send(SCI_GETSTYLEAT, pos) as usize & 0xFF;
        send(SCI_STYLEGETCHANGEABLE, style) != 0 && send(SCI_STYLEGETVISIBLE, style) != 0
    })
}

/// Groups a Scintilla editor's edits into one undo step.
pub fn scintilla_undo_group(hwnd: HWND, begin: bool) {
    let msg = if begin { SCI_BEGINUNDOACTION } else { SCI_ENDUNDOACTION };
    unsafe { SendMessageW(hwnd, msg, None, None) };
}

/// Whether the window answers a document feed request at all.
pub fn answers_feed(hwnd: HWND) -> bool {
    let size = unsafe { SendMessageW(hwnd, WM_IME_REQUEST, Some(WPARAM(IMR_DOCUMENTFEED)), None) }.0;
    size >= HEADER as isize
}

/// Asks the app for the text around its caret (IMR_DOCUMENTFEED). None when
/// the app does not answer or the answer does not add up.
pub fn document_feed(hwnd: HWND) -> Option<Feed> {
    // An Edit control is read and edited as one, even one that answers the
    // feed: its rewrites go through EM_REPLACESEL.
    if is_edit_class(hwnd) {
        return edit_control_feed(hwnd);
    }
    let size = unsafe { SendMessageW(hwnd, WM_IME_REQUEST, Some(WPARAM(IMR_DOCUMENTFEED)), None) }.0;
    if size < HEADER as isize || size > 1 << 20 {
        return edit_control_feed(hwnd);
    }
    // u64 storage keeps the header aligned.
    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
    let rs = buf.as_mut_ptr() as *mut ReconvertString;
    unsafe { (*rs).size = size as u32 };
    let got = unsafe {
        SendMessageW(hwnd, WM_IME_REQUEST, Some(WPARAM(IMR_DOCUMENTFEED)), Some(LPARAM(rs as isize)))
    };
    if got.0 == 0 {
        return None;
    }
    let h = unsafe { *rs };
    // Positions only, never the text.
    crate::config::detail(&format!(
        "feed: size {size}, str len {} at {}, comp len {} at {}, target len {} at {}",
        h.str_len, h.str_offset, h.comp_str_len, h.comp_str_offset, h.target_str_len, h.target_str_offset
    ));
    let start = h.str_offset as usize;
    let len = h.str_len as usize;
    let caret = h.comp_str_offset as usize / 2;
    if start < HEADER || start > size as usize || len > (size as usize - start) / 2 || caret > len || h.comp_str_len != 0 {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts((rs as *const u8).add(start), len * 2) };
    let text: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    Some(Feed { text, caret, selected: 0, edit_control: false })
}

/// The text a window reports with its document feed and what of it stands
/// before the composition, None with none open. For Excel's cell editor: its
/// text is right, but where the caret is only while a word is composed.
pub fn feed_text(hwnd: HWND) -> Option<(String, Option<String>)> {
    let size = unsafe { SendMessageW(hwnd, WM_IME_REQUEST, Some(WPARAM(IMR_DOCUMENTFEED)), None) }.0;
    if size < HEADER as isize || size > 1 << 20 {
        return None;
    }
    // u64 storage keeps the header aligned.
    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
    let rs = buf.as_mut_ptr() as *mut ReconvertString;
    unsafe { (*rs).size = size as u32 };
    let got = unsafe { SendMessageW(hwnd, WM_IME_REQUEST, Some(WPARAM(IMR_DOCUMENTFEED)), Some(LPARAM(rs as isize))) };
    let h = unsafe { *rs };
    let (start, len) = (h.str_offset as usize, h.str_len as usize);
    if got.0 == 0 || start < HEADER || start > size as usize || len > (size as usize - start) / 2 {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts((rs as *const u8).add(start), len * 2) };
    let text: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    let at = h.comp_str_offset as usize / 2;
    let before = (h.comp_str_len > 0 && at <= len).then(|| String::from_utf16_lossy(&text[..at]));
    Some((String::from_utf16_lossy(&text), before))
}

/// Whether the window is Excel's cell grid, cell editor or formula bar, not
/// one of its dialogs.
pub fn is_excel_cell(hwnd: HWND) -> bool {
    class_name(hwnd).starts_with("excel")
}

/// Whether it is the grid, whose feed is the cell a key would replace.
pub fn is_excel_grid(hwnd: HWND) -> bool {
    class_name(hwnd) == "excel7"
}

fn class_name(hwnd: HWND) -> String {
    let mut class = [0u16; 32];
    let n = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
    String::from_utf16_lossy(&class[..n]).to_ascii_lowercase()
}

/// Whether the keyboard focus is where AutoCAD takes commands.
pub fn in_command_box() -> bool {
    let mut chain = Vec::new();
    let mut hwnd = focus();
    // The docked command bar is five deep.
    while let Some(h) = hwnd.filter(|_| chain.len() < 8) {
        let mut title = [0u16; 32];
        // Kept by Windows for a window of this process: no message to an app
        // window that may be busy.
        let n = unsafe { InternalGetWindowText(h, &mut title) }.max(0) as usize;
        chain.push(wingosen_typing::WindowInfo {
            class: class_name(h),
            title: String::from_utf16_lossy(&title[..n]),
            style: unsafe { GetWindowLongW(h, GWL_STYLE) } as u32,
        });
        hwnd = unsafe { GetParent(h) }.ok().filter(|p| !p.is_invalid());
    }
    wingosen_typing::is_command_box(&chain)
}

pub fn is_plain_edit(hwnd: HWND) -> bool {
    class_name(hwnd) == "edit"
}

/// Whether the window is a standard Edit control, also under the name a
/// toolkit gives its text boxes, which are Edit controls all the same.
pub fn is_edit_class(hwnd: HWND) -> bool {
    // WinForms ("WindowsForms10.EDIT.app.0.141b42a_r8_ad1"), VB6, Delphi.
    const NAMES: [&str; 5] = ["edit", "thunderrt6textbox", "thundertextbox", "tedit", "tmemo"];
    let class = class_name(hwnd);
    NAMES.contains(&class.as_str()) || class.starts_with("windowsforms10.edit.")
}

/// Standard Edit controls (rename boxes, Run, file dialogs) do not answer a
/// document feed, but in their own process they give their text and caret
/// when asked. Password fields are left alone. A selection (the old name in
/// a rename box) reads as a caret at its start: typing replaces it.
fn edit_control_feed(hwnd: HWND) -> Option<Feed> {
    if !is_edit_class(hwnd) {
        return None;
    }
    if unsafe { GetWindowLongW(hwnd, GWL_STYLE) } & ES_PASSWORD != 0 {
        return None;
    }
    let len = unsafe { SendMessageW(hwnd, WM_GETTEXTLENGTH, None, None) }.0;
    if !(0..=1 << 20).contains(&len) {
        return None;
    }
    let mut text = vec![0u16; len as usize + 1];
    let got = unsafe {
        SendMessageW(hwnd, WM_GETTEXT, Some(WPARAM(text.len())), Some(LPARAM(text.as_mut_ptr() as isize)))
    }
    .0;
    text.truncate((got.max(0) as usize).min(len as usize));
    let (mut start, mut end) = (0u32, 0u32);
    unsafe {
        SendMessageW(
            hwnd,
            EM_GETSEL,
            Some(WPARAM(&mut start as *mut u32 as usize)),
            Some(LPARAM(&mut end as *mut u32 as isize)),
        )
    };
    if start > end || end as usize > text.len() {
        return None;
    }
    let selected = (end - start) as usize;
    crate::config::detail(&format!("feed: edit control, {} units, caret at {start}, {selected} selected", text.len()));
    Some(Feed { text, caret: start as usize, selected, edit_control: true })
}

/// Deletes the selection of a text box built on the Edit control under
/// another class name (WinForms, Delphi), as typing would. These get a
/// composition, which Windows draws after the selection until the word ends.
pub fn clear_edit_selection(hwnd: HWND) {
    let mut class = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
    let class = String::from_utf16_lossy(&class[..n]).to_ascii_lowercase();
    if !class.contains("edit") || class.contains("richedit") || edit_read_only(hwnd) {
        return;
    }
    let (mut start, mut end) = (0u32, 0u32);
    unsafe {
        SendMessageW(
            hwnd,
            EM_GETSEL,
            Some(WPARAM(&mut start as *mut u32 as usize)),
            Some(LPARAM(&mut end as *mut u32 as isize)),
        )
    };
    if start < end {
        crate::config::detail("composition: selection deleted first");
        unsafe { SendMessageW(hwnd, WM_CLEAR, None, None) };
    }
}

/// The property the settings window puts on its one-line fields: they filter
/// no key and scroll sideways, so words can be restored there as in an editor.
const FREE_FIELD: PCWSTR = w!("NgoSen.FreeField");

/// The property on the settings window's field for an abbreviation: one there
/// is already must not expand while a longer one is typed (`vn.com`).
const ABBREVIATION_FIELD: PCWSTR = w!("NgoSen.AbbreviationField");

pub fn writes_abbreviation() -> bool {
    focus().is_some_and(|hwnd| !unsafe { GetPropW(hwnd, ABBREVIATION_FIELD) }.is_invalid())
}

fn is_free_field(hwnd: HWND) -> bool {
    !unsafe { GetPropW(hwnd, FREE_FIELD) }.is_invalid()
}

/// Whether an Edit control takes an edit through EM_REPLACESEL as it would
/// take typing: a multiline editor (Notepad), not read-only, and without a
/// filter on what is typed (digits only, one case), which EM_REPLACESEL
/// gets past. Single-line fields are left out: dialogs filter their keys in
/// code (file names refuse `/`) and may cut text at their width. One that
/// carries the FREE_FIELD property does neither.
pub fn edit_takes_rewrites(hwnd: HWND) -> bool {
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) };
    (style & ES_MULTILINE != 0 || is_free_field(hwnd))
        && style & (ES_READONLY | ES_NUMBER | ES_UPPERCASE | ES_LOWERCASE) == 0
}

/// Whether a word end in an Edit control that takes rewrites can also be
/// taken back, so it may drop keys, expand abbreviations and write
/// guesses. Not in ANSI controls: a code page may not hold the rewrite,
/// and what is stored then would not match the take-back. Not in boxes
/// that do not scroll down (neither ES_AUTOVSCROLL nor a vertical scroll
/// bar; Windows 10's Notepad has only the bar): one may take the word and
/// refuse the separator past its last line, leaving the caret short of
/// where the take-back expects it.
pub fn edit_takes_back(hwnd: HWND) -> bool {
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) };
    edit_takes_rewrites(hwnd)
        && (style & (ES_AUTOVSCROLL | WS_VSCROLL_BIT) != 0 || is_free_field(hwnd))
        && unsafe { IsWindowUnicode(hwnd) }.as_bool()
}

/// Whether replacing `units` before the caret with `text` stays within the
/// control's length limit; past it, EM_REPLACESEL inserts only part.
pub fn edit_fits(hwnd: HWND, feed: &Feed, units: usize, text: &str) -> bool {
    let limit = unsafe { SendMessageW(hwnd, EM_GETLIMITTEXT, None, None) }.0.max(0) as usize;
    feed.text.len() - units - feed.selected + text.encode_utf16().count() <= limit
}

/// Whether an Edit control is read-only: it ignores typing, but not
/// EM_REPLACESEL.
pub fn edit_read_only(hwnd: HWND) -> bool {
    (unsafe { GetWindowLongW(hwnd, GWL_STYLE) } & ES_READONLY) != 0
}

/// Replaces the `units` UTF-16 units before an Edit control's caret, and its
/// selection, with `text` in one undoable step. An Edit control deletes on the Backspace
/// character, not on the key, so `send_backspaces` leaves some (Run) as is.
pub fn replace_in_edit(hwnd: HWND, feed: &Feed, units: usize, text: &str) -> bool {
    let Some(start) = feed.caret.checked_sub(units) else { return false };
    // A control at its length limit would delete and insert only part of
    // the text: the edit is left to the keys instead.
    if !edit_fits(hwnd, feed, units, text) {
        return false;
    }
    // What stays is not typed again: the first character typed over the
    // selection then changes the text, which tells `type_over` it was taken.
    let old = String::from_utf16_lossy(&feed.text[start..feed.caret + feed.selected]);
    let same: usize = old.chars().zip(text.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
    let start = start + old[..same].encode_utf16().count();
    let text = &text[same..];
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    unsafe {
        SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(start)), Some(LPARAM((feed.caret + feed.selected) as isize)));
        // A toolkit's box may keep its own copy of the text (a WinForms box
        // with a mask) and draws that at the next key: typed over the
        // selection, the change reaches both.
        if !text.is_empty() && !text.contains(char::is_control) && !is_plain_edit(hwnd) {
            return type_over(hwnd, text);
        } else {
            SendMessageW(hwnd, EM_REPLACESEL, Some(WPARAM(1)), Some(LPARAM(wide.as_ptr() as isize)));
        }
    }
    true
}

/// Replaces `old`, the word around a plain Edit control's caret that starts
/// at `start`, with `new` in one undoable step, and puts the caret `caret`
/// UTF-16 units into it. Only what differs is written. False when it does not
/// fit the control's length limit.
pub fn replace_around_in_edit(hwnd: HWND, feed: &Feed, start: usize, old: &str, new: &str, caret: usize) -> bool {
    if !edit_fits(hwnd, feed, old.encode_utf16().count(), new) {
        return false;
    }
    let (old, new): (Vec<u16>, Vec<u16>) = (old.encode_utf16().collect(), new.encode_utf16().collect());
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let mut text = new[head..new.len() - tail].to_vec();
    text.push(0);
    let select = |from: usize, to: usize| unsafe { SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(from)), Some(LPARAM(to as isize))) };
    select(start + head, start + old.len() - tail);
    unsafe { SendMessageW(hwnd, EM_REPLACESEL, Some(WPARAM(1)), Some(LPARAM(text.as_ptr() as isize))) };
    select(start + caret, start + caret);
    true
}

/// Types `text` over the selection, or at the caret. A box that refuses the
/// first character keeps its text and this is false: the rest typed alone
/// would leave half a word.
fn type_over(hwnd: HWND, text: &str) -> bool {
    // The text, not the selection: a masked box drops that when it refuses.
    let before = edit_control_feed(hwnd);
    let first = text.chars().next().map_or(0, char::len_utf8);
    send_chars(hwnd, &text[..first]);
    if let Some(old) = before
        && edit_control_feed(hwnd).is_some_and(|new| new.text == old.text)
    {
        let end = old.caret + old.selected;
        unsafe { SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(end)), Some(LPARAM(end as isize))) };
        return false;
    }
    send_chars(hwnd, &text[first..]);
    true
}

/// Asks the app to select the `units` UTF-16 units before its caret, as an
/// input method does to reconvert text (IMR_CONFIRMRECONVERTSTRING). Text the
/// input method commits next replaces the selection.
pub fn select_before(hwnd: HWND, feed: &Feed, units: usize) -> bool {
    if units == 0 {
        return true;
    }
    if units > feed.caret {
        return false;
    }
    let mut buf = vec![0u64; (HEADER + feed.text.len() * 2).div_ceil(8)];
    let rs = buf.as_mut_ptr() as *mut ReconvertString;
    let from = ((feed.caret - units) * 2) as u32;
    unsafe {
        *rs = ReconvertString {
            size: (HEADER + feed.text.len() * 2) as u32,
            version: 0,
            str_len: feed.text.len() as u32,
            str_offset: HEADER as u32,
            comp_str_len: units as u32,
            comp_str_offset: from,
            target_str_len: units as u32,
            target_str_offset: from,
        };
        let dst = (rs as *mut u8).add(HEADER) as *mut u16;
        std::ptr::copy_nonoverlapping(feed.text.as_ptr(), dst, feed.text.len());
    }
    let ok = unsafe {
        SendMessageW(hwnd, WM_IME_REQUEST, Some(WPARAM(IMR_CONFIRMRECONVERTSTRING)), Some(LPARAM(rs as isize)))
    };
    ok.0 != 0
}

const BACK_SCAN: isize = 0x0E;

/// Delivers Backspace to the window directly: handled before this call
/// returns, so it cannot be overtaken by keys still in the queue.
pub fn send_backspaces(hwnd: HWND, n: usize) {
    let down = LPARAM(1 | (BACK_SCAN << 16));
    let up = LPARAM(1 | (BACK_SCAN << 16) | (1 << 30) | (1 << 31));
    for _ in 0..n {
        unsafe {
            SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_BACK.0 as usize)), Some(down));
            SendMessageW(hwnd, WM_KEYUP, Some(WPARAM(VK_BACK.0 as usize)), Some(up));
        }
    }
}

/// As `send_backspaces`, with the Delete key.
pub fn send_deletes(hwnd: HWND, n: usize) {
    // Bit 24: an extended key, not the keypad's.
    let down = LPARAM(1 | (0x53 << 16) | (1 << 24));
    let up = LPARAM(1 | (0x53 << 16) | (1 << 24) | (1 << 30) | (1 << 31));
    for _ in 0..n {
        unsafe {
            SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_DELETE.0 as usize)), Some(down));
            SendMessageW(hwnd, WM_KEYUP, Some(WPARAM(VK_DELETE.0 as usize)), Some(up));
        }
    }
}

/// Posts `n` Backspaces to the window: it handles them once it is done with
/// the key in hand, and before any key queued with `send_keys`.
pub fn post_backspaces(hwnd: HWND, n: usize) {
    let down = LPARAM(1 | (BACK_SCAN << 16));
    let up = LPARAM(1 | (BACK_SCAN << 16) | (1 << 30) | (1 << 31));
    for _ in 0..n {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(VK_BACK.0 as usize), down);
            let _ = PostMessageW(Some(hwnd), WM_KEYUP, WPARAM(VK_BACK.0 as usize), up);
        }
    }
}

/// Moves the caret `n` characters left (or right) with arrow keys delivered
/// to the window directly.
pub fn send_arrows(hwnd: HWND, right: bool, n: usize) {
    let (vk, scan) = if right { (VK_RIGHT, 0x4Disize) } else { (VK_LEFT, 0x4Bisize) };
    // Bit 24: the arrow keys are extended keys (not the keypad).
    let down = LPARAM(1 | (scan << 16) | (1 << 24));
    let up = LPARAM(1 | (scan << 16) | (1 << 24) | (1 << 30) | (1 << 31));
    for _ in 0..n {
        unsafe {
            SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(vk.0 as usize)), Some(down));
            SendMessageW(hwnd, WM_KEYUP, Some(WPARAM(vk.0 as usize)), Some(up));
        }
    }
}

/// Delivers text to the window as WM_CHAR, one UTF-16 unit each.
pub fn send_chars(hwnd: HWND, text: &str) {
    for unit in text.encode_utf16() {
        unsafe { SendMessageW(hwnd, WM_CHAR, Some(WPARAM(unit as usize)), Some(LPARAM(1))) };
    }
}

/// Queues Backspaces and letter keys (a-z, A-Z) as typed keys: unlike
/// `send_input`, the letters come back through the input method.
pub fn send_keys(backspaces: usize, letters: &str) -> bool {
    let caps = unsafe { GetKeyState(VK_CAPITAL.0 as i32) } & 1 != 0;
    let mut inputs = Vec::new();
    for _ in 0..backspaces {
        inputs.push(key(VK_BACK, 0, KEYBD_EVENT_FLAGS(0)));
        inputs.push(key(VK_BACK, 0, KEYEVENTF_KEYUP));
    }
    for c in letters.chars() {
        if !c.is_ascii_alphabetic() {
            return false;
        }
        let vk = VIRTUAL_KEY(c.to_ascii_uppercase() as u16);
        let shift = c.is_ascii_uppercase() != caps;
        if shift {
            inputs.push(key(VK_SHIFT, 0, KEYBD_EVENT_FLAGS(0)));
        }
        inputs.push(key(vk, 0, KEYBD_EVENT_FLAGS(0)));
        inputs.push(key(vk, 0, KEYEVENTF_KEYUP));
        if shift {
            inputs.push(key(VK_SHIFT, 0, KEYEVENTF_KEYUP));
        }
    }
    send_rewrite(inputs)
}

/// Queues the keys that typed `chars`, then the key pressed now, if any
/// (`last`, as its message told it), for a game: with scan codes, which games
/// read, and a key still held stays down. False when a character is no letter
/// or digit; nothing is sent then. `with_shift` presses Shift again for a
/// letter typed with it, when it was let go before the letter.
pub fn send_game_keys(chars: &str, last: Option<(WPARAM, LPARAM)>, with_shift: bool) -> bool {
    if !chars.chars().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let caps = unsafe { GetKeyState(VK_CAPITAL.0 as i32) } & 1 != 0;
    let shift_up = with_shift && unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) } >= 0;
    let shifted: Vec<bool> =
        chars.chars().map(|c| shift_up && c.is_ascii_alphabetic() && c.is_ascii_uppercase() != caps).collect();
    let mut keys: Vec<(u16, u16, bool)> = chars
        .bytes()
        .map(|c| {
            let vk = c.to_ascii_uppercase() as u16;
            (vk, unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16, false)
        })
        .collect();
    if let Some((last, info)) = last {
        // The first letter held down: a second press would be a double tap.
        let repeat = info.0 & (1 << 30) != 0 && keys.last().is_some_and(|k| k.0 == last.0 as u16);
        if !repeat {
            keys.push((last.0 as u16, (info.0 >> 16) as u16 & 0xFF, info.0 & (1 << 24) != 0));
        }
    }
    let mut inputs = Vec::new();
    for (i, &(vk, scan, extended)) in keys.iter().enumerate() {
        let extended = if extended { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
        let down = unsafe { GetAsyncKeyState(vk as i32) } < 0;
        if down {
            // Windows knows it as down: without this the game gets a repeat.
            inputs.push(key(VIRTUAL_KEY(vk), scan, extended | KEYEVENTF_KEYUP));
        }
        let shift = shifted.get(i).copied().unwrap_or(false);
        if shift {
            inputs.push(key(VK_SHIFT, 0x2A, KEYBD_EVENT_FLAGS(0)));
        }
        inputs.push(key(VIRTUAL_KEY(vk), scan, extended));
        if shift {
            inputs.push(key(VK_SHIFT, 0x2A, KEYEVENTF_KEYUP));
        }
        let held = down && !keys[i + 1..].iter().any(|k| k.0 == vk);
        if !held {
            inputs.push(key(VIRTUAL_KEY(vk), scan, extended | KEYEVENTF_KEYUP));
        }
    }
    send_rewrite(inputs)
}

fn key(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

/// Marks a character sent by `send_typed`, for `is_ours`.
const OURS: usize = 0x4E67_6F53;

/// Queues `c` as if a key had typed it. It comes back through the input
/// method as VK_PACKET, where `is_ours` tells it from other programs' text.
pub fn send_typed(c: char) -> bool {
    let mut units = [0; 2];
    let mut inputs = Vec::new();
    for &unit in c.encode_utf16(&mut units).iter() {
        for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
            let mut input = key(VIRTUAL_KEY(0), unit, flags);
            input.Anonymous.ki.dwExtraInfo = OURS;
            inputs.push(input);
        }
    }
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

/// Marks the keys `send_input` and `send_keys` rewrite a word with. They are
/// handled as before; only `from_us` tells them from another program's.
const REWRITE: usize = OURS + 1;

fn send_rewrite(mut inputs: Vec<INPUT>) -> bool {
    for input in &mut inputs {
        input.Anonymous.ki.dwExtraInfo = REWRITE;
    }
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

/// Whether the key being handled is one this input method sent.
pub fn from_us() -> bool {
    matches!(unsafe { GetMessageExtraInfo() }.0 as usize, OURS | REWRITE)
}

/// Marks a key of the user's that `send_again` put behind keys of ours.
const AGAIN: usize = OURS + 2;

/// Whether the key being handled is one `send_again` sent.
pub fn sent_again() -> bool {
    unsafe { GetMessageExtraInfo() }.0 as usize == AGAIN
}

/// Whether Ctrl, Alt, the Windows key or a mouse button is held or was pressed since this was last
/// asked. One still waiting to be handled counts too, such as the one about to open the Start menu.
pub fn shortcut_or_click() -> bool {
    // Every key is asked about: that is what starts the count anew.
    [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN, VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().fold(false, |used, k| unsafe { GetAsyncKeyState(k.0 as i32) } != 0 || used)
}

/// Queues a key the user typed once more, behind those already queued, with Shift, Ctrl and Alt as
/// they were for it.
pub fn send_again(vk: usize, lparam: LPARAM) -> bool {
    let extended = if lparam.0 >> 24 & 1 == 1 { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
    let press = |vk: VIRTUAL_KEY, scan: u16, flags| {
        let mut input = key(vk, scan, flags);
        input.Anonymous.ki.dwExtraInfo = AGAIN;
        input
    };
    let scan = (lparam.0 >> 16 & 0xFF) as u16;
    let vk = VIRTUAL_KEY(vk as u16);
    let mut inputs = vec![press(vk, scan, extended), press(vk, scan, extended | KEYEVENTF_KEYUP)];
    for held in [VK_SHIFT, VK_CONTROL, VK_MENU] {
        let then = unsafe { GetKeyState(held.0 as i32) } < 0;
        let now = unsafe { GetAsyncKeyState(held.0 as i32) } < 0;
        if then != now {
            let (down, up) = (KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP);
            let (before, after) = if then { (down, up) } else { (up, down) };
            inputs.insert(0, press(held, 0, before));
            inputs.push(press(held, 0, after));
        }
    }
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

/// Queues Backspaces, then `text`; how many key presses went. Space, Enter
/// and Backspace go as keys: an app may act on the key rather than on the
/// character (AutoCAD's command line).
pub fn send_in_order(backspaces: usize, text: &str) -> Option<usize> {
    let mut inputs = Vec::new();
    // No scan code: `no_scan_code` tells them from a keyboard's by it.
    let mut press = |vk: VIRTUAL_KEY, unit: u16, flags: KEYBD_EVENT_FLAGS| {
        inputs.push(key(vk, unit, flags));
        inputs.push(key(vk, unit, flags | KEYEVENTF_KEYUP));
    };
    for _ in 0..backspaces {
        press(VK_BACK, 0, KEYBD_EVENT_FLAGS(0));
    }
    for unit in text.encode_utf16() {
        match unit {
            0x08 => press(VK_BACK, 0, KEYBD_EVENT_FLAGS(0)),
            0x0A => press(VK_RETURN, 0, KEYBD_EVENT_FLAGS(0)),
            0x20 => press(VK_SPACE, 0, KEYBD_EVENT_FLAGS(0)),
            _ => press(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE),
        }
    }
    let presses = inputs.len() / 2;
    (inputs.is_empty() || send_rewrite(inputs)).then_some(presses)
}

/// Whether a key message comes from a program, not a keyboard. In an IMM32
/// app `from_us` cannot tell in OnTestKeyDown: Windows asks while the app is
/// still fetching the message, and the mark read is the previous one's.
pub fn no_scan_code(lparam: LPARAM) -> bool {
    lparam.0 >> 16 & 0xFF == 0
}

/// Whether the key being handled was sent by `send_typed`.
pub fn is_ours(vk: usize) -> bool {
    vk == VK_PACKET.0 as usize && unsafe { GetMessageExtraInfo() }.0 as usize == OURS
}

/// The way most Vietnamese input methods on Windows work: queue fake
/// Backspaces and the new text behind the key being handled.
pub fn send_input(backspaces: usize, text: &str) -> bool {
    let mut inputs = Vec::new();
    for _ in 0..backspaces {
        inputs.push(key(VK_BACK, 0, KEYBD_EVENT_FLAGS(0)));
        inputs.push(key(VK_BACK, 0, KEYEVENTF_KEYUP));
    }
    for unit in text.encode_utf16() {
        inputs.push(key(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE));
        inputs.push(key(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
    }
    send_rewrite(inputs)
}
