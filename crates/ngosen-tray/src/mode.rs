//! Ngo Sen's own Vietnamese/English switch, for the UniKey style: the Windows keyboard stays, and
//! every process learns the mode from a global TSF compartment, elevated and sandboxed ones included.

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::TextServices::{CLSID_TF_ThreadMgr, ITfCompartment, ITfThreadMgrEx, TF_TMAE_NOACTIVATETIP};
use windows_core::{GUID, Interface, Result};

/// 1 is English; unset or anything else Vietnamese. Must match wingosen-tsf's service.rs.
const MODE: GUID = GUID::from_u128(0x7d0e3a94_52c6_4b1f_8e27_c41b96f0da35);

/// Must match SETTINGS_COMPARTMENT in wingosen-tsf's service.rs.
const SETTINGS: GUID = GUID::from_u128(0xe4c81f5d_fcd7_439d_b220_ae29997eae1e);

/// The mode as it is now; None before anything set it in this session.
pub fn english() -> Option<bool> {
    let value = with_value(&MODE, |value, _| unsafe { value.GetValue() }).ok().filter(|v| !v.is_empty())?;
    i32::try_from(&value).ok().map(|v| v == 1)
}

pub fn set_english(english: bool) -> Result<()> {
    with_value(&MODE, |value, client| unsafe { value.SetValue(client, &VARIANT::from(i32::from(english))) })
}

/// Has every app look again at its settings and at whether the icon is there, as the settings
/// window does. Any new value wakes them; a counter keeps it new.
pub fn look_again() -> Result<()> {
    with_value(&SETTINGS, |value, client| unsafe {
        let old = value.GetValue().ok().and_then(|v| i32::try_from(&v).ok()).unwrap_or(0);
        value.SetValue(client, &VARIANT::from(old.wrapping_add(1)))
    })
}

/// Made for each switch and let go after, as the profile manager is. Without NOACTIVATETIP, Windows
/// would load an input method into this program.
fn with_value<T>(guid: &GUID, act: impl FnOnce(&ITfCompartment, u32) -> Result<T>) -> Result<T> {
    unsafe {
        let tm: ITfThreadMgrEx = CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)?;
        let mut client = 0;
        tm.ActivateEx(&mut client, TF_TMAE_NOACTIVATETIP)?;
        let done = (|| {
            let value = tm.GetGlobalCompartment()?.GetCompartment(guid)?;
            act(&value, client)
        })();
        let _ = tm.cast::<windows::Win32::UI::TextServices::ITfThreadMgr>()?.Deactivate();
        done
    }
}
