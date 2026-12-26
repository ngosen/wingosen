//! Ngo Sen's own Vietnamese/English switch, for the UniKey style: the Windows keyboard stays, and
//! every process learns the mode from a global TSF compartment, elevated and sandboxed ones included.

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::TextServices::{CLSID_TF_ThreadMgr, ITfThreadMgrEx, TF_TMAE_NOACTIVATETIP};
use windows_core::{GUID, Interface, Result};

/// 1 is English; unset or anything else Vietnamese. Must match wingosen-tsf's service.rs.
const MODE: GUID = GUID::from_u128(0x7d0e3a94_52c6_4b1f_8e27_c41b96f0da35);

/// Made for each switch and let go after, as the profile manager is. Without NOACTIVATETIP, Windows
/// would load an input method into this program.
pub fn set_english(english: bool) -> Result<()> {
    unsafe {
        let tm: ITfThreadMgrEx = CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)?;
        let mut client = 0;
        tm.ActivateEx(&mut client, TF_TMAE_NOACTIVATETIP)?;
        let done = (|| {
            let value = tm.GetGlobalCompartment()?.GetCompartment(&MODE)?;
            value.SetValue(client, &VARIANT::from(i32::from(english)))
        })();
        let _ = tm.cast::<windows::Win32::UI::TextServices::ITfThreadMgr>()?.Deactivate();
        done
    }
}
