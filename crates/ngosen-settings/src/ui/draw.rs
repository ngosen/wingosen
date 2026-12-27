//! A back buffer: Windows draws the text (ClearType), the few shapes are filled here with smooth edges.
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;

pub struct Canvas {
    pub dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
    pub clip: RECT,
}

/// A font and the width text is wrapped to; -1 for text on one line, which is measured across.
type Fit = (usize, i32);

thread_local! {
    /// Text measured before. Windows takes up to a millisecond for each,
    /// and a page is measured whole at every step of a scroll.
    static MEASURED: RefCell<HashMap<Fit, HashMap<String, i32>>> = RefCell::new(HashMap::new());
}

/// Fonts are about to go, and Windows may give their handles to others.
pub fn forget_measures() {
    // Fonts are also dropped as the thread ends, maybe after this.
    let _ = MEASURED.try_with(|m| m.take());
}

fn measured(s: &str, fit: Fit, measure: impl FnOnce() -> i32) -> i32 {
    if let Some(v) = MEASURED.with_borrow(|m| m.get(&fit).and_then(|t| t.get(s)).copied()) {
        return v;
    }
    let v = measure();
    // Long text is pasted, not ours.
    if s.len() > 2000 {
        return v;
    }
    MEASURED.with_borrow_mut(|m| {
        // Room for any page; typed text and the widths of a window being
        // resized would otherwise pile up.
        if m.values().map(HashMap::len).sum::<usize>() >= 4000 {
            m.clear();
        }
        m.entry(fit).or_default().insert(s.to_string(), v);
    });
    v
}

/// 0xRRGGBB to GDI's order.
pub fn colorref(c: u32) -> u32 {
    (c & 0xff) << 16 | c & 0xff00 | c >> 16 & 0xff
}

impl Canvas {
    /// None when Windows has no room for the picture.
    pub fn new(screen: HDC, w: i32, h: i32) -> Option<Canvas> {
        unsafe {
            let dc = CreateCompatibleDC(screen);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..std::mem::zeroed()
            };
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap as _);
            SetBkMode(dc, TRANSPARENT as _);
            Some(Canvas {
                dc,
                bitmap,
                old,
                bits: bits as *mut u32,
                w,
                h,
                clip: RECT { left: 0, top: 0, right: w, bottom: h },
            })
        }
    }

    fn each(&mut self, r: RECT, color: u32, cover: impl Fn(f32, f32) -> f32) {
        unsafe { GdiFlush() };
        let mix = |a: u32, b: u32, k: f32| (a as f32 + (b as f32 - a as f32) * k + 0.5) as u32;
        let k = self.clip;
        for y in r.top.max(k.top).max(0)..r.bottom.min(k.bottom).min(self.h) {
            for x in r.left.max(k.left).max(0)..r.right.min(k.right).min(self.w) {
                let k = cover(x as f32 + 0.5, y as f32 + 0.5).clamp(0.0, 1.0);
                if k > 0.0 {
                    // Inside the buffer: x and y are held to its size above.
                    let p = unsafe { &mut *self.bits.add((y * self.w + x) as usize) };
                    let ch = |s: u32| mix(*p >> s & 0xff, color >> s & 0xff, k) << s;
                    *p = ch(16) | ch(8) | ch(0);
                }
            }
        }
    }

    /// Holds drawing to the part of `r` inside the present clip; returns that clip to put back.
    pub fn clip_to(&mut self, r: RECT) -> RECT {
        let old = self.clip;
        self.set_clip(RECT {
            left: r.left.max(old.left),
            top: r.top.max(old.top),
            right: r.right.min(old.right),
            bottom: r.bottom.min(old.bottom),
        });
        old
    }
    pub fn set_clip(&mut self, r: RECT) {
        self.clip = r;
        unsafe {
            let region = CreateRectRgn(r.left, r.top, r.right.max(r.left), r.bottom.max(r.top));
            SelectClipRgn(self.dc, region);
            DeleteObject(region as _);
        }
    }

    pub fn clip_none(&self) {
        unsafe { SelectClipRgn(self.dc, null_mut()) };
    }

    /// A box with nothing to blend.
    fn solid(&mut self, r: RECT, color: u32) {
        unsafe { GdiFlush() };
        let k = self.clip;
        let (left, right) = (r.left.max(k.left).max(0), r.right.min(k.right).min(self.w));
        if left >= right {
            return;
        }
        for y in r.top.max(k.top).max(0)..r.bottom.min(k.bottom).min(self.h) {
            // Inside the buffer: both are held to its size above.
            let row = unsafe {
                std::slice::from_raw_parts_mut(self.bits.add((y * self.w + left) as usize), (right - left) as usize)
            };
            row.fill(color);
        }
    }

    pub fn fill(&mut self, r: RECT, radius: i32, color: u32) {
        // The largest boxes are square, with no soft edge to work out.
        if radius == 0 { self.solid(r, color) } else { self.each(r, color, |x, y| 0.5 - distance(&r, radius, x, y)) }
    }

    /// Dims what is already drawn, under a question.
    pub fn shade(&mut self, r: RECT) {
        self.each(r, 0, |_, _| 0.45);
    }

    pub fn stroke(&mut self, r: RECT, radius: i32, width: i32, color: u32) {
        self.each(r, color, |x, y| {
            let d = distance(&r, radius, x, y);
            (0.5 - d).clamp(0.0, 1.0) - (0.5 - d - width as f32).clamp(0.0, 1.0)
        });
    }

    /// A small arrow head, pointing down or up, centred on x, y.
    pub fn chevron(&mut self, x: i32, y: i32, size: f32, up: bool, color: u32) {
        let (cx, cy, s) = (x as f32, y as f32, if up { -1.0 } else { 1.0 });
        let r = RECT {
            left: x - size as i32 - 3,
            top: y - size as i32 - 3,
            right: x + size as i32 + 3,
            bottom: y + size as i32 + 3,
        };
        self.each(r, color, |px, py| {
            let (dx, dy) = ((px - cx).abs(), (py - cy) * s);
            // The segment from (0, size/2) to (size, -size/2).
            let t = ((dx * size - (dy - size / 2.0) * size) / (2.0 * size * size)).clamp(0.0, 1.0);
            let (ex, ey) = (dx - t * size, dy - size / 2.0 + t * size);
            0.5 + size / 7.0 - (ex * ex + ey * ey).sqrt()
        });
    }

    /// Draws wrapped text, or only measures it. Returns its height.
    pub fn text(&self, s: &str, font: HFONT, color: u32, x: i32, y: i32, width: i32, paint: bool) -> i32 {
        let flags = DT_WORDBREAK | DT_NOPREFIX;
        let tall = measured(s, (font as usize, width.max(0)), || {
            let wide: Vec<u16> = s.encode_utf16().collect();
            let mut r = RECT { left: 0, top: 0, right: width, bottom: 0 };
            unsafe {
                SelectObject(self.dc, font as _);
                DrawTextW(self.dc, wide.as_ptr(), wide.len() as i32, &mut r, flags | DT_CALCRECT);
            }
            r.bottom
        });
        if paint && y < self.clip.bottom && y + tall > self.clip.top {
            let wide: Vec<u16> = s.encode_utf16().collect();
            let mut r = RECT { left: x, top: y, right: x + width, bottom: y + tall };
            unsafe {
                SelectObject(self.dc, font as _);
                SetTextColor(self.dc, colorref(color));
                DrawTextW(self.dc, wide.as_ptr(), wide.len() as i32, &mut r, flags);
            }
        }
        tall
    }

    /// One line, cut with an ellipsis when too long, centred on `mid`.
    pub fn line(&self, s: &str, font: HFONT, color: u32, x: i32, mid: i32, width: i32) {
        // An empty vector's address is no address: Wine reads there even for no letters.
        if s.is_empty() || mid + 200 <= self.clip.top || mid - 200 >= self.clip.bottom {
            return;
        }
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut r = RECT { left: x, top: mid - 200, right: x + width, bottom: mid + 200 };
        unsafe {
            SelectObject(self.dc, font as _);
            SetTextColor(self.dc, colorref(color));
            DrawTextW(
                self.dc,
                wide.as_ptr(),
                wide.len() as i32,
                &mut r,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }

    pub fn width(&self, s: &str, font: HFONT) -> i32 {
        measured(s, (font as usize, -1), || {
            let wide: Vec<u16> = s.encode_utf16().collect();
            let mut size = SIZE { cx: 0, cy: 0 };
            unsafe {
                SelectObject(self.dc, font as _);
                GetTextExtentPoint32W(self.dc, wide.as_ptr(), wide.len() as i32, &mut size);
            }
            size.cx
        })
    }
}

/// How far a point is outside a rounded box; negative inside.
fn distance(r: &RECT, radius: i32, x: f32, y: f32) -> f32 {
    let (hw, hh) = ((r.right - r.left) as f32 / 2.0, (r.bottom - r.top) as f32 / 2.0);
    let k = (radius as f32).min(hw).min(hh);
    let qx = (x - r.left as f32 - hw).abs() - hw + k;
    let qy = (y - r.top as f32 - hh).abs() - hh + k;
    qx.max(qy).min(0.0) + (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() - k
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap as _);
            DeleteDC(self.dc);
        }
    }
}
