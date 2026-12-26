//! Whether Ngó Sen types Vietnamese now, as the tray icon shows it. The tray program knows the state
//! and does the switching: this asks it, by messages between the two windows.
use super::*;
use crate::pages::{Capture, Id, SWITCH_STYLE, VIETNAMESE};
use crate::sys::tray_window;
use wingosen_typing::hotkey::{ALT_Z, Hotkey};

// These must match crates/ngosen-tray/src/app.rs.
const ASK: u32 = WM_APP + 0x103;
pub const STATE: u32 = WM_APP + 0x104;
const SET: u32 = WM_APP + 0x105;

const SOON: u32 = 500;
const LATER: u32 = 2000;

#[derive(Default)]
pub struct Typing {
    /// The page with the switch is on screen.
    shown: bool,
    /// Answers are taken: also for a while after leaving the page, as a switch may still fail.
    listening: bool,
    /// A question or a switch has no answer yet.
    waiting: bool,
    unanswered: u32,
    on: bool,
}

/// Follows the page on screen.
pub fn follow(hwnd: HWND, shown: bool) {
    let was = with(|a| std::mem::replace(&mut a.typing.shown, shown)).unwrap_or(false);
    if shown {
        with(|a| {
            a.typing.listening = true;
            if !was {
                a.typing.unanswered = 0;
            }
        });
        unsafe { KillTimer(hwnd, TIMER_LEAVE) };
        ask(hwnd);
    } else if was {
        unsafe {
            KillTimer(hwnd, TIMER_ASK);
            KillTimer(hwnd, TIMER_SETTLE);
            SetTimer(hwnd, TIMER_LEAVE, 10_000, None);
        }
    }
}

/// Lets the tray program's answer through: this window may have been opened by an elevated program,
/// and the tray always runs with the user's rights.
pub fn allow(hwnd: HWND) {
    unsafe { ChangeWindowMessageFilterEx(hwnd, STATE, MSGFLT_ALLOW, null_mut()) };
}

/// Asks again: the tray program may have been closed or started since.
pub fn refresh_state(hwnd: HWND) {
    if with(|a| a.typing.shown) == Some(true) {
        ask(hwnd);
    }
}

pub fn switch(hwnd: HWND, to: bool) {
    // Not what was told before this.
    unsafe { KillTimer(hwnd, TIMER_SETTLE) };
    with(|a| a.state.vietnamese = Some(to));
    unsafe { PostMessageW(tray_window(), SET, to as usize, hwnd as isize) };
    wait(hwnd);
}

fn ask(hwnd: HWND) {
    let tray = tray_window();
    if !tray.is_null() {
        unsafe { PostMessageW(tray, ASK, hwnd as usize, 0) };
    }
    wait(hwnd);
}

// Until it answers: it may be starting along with this window.
fn wait(hwnd: HWND) {
    with(|a| a.typing.waiting = true);
    unsafe { SetTimer(hwnd, TIMER_ASK, SOON, None) };
}

/// The tray program's answer, and why a switch asked for here failed (0: it did not).
pub fn told(hwnd: HWND, on: bool, failed: isize) {
    let shown = with(|a| {
        let t = &mut a.typing;
        (t.waiting, t.unanswered, t.on) = (false, 0, on);
        t.listening.then_some(t.shown)
    });
    let Some(Some(shown)) = shown else { return };
    unsafe {
        KillTimer(hwnd, TIMER_SETTLE);
        // Still now and then: the program may be closed while this shows.
        if shown {
            SetTimer(hwnd, TIMER_ASK, LATER, None);
        }
        // An app still switching reports its old keyboard for a moment. A failure is final: the tray
        // program has waited already.
        if failed == 0 {
            SetTimer(hwnd, TIMER_SETTLE, 150, None);
            return;
        }
    }
    show(hwnd, Some(on));
    let text = match (failed, on) {
        (2, _) => "Chưa chuyển được bàn phím. Hãy bấm lại công tắc.",
        (_, true) => {
            "Chưa tắt được: không chuyển được sang tiếng Anh. Nếu chưa có tiếng Anh, thêm trong Cài đặt Windows, mục Thời gian & ngôn ngữ."
        }
        _ => "Không bật được: Windows không cho chuyển sang Ngó Sen. Xem trang Kiểm tra máy.",
    };
    // Not an error of a saved setting: without its Undo.
    message(hwnd, text, false);
}

pub fn timer(hwnd: HWND, id: usize) {
    match id {
        TIMER_ASK => {
            let gone = with(|a| {
                let t = &mut a.typing;
                // Only a question left without an answer.
                if t.waiting {
                    t.unanswered += 1;
                }
                t.unanswered >= 2
            });
            if gone == Some(true) {
                show(hwnd, None);
            }
            ask(hwnd);
        }
        TIMER_SETTLE => {
            unsafe { KillTimer(hwnd, id) };
            let on = with(|a| a.typing.on);
            show(hwnd, on);
        }
        _ => {
            unsafe { KillTimer(hwnd, id) };
            with(|a| a.typing.listening = false);
        }
    }
}

fn show(hwnd: HWND, on: Option<bool>) {
    let Some(was) = with(|a| std::mem::replace(&mut a.state.vietnamese, on)) else { return };
    if was == on {
        return;
    }
    refresh(hwnd);
    if let (Some(was), Some(on)) = (was, on)
        && was != on
    {
        access::toggled(hwnd, Act { kind: Kind::Toggle, id: VIETNAMESE, row: 0 }, was);
    }
}

/// Where the keyboard is listed and Windows' key that switches, read again.
pub fn read_switching() {
    let (style, key) = crate::checks::switching();
    let (own, lost) = crate::checks::own_key();
    with(|a| (a.state.style, a.state.switch_key, a.state.own_key, a.state.own_key_lost) = (style, key, own, lost));
}

/// A pick among the keys of the user's own: the ready-made one and the one to
/// press are both shown in the box first, with what they cost.
fn pick_own(hwnd: HWND, row: usize) {
    let Some((own, last)) = with(|a| (a.state.own_key, a.state.choices(SWITCH_KEY).len() - 1)) else {
        return;
    };
    let capture = if row == last {
        Some(Capture::default())
    } else if row == crate::switching::Key::ALL.len() && own != Some(ALT_Z) {
        Some(Capture { pressed: Some(ALT_Z), taken: !crate::sys::hotkey_free(ALT_Z) })
    } else {
        // The one in use.
        None
    };
    with(|a| a.state.capture = capture);
    refresh(hwnd);
}

pub fn cancel_capture(hwnd: HWND) {
    with(|a| a.state.capture = None);
    refresh(hwnd);
}

/// A key while the box waits for a chord; true when it was taken here.
pub fn capture_key(hwnd: HWND, m: &MSG) -> bool {
    if !matches!(m.message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP) {
        return false;
    }
    let down = |k: u16| unsafe { GetKeyState(k as _) } < 0;
    let vk = m.wParam as u16;
    let held = [
        VK_CONTROL,
        VK_MENU,
        VK_SHIFT,
        VK_LWIN,
        VK_RWIN,
        VK_LCONTROL,
        VK_RCONTROL,
        VK_LMENU,
        VK_RMENU,
        VK_LSHIFT,
        VK_RSHIFT,
    ];
    if held.contains(&vk) {
        // Alt let go on its own would open the window's menu.
        return matches!(m.message, WM_SYSKEYDOWN | WM_SYSKEYUP);
    }
    let (ctrl, alt, win) = (down(VK_CONTROL), down(VK_MENU), down(VK_LWIN) || down(VK_RWIN));
    if !(ctrl || alt || win) {
        if vk == VK_ESCAPE {
            if m.message == WM_KEYDOWN {
                cancel_capture(hwnd);
            }
            return true;
        }
        // Tab, Space, Enter and the arrows still move among the buttons, and a
        // field keeps what is typed in it.
        if m.hwnd != hwnd || matches!(vk, VK_TAB | VK_RETURN | VK_SPACE | VK_LEFT..=VK_DOWN) {
            return false;
        }
    }
    if m.message == WM_KEYDOWN || m.message == WM_SYSKEYDOWN {
        let key = Hotkey { ctrl, alt, shift: down(VK_SHIFT), win, key: vk };
        let taken = key.refused().is_none() && !crate::sys::hotkey_free(key);
        with(|a| a.state.capture = Some(Capture { pressed: Some(key), taken }));
        refresh(hwnd);
    }
    true
}

/// The chord in the box becomes the switch key. Windows' own key goes: the
/// choice holds one key.
pub fn use_own(hwnd: HWND) {
    use crate::switching::Key;
    read_switching();
    let Some((Some(now), key, Some(own))) = with(|a| {
        let own = a.state.capture.filter(|c| c.says().1).and_then(|c| c.pressed);
        (a.state.style, a.state.switch_key, own)
    }) else {
        return;
    };
    with(|a| a.state.fixing = true);
    refresh(hwnd);
    crate::ui::lists::work(
        hwnd,
        move || {
            let done = (key == Key::None || crate::checks::set_switching(now, None, Key::None))
                && crate::checks::set_own_key(Some(own));
            // The tray program asks Windows for the chord and says whether it got it.
            std::thread::sleep(std::time::Duration::from_millis(400));
            done
        },
        move |hwnd, done| {
            with(|a| {
                a.state.fixing = false;
                if done {
                    a.state.capture = None;
                }
            });
            read_switching();
            let lost = with(|a| a.state.own_key_lost) == Some(true);
            let name = own.label();
            let said = if !done {
                "Không đổi được. Thử lại, hoặc chạy lại bộ cài Ngó Sen.".to_string()
            } else if lost {
                format!("{name} đang bị một chương trình khác giữ nên chưa chạy.")
            } else if tray_window().is_null() {
                format!("Đã lưu {name}. Phím sẽ chạy khi biểu tượng Ngó Sen cạnh đồng hồ chạy.")
            } else {
                format!("Phím chuyển Anh/Việt giờ là {name}.")
            };
            message(hwnd, &said, false);
        },
    );
}

/// A pick in one of the two boxes. Windows can take long over its keyboard list, so that goes aside.
pub fn pick_switching(hwnd: HWND, id: Id, row: usize) {
    use crate::switching::{Key, Style};
    read_switching();
    if id == SWITCH_KEY && row >= Key::ALL.len() {
        return pick_own(hwnd, row);
    }
    let Some((Some(now), key)) = with(|a| (a.state.style, a.state.switch_key)) else {
        return refresh(hwnd);
    };
    // One of Windows' keys takes the place of the user's own.
    let own = id == SWITCH_KEY && with(|a| a.state.own_key.is_some()) == Some(true);
    let was = key;
    let (to, key) = if id == SWITCH_STYLE {
        let to = Style::ALL.get(row).copied().filter(|s| *s != now);
        // Win+Space alone would leave no key: there is no other keyboard to go to.
        let none = to == Some(Style::Alone) && key == Key::None && with(|a| a.state.own_key.is_none()) == Some(true);
        (to, if none { Key::CtrlShift } else { key })
    } else {
        (None, Key::ALL.get(row).copied().unwrap_or(key))
    };
    if to.is_none() && was == key && !own {
        return refresh(hwnd);
    }
    with(|a| (a.state.fixing, a.state.capture) = (true, None));
    refresh(hwnd);
    crate::ui::lists::work(
        hwnd,
        move || {
            (to.is_none() && was == key || crate::checks::set_switching(now, to, key))
                && (!own || crate::checks::set_own_key(None))
        },
        move |hwnd, done| {
            with(|a| a.state.fixing = false);
            read_switching();
            let said = match (done, to) {
                (false, _) => "Không đổi được. Thử lại, hoặc chạy lại bộ cài Ngó Sen.".to_string(),
                (true, Some(Style::English)) => "Đã đổi sang Kiểu UniKey. App đang mở cần mở lại.".to_string(),
                (true, Some(Style::Windows)) => "Đã đổi về Theo Windows. App đang mở cần mở lại.".to_string(),
                (true, Some(Style::Alone)) => "Chỉ còn Ngó Sen gõ tiếng Anh và tiếng Việt. App đang mở cần mở lại.".to_string(),
                (true, None) if key == Key::None && now == Style::Alone => {
                    "Đã bỏ phím đổi. Bấm biểu tượng V / E để đổi.".to_string()
                }
                (true, None) if key == Key::None => "Đã bỏ phím đổi. Win+Space vẫn đổi được.".to_string(),
                (true, None) => format!("Phím chuyển Anh/Việt giờ là {}.", key.name()),
            };
            message(hwnd, &said, false);
        },
    );
}
