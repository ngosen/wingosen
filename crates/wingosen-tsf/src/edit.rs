//! Edit sessions and the range helpers used inside them. Every function here
//! takes the edit cookie `ec` of a session TSF has granted.

use std::mem::ManuallyDrop;

use windows::Win32::UI::TextServices::{
    ITfContext, ITfEditSession, ITfEditSession_Impl, ITfRange, TF_AE_END, TF_ANCHOR_END,
    TF_ANCHOR_START, TF_DEFAULT_SELECTION, TF_SELECTION, TF_SELECTIONSTYLE,
};
use windows_core::{Result, implement};

use crate::sta::Sta;

type Body = Box<dyn FnOnce(u32) -> Result<()>>;

#[implement(ITfEditSession, Agile = false)]
pub struct EditSession(Sta<Option<Body>>);

impl EditSession {
    pub fn new(body: impl FnOnce(u32) -> Result<()> + 'static) -> ITfEditSession {
        EditSession(Sta::new(Some(Box::new(body)))).into()
    }
}

impl ITfEditSession_Impl for EditSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        crate::guard("DoEditSession", || match self.0.borrow_mut().take() {
            Some(body) => body(ec),
            None => Ok(()),
        })
    }
}

/// The current selection, if there is exactly one.
pub fn selection(ctx: &ITfContext, ec: u32) -> Result<Option<ITfRange>> {
    let mut sel = [TF_SELECTION::default()];
    let mut fetched = 0u32;
    unsafe { ctx.GetSelection(ec, TF_DEFAULT_SELECTION, &mut sel, &mut fetched)? };
    if fetched == 0 {
        return Ok(None);
    }
    Ok(unsafe { ManuallyDrop::take(&mut sel[0].range) })
}

/// How many selections the field has, counting up to two.
pub fn selection_count(ctx: &ITfContext, ec: u32) -> Result<u32> {
    let mut sel = [TF_SELECTION::default(), TF_SELECTION::default()];
    let mut fetched = 0u32;
    unsafe { ctx.GetSelection(ec, 0, &mut sel, &mut fetched)? };
    for s in &mut sel[..fetched as usize] {
        drop(unsafe { ManuallyDrop::take(&mut s.range) });
    }
    Ok(fetched)
}

pub fn is_empty(range: &ITfRange, ec: u32) -> Result<bool> {
    Ok(unsafe { range.IsEmpty(ec)? }.as_bool())
}

pub fn read(range: &ITfRange, ec: u32, max: usize) -> Result<String> {
    let mut buf = vec![0u16; max];
    let mut got = 0u32;
    unsafe { range.GetText(ec, 0, &mut buf, &mut got)? };
    buf.truncate(got as usize);
    Ok(String::from_utf16_lossy(&buf))
}

/// Up to `max` UTF-16 units of text just before the start of `at`.
pub fn text_before(at: &ITfRange, ec: u32, max: usize) -> Result<String> {
    let r = unsafe { at.Clone()? };
    unsafe {
        r.Collapse(ec, TF_ANCHOR_START)?;
        let mut moved = 0i32;
        r.ShiftStart(ec, -(max as i32), &mut moved, std::ptr::null())?;
    }
    read(&r, ec, max)
}

/// The character just after the end of `at`, if any.
pub fn char_after(at: &ITfRange, ec: u32) -> Result<Option<char>> {
    let r = unsafe { at.Clone()? };
    unsafe {
        r.Collapse(ec, TF_ANCHOR_END)?;
        let mut moved = 0i32;
        r.ShiftEnd(ec, 2, &mut moved, std::ptr::null())?;
    }
    Ok(read(&r, ec, 2)?.chars().next())
}

/// Up to `max` UTF-16 units of text just after the end of `at`.
pub fn text_after(at: &ITfRange, ec: u32, max: usize) -> Result<String> {
    let r = unsafe { at.Clone()? };
    unsafe {
        r.Collapse(ec, TF_ANCHOR_END)?;
        let mut moved = 0i32;
        r.ShiftEnd(ec, max as i32, &mut moved, std::ptr::null())?;
    }
    read(&r, ec, max)
}

/// `at` with its end moved to the end of the text, at most 65536 units on.
pub fn to_end(at: &ITfRange, ec: u32) -> Result<ITfRange> {
    let r = unsafe { at.Clone()? };
    let mut moved = 0i32;
    unsafe { r.ShiftEnd(ec, 0x1_0000, &mut moved, std::ptr::null())? };
    Ok(r)
}

/// Deletes the text of `range`.
pub fn clear(range: &ITfRange, ec: u32) -> Result<()> {
    unsafe { range.SetText(ec, 0, &[]) }
}

/// Replaces the `delete` UTF-16 units before the caret `at` with `insert`,
/// then puts the caret after the inserted text. Fails without touching the
/// document when fewer than `delete` units precede the caret.
pub fn replace_before(
    ctx: &ITfContext,
    ec: u32,
    at: &ITfRange,
    delete: usize,
    insert: &str,
    flags: u32,
) -> Result<()> {
    let r = write_before(ec, at, delete, insert, flags)?;
    let Some(r) = r else { return Err(windows::Win32::Foundation::E_FAIL.into()) };
    set_caret(ctx, ec, &r)
}

/// `replace_before` where `at` may hold a selection, replaced with the units
/// before it in the same edit.
pub fn replace_with_selection(
    ctx: &ITfContext,
    ec: u32,
    at: &ITfRange,
    delete: usize,
    insert: &str,
    flags: u32,
) -> Result<()> {
    let r = unsafe { at.Clone()? };
    unsafe {
        let mut moved = 0i32;
        r.ShiftStart(ec, -(delete as i32), &mut moved, std::ptr::null())?;
        if moved != -(delete as i32) {
            return Err(windows::Win32::Foundation::E_FAIL.into());
        }
        let text: Vec<u16> = insert.encode_utf16().collect();
        r.SetText(ec, flags, &text)?;
        r.Collapse(ec, TF_ANCHOR_END)?;
    }
    set_caret(ctx, ec, &r)
}

/// The text part of `replace_before`, the caret not moved: the collapsed
/// range after the inserted text, or None when the text was written but
/// that range could not be made. Fails without touching the document when
/// fewer than `delete` units precede the caret.
pub fn write_before(ec: u32, at: &ITfRange, delete: usize, insert: &str, flags: u32) -> Result<Option<ITfRange>> {
    let r = unsafe { at.Clone()? };
    unsafe {
        r.Collapse(ec, TF_ANCHOR_START)?;
        let mut moved = 0i32;
        r.ShiftStart(ec, -(delete as i32), &mut moved, std::ptr::null())?;
        if moved != -(delete as i32) {
            return Err(windows::Win32::Foundation::E_FAIL.into());
        }
        let text: Vec<u16> = insert.encode_utf16().collect();
        r.SetText(ec, flags, &text)?;
        Ok(r.Collapse(ec, TF_ANCHOR_END).is_ok().then_some(r))
    }
}

pub fn set_caret(ctx: &ITfContext, ec: u32, at: &ITfRange) -> Result<()> {
    let mut sel = TF_SELECTION {
        range: ManuallyDrop::new(Some(at.clone())),
        style: TF_SELECTIONSTYLE { ase: TF_AE_END, fInterimChar: false.into() },
    };
    let r = unsafe { ctx.SetSelection(ec, std::slice::from_ref(&sel)) };
    unsafe { ManuallyDrop::drop(&mut sel.range) };
    r
}
