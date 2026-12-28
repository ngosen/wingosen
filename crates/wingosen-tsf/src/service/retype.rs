//! Cứu chữ: what was typed in English by mistake gets its marks when
//! Vietnamese is switched on. Only the styles that keep Ngó Sen on while
//! typing English have it: with Windows' own switch no key comes here then.

use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::GetCapture;

/// The keys typed while English and what became of them.
#[derive(Default)]
pub(super) struct Rescue {
    /// RetypeAfterSwitch.
    pub(super) on: bool,
    kept: wingosen_typing::KeptKeys,
    /// Clicks seen when a key was last kept (`click_mark`).
    clicks: Option<(u32, u32)>,
    /// The key OnTestKeyDown kept and its field, so OnKeyDown does not keep
    /// it twice.
    tested: Option<(usize, usize)>,
    /// Whether the field keys were last kept for takes no password, number
    /// or address.
    scope: Option<(usize, bool)>,
    /// The key last kept and not yet let go: another down for it is a repeat.
    held: Option<usize>,
    /// The text just changed: Esc right after puts it back.
    done: Option<Rescued>,
    /// Kept until the app takes edits again (`retype_kept`); the next key
    /// drops them.
    waiting: Option<KeptText>,
}

impl Rescue {
    /// Another field, window or context: starts over.
    pub(super) fn forget(&mut self) {
        self.waiting = None;
        self.kept.clear();
        self.scope = None;
        self.done = None;
        // Let go elsewhere, its up is never seen here.
        self.held = None;
        self.tested = None;
    }

    /// The keys kept, as the mode changes.
    pub(super) fn take(&mut self) -> KeptText {
        self.waiting = None;
        self.done = None;
        KeptText { keys: std::mem::take(&mut self.kept), clicks: self.clicks }
    }

    pub(super) fn key_up(&mut self, vk: usize) {
        // Its down went by: the next one is another key.
        self.tested = None;
        if self.held == Some(vk) {
            self.held = None;
        }
    }
}

/// What `Rescue::take` hands to `retype_kept`.
pub(super) struct KeptText {
    keys: wingosen_typing::KeptKeys,
    clicks: Option<(u32, u32)>,
}

impl TextService_Impl {
    /// A key planned while typing English, from OnTestKeyDown (`test`) or
    /// OnKeyDown. One Ngó Sen writes itself (a macro) starts over: its text
    /// is not what was typed.
    pub(super) fn follow_english_key(&self, ctx: Option<&ITfContext>, vk: usize, lparam: isize, passed: bool, test: bool) {
        let key = ctx.map(|c| (ctx_id(c), vk));
        // Some apps send keys to OnKeyDown alone (Notepad).
        let seen = !test && key.is_some() && self.inner.borrow_mut().rescue.tested.take() == key;
        if !passed {
            self.inner.borrow_mut().rescue.kept.clear();
        } else if !seen {
            self.keep_key_while_off(ctx, vk, lparam);
        }
        if test {
            self.inner.borrow_mut().rescue.tested = key;
        }
    }

    /// The field with the focus on this thread.
    pub(super) fn focused_context(&self) -> Option<ITfContext> {
        let tm = self.inner.borrow().thread_mgr.clone()?;
        unsafe { tm.GetFocus().ok()?.GetTop().ok() }
    }

    /// Whether the field is one Cứu chữ keeps out of, by its input scope;
    /// None when that could not be read. An Incognito field is not one.
    fn no_retype_field(&self, ctx: &ITfContext) -> Option<bool> {
        self.field_has_scope(ctx, &NO_RETYPE_SCOPES)
    }

    /// Keeps a key typed while English for Cứu chữ (`retype_kept`). Only
    /// while the text before the caret is known to be those keys: a click,
    /// a shortcut or a key that types no character starts over. Never in a
    /// password field or a code editor, never logged.
    fn keep_key_while_off(&self, ctx: Option<&ITfContext>, vk: usize, lparam: isize) {
        if is_toggle_or_shift(vk) || matches!(vk, 0x5B | 0x5C) {
            return;
        }
        // A held key's repeats may come one or several to a message, through
        // either sink, and WPF sends each as a new press: the keys typed can
        // no longer be counted.
        let held = std::mem::replace(&mut self.inner.borrow_mut().rescue.held, Some(vk)) == Some(vk);
        if held || lparam & 0x4000_0000 != 0 || lparam & 0xFFFF != 1 {
            self.inner.borrow_mut().rescue.kept.clear();
            return;
        }
        // A code editor's terminal cannot always be told apart: in a screen
        // reader's mode it shows the keys it sends to the shell.
        let ctx = ctx.filter(|c| self.inner.borrow().rescue.on && self.retype_route(c) && !keyboard_disabled(c));
        let Some(ctx) = ctx else {
            self.inner.borrow_mut().rescue.kept.clear();
            return;
        };
        let id = ctx_id(ctx);
        let clicks = click_mark();
        {
            let mut inner = self.inner.borrow_mut();
            if clicks.is_none() || clicks != std::mem::replace(&mut inner.rescue.clicks, clicks) {
                inner.rescue.kept.clear();
            }
        }
        // Asked once per run of keys: reading the scope takes an edit
        // session, and "show password" changes it in the same field.
        let known = {
            let inner = self.inner.borrow();
            let same = inner.rescue.scope.filter(|(f, ok)| *f == id && !(*ok && inner.rescue.kept.is_empty()));
            same.map(|(_, ok)| ok)
        };
        let not_password = known.or_else(|| {
            let ok = self.no_retype_field(ctx).map(|p| !p);
            if let Some(ok) = ok {
                self.inner.borrow_mut().rescue.scope = Some((id, ok));
            }
            ok
        });
        let mut inner = self.inner.borrow_mut();
        if not_password != Some(true) || modifier_down() {
            inner.rescue.kept.clear();
        }
        if not_password != Some(true) || clicks.is_none() || modifier_down() {
            return;
        }
        if vk == VK_BACK.0 as usize {
            inner.rescue.kept.back(id);
            return;
        }
        match typed_char(vk) {
            Some(c) => inner.rescue.kept.typed(id, c),
            None => inner.rescue.kept.clear(),
        }
    }

    /// Cứu chữ, as Vietnamese is switched on: see `retype_now`. The mode changes in a compartment callback, where Word lets no one
    /// edit at once: there it is done as soon as Word lets it.
    pub(super) fn retype_kept(&self, ctx: &ITfContext, kept: KeptText) {
        if kept.keys.is_empty() {
            return;
        }
        if self.edit(ctx, false, |_| Ok(())) {
            return self.retype_now(ctx, kept);
        }
        self.inner.borrow_mut().rescue.waiting = Some(kept);
        let this = self.to_object();
        let ctx2 = ctx.clone();
        self.request(ctx, TF_ES_ASYNC | TF_ES_READWRITE, move |_| {
            // Gone after a key, another switch or another field.
            let kept = this.inner.borrow_mut().rescue.waiting.take();
            if let Some(kept) = kept {
                this.retype_now(&ctx2, kept);
            }
            Ok(())
        });
    }

    /// The keys typed while English, typed again with marks in place of what
    /// they typed, when they are surely Vietnamese
    /// (`wingosen_typing::retyped`), where `retype_route` allows.
    fn retype_now(&self, ctx: &ITfContext, kept: KeptText) {
        let KeptText { mut keys, clicks } = kept;
        let id = ctx_id(ctx);
        let Some(typed) = keys.take(id) else { return };
        if !self.inner.borrow().rescue.on || !self.retype_route(ctx) {
            return;
        }
        let n = typed.chars().count();
        if clicks.is_none() || click_mark() != clicks {
            config::detail("retype: a click since the last key, left as typed");
            return;
        }
        // WPF leaves the focus here while a menu opened with F10 has the keys.
        if read_only(ctx) || !unsafe { GetCapture() }.is_invalid() {
            return;
        }
        // Read again: "show password" may have changed it.
        if keyboard_disabled(ctx) || self.url_field(ctx) || self.no_retype_field(ctx) != Some(false) {
            config::log("retype: not in a password, number or address field");
            return;
        }
        let Some(marked) = wingosen_typing::retyped(&typed) else {
            config::detail(&format!("retype: {n} keys left as typed"));
            return;
        };
        let (mut typed, mut marked) = (typed, marked);
        let mut done = self.replace_typed(ctx, &typed, &marked, None, true);
        // Office capitalizes the first letter of a sentence by itself.
        if matches!(done, Replaced::No)
            && let (Some(t), Some(m)) = (wingosen_typing::with_capital(&typed), wingosen_typing::with_capital(&marked))
        {
            (typed, marked) = (t, m);
            done = self.replace_typed(ctx, &typed, &marked, None, true);
        }
        match done {
            Replaced::Checked(caret) => {
                config::log(&format!("retype: {n} keys typed again with marks"));
                let mut inner = self.inner.borrow_mut();
                inner.word.moved();
                // The next key must not end a macro the old text began.
                inner.symbols.forget();
                inner.rescue.done = Some(Rescued {
                    field: id,
                    typed,
                    marked,
                    at: std::time::Instant::now(),
                    clicks,
                    caret,
                    claimed: None,
                });
            }
            Replaced::Written => {
                config::log(&format!("retype: {n} keys typed again, not read back: nothing to put back"));
                let mut inner = self.inner.borrow_mut();
                inner.word.moved();
                inner.symbols.forget();
            }
            Replaced::No => config::log(&format!("retype: {n} keys not found as a word before the caret, left as typed")),
        }
    }

    /// Whether Cứu chữ works in this field: one whose text can be read and
    /// checked first, so not consoles, code editors (a terminal in a screen
    /// reader's mode shows the keys it sends), Notepad++ (read through its
    /// window), IMM32 apps or apps typed as keys.
    fn retype_route(&self, ctx: &ITfContext) -> bool {
        let inner = self.inner.borrow();
        !inner.console
            && !inner.as_keys
            && !inner.sent_keys
            && !config::code_editor()
            && !config::excel()
            && !inner.via_window.contains(&ctx_id(ctx))
            && !is_imm_emulated(ctx)
            && !self.known_game(ctx)
    }

    /// Whether Esc may put back what Cứu chữ changed: right after it, within
    /// `RESCUE_TAKE_BACK`, in the same field, with no click between. Not Tab:
    /// in a form it moves to the next field. A key claimed in time at its
    /// test is still in time at its dispatch.
    fn rescue_undo_key(&self, ctx: &ITfContext, vk: usize, r: &Rescued) -> bool {
        vk == VK_ESCAPE.0 as usize
            && !modifier_down()
            && !key_down(VK_SHIFT.0)
            && self.inner.borrow().rescue.on
            && r.field == ctx_id(ctx)
            && (r.at.elapsed() <= RESCUE_TAKE_BACK || r.claimed == Some(vk))
            && click_mark() == r.clicks
    }

    /// OnTestKeyDown's part of `take_back_rescue`: whether to claim the key.
    /// The text changes only when the key is dispatched: a WPF handler may
    /// take it between the two. Any other key keeps the new text.
    pub(super) fn rescue_key(&self, ctx: &ITfContext, vk: usize) -> bool {
        if is_toggle_or_shift(vk) || matches!(vk, 0x5B | 0x5C) {
            return false;
        }
        let r = {
            let mut inner = self.inner.borrow_mut();
            inner.rescue.waiting = None;
            inner.rescue.done.take()
        };
        let Some(r) = r else { return false };
        let r = Rescued { claimed: None, ..r };
        // Checked before the key is claimed: a WPF control does not get it back.
        let claim = self.rescue_undo_key(ctx, vk, &r)
            && !read_only(ctx)
            && self.no_retype_field(ctx) == Some(false)
            && !matches!(self.replace_typed(ctx, &r.marked, &r.typed, Some(r.caret.clone()), false), Replaced::No);
        if claim {
            self.inner.borrow_mut().rescue.done = Some(Rescued { claimed: Some(vk), ..r });
        } else if vk == VK_ESCAPE.0 as usize {
            config::log(&format!("retype: Esc left to the app {} ms after", r.at.elapsed().as_millis()));
        }
        claim
    }

    /// Esc right after Cứu chữ puts back the keys as typed, with the
    /// caret where Cứu chữ left it and the new text still before it.
    /// Otherwise the key goes to the app.
    pub(super) fn take_back_rescue(&self, ctx: &ITfContext, vk: usize) -> bool {
        if is_toggle_or_shift(vk) || matches!(vk, 0x5B | 0x5C) {
            return false;
        }
        let r = {
            let mut inner = self.inner.borrow_mut();
            inner.rescue.waiting = None;
            inner.rescue.done.take()
        };
        let Some(r) = r else { return false };
        if !self.rescue_undo_key(ctx, vk, &r) || read_only(ctx) || self.no_retype_field(ctx) != Some(false) {
            return false;
        }
        let back = !matches!(self.replace_typed(ctx, &r.marked, &r.typed, Some(r.caret), true), Replaced::No);
        config::log(if back { "retype: put back as typed" } else { "retype: not put back, the text changed" });
        if back {
            let mut inner = self.inner.borrow_mut();
            inner.word.moved();
            inner.symbols.forget();
        }
        back
    }

    /// Replaces `from` before the caret with `to`, when the field has one
    /// selection, empty, at `at` if given, and `from` starts a word there:
    /// after whitespace, ASCII punctuation or nothing, not joined to text
    /// typed before the keys were kept. With `write` false, only says
    /// whether it would (`Written`).
    fn replace_typed(&self, ctx: &ITfContext, from: &str, to: &str, at: Option<ITfRange>, write: bool) -> Replaced {
        // Word copies text an input method edits.
        if !write || !(config::word_app() || self.rewrites_committed(ctx)) {
            return self.replace_before_caret(ctx, from, to, at, write);
        }
        crate::convert_key::settle_kept();
        let Some(Ok(kept)) = (!crate::convert_key::running()).then(crate::convert_key::keep_clipboard_typing) else {
            config::log("retype: clipboard cannot be kept, left as typed");
            return Replaced::No;
        };
        let done = self.replace_before_caret(ctx, from, to, at, write);
        if matches!(done, Replaced::No) {
            crate::convert_key::drop_kept();
        } else {
            crate::convert_key::after_typing_edit(kept);
        }
        done
    }

    fn replace_before_caret(&self, ctx: &ITfContext, from: &str, to: &str, at: Option<ITfRange>, write: bool) -> Replaced {
        let done = Rc::new(RefCell::new(Replaced::No));
        let out = done.clone();
        let (ctx2, from, mut to) = (ctx.clone(), from.to_owned(), to.to_owned());
        self.edit(ctx, write, move |ec| {
            if edit::selection_count(&ctx2, ec)? != 1 {
                return Ok(());
            }
            let Some(sel) = edit::selection(&ctx2, ec)? else { return Ok(()) };
            if !edit::is_empty(&sel, ec)? {
                config::detail("retype: text is selected");
                return Ok(());
            }
            if let Some(at) = &at
                && !unsafe { sel.IsEqualStart(ec, at, TF_ANCHOR_START) }.is_ok_and(|b| b.as_bool())
            {
                config::detail("retype: the caret is elsewhere");
                return Ok(());
            }
            let units = from.encode_utf16().count();
            let before = edit::text_before(&sel, ec, units + PATH_LOOK_BACK)?;
            // Chromium's contenteditable reports a trailing space as U+00A0;
            // it is written back as it was.
            let nbsp = from.ends_with(' ') && before.ends_with('\u{a0}');
            let read = if nbsp { format!("{} ", &before[..before.len() - '\u{a0}'.len_utf8()]) } else { before };
            let Some(lead) = read.strip_suffix(from.as_str()) else {
                config::detail(&format!("retype: other text before the caret ({} of {units})", read.encode_utf16().count()));
                return Ok(());
            };
            // A lone half of a surrogate pair reads as U+FFFD: not a word start.
            let joined = !from.starts_with(char::is_whitespace)
                && lead.chars().next_back().is_some_and(joins);
            // Nor to text after the caret: `boo` typed before a `k` is `book`.
            let continues = !from.ends_with(char::is_whitespace)
                && edit::char_after(&sel, ec)?.is_some_and(joins);
            // A path or a command pasted before the keys goes on with them.
            let slash = wingosen_typing::raw_after_slash_on()
                && (lead.ends_with('/') || wingosen_typing::run_in(lead, true).is_some_and(wingosen_typing::starts_with_slash));
            if joined || continues || slash {
                config::detail("retype: joined to the text around it");
                return Ok(());
            }
            if nbsp && to.ends_with(' ') {
                to.pop();
                to.push('\u{a0}');
            }
            if !write {
                *out.borrow_mut() = Replaced::Written;
                return Ok(());
            }
            let r = edit::write_before(ec, &sel, units, &to, 0)?;
            *out.borrow_mut() = Replaced::Written;
            // Written: a failure from here on must not say it was not.
            let checked = (|| -> Result<Option<ITfRange>> {
                let Some(r) = r else { return Ok(None) };
                edit::set_caret(&ctx2, ec, &r)?;
                let Some(sel) = edit::selection(&ctx2, ec)? else { return Ok(None) };
                if edit::text_before(&sel, ec, to.encode_utf16().count())? != to {
                    return Ok(None);
                }
                Ok(caret_at(&ctx2, &sel, ec).map(|(_, caret)| caret))
            })();
            if let Ok(Some(caret)) = checked {
                *out.borrow_mut() = Replaced::Checked(caret);
            }
            Ok(())
        });
        done.replace(Replaced::No)
    }
}

/// Whether `c` next to the kept keys makes them part of a longer word:
/// anything but whitespace and punctuation, and the brackets that type
/// ư and ơ in Microsoft layout.
fn joins(c: char) -> bool {
    !c.is_whitespace() && (!c.is_ascii_punctuation() || matches!(c, '[' | ']'))
}

/// What `replace_typed` did.
enum Replaced {
    No,
    /// Written, but the caret or the text after it could not be read.
    Written,
    /// Written and read back, the caret after it.
    Checked(ITfRange),
}

/// How far before the kept keys a `/` that makes them part of a path is
/// looked for, in UTF-16 units.
const PATH_LOOK_BACK: usize = 128;

/// How long after Cứu chữ Esc still puts the keys back.
const RESCUE_TAKE_BACK: std::time::Duration = std::time::Duration::from_secs(5);

/// What Cứu chữ changed, for Esc right after (`take_back_rescue`).
struct Rescued {
    field: usize,
    typed: String,
    marked: String,
    at: std::time::Instant,
    clicks: Option<(u32, u32)>,
    caret: ITfRange,
    /// Esc claimed at its test, to be taken at its dispatch.
    claimed: Option<usize>,
}

/// The clicks seen on this thread, to tell whether one came between two
/// looks; None when they cannot be watched.
fn click_mark() -> Option<(u32, u32)> {
    clickwatch::start().then(|| (clickwatch::starts(), clickwatch::presses()))
}
