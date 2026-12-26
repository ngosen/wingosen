//! The V and E icons, drawn by the same files as the DLL's button.

use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, DestroyIcon, GetSystemMetrics, HICON, LR_DEFAULTCOLOR, SM_CXSMICON,
};

const SIZES: [i32; 6] = [16, 20, 24, 32, 40, 48];

/// CreateIconFromResourceEx wants its buffer DWORD-aligned; include_bytes!
/// promises no alignment.
#[repr(C, align(4))]
struct Aligned<B: ?Sized>(B);

macro_rules! aligned {
    ($path:expr) => {{
        static A: &Aligned<[u8]> = &Aligned(*include_bytes!($path));
        &A.0
    }};
}

macro_rules! icon_set {
    ($name:literal) => {
        [
            aligned!(concat!("../../wingosen-tsf/icons/", $name, "-16.png")),
            aligned!(concat!("../../wingosen-tsf/icons/", $name, "-20.png")),
            aligned!(concat!("../../wingosen-tsf/icons/", $name, "-24.png")),
            aligned!(concat!("../../wingosen-tsf/icons/", $name, "-32.png")),
            aligned!(concat!("../../wingosen-tsf/icons/", $name, "-40.png")),
            aligned!(concat!("../../wingosen-tsf/icons/", $name, "-48.png")),
        ]
    };
}

static V_COLOUR: [&[u8]; 6] = icon_set!("v");
static V_WHITE: [&[u8]; 6] = icon_set!("v-white");
static V_BLACK: [&[u8]; 6] = icon_set!("v-black");
// The same with an orange dot: a legacy output charset (TCVN3, VNI) is on,
// which garbles every field but old-font documents if left on.
static V_COLOUR_LEGACY: [&[u8]; 6] = icon_set!("v-legacy");
static V_WHITE_LEGACY: [&[u8]; 6] = icon_set!("v-white-legacy");
static V_BLACK_LEGACY: [&[u8]; 6] = icon_set!("v-black-legacy");
static E_COLOUR: [&[u8]; 6] = icon_set!("e");
static E_WHITE: [&[u8]; 6] = icon_set!("e-white");
static E_BLACK: [&[u8]; 6] = icon_set!("e-black");
// Faded: Ngo Sen is off Windows' keyboard list.
static OFF_COLOUR: [&[u8]; 6] = icon_set!("off");
static OFF_WHITE: [&[u8]; 6] = icon_set!("off-white");
static OFF_BLACK: [&[u8]; 6] = icon_set!("off-black");

/// What the icons are drawn for: TrayIcon=letters, a light taskbar and the
/// small icon size, which follows the screen's scale.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Look {
    pub letters: bool,
    pub light: bool,
    pub size: i32,
    /// OutputCharset, read once for the icon and its tip.
    pub charset: &'static str,
}

impl Look {
    pub fn now() -> Self {
        let letters = crate::sys::string(windows_core::w!("TrayIcon")).is_some_and(|v| v.eq_ignore_ascii_case("letters"));
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
        let charset = crate::sys::string(windows_core::w!("OutputCharset"))
            .and_then(|v| wingosen_typing::output_charset(&v))
            .unwrap_or("Unicode");
        Look { letters, light: letters && crate::sys::light_taskbar(), size, charset }
    }
}

/// The icons for one look; destroyed when dropped.
pub struct Icons {
    pub look: Look,
    pub v: HICON,
    pub e: HICON,
    pub off: HICON,
}

impl Icons {
    pub fn new(look: Look) -> Self {
        let (v, e) = match (look.letters, look.light, look.charset != "Unicode") {
            (false, _, false) => (&V_COLOUR, &E_COLOUR),
            (false, _, true) => (&V_COLOUR_LEGACY, &E_COLOUR),
            (true, false, false) => (&V_WHITE, &E_WHITE),
            (true, false, true) => (&V_WHITE_LEGACY, &E_WHITE),
            (true, true, false) => (&V_BLACK, &E_BLACK),
            (true, true, true) => (&V_BLACK_LEGACY, &E_BLACK),
        };
        let off = match (look.letters, look.light) {
            (false, _) => &OFF_COLOUR,
            (true, false) => &OFF_WHITE,
            (true, true) => &OFF_BLACK,
        };
        let i = SIZES.iter().position(|&s| s >= look.size).unwrap_or(SIZES.len() - 1);
        let make = |set: &[&[u8]; 6]| unsafe {
            CreateIconFromResourceEx(set[i], true, 0x0003_0000, look.size, look.size, LR_DEFAULTCOLOR)
                .unwrap_or_default()
        };
        Icons { look, v: make(v), e: make(e), off: make(off) }
    }
}

impl Drop for Icons {
    fn drop(&mut self) {
        for icon in [self.v, self.e, self.off] {
            if !icon.is_invalid() {
                let _ = unsafe { DestroyIcon(icon) };
            }
        }
    }
}
