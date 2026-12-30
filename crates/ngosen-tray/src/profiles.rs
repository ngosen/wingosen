//! Switching the keyboard for the whole session, as Win+Space does. The
//! profile manager is made for each switch and let go after: switches are
//! rare, and keeping it would keep the text framework's code in memory.

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Input::KeyboardAndMouse::HKL;
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, ITfInputProcessorProfileMgr, TF_INPUTPROCESSORPROFILE,
    TF_IPP_FLAG_ENABLED, TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE, TF_IPPMF_FORSESSION, TF_PROFILETYPE_INPUTPROCESSOR,
    TF_PROFILETYPE_KEYBOARDLAYOUT,
};
use windows_core::{GUID, Result};

use crate::state::LANG_VI;

const CLSID_NGOSEN: GUID = GUID::from_u128(0xFEF335C1_45C7_4881_BD3F_EFF4DE739B68);
const PROFILE_NGOSEN: GUID = GUID::from_u128(0x4C471A3C_972C_4DA5_AB01_CC2F39195DF6);
const LANG_EN_US: u16 = 0x0409;
const FLAGS: u32 = TF_IPPMF_FORSESSION | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE;

fn manager() -> Result<ITfInputProcessorProfileMgr> {
    unsafe { CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER) }
}

/// Switches to Ngo Sen (measured to work from a background process on
/// Windows 10, 2026-12-14).
///
/// `home` is the language Ngo Sen is listed under.
pub fn activate_ngosen(home: u16) -> Result<()> {
    unsafe {
        manager()?.ActivateProfile(
            TF_PROFILETYPE_INPUTPROCESSOR,
            home,
            &CLSID_NGOSEN,
            &PROFILE_NGOSEN,
            HKL::default(),
            FLAGS,
        )
    }
}

/// Whether Ngo Sen is under English with no plain keyboard on in that language: it types both, and
/// Windows' key between keyboards has nowhere to go.
pub fn alone(home: u16) -> bool {
    try_alone(home).unwrap_or(false)
}

/// As `alone`; None when Windows does not tell.
pub fn try_alone(home: u16) -> Option<bool> {
    if home == LANG_VI {
        return Some(false);
    }
    let read = || -> Result<bool> {
        let profiles = unsafe { manager()?.EnumProfiles(0)? };
        loop {
            let mut p = [TF_INPUTPROCESSORPROFILE::default()];
            let mut got = 0u32;
            unsafe { profiles.Next(&mut p, &mut got) }?;
            if got == 0 {
                return Ok(true);
            }
            let p = p[0];
            let on = p.dwFlags & TF_IPP_FLAG_ENABLED != 0;
            if on && p.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT && p.langid == home {
                return Ok(false);
            }
        }
    };
    read().inspect_err(|e| crate::sys::log(&format!("tray: keyboards not read: {e}"))).ok()
}

/// Switches to the user's first keyboard in another language, US English
/// first: the one Ctrl+Shift would reach. Gives its layout, for the caller
/// to ask the app as well; None when there is none. `layout` is taken before
/// those when it is in the list, then any keyboard of its language, another
/// Vietnamese one included: Windows tells no other program which
/// one an app uses, so with several the first is taken.
///
/// With Ngo Sen under an English `home`, the other keyboard may be one of
/// that same language.
pub fn activate_other(layout: Option<u32>, home: u16) -> Result<Option<HKL>> {
    let mgr = manager()?;
    let profiles = unsafe { mgr.EnumProfiles(0)? };
    let mut best: Option<TF_INPUTPROCESSORPROFILE> = None;
    loop {
        let mut p = [TF_INPUTPROCESSORPROFILE::default()];
        let mut got = 0u32;
        if unsafe { profiles.Next(&mut p, &mut got) }.is_err() || got == 0 {
            break;
        }
        let p = p[0];
        let wanted = |p: &TF_INPUTPROCESSORPROFILE| {
            p.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT && layout.is_some_and(|l| p.hkl.0 as usize as u32 == l)
        };
        let same_language = |p: &TF_INPUTPROCESSORPROFILE| layout.is_some_and(|l| l as u16 == p.langid);
        if p.dwFlags & TF_IPP_FLAG_ENABLED == 0 || p.clsid == CLSID_NGOSEN || (home == LANG_VI && p.langid == LANG_VI && !same_language(&p)) {
            continue;
        }
        // Under English, the keyboard beside Ngo Sen: the key that switches
        // the two only goes round that language.
        let beside = |p: &TF_INPUTPROCESSORPROFILE| home != LANG_VI && p.langid == home;
        let rank = |p: &TF_INPUTPROCESSORPROFILE| (wanted(p), same_language(p), beside(p), p.langid == LANG_EN_US);
        if best.as_ref().is_none_or(|b| rank(&p) > rank(b)) {
            best = Some(p);
        }
    }
    let Some(p) = best else { return Ok(None) };
    let mut off = false;
    if home != LANG_VI {
        // Windows 11 takes a keyboard with Ngo Sen's own layout as chosen
        // already and does nothing (measured 2026-12-25). Refused, the switch
        // below may still do.
        let done = unsafe {
            mgr.DeactivateProfile(
                TF_PROFILETYPE_INPUTPROCESSOR,
                home,
                &CLSID_NGOSEN,
                &PROFILE_NGOSEN,
                HKL::default(),
                TF_IPPMF_FORSESSION,
            )
        };
        off = done.is_ok();
        if let Err(e) = done {
            crate::sys::log(&format!("tray: Ngo Sen not switched off by itself: {e}"));
        }
    }
    if let Err(e) = unsafe { mgr.ActivateProfile(p.dwProfileType, p.langid, &p.clsid, &p.guidProfile, p.hkl, FLAGS) } {
        if off {
            // Switched off above: the caller is told nothing changed.
            let _ = activate_ngosen(home);
        }
        return Err(e);
    }
    Ok(Some(p.hkl))
}
