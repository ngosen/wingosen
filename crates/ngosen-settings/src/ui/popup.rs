//! The list a choice opens, and a text field's menu: a window of our own that never takes the focus.
//! Windows' menu stays light in the dark theme.
use super::*;
use crate::words::choice_icon;

const FADE_TIMER: usize = 1;
/// How solid a list begins. Its shadow is whole from the start, and a click
/// goes through a window that cannot be seen at all.
const FAINT: u8 = 90;

/// The choices of `act` in a list of our own: Windows' menu stays light in the dark theme.
pub fn open_choice(hwnd: HWND, act: Act) {
    let Some(Some((r, now, items))) = with(|a| {
        let h = a.hits.iter().find(|h| h.act == act)?;
        // The list of apps to add is a menu: none of them is picked yet.
        let now = (act.id != crate::apps::APP).then(|| a.state.picked(act.id));
        Some((h.rect, now, a.state.choices(act.id)))
    }) else {
        return;
    };
    let items = items.into_iter().enumerate().map(|(n, s)| (s, n as u32, true)).collect();
    let mut at = [POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom }];
    unsafe { MapWindowPoints(hwnd, null_mut(), at.as_mut_ptr(), 2) };
    open_popup(
        hwnd,
        RECT { left: at[0].x, top: at[0].y, right: at[1].x, bottom: at[1].y },
        items,
        now,
        Some(act),
        null_mut(),
    );
    access::opened(hwnd, act, Act { kind: Kind::Option, id: act.id, row: now.unwrap_or(0) as u32 });
}

pub fn open_popup(
    owner: HWND,
    at: RECT,
    items: Vec<(String, u32, bool)>,
    now: Option<usize>,
    act: Option<Act>,
    field: HWND,
) {
    with(|a| a.glide = None);
    close_popup();
    let fades = glides();
    unsafe {
        let dc = GetDC(owner);
        let Some((w, item, gap)) = with(|a| {
            let c = Canvas::new(dc, 1, 1)?;
            let px = |v: f32| (v * a.scale).round() as i32;
            let icon = if act.is_some_and(|x| choice_icon(x.id, 0).is_some()) { px(28.0) } else { 0 };
            Some((
                items.iter().map(|i| c.width(&i.0, a.fonts.body)).max().unwrap_or(0) + icon + px(56.0),
                px(36.0),
                px(4.0),
            ))
        })
        .flatten() else {
            ReleaseDC(owner, dc);
            return;
        };
        ReleaseDC(owner, dc);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromRect(&at, MONITOR_DEFAULTTONEAREST), &mut info);
        let work = info.rcWork;
        // On the side of the box with room for it all, else the larger one: never over the box.
        let (below, above) = (work.bottom - at.bottom - gap, at.top - gap - work.top);
        let all = item * items.len() as i32 + 2 * gap;
        let down = all <= below || (all > above && below >= above);
        let room = if down { below } else { above };
        let seen = items.len().min(((room - 2 * gap) / item).max(1) as usize);
        let (w, h) = (w.max(at.right - at.left), item * seen as i32 + 2 * gap);
        let y = if down { at.bottom + gap } else { at.top - gap - h };
        let x = at.left.min(work.right - w).max(work.left);
        let pop = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | if fades { WS_EX_LAYERED } else { 0 },
            w!("NgoSenSettingsList"),
            null(),
            WS_POPUP,
            x,
            y,
            w,
            h,
            owner,
            null_mut(),
            GetModuleHandleW(null()) as _,
            null(),
        );
        // Windows 11 rounds it and draws the shadow; Windows 10 ignores this and keeps the class's shadow.
        DwmSetWindowAttribute(pop, 33, &3i32 as *const _ as _, 4);
        let mut p = Popup {
            hwnd: pop,
            act,
            field,
            items,
            at: now,
            now,
            top: 0,
            seen,
            turned: 0,
            drag: None,
            pressed: false,
            since: None,
        };
        p.show(now.unwrap_or(0));
        if fades && !pop.is_null() {
            let timed = SetTimer(pop, FADE_TIMER, USER_TIMER_MINIMUM, None) != 0;
            SetLayeredWindowAttributes(pop, 0, if timed { FAINT } else { 255 }, LWA_ALPHA);
            p.since = Some(Instant::now());
        }
        with(|a| a.popup = Some(p));
        ShowWindow(pop, SW_SHOWNOACTIVATE);
        // Its shadow is there at once: an empty frame until the first paint.
        UpdateWindow(pop);
    }
}

pub fn close_popup() -> bool {
    let Some(Some(p)) = with(|a| a.popup.take()) else { return false };
    unsafe { DestroyWindow(p.hwnd) };
    true
}

/// Three rows a notch. While a list is open the wheel is its own: the page stays.
pub fn popup_wheel(step: i32) -> bool {
    let moved = with(|a| {
        a.popup.as_mut().filter(|p| p.seen < p.items.len()).map(|p| {
            p.turned += step * 3;
            let rows = p.turned / WHEEL_DELTA as i32;
            p.turned -= rows * WHEEL_DELTA as i32;
            (p.hwnd, p.turn((p.top as i32 - rows).max(0) as usize))
        })
    })
    .flatten();
    if let Some((pop, true)) = moved {
        unsafe { InvalidateRect(pop, null(), 0) };
    }
    moved.is_some()
}

pub fn show_row(row: usize) {
    let pop = with(|a| {
        a.popup.as_mut().filter(|p| row < p.items.len()).map(|p| {
            p.show(row);
            p.hwnd
        })
    });
    if let Some(Some(pop)) = pop {
        unsafe { InvalidateRect(pop, null(), 0) };
    }
}

/// The strip at the right with the bar, and the bar in it, of a list longer than its window.
fn popup_bar(p: &Popup, scale: f32, w: i32, h: i32) -> Option<(RECT, RECT)> {
    (p.seen < p.items.len()).then(|| {
        let px = |v: f32| (v * scale).round() as i32;
        let area = RECT { left: w - px(12.0), top: px(4.0), right: w - px(4.0), bottom: h - px(4.0) };
        (area, layout::thumb(area, p.items.len() as i32, p.top as i32, p.seen as i32, px(32.0)))
    })
}

/// The bar follows the pointer while it is held.
fn drag_bar(hwnd: HWND, x: i32, y: i32, press: bool) -> bool {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(hwnd, &mut r) };
    let held = with(|a| {
        let scale = a.scale;
        let p = a.popup.as_mut()?;
        let (area, bar) = popup_bar(p, scale, r.right, r.bottom)?;
        if press && x >= area.left {
            // Beside the bar, it comes to the pointer by its middle.
            let on = y >= bar.top && y < bar.bottom;
            p.drag = Some(if on { y - bar.top } else { (bar.bottom - bar.top) / 2 });
            if on {
                return Some(true);
            }
        }
        let Some(from) = p.drag else { return Some(false) };
        let (size, rows) = (bar.bottom - bar.top, (p.items.len() - p.seen) as i32);
        let room = (area.bottom - area.top - size).max(1);
        let to = (y - area.top - from).clamp(0, room);
        p.turn(((to * rows + room / 2) / room) as usize);
        Some(true)
    })
    .flatten()
        == Some(true);
    if held {
        unsafe {
            if press {
                SetCapture(hwnd);
            }
            InvalidateRect(hwnd, null(), 0);
        }
    }
    held
}

pub fn popup_choose(hwnd: HWND, n: usize) {
    let Some(Some((of, field, cmd, enabled))) =
        with(|a| a.popup.as_ref().and_then(|p| p.items.get(n).map(|i| (p.act, p.field, i.1, i.2))))
    else {
        return;
    };
    if !enabled {
        return;
    }
    match of {
        Some(c) => act(hwnd, Act { kind: Kind::Option, id: c.id, row: n as u32 }),
        None => {
            close_popup();
            unsafe {
                if cmd == EM_SETSEL {
                    SendMessageW(field, EM_SETSEL, 0, -1);
                } else {
                    SendMessageW(field, cmd, 0, 0);
                }
            }
        }
    }
}

/// Keys while a list is open; the focus stays where it was.
pub fn popup_key(hwnd: HWND, vk: u16) {
    let Some(Some((at, items, of, pop))) = with(|a| a.popup.as_ref().map(|p| (p.at, p.items.clone(), p.act, p.hwnd)))
    else {
        return;
    };
    let n = items.len();
    let to = match vk {
        VK_ESCAPE | VK_TAB => {
            close_popup();
            if let Some(o) = of {
                access::picked(hwnd, o);
            }
            return;
        }
        VK_RETURN | VK_SPACE => {
            match at {
                Some(i) => popup_choose(hwnd, i),
                None => {
                    close_popup();
                }
            }
            return;
        }
        VK_DOWN => Some(at.map_or(0, |i| (i + 1).min(n - 1))),
        VK_UP => Some(at.map_or(n - 1, |i| i.saturating_sub(1))),
        VK_HOME => Some(0),
        VK_END => Some(n - 1),
        _ => {
            let first = |i: usize| {
                items[i].0.chars().next().map(|c| match c {
                    'Đ' => 'D',
                    'Ừ' | 'Ư' => 'U',
                    c => c.to_ascii_uppercase(),
                })
            };
            let from = at.map_or(0, |i| i + 1);
            (0..n).map(|i| (from + i) % n).find(|&i| first(i) == char::from_u32(vk as u32))
        }
    };
    let Some(to) = to else { return };
    with(|a| {
        if let Some(p) = &mut a.popup {
            p.at = Some(to);
            p.show(to);
        }
    });
    unsafe { InvalidateRect(pop, null(), 0) };
    if let Some(o) = of {
        access::focused(hwnd, Node::Item(Act { kind: Kind::Option, id: o.id, row: to as u32 }));
    }
}

pub unsafe extern "system" fn popup_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
    let row = |y: i32| {
        with(|a| {
            let p = a.popup.as_ref()?;
            let (g, h) = ((4.0 * a.scale).round() as i32, (36.0 * a.scale).round() as i32);
            (y >= g).then(|| ((y - g) / h) as usize).filter(|n| *n < p.seen).map(|n| n + p.top)
        })
        .flatten()
    };
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => MA_NOACTIVATE as _,
            WM_ERASEBKGND => 1,
            WM_TIMER => {
                let since = with(|a| a.popup.as_ref().and_then(|p| p.since)).flatten();
                let t = since.map_or(1.0, |s| eased(s.elapsed(), FADE));
                SetLayeredWindowAttributes(hwnd, 0, FAINT + ((255 - FAINT) as f32 * t).round() as u8, LWA_ALPHA);
                if t >= 1.0 {
                    KillTimer(hwnd, wp);
                }
                0
            }
            WM_MOUSEWHEEL => {
                popup_wheel((wp >> 16) as i16 as i32);
                0
            }
            WM_LBUTTONDOWN => {
                with(|a| a.popup.as_mut().map(|p| p.pressed = true));
                drag_bar(hwnd, x, y, true);
                0
            }
            WM_CAPTURECHANGED => {
                with(|a| a.popup.as_mut().map(|p| p.drag = None));
                0
            }
            WM_MOUSEMOVE => {
                if drag_bar(hwnd, x, y, false) {
                    return 0;
                }
                let to = row(y);
                if to.is_some()
                    && with(|a| a.popup.as_mut().is_some_and(|p| std::mem::replace(&mut p.at, to) != to)) == Some(true)
                {
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_LBUTTONUP => {
                // Of the click that opened the list.
                if with(|a| a.popup.as_mut().is_some_and(|p| std::mem::take(&mut p.pressed))) != Some(true) {
                    return 0;
                }
                if with(|a| a.popup.as_ref().is_some_and(|p| p.drag.is_some())) == Some(true) {
                    ReleaseCapture();
                } else if let Some(n) = row(y) {
                    popup_choose(GetWindow(hwnd, GW_OWNER), n);
                }
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut r: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut r);
                with(|a| {
                    let Some(p) = &a.popup else { return };
                    let k = a.look;
                    let px = |v: f32| (v * a.scale).round() as i32;
                    let Some(mut c) = Canvas::new(dc, r.right, r.bottom) else { return };
                    c.fill(r, 0, k.field);
                    c.stroke(r, 0, px(1.0).max(1), if k.dark || a.hc { k.edge } else { k.hair });
                    let bar = popup_bar(p, a.scale, r.right, r.bottom).map(|b| b.1);
                    let right = r.right - if bar.is_some() { px(12.0) } else { 0 };
                    if let Some(b) = bar {
                        c.fill(b, px(4.0), k.edge);
                    }
                    for (n, (s, _, enabled)) in p.items.iter().enumerate().skip(p.top).take(p.seen) {
                        let top = px(4.0) + (n - p.top) as i32 * px(36.0);
                        let row = RECT { left: px(4.0), top, right: right - px(4.0), bottom: top + px(36.0) };
                        let on = p.at == Some(n) && *enabled;
                        if on {
                            c.fill(row, px(4.0), if a.hc { k.on } else { k.tint });
                        }
                        let ink = if on && a.hc {
                            k.on_ink
                        } else if *enabled {
                            k.ink
                        } else {
                            k.off
                        };
                        let mid = (row.top + row.bottom) / 2;
                        let mut x = px(12.0);
                        if let Some(i) = p.act.and_then(|act| choice_icon(act.id, n)) {
                            a.draw_choice_icon(&c, i, x, mid - px(10.0), px(20.0), ink);
                            x += px(28.0);
                        }
                        c.line(s, a.fonts.body, ink, x, mid, right - px(24.0) - x);
                        if p.now == Some(n) {
                            c.line(
                                "\u{E73E}",
                                a.fonts.icon,
                                if a.hc { ink } else { k.accent },
                                right - px(32.0),
                                mid,
                                px(24.0),
                            );
                        }
                    }
                    BitBlt(dc, 0, 0, r.right, r.bottom, c.dc, 0, 0, SRCCOPY);
                });
                EndPaint(hwnd, &ps);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
