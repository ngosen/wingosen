//! The text fields: Windows' own, so Ngó Sen types in them as in any app.
use super::*;
use crate::words::field_name;

pub fn new_field(hwnd: HWND, id: &'static str, multi: bool) -> HWND {
    unsafe {
        let mut style =
            WS_CHILD | if multi { ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN } else { ES_AUTOHSCROLL } as u32;
        if id == "result" {
            style |= ES_READONLY as u32;
        }
        let h = CreateWindowExW(
            0,
            w!("EDIT"),
            null(),
            style,
            0,
            0,
            10,
            10,
            hwnd,
            null_mut(),
            GetModuleHandleW(null()) as _,
            null(),
        );
        let font = with(|a| {
            a.fields.push((id, h));
            if id == "try" { a.fonts.field } else { a.fonts.body }
        });
        SendMessageW(h, WM_SETFONT, font.unwrap_or(null_mut()) as _, 0);
        // Pasted text may be longer than what Windows allows to be typed.
        SendMessageW(h, EM_SETLIMITTEXT, 0, 0);
        SetWindowSubclass(h, Some(edit_proc), 1, 0);
        // Tells Ngó Sen that this one-line field takes its corrections (wingosen-tsf, imm.rs).
        if !multi {
            SetPropW(h, w!("NgoSen.FreeField"), 1 as _);
        }
        // And that abbreviations are written here, not expanded.
        if matches!(id, "macro-key" | "template-key") {
            SetPropW(h, w!("NgoSen.AbbreviationField"), 1 as _);
        }
        access::name_field(h, field_name(id).0);
        h
    }
}

fn field_id(field: HWND) -> Id {
    with(|a| a.fields.iter().find(|f| f.1 == field).map(|f| f.0)).flatten().unwrap_or("")
}

/// A text field: its hint in the page's own colour, a menu of our own, and the wheel passed on.
unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    unsafe {
        let parent = GetParent(hwnd);
        match msg {
            WM_MOUSEWHEEL => return SendMessageW(parent, msg, wp, lp),
            // A one-line field beeps at these.
            WM_CHAR
                if (wp == 13 || wp == 27) && GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & ES_MULTILINE as u32 == 0 =>
            {
                return 0;
            }
            // Ctrl+Backspace and other chords put a control character in the text, which no macro may hold.
            WM_CHAR
                if field_id(hwnd) == "template-text"
                    && matches!(wp, 2 | 4..=7 | 9 | 11 | 12 | 14..=21 | 23 | 25 | 27..=31 | 127) =>
            {
                return 0;
            }
            // A word is added by Enter. Escape empties the field first, then leaves the page.
            WM_KEYDOWN if wp as u16 == VK_RETURN && field_id(hwnd) == "mine-word" => {
                act(parent, push("mine-add"));
                return 0;
            }
            WM_KEYDOWN if wp as u16 == VK_RETURN && matches!(field_id(hwnd), "macro-key" | "macro-text") => {
                act(parent, push("macro-add"));
                return 0;
            }
            WM_KEYDOWN if wp as u16 == VK_RETURN && field_id(hwnd) == "template-key" => {
                templates_page::key_done(parent);
                return 0;
            }
            WM_KEYDOWN if wp as u16 == VK_ESCAPE && matches!(field_id(hwnd), "macro-key" | "macro-text") => {
                if with(|a| a.state.editing.is_some()) == Some(true) {
                    act(parent, push("macro-cancel"));
                }
                return 0;
            }
            WM_KEYDOWN
                if wp as u16 == VK_ESCAPE
                    && matches!(field_id(hwnd), "mine-word" | "find-word" | "macro-find" | "template-find") =>
            {
                if lists::clear_field(field_id(hwnd)) {
                    return 0;
                }
                SendMessageW(parent, msg, wp, lp);
                return 0;
            }
            WM_PASTE if field_id(hwnd) == "mine-word" && lists::paste_word(parent, hwnd) => return 0,
            WM_PASTE if field_id(hwnd) == "macro-text" && templates_page::paste_outside(parent, hwnd) => return 0,
            WM_PASTE if field_id(hwnd) == "template-text" && templates_page::paste(parent, hwnd) => return 0,
            WM_PASTE if field_id(hwnd) == "source" && convert_page::paste_lines(parent, hwnd) => return 0,
            WM_KEYDOWN if wp as u16 == VK_ESCAPE => {
                SendMessageW(parent, msg, wp, lp);
                return 0;
            }
            WM_NCDESTROY => {
                RemovePropW(hwnd, w!("NgoSen.FreeField"));
            }
            WM_LBUTTONDOWN => {
                // The field must not move under a selection being dragged.
                with(|a| a.glide = None);
                close_popup();
            }
            WM_CONTEXTMENU => {
                let (mut a, mut b) = (0u32, 0u32);
                SetFocus(hwnd);
                SendMessageW(hwnd, EM_GETSEL, &mut a as *mut _ as _, &mut b as *mut _ as _);
                let locked = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & ES_READONLY as u32 != 0;
                let (sel, any) = (a != b, GetWindowTextLengthW(hwnd) > 0);
                let items = [
                    ("Hoàn tác", EM_UNDO, SendMessageW(hwnd, EM_CANUNDO, 0, 0) != 0),
                    ("Cắt", WM_CUT, sel && !locked),
                    ("Chép", WM_COPY, sel),
                    ("Dán", WM_PASTE, !locked && IsClipboardFormatAvailable(13) != 0),
                    ("Chọn tất cả", EM_SETSEL, any),
                ]
                .map(|(s, m, on)| (s.to_string(), m, on))
                .to_vec();
                let mut p = POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 };
                if lp == -1 {
                    p = POINT { x: 0, y: 24 };
                    ClientToScreen(hwnd, &mut p);
                }
                open_popup(parent, RECT { left: p.x, top: p.y, right: p.x, bottom: p.y }, items, None, None, hwnd);
                return 0;
            }
            _ => {}
        }
        let result = DefSubclassProc(hwnd, msg, wp, lp);
        if matches!(msg, WM_PAINT | WM_PRINTCLIENT) && GetWindowTextLengthW(hwnd) == 0 {
            if let Some((k, font, id)) = with(|a| {
                let id = a.fields.iter().find(|f| f.1 == hwnd).map_or("", |f| f.0);
                (a.look, if id == "try" { a.fonts.field } else { a.fonts.body }, id)
            }) {
                let hint: Vec<u16> = field_name(id).1.encode_utf16().collect();
                let dc = if msg == WM_PRINTCLIENT { wp as HDC } else { GetDC(hwnd) };
                let old = SelectObject(dc, font as _);
                SetTextColor(dc, colorref(k.soft));
                SetBkColor(dc, colorref(k.field));
                TextOutW(dc, 0, 0, hint.as_ptr(), hint.len() as i32);
                SelectObject(dc, old);
                if msg == WM_PAINT {
                    ReleaseDC(hwnd, dc);
                }
            }
        }
        // Typing or the caret may have moved the lines under the bar.
        if matches!(msg, WM_KEYUP | WM_LBUTTONUP)
            && GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & ES_MULTILINE as u32 != 0
        {
            InvalidateRect(parent, null(), 0);
        }
        result
    }
}
