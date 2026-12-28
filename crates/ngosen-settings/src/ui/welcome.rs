//! The question of a first install: how to switch between English and Vietnamese. The tray program
//! opens it while the installer's note is there (`checks::ASKED`).
use super::layout::Pen;
use super::*;
use crate::checks;
use crate::switching::{Key, Style};

pub const CHOICE: Id = "welcome";
pub const DONE_BUTTON: Id = "welcome-done";
pub const RESTART: Id = "welcome-restart";
pub const CLOSE: Id = "welcome-close";
/// The window's width without its frame.
pub const WIDTH: i32 = 640;

const ASK: &str = "Chuyển Anh/Việt bằng cách nào?";

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Asking { failed: bool },
    Changing,
    Told { restart: Restart },
}

/// What a restart of Windows is still needed for.
#[derive(Clone, Copy, PartialEq)]
enum Restart {
    None,
    /// Windows' own Vietnamese layout is loaded until then.
    Digits,
    /// Windows 10 shows V / E next to the clock only from the next sign-in; typing is right before it.
    Icon,
}

pub struct Welcome {
    pick: Style,
    /// Windows would show no language next to the clock with Ngó Sen alone.
    english_only: bool,
    step: Step,
}

/// The two styles offered, in the order shown.
const STYLES: [Style; 2] = [Style::Alone, Style::Windows];

impl Welcome {
    pub fn new() -> Welcome {
        let english_only = checks::english_only();
        Welcome {
            pick: if english_only { Style::Alone } else { Style::Windows },
            english_only,
            step: Step::Asking { failed: false },
        }
    }
    pub fn picked(&self) -> u32 {
        STYLES.iter().position(|s| *s == self.pick).unwrap_or(0) as u32
    }
    pub fn works(&self) -> bool {
        self.step != Step::Changing
    }
    pub fn title(&self) -> &'static str {
        if matches!(self.step, Step::Told { .. }) { "Xong rồi" } else { ASK }
    }
}

fn radio(style: Style) -> Act {
    Act { kind: Kind::Radio, id: CHOICE, row: STYLES.iter().position(|s| *s == style).unwrap_or(0) as u32 }
}

pub fn first_focus() -> Act {
    radio(with(|a| a.welcome.as_ref().map(|w| w.pick)).flatten().unwrap_or(Style::Windows))
}

pub fn pick(hwnd: HWND, act: Act) {
    with(|a| {
        if let (Some(w), Some(style)) = (a.welcome.as_mut(), STYLES.get(act.row as usize)) {
            // A screen reader can hold a choice that is no longer shown.
            if matches!(w.step, Step::Asking { .. }) {
                w.pick = *style;
                w.step = Step::Asking { failed: false };
            }
        }
    });
    refresh(hwnd);
    access::selected(hwnd, act);
}

/// The other choice, with the arrows.
pub fn other(hwnd: HWND, act: Act) {
    let to = Act { row: 1 - act.row.min(1), ..act };
    pick(hwnd, to);
    focus(hwnd, to, true);
}

pub fn pushed(hwnd: HWND, id: Id) {
    match id {
        DONE_BUTTON => done(hwnd),
        // The window stays until Windows closes it: a restart may be refused.
        RESTART => sys::restart_windows(),
        _ => leave(hwnd),
    }
}

fn done(hwnd: HWND) {
    // Windows has it that way already, and its keys stay as they are.
    if with(|a| a.welcome.as_ref().map(|w| w.pick)).flatten() != Some(Style::Alone) {
        checks::set_asked();
        return tell(hwnd);
    }
    step(hwnd, Step::Changing);
    lists::work(
        hwnd,
        || checks::set_switching(Style::Windows, Some(Style::Alone), Key::CtrlShift),
        |hwnd, done| {
            if done {
                checks::set_asked();
                tell(hwnd);
            } else {
                step(hwnd, Step::Asking { failed: true });
                focus(hwnd, push(DONE_BUTTON), false);
                access::announce(hwnd, FAILED);
            }
        },
    );
}

const FAILED: &str = "Không đổi được. Bấm Xong để thử lại, hoặc chọn Theo Windows.";

fn tell(hwnd: HWND) {
    let alone = with(|a| a.welcome.as_ref().is_some_and(|w| w.pick == Style::Alone)) == Some(true);
    let restart = if checks::sign_in_pending() {
        Restart::Digits
    } else if alone && sys::windows10() {
        Restart::Icon
    } else {
        Restart::None
    };
    step(hwnd, Step::Told { restart });
    // Not on the restart: a second Enter must not close the user's apps.
    focus(hwnd, push(CLOSE), false);
    access::changed(hwnd);
}

fn step(hwnd: HWND, to: Step) {
    with(|a| {
        if let Some(w) = a.welcome.as_mut() {
            w.step = to;
        }
    });
    fit(hwnd);
}

fn leave(hwnd: HWND) {
    unsafe { DestroyWindow(hwnd) };
}

/// Whether the window may close. Closing without an answer changes nothing and is not asked again.
pub fn may_close(hwnd: HWND) -> bool {
    match with(|a| a.welcome.as_ref().map(|w| w.step)).flatten() {
        // The keyboard list is half changed.
        Some(Step::Changing) => false,
        Some(Step::Asking { .. }) => {
            checks::set_asked();
            // Setup leaves this to be said here.
            if checks::sign_in_pending() {
                with(|a| a.welcome.as_mut().map(|w| w.pick = Style::Windows));
                tell(hwnd);
                return false;
            }
            true
        }
        _ => true,
    }
}

/// Makes the window as tall as what it says, within the screen.
pub fn fit(hwnd: HWND) {
    refresh(hwnd);
    let Some((height, scale)) = with(|a| (a.height, a.scale)) else { return };
    unsafe {
        let (mut all, mut inner): (RECT, RECT) = (std::mem::zeroed(), std::mem::zeroed());
        GetWindowRect(hwnd, &mut all);
        GetClientRect(hwnd, &mut inner);
        let frame = (all.right - all.left - inner.right, all.bottom - all.top - inner.bottom);
        let work = work_area(hwnd);
        let w = ((WIDTH as f32 * scale).round() as i32 + frame.0).min(work.right - work.left);
        let h = (height + frame.1).min(work.bottom - work.top);
        let (x, y) = ((work.left + work.right - w) / 2, (work.top + work.bottom - h) / 2);
        SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    refresh(hwnd);
}

pub fn lay(p: &mut Pen) {
    let Some((pick, english_only, step)) = p.app.welcome.as_ref().map(|w| (w.pick, w.english_only, w.step)) else {
        return;
    };
    let (k, title) = (p.app.look, p.app.welcome.as_ref().map_or("", Welcome::title));
    let m = p.px(32);
    (p.x, p.w) = (m, p.c.w - 2 * m);
    p.y = p.px(24) - p.app.scroll;
    p.y += p.say(title, p.app.fonts.title, k.ink, p.x, p.y, p.w) + p.px(16);
    if let Step::Told { restart } = step {
        told(p, pick, restart);
    } else {
        let alone = if english_only {
            "Chỉ còn chữ V / E của Ngó Sen cạnh đồng hồ. Trong Cài đặt, kiểu này tên là “Chỉ Ngó Sen”."
        } else {
            "Ngó Sen gõ cả tiếng Việt lẫn tiếng Anh. Trong Cài đặt, kiểu này tên là “Chỉ Ngó Sen”."
        };
        option(p, Style::Alone, pick, "Giống UniKey", "Ctrl+Shift", alone, !english_only);
        p.y += p.px(8);
        let windows = "Hợp với máy gõ thêm tiếng Nhật, Hàn, Trung. Windows hiện VIE / ENG cạnh đồng hồ.";
        option(p, Style::Windows, pick, "Theo Windows", "Win+Space", windows, true);
        p.y += p.px(20);
        p.rule(k.hair);
        let (note, color) = match step {
            Step::Changing => ("Đang đổi, chờ vài giây…", k.soft),
            Step::Asking { failed: true } => (FAILED, k.bad),
            _ => ("Đổi lại lúc nào cũng được trong Cài đặt, trang Gõ chữ.", k.soft),
        };
        footer(p, note, color, &[(DONE_BUTTON, "Xong")]);
    }
    p.app.height = p.y + p.app.scroll + p.px(24);
}

fn told(p: &mut Pen, pick: Style, restart: Restart) {
    let k = p.app.look;
    let (keys, how) = match pick {
        Style::Alone => ("Ctrl+Shift", "Chuyển Anh/Việt. Chữ V là gõ tiếng Việt, E là gõ tiếng Anh."),
        _ => ("Win+Space", "Chuyển Anh/Việt. VIE là gõ tiếng Việt, ENG là gõ tiếng Anh."),
    };
    let (body, wide) = (p.app.fonts.body, p.keys_width(keys));
    let left = p.x + wide + p.px(16);
    let tall = p.c.text(how, body, k.ink, 0, 0, p.x + p.w - left, false).max(p.px(26));
    let (x, mid) = (p.x, p.y + tall / 2);
    p.keys(keys, x + wide, mid);
    let text = p.c.text(how, body, k.ink, 0, 0, p.x + p.w - left, false);
    p.say(how, body, k.ink, left, mid - text / 2, p.x + p.w - left);
    p.y += tall + p.px(12);
    let note = match restart {
        Restart::None => "App đang mở cần mở lại mới gõ được tiếng Việt.",
        Restart::Digits => "Khởi động lại máy một lần rồi hãy gõ: trước đó, hàng phím số có thể ra chữ ă, â, ê.",
        Restart::Icon => {
            "Gõ được ngay, app đang mở thì cần mở lại. Khởi động lại máy một lần thì chữ V / E mới hiện cạnh đồng hồ."
        }
    };
    let buttons: &[(Id, &'static str)] = if restart == Restart::None {
        &[(CLOSE, "Đóng")]
    } else {
        &[(CLOSE, "Để sau"), (RESTART, "Khởi động lại")]
    };
    p.y += p.say(note, body, k.ink, p.x, p.y, p.w) + p.px(20);
    p.rule(k.hair);
    footer(p, "Đổi cách chuyển trong Cài đặt, trang Gõ chữ.", k.soft, buttons);
}

/// A line of small text and the buttons, the last one the main one.
fn footer(p: &mut Pen, note: &str, color: u32, buttons: &[(Id, &'static str)]) {
    p.y += p.px(16);
    let (gap, mid) = (p.px(8), p.y + p.px(18));
    let all: i32 = buttons.iter().map(|b| p.button_width(b.1) + gap).sum();
    let (help, room) = (p.app.fonts.help, p.w - all - p.px(16));
    let tall = p.c.text(note, help, color, 0, 0, room, false);
    p.say(note, help, color, p.x, mid - tall / 2, room);
    let mut x = p.x + p.w - all + gap;
    for (i, (id, label)) in buttons.iter().enumerate() {
        x += p.button(push(id), label, label, false, i + 1 == buttons.len(), x, mid) + gap;
    }
    p.y += p.px(36);
}

fn option(p: &mut Pen, style: Style, pick: Style, name: &str, keys: &'static str, help: &str, labels: bool) {
    let (k, on) = (p.app.look, style == pick);
    let (pad, dot, inset) = (p.px(16), p.px(20), p.px(34));
    let (left, right) = (p.x - pad, p.x + p.w + pad);
    let (tx, tw) = (p.x + inset, p.w - inset);
    let (group, small) = (p.app.fonts.group, p.app.fonts.help);
    let help_tall = p.c.text(help, small, 0, 0, 0, tw, false);
    let (head, strip, caption) = (p.px(26), p.px(44), p.c.text("Ậg", small, 0, 0, 0, tw, false));
    let full = pad + head + p.px(4) + help_tall + p.px(12) + strip + p.px(4) + caption + pad;
    let r = RECT { left, top: p.y, right, bottom: p.y + full };
    let act = radio(style);
    if p.paint {
        let round = p.px(6);
        if on || p.app.hover == Some(act) {
            let thin = p.px(1).max(1);
            if on {
                p.c.fill(r, round, k.tint);
            }
            if p.app.hc || !on {
                p.c.stroke(r, round, thin, k.edge);
            }
        }
        let top = p.y + pad + (head - dot) / 2;
        let b = RECT { left: p.x, top, right: p.x + dot, bottom: top + dot };
        p.c.fill(b, dot, k.field);
        let ring = p.px(if on { 6 } else { 2 });
        p.c.stroke(b, dot, ring, if on { k.on } else { k.edge });
        p.c.line(name, group, k.ink, tx, p.y + pad + head / 2, tw);
        p.c.text(help, small, k.soft, tx, p.y + pad + head + p.px(4), tw, true);
    }
    // The whole card is one control: it says its keys and help itself.
    let about = format!("{keys}. {help}");
    p.hit(r, act, name, &about);
    if p.paint {
        p.draw_keys(keys, p.x + p.w, p.y + pad + head / 2);
        let gap = p.px(16);
        let (wide, top) = ((tw - gap) / 2, p.y + pad + head + p.px(4) + help_tall + p.px(12));
        for (i, (letter, label, says)) in
            [(true, "VIE", "Tiếng Việt"), (false, "ENG", "Tiếng Anh")].into_iter().enumerate()
        {
            // Alone, Windows keeps the English label whichever of the two is typed.
            let label = match (labels, style) {
                (false, _) => "",
                (true, Style::Alone) => "ENG",
                _ => label,
            };
            let x = tx + i as i32 * (wide + gap);
            taskbar(p, RECT { left: x, top, right: x + wide, bottom: top + strip }, letter, label);
            let w = p.c.width(says, small);
            p.c.line(says, small, k.soft, x + wide - w, top + strip + p.px(4) + caption / 2, w + 1);
        }
    }
    p.y = r.bottom;
}

/// The end of the taskbar as it looks with this choice.
fn taskbar(p: &mut Pen, r: RECT, vietnamese: bool, label: &str) {
    let k = p.app.look;
    let (round, thin, gap, mid) = (p.px(4), p.px(1).max(1), p.px(10), (r.top + r.bottom) / 2);
    p.c.fill(r, round, k.btn);
    p.c.stroke(r, round, thin, k.hair);
    let (small, icons) = (p.app.fonts.help, p.app.fonts.icon);
    let clock = p.c.width("28/12", small);
    let mut right = r.right - p.px(12);
    for (text, up) in [("9:41", -8), ("28/12", 8)] {
        p.c.line(text, small, k.ink, right - p.c.width(text, small), mid + p.px(up), clock + 1);
    }
    right -= clock + gap;
    let mut glyph = |p: &mut Pen, s: &str, font| {
        let w = p.c.width(s, font);
        p.c.line(s, font, k.ink, right - w, mid, w + 1);
        right -= w + gap;
    };
    glyph(p, "\u{E767}", icons);
    glyph(p, "\u{E701}", icons);
    if !label.is_empty() {
        glyph(p, label, small);
    }
    let size = p.px(20);
    draw_letter(p.c, vietnamese, right - size, mid - size / 2, size);
    right -= size + gap;
    let half = p.px(5);
    p.c.chevron(right - half, mid, half as f32, true, k.ink);
}

fn draw_letter(c: &Canvas, vietnamese: bool, x: i32, y: i32, size: i32) {
    let png: &[u8] = if vietnamese {
        include_bytes!("../../../wingosen-tsf/icons/v-48.png")
    } else {
        include_bytes!("../../../wingosen-tsf/icons/e-48.png")
    };
    unsafe {
        let icon = CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x30000, size, size, LR_DEFAULTCOLOR);
        DrawIconEx(c.dc, x, y, icon, size, size, 0, null_mut(), DI_NORMAL);
        DestroyIcon(icon);
    }
}
