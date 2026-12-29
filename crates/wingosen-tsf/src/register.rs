//! COM and TSF registration, run by `regsvr32` from an elevated installer.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::HKL;
use windows::Win32::UI::TextServices::{
    CLSID_TF_CategoryMgr, CLSID_TF_InputProcessorProfiles, GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
    GUID_TFCAT_TIP_KEYBOARD,
    GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT, GUID_TFCAT_TIPCAP_SECUREMODE, GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT, ITfCategoryMgr,
    ITfInputProcessorProfileMgr, ITfInputProcessorProfiles,
};
use windows_core::{GUID, HSTRING, PCWSTR, Result};

use crate::{CLSID_WINGOSEN, PROFILE_WINGOSEN, module};
use wingosen_typing::{ENGLISH_PROFILE_LANGUAGES, VIETNAMESE_PROFILE_LANGUAGE};

// The name users see; wingosen is only the repository name.
const DESCRIPTION: &str = "Ngó Sen";

/// US English keyboard layout (KLID 00000409).
const US_LAYOUT: HKL = HKL(0x0409_0409 as *mut core::ffi::c_void);

const CATEGORIES: [GUID; 4] = [
    GUID_TFCAT_TIP_KEYBOARD,
    // Lets apps ask for the look of the word being typed (no underline).
    GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
    // Store apps and the Start menu search box.
    GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    // The lock screen: Windows 11 lets no other input method be picked there, and with Ngo Sen as
    // the one English keyboard a password could not be typed (#306). It only passes keys there,
    // see `secure`.
    GUID_TFCAT_TIPCAP_SECUREMODE,
];

/// Lets Windows 11 show the V button. Windows 10 shows it without, and with it
/// keeps a place next to ENG that holds an X when there is no button (#338).
const TASKBAR: GUID = GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT;

fn clsid_key() -> String {
    format!("CLSID\\{{{:?}}}", CLSID_WINGOSEN)
}

fn dll_path() -> Vec<u16> {
    let mut buf = vec![0u16; 1024];
    let n = unsafe { GetModuleFileNameW(Some(module().into()), &mut buf) } as usize;
    buf.truncate(n);
    buf
}

/// The DLL's file name, which tells the build: two may share a version.
pub fn dll_name() -> String {
    let path = String::from_utf16_lossy(&dll_path());
    path.rsplit('\\').next().unwrap_or_default().to_owned()
}

fn check(rc: WIN32_ERROR) -> Result<()> {
    if rc.is_ok() { Ok(()) } else { Err(rc.to_hresult().into()) }
}

fn set_string(parent: HKEY, sub: &str, name: Option<&str>, value: &[u16]) -> Result<()> {
    let mut key = HKEY::default();
    unsafe {
        check(RegCreateKeyExW(
            parent,
            &HSTRING::from(sub),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        ))?;
        let mut data: Vec<u16> = value.to_vec();
        data.push(0);
        let bytes = std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2);
        let name = name.map(HSTRING::from);
        let rc = match &name {
            Some(n) => RegSetValueExW(key, n, None, REG_SZ, Some(bytes)),
            None => RegSetValueExW(key, PCWSTR::null(), None, REG_SZ, Some(bytes)),
        };
        let _ = RegCloseKey(key);
        check(rc)
    }
}

struct ComInit;

impl ComInit {
    fn new() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(ComInit)
    }
}

impl Drop for ComInit {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

/// An index past the DLL's one icon: Windows then shows the language's name.
const NO_ICON: u32 = 1;

pub fn register() -> Result<()> {
    let key = clsid_key();
    let desc: Vec<u16> = DESCRIPTION.encode_utf16().collect();
    set_string(HKEY_CLASSES_ROOT, &key, None, &desc)?;
    let inproc = format!("{key}\\InprocServer32");
    set_string(HKEY_CLASSES_ROOT, &inproc, None, &dll_path())?;
    let apartment: Vec<u16> = "Apartment".encode_utf16().collect();
    set_string(HKEY_CLASSES_ROOT, &inproc, Some("ThreadingModel"), &apartment)?;

    let _com = ComInit::new()?;
    unsafe {
        let profiles: ITfInputProcessorProfileMgr =
            CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)?;
        // Vietnamese is on for every user, as before. The English ones are
        // off until a user's language list names one: enabled by default,
        // Windows 10 loads a keyboard for languages the user never added.
        // Without an icon: Windows would show it on the taskbar in place of
        // VIE, a second V beside the tray icon. Windows 10's keyboard list has
        // a blank tile instead (measured 2026-12-25).
        let languages = [VIETNAMESE_PROFILE_LANGUAGE].into_iter().chain(ENGLISH_PROFILE_LANGUAGES);
        for language in languages {
            profiles.RegisterProfile(
                &CLSID_WINGOSEN,
                language,
                &PROFILE_WINGOSEN,
                &desc,
                &dll_path(),
                NO_ICON,
                // Without a substitute, Windows pairs the Vietnamese profile
                // with its legacy layout, which turns the number row into
                // ă â ê ô; under English the keys stay those of the US layout
                // whichever English keyboard the profile sits beside.
                US_LAYOUT,
                0,
                language == VIETNAMESE_PROFILE_LANGUAGE,
                0,
            )?;
        }
        let categories: ITfCategoryMgr =
            CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)?;
        for cat in &CATEGORIES {
            categories.RegisterCategory(&CLSID_WINGOSEN, cat, &CLSID_WINGOSEN)?;
        }
        if crate::config::windows_10() {
            // An earlier version registered it.
            let _ = categories.UnregisterCategory(&CLSID_WINGOSEN, &TASKBAR, &CLSID_WINGOSEN);
        } else {
            categories.RegisterCategory(&CLSID_WINGOSEN, &TASKBAR, &CLSID_WINGOSEN)?;
        }
    }
    Ok(())
}

pub fn unregister() -> Result<()> {
    {
        let _com = ComInit::new()?;
        unsafe {
            if let Ok(categories) = CoCreateInstance::<_, ITfCategoryMgr>(
                &CLSID_TF_CategoryMgr,
                None,
                CLSCTX_INPROC_SERVER,
            ) {
                for cat in CATEGORIES.iter().chain([&TASKBAR]) {
                    let _ = categories.UnregisterCategory(&CLSID_WINGOSEN, cat, &CLSID_WINGOSEN);
                }
            }
            if let Ok(profiles) = CoCreateInstance::<_, ITfInputProcessorProfileMgr>(
                &CLSID_TF_InputProcessorProfiles,
                None,
                CLSCTX_INPROC_SERVER,
            ) {
                for language in [VIETNAMESE_PROFILE_LANGUAGE].into_iter().chain(ENGLISH_PROFILE_LANGUAGES) {
                    let _ = profiles.UnregisterProfile(
                        &CLSID_WINGOSEN,
                        language,
                        &PROFILE_WINGOSEN,
                        0,
                    );
                }
            }
            // UnregisterProfile leaves the TIP's empty keys under CTF\TIP;
            // the older interface removes the whole entry.
            if let Ok(profiles) = CoCreateInstance::<_, ITfInputProcessorProfiles>(
                &CLSID_TF_InputProcessorProfiles,
                None,
                CLSCTX_INPROC_SERVER,
            ) {
                let _ = profiles.Unregister(&CLSID_WINGOSEN);
            }
        }
    }
    let rc = unsafe { RegDeleteTreeW(HKEY_CLASSES_ROOT, &HSTRING::from(clsid_key())) };
    if rc == ERROR_FILE_NOT_FOUND { Ok(()) } else { check(rc) }
}
