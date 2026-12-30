//! Which threads have Ngo Sen on, as the DLL reports it, and what follows
//! for the icon and for the Windows 10 fix-up.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashMap;
use std::time::Duration;

pub const LANG_VI: u16 = 0x042A;
/// The keyboard layout Ngo Sen runs over, and Windows 10's extra entry has:
/// US keys (0409) under Vietnamese (042A). Another Vietnamese keyboard the
/// user picked (042A042A) is left alone.
pub const HKL_PLAIN: u32 = 0x0409_042A;

/// Past this many threads, the ones that ended are let go.
pub const PRUNE_AT: usize = 256;

/// A thread's report, and whether it came from the thread asked about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    pub on: bool,
    pub own: bool,
}

#[derive(Default)]
pub struct Threads {
    map: HashMap<u32, Entry>,
    seq: u64,
    /// Threads whose input method follows the UniKey style's mode, and their processes.
    follow: HashMap<u32, u32>,
}

struct Entry {
    pid: u32,
    on: bool,
    seq: u64,
}

impl Threads {
    pub fn set(&mut self, tid: u32, pid: u32, on: bool) {
        self.seq += 1;
        self.map.insert(tid, Entry { pid, on, seq: self.seq });
    }

    pub fn follows(&mut self, tid: u32, pid: u32) {
        self.follow.insert(tid, pid);
    }

    /// Whether an app still runs an input method from before the mode, loaded before an update: it
    /// goes on typing Vietnamese whatever the mode says.
    pub fn deaf(&self, tid: u32, pid: u32) -> bool {
        self.latest(tid, pid).is_some_and(|r| r.on) && !self.follow.values().any(|&p| p == pid)
    }

    /// Ngo Sen's state in the app typed in: the latest report from any of its
    /// threads. Windows switches the keyboard for the whole app, but Windows 11
    /// Notepad runs Ngo Sen on several threads and the one that reports a
    /// switch is not the focused one, whose own last report is stale (seen on
    /// the VM). The thread's own report only when the process is unknown.
    #[cfg(test)]
    pub fn lookup(&self, tid: u32, pid: u32) -> Option<bool> {
        self.latest(tid, pid).map(|r| r.on)
    }

    /// As `lookup`, with whether the report came from `tid` itself.
    pub fn latest(&self, tid: u32, pid: u32) -> Option<Report> {
        if pid == 0 {
            return self.map.get(&tid).map(|e| Report { on: e.on, own: true });
        }
        self.map
            .iter()
            .filter(|(_, e)| e.pid == pid)
            .max_by_key(|(_, e)| e.seq)
            .map(|(&t, e)| Report { on: e.on, own: t == tid })
    }

    /// Lets go of a thread that ended with Ngo Sen still chosen, which is no
    /// switch. Returns its process. When its report was the process's latest,
    /// the older "off" ones it had outdated go with it.
    pub fn forget(&mut self, tid: u32) -> Option<u32> {
        self.follow.remove(&tid);
        let ended = self.map.remove(&tid)?;
        if ended.on {
            self.map.retain(|_, e| e.pid != ended.pid || e.on || e.seq > ended.seq);
        }
        Some(ended.pid)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Keeps the threads `alive` says still run: an id is reused once its
    /// thread ends.
    pub fn retain(&mut self, mut alive: impl FnMut(u32) -> bool) {
        self.map.retain(|&tid, _| alive(tid));
        self.follow.retain(|&tid, _| alive(tid));
    }
}

/// Whether a report that came while the taskbar or the desktop is in front is
/// a switch made there (Ctrl+Shift). Coming to the front makes it report too,
/// but then with the keyboard the icon already shows; its other threads may
/// still tell an older one.
pub fn switched_in_shell(focused: bool, on: bool, shown: bool) -> bool {
    focused && on != shown
}

/// Whether the icon shows V: what the DLL reported, else whether the
/// keyboard is the layout Ngo Sen runs over (Windows' own Vietnamese
/// keyboard, 042A042A, is not Ngo Sen). Never on a keyboard of another
/// language when the report is the focused thread's own: the DLL does not
/// always report off when the keyboard is switched away, and its last "on"
/// would keep the icon at V in English. Another thread's report is kept: in
/// Windows 11 Notepad the thread Ngo Sen starts on reports while the focused
/// one still has the English layout (seen on the VM). With no report the
/// layout says nothing while Ngo Sen is off the keyboard list (`listed`):
/// Windows can keep the plain Vietnamese entry, which has the same one.
///
/// `home` is the language Ngo Sen is listed under: Vietnamese, or an English
/// one in the style of UniKey, where the layout is the same for both keyboards
/// of the language and only the report tells them apart.
pub fn shows_on(known: Option<Report>, hkl: u32, listed: bool, home: u16) -> bool {
    match known {
        Some(Report { on, own: true }) => on && (hkl & 0xFFFF) as u16 == home,
        Some(Report { on, own: false }) => on,
        None => listed && home == LANG_VI && hkl == HKL_PLAIN,
    }
}

/// Whether a field no app reported for is on Ngo Sen under an English `home`, whose layout both
/// keyboards have: when this program gave it Ngo Sen, or the whole session is on it.
pub fn unreported_on(hkl: u32, home: u16, given: bool, session: bool) -> bool {
    (hkl & 0xFFFF) as u16 == home && (given || session)
}

/// What to do once Windows' keyboard list was read again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ListNews {
    /// Ngo Sen is there: a later removal is told again.
    Listed,
    /// Taken off, and the user not told yet.
    Tell,
    /// Taken off and told already, also before a restart: some take it off
    /// on purpose.
    Told,
}

/// `listed` is None when the list could not be read: nothing changes then.
pub fn list_news(listed: Option<bool>, told: bool) -> Option<ListNews> {
    Some(match (listed?, told) {
        (true, _) => ListNews::Listed,
        (false, false) => ListNews::Tell,
        (false, true) => ListNews::Told,
    })
}

/// Whether Ngo Sen went off the list between the last session and this sign-in,
/// when no user was there to take it off: the language it was under. `last` is
/// written as a session ends.
pub fn lost_between_sessions(listed: Option<bool>, last: Option<u32>, sign_in: bool) -> Option<u16> {
    let home = HOMES.into_iter().map(|(id, _)| id).find(|id| last == Some(*id as u32))?;
    (sign_in && listed == Some(false)).then_some(home)
}

/// Some machines have a program that writes the list anew shortly after signing in.
pub const SIGN_IN_TIME: Duration = Duration::from_secs(5 * 60);

/// The same while the session starts: `was` is the language Ngo Sen was listed under when last read,
/// `signed_in` how long ago the user signed in, None for a start by hand. Windows' settings seen in
/// front may have been the user's way to take it off.
pub fn lost_after_sign_in(listed: Option<bool>, was: Option<u16>, signed_in: Option<Duration>, settings_seen: bool) -> Option<u16> {
    let early = signed_in.is_some_and(|t| t < SIGN_IN_TIME);
    was.filter(|_| listed == Some(false) && early && !settings_seen)
}

/// The languages Ngo Sen can be listed under, with their names in Windows' list.
pub const HOMES: [(u16, &str); 4] = [(LANG_VI, "vi"), (0x0409, "en-US"), (0x0809, "en-GB"), (0x0C09, "en-AU")];

/// Something wrote over the language list, not the user taking Ngo Sen off. Put
/// back a few times per run, not for ever against a program that keeps writing,
/// and only after a wait: Windows takes a keyboard off in several steps.
#[derive(Default)]
pub struct Overwritten {
    since: Option<Duration>,
    asked: Option<Duration>,
    tries: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PutBack {
    No,
    LookAgain(Duration),
    Now,
}

pub const OVERWRITTEN_WAIT: Duration = Duration::from_secs(10);
/// PowerShell can take long just after signing in.
pub const PUT_BACK_TIME: Duration = Duration::from_secs(60);
pub const PUT_BACK_TRIES: u8 = 3;

impl Overwritten {
    /// `now` counts from any fixed moment.
    pub fn seen(&mut self, overwritten: bool, now: Duration) -> PutBack {
        if !overwritten {
            self.since = None;
            self.asked = None;
            return PutBack::No;
        }
        if let Some(asked) = self.asked {
            // Until then the repair may still be running.
            let left = PUT_BACK_TIME.saturating_sub(now.saturating_sub(asked));
            if !left.is_zero() {
                return PutBack::LookAgain(left);
            }
        }
        if self.tries == PUT_BACK_TRIES {
            return PutBack::No;
        }
        let waited = now.saturating_sub(*self.since.get_or_insert(now));
        if waited < OVERWRITTEN_WAIT {
            return PutBack::LookAgain(OVERWRITTEN_WAIT - waited);
        }
        self.asked = Some(now);
        self.tries += 1;
        PutBack::Now
    }
}

/// Whether the extra "Vietnamese - US keyboard" entry is in use: a
/// Vietnamese keyboard without Ngo Sen on. Windows 10 always lists it and
/// Windows 11 sometimes; it types plain English letters under a VIE label,
/// so it is moved back to Ngo Sen.
pub fn on_plain_vietnamese(known: Option<bool>, hkl: u32) -> bool {
    hkl == HKL_PLAIN && known != Some(true)
}

/// Where the plain Vietnamese entry is left for: the other keyboard only
/// when the user came from Ngo Sen in this app and the app reported Ngo Sen
/// off (from any of its threads: Notepad reports from another one); Ngo Sen
/// otherwise, which runs over the same layout, so a missing report never
/// switches the user away.
pub fn leave_plain_for_ngosen(on_before: bool, report: Option<Report>) -> bool {
    !(on_before && report.is_some_and(|r| !r.on))
}

/// Ngo Sen across a locked screen: Windows goes to English on unlock, with or
/// without this program and also with Vietnamese first in the list (measured
/// on Windows 11, 2026-12-18), so Ngo Sen is switched on again when it was on.
#[derive(Clone, Copy, Default)]
pub struct Lock {
    locked: bool,
    was_on: bool,
    owed: bool,
    /// Switched on once while the reports still said on.
    early: bool,
}

impl Lock {
    pub fn locked(&self) -> bool {
        self.locked
    }

    /// Whether Windows' own switch is still waited for.
    pub fn owed(&self) -> bool {
        self.owed
    }

    pub fn lock(&mut self, on: bool) {
        if !self.locked {
            self.was_on = on;
        }
        self.locked = true;
        self.owed = false;
        self.early = false;
    }

    /// Whether Ngo Sen is to be switched on again should Windows turn it off.
    pub fn unlock(&mut self) -> bool {
        self.owed = self.locked && self.was_on;
        self.locked = false;
        self.owed
    }

    /// Right after sign-in, where Windows starts on the first keyboard of the
    /// list: Ngo Sen is owed as after an unlock.
    pub fn signed_in(&mut self) {
        self.owed = true;
        self.early = false;
    }

    /// Windows went off Ngo Sen by itself: whether to go back now, or once unlocked.
    pub fn owe(&mut self) -> bool {
        if self.locked {
            self.was_on = true;
        } else {
            self.signed_in();
        }
        !self.locked
    }

    /// What the user had last, `on` being the state now: a locked screen has
    /// a keyboard of its own.
    pub fn left_on(&self, on: bool) -> bool {
        if self.locked { self.was_on } else { on }
    }

    /// Told the field's state after the unlock: whether to switch Ngo Sen on.
    /// Once it was reported off, so that a switch the user makes next stands.
    /// Another thread's last "on" may be out of date, or the field's layout
    /// behind it (both seen in Windows 11 Notepad): then it is switched on
    /// too, and still owed until the field is seen on it.
    /// Under an English `home` the layout says nothing, and the reports decide.
    pub fn give_back(&mut self, on: bool, hkl: u32, home: u16) -> bool {
        if home == LANG_VI && (hkl & 0xFFFF) as u16 == LANG_VI {
            if on && self.early {
                self.owed = false;
            }
            return false;
        }
        if !self.owed {
            return false;
        }
        if on {
            return !std::mem::replace(&mut self.early, true);
        }
        self.owed = false;
        true
    }

    /// The app in front just reported Ngo Sen on: an early switch arrived,
    /// also when the field's layout still lags behind.
    pub fn reported_on(&mut self) {
        if self.early {
            self.owed = false;
        }
    }

    /// Ngo Sen could not be switched on: the next look tries again.
    pub fn not_given(&mut self) {
        self.owed = true;
        self.early = false;
    }

    /// The unlock has settled: switches from here on are the user's. Whether
    /// Ngo Sen was still owed.
    pub fn settled(&mut self) -> bool {
        std::mem::take(&mut self.owed)
    }
}

/// Looks at the field after a sign-in until Ngo Sen is seen there: Windows may
/// still put its own keyboard back while it brings the desktop up (seen on
/// Windows 11, 2026-12-24, also with a window in front).
#[derive(Default)]
pub struct SignIn {
    looks: u32,
    again: u32,
}

impl SignIn {
    /// How often the field is looked at, and Ngo Sen switched on once more.
    const LOOKS: u32 = 30;
    const AGAIN: u32 = 3;

    pub fn start() -> Self {
        Self { looks: Self::LOOKS, again: Self::AGAIN }
    }

    /// Ngo Sen seen on in a window ends it, once: switches from here on are the
    /// user's, and nothing is owed any more.
    pub fn seen(&mut self, window: bool, on: bool) -> bool {
        let ends = window && on && self.looks > 0;
        if ends {
            *self = Self::default();
        }
        ends
    }

    /// At each look: whether Ngo Sen is still owed.
    pub fn look(&mut self, window: bool) -> bool {
        if self.looks == 0 || (window && self.again == 0) {
            *self = Self::default();
            return false;
        }
        self.looks -= 1;
        self.again -= window as u32;
        true
    }
}

/// Whether to go back to Ngo Sen at start: it was on when the last session
/// ended, and Windows started this program at the sign-in that followed.
pub fn back_after_sign_in(left_on: Option<u32>, at_sign_in: bool) -> bool {
    left_on == Some(1) && at_sign_in
}

/// How long, in ms, after an app follows a switch it may still go back on it by
/// itself: up to 31 measured (Windows 11 Notepad, 2026-12-25). The user is not
/// that fast to see the switch and press a key.
const GOES_BACK_MS: u64 = 150;

/// An app that has not followed after this many ms is no longer waited for.
const FOLLOWS_MS: u64 = 2000;

/// A switch this program made that the app may take back once.
#[derive(Default)]
pub struct Held(Option<HeldSwitch>);

struct HeldSwitch {
    /// The app switched for: another one's reports say nothing of it.
    pid: u32,
    on: bool,
    layout: Option<u32>,
    at: u64,
    /// When the app reported `on`.
    followed: Option<u64>,
}

impl Held {
    /// `on`: what was switched to, off with the other keyboard's `layout`;
    /// `at`: when, in ms, just before Windows was asked.
    pub fn new(pid: u32, on: bool, layout: Option<u32>, at: u64) -> Self {
        Self(Some(HeldSwitch { pid, on, layout, at, followed: None }))
    }

    /// The app `pid` reported `on` at `sent`; gives the layout when that undoes
    /// the switch, told once.
    pub fn taken_back(&mut self, pid: u32, on: bool, sent: u64) -> Option<Option<u32>> {
        let h = self.0.as_mut()?;
        // Sent before the switch, it says nothing of it.
        if pid != h.pid || sent < h.at {
            return None;
        }
        let over = match h.followed {
            Some(at) => sent.saturating_sub(at) > GOES_BACK_MS,
            None => sent - h.at > FOLLOWS_MS,
        };
        if over {
            self.0 = None;
            return None;
        }
        if on == h.on {
            h.followed.get_or_insert(sent);
            return None;
        }
        h.followed?;
        self.0.take().map(|h| h.layout)
    }
}

/// What a selection of the icon is.
#[derive(Debug, PartialEq)]
pub enum Selected<B> {
    Click,
    /// The second of two, with what the first switched away from.
    Double(Option<B>),
    /// Already told by `released`.
    Told,
}

/// The clicks on the icon: one switches at once, and a second one within the
/// double-click time takes that back. Each is told twice, when the button
/// goes down and, as a selection, when it comes up. `B` is what is put back.
pub struct Clicks<B> {
    before: Option<B>,
    second: bool,
    /// Selections since the first press.
    seen: u8,
    /// Selections of a double-click already told that may still come.
    late: u8,
    /// When a first press came, its double-click not yet.
    first: Option<u64>,
    /// When a double-click came before its first press.
    swapped: Option<u64>,
}

/// How far apart, in ms, the two clicks of one double-click may come: just after
/// an install, Windows 10's busy taskbar took over half a second (2026-12-19).
const CLICKS_APART: u64 = 2000;

impl<B> Default for Clicks<B> {
    fn default() -> Self {
        Self { before: None, second: false, seen: 0, late: 0, first: None, swapped: None }
    }
}

impl<B> Clicks<B> {
    /// The button went down; `second` when Windows calls it a double-click,
    /// `now` in ms. Windows 10 may send the first click after the second.
    pub fn pressed(&mut self, second: bool, now: u64) {
        let near = |at: u64| now.saturating_sub(at) < CLICKS_APART;
        if second {
            self.second = true;
            self.swapped = if self.first.take().is_some_and(near) { None } else { Some(now) };
            if self.swapped.is_some() {
                self.before = None;
                self.seen = 0;
            }
        } else if self.swapped.take().is_some_and(near) {
            return;
        } else {
            self.second = false;
            self.first = Some(now);
            self.before = None;
            self.seen = 0;
        }
        self.late = 0;
    }

    /// The button came up, on a system that may not send the second selection:
    /// what `select` would tell for a double-click.
    pub fn released(&mut self) -> Option<Option<B>> {
        if !std::mem::take(&mut self.second) {
            return None;
        }
        self.late = 2u8.saturating_sub(self.seen);
        Some(self.before.take())
    }

    pub fn select(&mut self) -> Selected<B> {
        if self.late > 0 {
            self.late -= 1;
            return Selected::Told;
        }
        self.seen = self.seen.saturating_add(1);
        if !self.second {
            self.before = None;
            return Selected::Click;
        }
        // Windows 10 may send the first click's only now.
        Selected::Double(self.released().flatten())
    }

    pub fn switched(&mut self, before: B) {
        self.before = Some(before);
    }
}

/// Whether Windows runs the Run entry at a sign-in: it is there, and the record Task Manager's Startup
/// list keeps beside it is none or starts with an even byte. The task that starts this program ahead
/// of that entry goes by it too.
/// `barred`: a policy keeps Windows from running the user's Run entries at all.
pub fn starts_at_sign_in(entry: bool, record: Option<u8>, barred: bool) -> bool {
    entry && !barred && record.is_none_or(|b| b.is_multiple_of(2))
}

pub const ICON_LOOK_MS: u32 = 3000;
/// What decides on the icon is looked at anew for half a minute after a start.
const ICON_LOOKS: u32 = 10;
/// An icon Windows did not take is tried for three minutes.
const ICON_TRIES: u32 = 60;

/// Whether the icon is looked at again after so many looks. `missing`: it should be there and is not.
pub fn look_again(looks: u32, missing: bool) -> bool {
    looks < if missing { ICON_TRIES } else { ICON_LOOKS }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_with_an_input_method_from_before_the_mode_is_deaf() {
        let mut t = Threads::default();
        t.set(1, 10, true);
        assert!(t.deaf(1, 10));
        t.follows(2, 10);
        assert!(!t.deaf(1, 10), "one of its threads knows the mode");
        assert!(!t.deaf(3, 30), "nothing known yet");
        t.set(4, 40, false);
        assert!(!t.deaf(4, 40), "on another keyboard");
        t.retain(|tid| tid == 1);
        assert!(t.deaf(1, 10), "that thread ended");
    }

    #[test]
    fn a_switch_taken_back_at_once_is_made_again_once() {
        for want in [true, false] {
            let mut h = Held::new(1, want, Some(7), 1000);
            assert_eq!(h.taken_back(1, !want, 1020), None, "a report from before the switch");
            assert_eq!(h.taken_back(1, want, 1050), None, "the app follows");
            assert_eq!(h.taken_back(2, !want, 1080), None, "another app");
            assert_eq!(h.taken_back(1, !want, 1100), Some(Some(7)), "then goes back");
            assert_eq!(h.taken_back(1, want, 1150), None);
            assert_eq!(h.taken_back(1, !want, 1200), None, "only once");
        }
        // Both queued before the switch: they do not use it up.
        let mut h = Held::new(1, true, None, 1000);
        assert_eq!(h.taken_back(1, true, 980), None);
        assert_eq!(h.taken_back(1, false, 990), None);
        assert_eq!(h.taken_back(1, true, 1300), None, "a slow app");
        assert_eq!(h.taken_back(1, false, 1330), Some(None));
        // Later it is the user's own switch.
        let mut h = Held::new(1, true, None, 1000);
        assert_eq!(h.taken_back(1, true, 1050), None);
        assert_eq!(h.taken_back(1, false, 1250), None);
        assert_eq!(h.taken_back(1, true, 1260), None);
        assert_eq!(h.taken_back(1, false, 1270), None, "given up for good");
        assert_eq!(Held::default().taken_back(1, false, 0), None);
    }

    #[test]
    fn only_a_loss_between_sessions_is_not_the_users() {
        let vi = Some(LANG_VI as u32);
        assert_eq!(lost_between_sessions(Some(false), vi, true), Some(LANG_VI));
        assert_eq!(lost_between_sessions(Some(false), Some(0x0409), true), Some(0x0409));
        // Started by hand, off already as the session ended, or this program not running then.
        assert_eq!(lost_between_sessions(Some(false), vi, false), None);
        assert_eq!(lost_between_sessions(Some(false), Some(0), true), None);
        assert_eq!(lost_between_sessions(Some(false), None, true), None);
        assert_eq!(lost_between_sessions(Some(true), vi, true), None);
        assert_eq!(lost_between_sessions(None, vi, true), None);
    }

    #[test]
    fn every_language_of_the_profile_can_be_put_back() {
        let ids: Vec<u16> = HOMES.iter().map(|h| h.0).collect();
        assert_eq!(ids[0], wingosen_typing::VIETNAMESE_PROFILE_LANGUAGE);
        assert_eq!(ids[1..], wingosen_typing::ENGLISH_PROFILE_LANGUAGES);
    }

    #[test]
    fn ngo_sen_owed_while_locked_comes_with_the_unlock() {
        let mut l = Lock::default();
        assert!(l.owe());
        assert!(l.owed());
        l.lock(false);
        assert!(!l.owe());
        assert!(!l.owed());
        assert!(l.unlock());
    }

    #[test]
    fn a_loss_just_after_signing_in_is_not_the_users() {
        let (vi, early) = (Some(LANG_VI), Some(Duration::from_secs(100)));
        assert_eq!(lost_after_sign_in(Some(false), vi, early, false), vi);
        assert_eq!(lost_after_sign_in(Some(false), Some(0x0409), early, false), Some(0x0409));
        assert_eq!(lost_after_sign_in(Some(false), vi, early, true), None, "Windows' settings were open");
        assert_eq!(lost_after_sign_in(Some(false), vi, Some(SIGN_IN_TIME), false), None, "later");
        assert_eq!(lost_after_sign_in(Some(false), vi, None, false), None, "started by hand");
        assert_eq!(lost_after_sign_in(Some(false), None, early, false), None, "off already");
        assert_eq!(lost_after_sign_in(Some(true), vi, early, false), None);
        assert_eq!(lost_after_sign_in(None, vi, early, false), None);
    }

    #[test]
    fn an_overwritten_list_is_put_right_a_few_times_after_a_wait() {
        let at = Duration::from_secs;
        let mut o = Overwritten::default();
        assert_eq!(o.seen(true, at(5)), PutBack::LookAgain(OVERWRITTEN_WAIT));
        assert_eq!(o.seen(true, at(8)), PutBack::LookAgain(at(7)));
        // The user took it off: the order followed the list.
        assert_eq!(o.seen(false, at(9)), PutBack::No);
        assert_eq!(o.seen(true, at(20)), PutBack::LookAgain(OVERWRITTEN_WAIT));
        assert_eq!(o.seen(true, at(30)), PutBack::Now);
        // The list changes while the repair runs: no word of it yet.
        assert_eq!(o.seen(true, at(33)), PutBack::LookAgain(at(57)));
        // Not put back: tried again.
        assert_eq!(o.seen(true, at(90)), PutBack::Now);
        // Back, then overwritten again: after a new wait.
        assert_eq!(o.seen(false, at(95)), PutBack::No);
        assert_eq!(o.seen(true, at(100)), PutBack::LookAgain(OVERWRITTEN_WAIT));
        assert_eq!(o.seen(true, at(110)), PutBack::Now);
        // That was the last one: left until the next sign-in.
        assert_eq!(o.seen(true, at(170)), PutBack::No);
        assert_eq!(o.seen(false, at(175)), PutBack::No);
        assert_eq!(o.seen(true, at(200)), PutBack::No);
    }

    #[test]
    fn a_removal_is_told_once_until_listed_again() {
        assert_eq!(list_news(Some(false), false), Some(ListNews::Tell));
        assert_eq!(list_news(Some(false), true), Some(ListNews::Told));
        assert_eq!(list_news(Some(true), true), Some(ListNews::Listed));
        assert_eq!(list_news(Some(true), false), Some(ListNews::Listed));
        assert_eq!(list_news(None, false), None);
        assert_eq!(list_news(None, true), None);
    }

    #[test]
    fn off_the_list_the_leftover_entry_is_not_ngo_sen() {
        assert!(!shows_on(None, HKL_PLAIN, false, LANG_VI));
        // An app that still has Ngo Sen running says so itself.
        assert!(shows_on(Some(Report { on: true, own: true }), HKL_PLAIN, false, LANG_VI));
    }

    #[test]
    fn latest_in_process_then_thread_then_none() {
        let mut t = Threads::default();
        t.set(10, 1, true);
        t.set(11, 1, false);
        // Thread 10's own report is older than thread 11's switch.
        assert_eq!(t.lookup(10, 1), Some(false));
        assert_eq!(t.lookup(12, 1), Some(false));
        assert_eq!(t.lookup(12, 2), None);
        assert_eq!(t.lookup(10, 0), Some(true));
        assert_eq!(t.lookup(12, 0), None);
        t.set(10, 1, true);
        assert_eq!(t.lookup(11, 1), Some(true));
    }

    #[test]
    fn prune() {
        let mut t = Threads::default();
        t.set(1, 1, true);
        t.set(2, 1, true);
        t.retain(|tid| tid == 2);
        assert_eq!(t.len(), 1);
        assert_eq!(t.lookup(1, 0), None);
    }

    #[test]
    fn ended_thread_is_no_switch() {
        let mut t = Threads::default();
        t.set(10, 1, true);
        t.set(11, 1, true);
        assert_eq!(t.forget(11), Some(1));
        assert_eq!(t.latest(10, 1), Some(Report { on: true, own: true }));
        assert_eq!(t.forget(11), None);
        // An older "off" does not come back with the newer "on" gone.
        t.set(10, 1, false);
        t.set(20, 2, false);
        t.set(12, 1, true);
        t.forget(12);
        assert_eq!(t.latest(10, 1), None);
        assert_eq!(t.lookup(20, 2), Some(false));
        // A newer one stands.
        t.set(12, 1, true);
        t.set(10, 1, false);
        t.forget(12);
        assert_eq!(t.lookup(10, 1), Some(false));
    }

    #[test]
    fn lock_gives_ngosen_back_once() {
        let mut l = Lock::default();
        l.lock(true);
        assert!(l.locked());
        assert!(l.unlock());
        // Seen before Windows changes the keyboard, then after.
        assert!(!l.give_back(true, HKL_PLAIN, LANG_VI));
        assert!(l.give_back(false, 0x0409_0409, LANG_VI));
        assert!(!l.give_back(false, 0x0409_0409, LANG_VI));
    }

    #[test]
    fn lock_owes_after_an_early_switch_until_seen() {
        let mut l = Lock::default();
        l.lock(true);
        assert!(l.unlock());
        assert!(l.give_back(true, 0x0409_0409, LANG_VI));
        assert!(!l.give_back(true, 0x0409_0409, LANG_VI));
        assert!(l.give_back(false, 0x0409_0409, LANG_VI));
        assert!(!l.give_back(false, 0x0409_0409, LANG_VI));
        // Seen on it: the next switch is the user's.
        l.lock(true);
        assert!(l.unlock());
        assert!(l.give_back(true, 0x0409_0409, LANG_VI));
        assert!(!l.give_back(true, HKL_PLAIN, LANG_VI));
        assert!(!l.give_back(false, 0x0409_0409, LANG_VI));
    }

    #[test]
    fn lock_settles_on_a_fresh_report() {
        let mut l = Lock::default();
        l.lock(true);
        assert!(l.unlock());
        // No switch was made yet: the report says nothing about one.
        l.reported_on();
        assert!(l.give_back(true, 0x0409_0409, LANG_VI));
        l.reported_on();
        assert!(!l.give_back(false, 0x0409_0409, LANG_VI));
    }

    #[test]
    fn lock_tries_again_after_a_failure() {
        let mut l = Lock::default();
        l.lock(true);
        assert!(l.unlock());
        assert!(l.give_back(false, 0x0409_0409, LANG_VI));
        l.not_given();
        assert!(l.give_back(false, 0x0409_0409, LANG_VI));
    }

    #[test]
    fn lock_leaves_english_and_later_switches_alone() {
        let mut l = Lock::default();
        l.lock(false);
        assert!(!l.unlock());
        assert!(!l.give_back(false, 0x0409_0409, LANG_VI));
        l.lock(true);
        // A second notice while locked: the first one's state stands.
        l.lock(false);
        assert!(l.unlock());
        assert!(l.settled());
        assert!(!l.settled());
        assert!(!l.give_back(false, 0x0409_0409, LANG_VI));
        assert!(!l.unlock());
    }

    #[test]
    fn a_silent_app_is_on_once_given_ngo_sen() {
        // One keyboard for each window: without this every press turned Vietnamese on again.
        assert!(!unreported_on(0x0409_0409, 0x0409, false, false));
        assert!(unreported_on(0x0409_0409, 0x0409, true, false));
        assert!(unreported_on(0x0409_0409, 0x0409, false, true));
        // Moved to Windows' Vietnamese keyboard since.
        assert!(!unreported_on(0x0409_042A, 0x0409, true, true));
    }

    #[test]
    fn latest_says_whose_report() {
        let mut t = Threads::default();
        t.set(10, 1, true);
        assert_eq!(t.latest(10, 1), Some(Report { on: true, own: true }));
        assert_eq!(t.latest(11, 1), Some(Report { on: true, own: false }));
        assert_eq!(t.latest(10, 0), Some(Report { on: true, own: true }));
        // The taskbar's own report stands when another thread of the shell
        // tells an older state after it.
        t.set(10, 1, false);
        t.set(11, 1, true);
        assert_eq!(t.latest(10, 0), Some(Report { on: false, own: true }));
    }

    #[test]
    fn icon() {
        let own = |on| Some(Report { on, own: true });
        let other = |on| Some(Report { on, own: false });
        assert!(shows_on(own(true), HKL_PLAIN, true, LANG_VI));
        // The focused thread's report left from before a switch to English.
        assert!(!shows_on(own(true), 0x0409_0409, true, LANG_VI));
        // Another thread's fresh report, the focused thread not switched yet.
        assert!(shows_on(other(true), 0x0409_0409, true, LANG_VI));
        assert!(!shows_on(own(false), HKL_PLAIN, true, LANG_VI));
        assert!(!shows_on(other(false), HKL_PLAIN, true, LANG_VI));
        assert!(shows_on(None, HKL_PLAIN, true, LANG_VI));
        assert!(!shows_on(None, 0x0409_0409, true, LANG_VI));
        assert!(!shows_on(None, 0x042A_042A, true, LANG_VI));
    }

    #[test]
    fn plain_entry_left_the_way_the_user_went() {
        let off_own = Some(Report { on: false, own: true });
        assert!(leave_plain_for_ngosen(false, off_own));
        assert!(!leave_plain_for_ngosen(true, off_own));
        assert!(!leave_plain_for_ngosen(true, Some(Report { on: false, own: false })));
        // No report yet: back to Ngo Sen, never away.
        assert!(leave_plain_for_ngosen(true, None));
    }

    #[test]
    fn fix_up_only_on_vietnamese_without_ngo_sen() {
        assert!(on_plain_vietnamese(Some(false), HKL_PLAIN));
        assert!(on_plain_vietnamese(None, HKL_PLAIN));
        assert!(!on_plain_vietnamese(Some(true), HKL_PLAIN));
        // English (Ctrl+Shift) is left alone.
        assert!(!on_plain_vietnamese(Some(false), 0x0409_0409));
        // So is Windows' own Vietnamese keyboard, picked on purpose.
        assert!(!on_plain_vietnamese(Some(false), 0x042A_042A));
    }

    #[test]
    fn a_sign_in_is_looked_after_until_ngosen_is_seen() {
        let mut s = SignIn::start();
        // No window yet: waiting costs no try, and "on" there proves nothing.
        for _ in 0..5 {
            assert!(!s.seen(false, true));
            assert!(s.look(false));
        }
        // Windows put English back: switched on again, a few times only.
        for _ in 0..3 {
            assert!(!s.seen(true, false));
            assert!(s.look(true));
        }
        assert!(!s.look(true));
        assert!(!s.look(false));

        // Once seen, a switch to English is the user's.
        let mut s = SignIn::start();
        assert!(s.seen(true, true));
        assert!(!s.look(true));
        // Later sights say nothing: an unlock may owe Ngo Sen by then.
        assert!(!s.seen(true, true));

        // A desktop left alone is not waited for forever.
        let mut s = SignIn::start();
        assert_eq!((0..100).filter(|_| s.look(false)).count(), 30);
        assert!(!SignIn::default().look(true));
    }

    #[test]
    fn a_sign_in_goes_back_to_ngo_sen_when_it_was_on() {
        assert!(back_after_sign_in(Some(1), true));
        assert!(!back_after_sign_in(Some(0), true));
        assert!(!back_after_sign_in(None, true));
        // Started by hand, or by the installer or the settings window.
        assert!(!back_after_sign_in(Some(1), false));

        let mut l = Lock::default();
        l.signed_in();
        assert!(l.give_back(false, 0x0409_0409, LANG_VI));
        // Once: what the user picks next stands.
        assert!(!l.give_back(false, 0x0409_0409, LANG_VI));
    }

    #[test]
    fn a_session_ended_from_the_lock_screen_keeps_the_users_state() {
        let mut l = Lock::default();
        assert!(l.left_on(true) && !l.left_on(false));
        l.lock(true);
        assert!(l.left_on(false));
        l.unlock();
        assert!(!l.left_on(false));
    }

    #[test]
    fn a_switch_in_the_taskbar_is_told_from_its_coming_forward() {
        // The taskbar comes forward on the session's keyboard.
        assert!(!switched_in_shell(true, true, true));
        assert!(!switched_in_shell(true, false, false));
        // Ctrl+Shift there, both ways.
        assert!(switched_in_shell(true, false, true));
        assert!(switched_in_shell(true, true, false));
        // Another thread of the shell says nothing about the keyboard.
        assert!(!switched_in_shell(false, true, false));
    }

    #[test]
    fn a_double_click_gives_back_what_the_first_click_changed() {
        let mut c = Clicks::default();
        c.pressed(false, 0);
        assert_eq!(c.select(), Selected::Click);
        c.switched("V");
        c.pressed(true, 0);
        assert_eq!(c.select(), Selected::Double(Some("V")));
        c.pressed(false, 0);
        assert_eq!(c.select(), Selected::Click);
    }

    #[test]
    fn a_double_click_told_on_release_is_not_told_again() {
        let mut c = Clicks::default();
        c.pressed(false, 0);
        assert_eq!(c.released(), None);
        assert_eq!(c.select(), Selected::Click);
        c.switched("V");
        c.pressed(true, 0);
        assert_eq!(c.released(), Some(Some("V")));
        // Windows 10 sends this one only sometimes.
        assert_eq!(c.select(), Selected::Told);
        c.pressed(false, 0);
        assert_eq!(c.released(), None);
        assert_eq!(c.select(), Selected::Click);
    }

    #[test]
    fn selections_after_the_double_click_switch_nothing() {
        let mut c = Clicks::<&str>::default();
        c.pressed(false, 0);
        c.pressed(true, 0);
        assert_eq!(c.released(), Some(None));
        assert_eq!(c.select(), Selected::Told);
        assert_eq!(c.select(), Selected::Told);
        assert_eq!(c.select(), Selected::Click);
        // The first one between the second press and its release.
        c.pressed(false, 0);
        c.pressed(true, 0);
        assert_eq!(c.select(), Selected::Double(None));
        assert_eq!(c.released(), None);
        assert_eq!(c.select(), Selected::Told);
        assert_eq!(c.select(), Selected::Click);
    }

    #[test]
    fn a_first_click_sent_after_the_second_switches_nothing() {
        for (after, soon) in [(900, true), (CLICKS_APART, false)] {
            let mut c = Clicks::default();
            // An earlier click of its own.
            c.pressed(false, 0);
            assert_eq!(c.select(), Selected::Click);
            c.switched("V");
            c.pressed(true, 5000);
            assert_eq!(c.released(), Some(None));
            assert_eq!(c.select(), Selected::Told);
            c.pressed(false, 5000 + after);
            assert_eq!(c.released(), None);
            // Later than that it is a click of its own.
            assert_eq!(c.select(), if soon { Selected::Told } else { Selected::Click });
            c.pressed(false, 9000);
            assert_eq!(c.select(), Selected::Click);
        }
    }

    #[test]
    fn a_first_press_sent_during_the_second_keeps_the_double_click() {
        let mut c = Clicks::<&str>::default();
        c.pressed(true, 0);
        c.pressed(false, 10);
        assert_eq!(c.released(), Some(None));
        assert_eq!(c.select(), Selected::Told);
        assert_eq!(c.select(), Selected::Told);
        c.pressed(false, 20);
        assert_eq!(c.select(), Selected::Click);
    }

    #[test]
    fn a_double_click_puts_back_only_its_own_click() {
        let mut c = Clicks::default();
        c.pressed(false, 0);
        assert_eq!(c.select(), Selected::Click);
        c.switched("V");
        // The first press of these two was not followed by a selection.
        c.pressed(false, 0);
        c.pressed(true, 0);
        assert_eq!(c.select(), Selected::Double(None));
    }

    #[test]
    fn under_english_the_report_alone_tells_ngo_sen_from_the_other_keyboard() {
        let own = |on| Some(Report { on, own: true });
        // Both keyboards of en-US have the US layout.
        assert!(shows_on(own(true), 0x0409_0409, true, 0x0409));
        assert!(!shows_on(own(false), 0x0409_0409, true, 0x0409));
        assert!(!shows_on(None, 0x0409_0409, true, 0x0409));
        // In another language of the list it is off whatever was last reported.
        assert!(!shows_on(own(true), 0x0411_0411, true, 0x0409));
        // The plain Vietnamese entry is another language's keyboard there.
        assert!(!shows_on(None, HKL_PLAIN, true, 0x0409));
        // After an unlock the layout cannot say that the field is back on Ngo Sen.
        let mut l = Lock::default();
        l.lock(true);
        l.unlock();
        assert!(l.give_back(false, 0x0409_0409, 0x0409));
        assert!(!l.give_back(false, 0x0409_0409, 0x0409));
    }

    #[test]
    fn the_early_start_goes_by_the_switch_of_the_run_entry() {
        assert!(starts_at_sign_in(true, None, false));
        assert!(starts_at_sign_in(true, Some(2), false) && starts_at_sign_in(true, Some(6), false));
        assert!(!starts_at_sign_in(true, Some(3), false) && !starts_at_sign_in(true, Some(7), false), "switched off in Task Manager or the settings");
        assert!(!starts_at_sign_in(false, None, false), "the entry was removed");
        assert!(!starts_at_sign_in(true, None, true), "a managed PC that runs no Run entries");
    }

    #[test]
    fn an_icon_not_taken_is_tried_for_longer_than_a_slow_sign_in() {
        assert!(look_again(1, false) && look_again(1, true));
        assert!(!look_again(ICON_LOOKS, false));
        assert!(look_again(ICON_LOOKS, true));
        assert!(!look_again(ICON_TRIES, true));
    }
}
