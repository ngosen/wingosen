//! Registry reads, the log and other small calls to Windows.

use windows::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows_core::{HSTRING, PCWSTR, w};

const OURS: PCWSTR = w!("Software\\NgoSen");

fn read(root: HKEY, key: PCWSTR, name: PCWSTR, kind: REG_ROUTINE_FLAGS, buf: &mut [u8]) -> Option<usize> {
    let mut size = buf.len() as u32;
    let rc = unsafe { RegGetValueW(root, key, name, kind, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
    rc.is_ok().then_some(size as usize)
}

fn dword_at(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut buf = [0u8; 4];
    read(root, key, name, RRF_RT_REG_DWORD, &mut buf).map(|_| u32::from_ne_bytes(buf))
}

fn string_at(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 256];
    let bytes = unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), std::mem::size_of_val(&buf)) };
    read(root, key, name, RRF_RT_REG_SZ, bytes)?;
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Where Windows 11 keeps each notification-area icon's place: one subkey
/// per program, ExecutablePath (Program Files written as its folder GUID)
/// and IsPromoted, present once the user moved the icon either way.
const ICON_SETTINGS: PCWSTR = w!("Control Panel\\NotifyIconSettings");

/// Puts this program's icon on the taskbar instead of behind the overflow
/// arrow, unless the user already placed it. Some(true) done or nothing to
/// do, Some(false) the entry is not there yet (Explorer writes it after the
/// icon is added), None it cannot be read.
pub fn show_icon_on_taskbar() -> Option<bool> {
    use windows::Win32::System::Registry::{
        HKEY, KEY_READ, KEY_SET_VALUE, REG_DWORD, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegSetValueExW,
    };
    use windows_core::PWSTR;
    let mut root = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, ICON_SETTINGS, None, KEY_READ, &mut root) }.is_err() {
        return None;
    }
    let Some(own) = std::env::current_exe().ok().map(|p| p.to_string_lossy().to_lowercase()) else {
        return None;
    };
    let mut found = false;
    let mut index = 0u32;
    loop {
        let mut name = [0u16; 64];
        let mut len = name.len() as u32;
        let rc = unsafe {
            RegEnumKeyExW(root, index, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None)
        };
        if rc.is_err() {
            break;
        }
        index += 1;
        let sub = format!("Control Panel\\NotifyIconSettings\\{}", String::from_utf16_lossy(&name[..len as usize]));
        let sub_w = HSTRING::from(sub.as_str());
        let path = string_at(HKEY_CURRENT_USER, PCWSTR(sub_w.as_ptr()), w!("ExecutablePath")).unwrap_or_default();
        // Another copy's entry (a test build) must not stand for this one.
        if expand_known_folder(&path).to_lowercase() != own {
            continue;
        }
        if dword_at(HKEY_CURRENT_USER, PCWSTR(sub_w.as_ptr()), w!("IsPromoted")).is_some() {
            found = true;
            continue;
        }
        let mut key = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub_w.as_ptr()), None, KEY_SET_VALUE, &mut key) }.is_ok() {
            let one = 1u32.to_ne_bytes();
            found |= unsafe { RegSetValueExW(key, w!("IsPromoted"), None, REG_DWORD, Some(&one)) }.is_ok();
            unsafe {
                let _ = RegCloseKey(key);
            }
        }
    }
    unsafe {
        let _ = RegCloseKey(root);
    }
    Some(found)
}

/// Whether the user's language list holds the plain "Vietnamese - US
/// keyboard" (042A:00000409). Windows 11 can add it on its own after a
/// restart (as keymanapp/keyman#15507 sees for other TSF input methods).
pub fn plain_vietnamese_listed() -> bool {
    use windows::Win32::System::Registry::RRF_RT_ANY;
    let mut buf = [0u8; 8];
    read(
        HKEY_CURRENT_USER,
        w!("Control Panel\\International\\User Profile\\vi"),
        w!("042A:00000409"),
        RRF_RT_ANY,
        &mut buf,
    )
    .is_some()
}

const USER_PROFILE: PCWSTR = w!("Control Panel\\International\\User Profile");

fn languages() -> Option<Vec<String>> {
    use windows::Win32::System::Registry::RRF_RT_REG_MULTI_SZ;
    let mut buf = [0u16; 2048];
    let bytes = unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), std::mem::size_of_val(&buf)) };
    let len = read(HKEY_CURRENT_USER, USER_PROFILE, w!("Languages"), RRF_RT_REG_MULTI_SZ, bytes)? / 2;
    Some(buf[..len].split(|&c| c == 0).filter(|l| !l.is_empty()).map(String::from_utf16_lossy).collect())
}

/// The language in the user's list that holds Ngo Sen: Vietnamese, or an
/// English one the settings window moved it to. Some(None) when no language
/// does, None when the list cannot be read. A removed language can leave its
/// key behind, so only those named in the list count.
pub fn ngosen_language() -> Option<Option<u16>> {
    use windows::Win32::System::Registry::RRF_RT_ANY;
    const SUFFIX: &str = ":{FEF335C1-45C7-4881-BD3F-EFF4DE739B68}{4C471A3C-972C-4DA5-AB01-CC2F39195DF6}";
    let languages = languages()?;
    // Vietnamese first: an entry left under English beside it switches nothing.
    let ids = [crate::state::LANG_VI].into_iter().chain(wingosen_typing::ENGLISH_PROFILE_LANGUAGES);
    for id in ids {
        let name = HSTRING::from(format!("{id:04X}{SUFFIX}"));
        for language in &languages {
            let key = HSTRING::from(format!("Control Panel\\International\\User Profile\\{language}"));
            let mut value = [0u8; 8];
            if read(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), RRF_RT_ANY, &mut value).is_some() {
                return Some(Some(id));
            }
        }
    }
    Some(None)
}

pub fn ngosen_listed() -> Option<bool> {
    ngosen_language().map(|l| l.is_some())
}

/// The language that lost only its Ngo Sen entry while Windows still offers
/// it: the order of its keyboards still names it. Windows updates both when the
/// user takes a keyboard off; a program that only writes the list does not. The
/// order alone is not enough: it outlives a language taken off whole.
pub fn ngosen_overwritten() -> Option<u16> {
    if ngosen_listed() != Some(false) {
        return None;
    }
    let languages = languages()?;
    crate::state::HOMES
        .into_iter()
        .find(|(id, tag)| languages.iter().any(|l| l.eq_ignore_ascii_case(tag)) && ngosen_in_order(*id))
        .map(|(id, _)| id)
}

fn ngosen_in_order(language: u16) -> bool {
    (0..32).any(|place| {
        // GUID_TFCAT_TIP_KEYBOARD, then the place in the order.
        let key = HSTRING::from(format!(
            "Software\\Microsoft\\CTF\\SortOrder\\AssemblyItem\\{language:#010x}\\{{34745C63-B2F0-4784-8B67-5E12C8701A31}}\\{place:08x}"
        ));
        string_at(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), w!("CLSID"))
            .is_some_and(|id| id.eq_ignore_ascii_case("{FEF335C1-45C7-4881-BD3F-EFF4DE739B68}"))
    })
}

/// The keyboards loaded in this session, for the log: Windows can offer one
/// that is not in the language list.
pub fn session_keyboards() -> String {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayoutList, HKL};
    let mut list = [HKL::default(); 32];
    let n = unsafe { GetKeyboardLayoutList(Some(&mut list)) }.max(0) as usize;
    list[..n.min(list.len())].iter().map(|h| format!("{:08x}", h.0 as usize as u32)).collect::<Vec<_>>().join(" ")
}

/// Takes the plain Vietnamese keyboard out of the language list the way the
/// installer does, only while Ngo Sen stays in the list and the entry is not
/// the user's default. Not saved for uninstall to put back: Windows adds it
/// on its own, and putting it back would keep the language Ngo Sen added.
/// Runs PowerShell hidden; does not wait for it.
pub fn remove_plain_vietnamese() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const SCRIPT: &str = "$l = Get-WinUserLanguageList; \
        $vi = $l | Where-Object { $_.LanguageTag -eq 'vi' } | Select-Object -First 1; \
        $ngosen = '042A:{FEF335C1-45C7-4881-BD3F-EFF4DE739B68}{4C471A3C-972C-4DA5-AB01-CC2F39195DF6}'; \
        $default = [string](Get-ItemProperty 'HKCU:\\Control Panel\\International\\User Profile' -ErrorAction SilentlyContinue).InputMethodOverride; \
        if ($vi -and ($vi.InputMethodTips -icontains $ngosen) -and ($vi.InputMethodTips -icontains '042A:00000409') -and ($default -ine '042A:00000409')) { \
        foreach ($t in @($vi.InputMethodTips | Where-Object { $_ -ieq '042A:00000409' })) { [void]$vi.InputMethodTips.Remove($t) }; \
        Set-WinUserLanguageList $l -Force }";
    let Ok(root) = std::env::var("SystemRoot") else { return false };
    let exe = std::path::Path::new(&root).join("System32\\WindowsPowerShell\\v1.0\\powershell.exe");
    let script = format!("{}{SCRIPT}", wingosen_typing::language_list::KEEP_FORMATS);
    std::process::Command::new(exe)
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok()
}

/// Whether the user picked the plain Vietnamese keyboard as the default.
pub fn plain_vietnamese_default() -> bool {
    string_at(HKEY_CURRENT_USER, USER_PROFILE, w!("InputMethodOverride"))
        .is_some_and(|d| d.eq_ignore_ascii_case("042A:00000409"))
}

/// Explorer writes Program Files as its known-folder GUID in ExecutablePath.
fn expand_known_folder(path: &str) -> String {
    const FOLDERS: [(&str, &str); 2] = [
        ("{6D809377-6AF0-444B-8957-A3773F02200E}", "ProgramFiles"),
        ("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", "ProgramFiles(x86)"),
    ];
    for (guid, var) in FOLDERS {
        if let Some(rest) = path.strip_prefix(guid)
            && let Ok(dir) = std::env::var(var)
        {
            return format!("{dir}{rest}");
        }
    }
    path.to_string()
}

/// Writes a DWORD under HKCU\Software\NgoSen.
pub fn set_dword(name: PCWSTR, value: u32) {
    use windows::Win32::System::Registry::{REG_DWORD, RegSetKeyValueW};
    let bytes = value.to_ne_bytes();
    let _ = unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, OURS, name, REG_DWORD.0, Some(bytes.as_ptr().cast()), bytes.len() as u32)
    };
}

/// Writes a string under HKCU\Software\NgoSen.
pub fn set_string(name: PCWSTR, value: &str) {
    use windows::Win32::System::Registry::{REG_SZ, RegSetKeyValueW};
    let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let _ = unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, OURS, name, REG_SZ.0, Some(wide.as_ptr().cast()), (wide.len() * 2) as u32)
    };
}

/// A DWORD from HKLM\SOFTWARE\NgoSen: set by an administrator for every
/// user of the machine.
pub fn machine_dword(name: PCWSTR) -> Option<u32> {
    dword_at(HKEY_LOCAL_MACHINE, w!("SOFTWARE\\NgoSen"), name)
}

/// Opens a web page in the default browser.
pub fn open_url(url: &str) -> bool {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let done = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    // Greater than 32 on success.
    done.0 as usize > 32
}

/// Seconds since 1970, as kept in UpdateLastCheck (enough until 2106).
pub fn unix_now() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as u32).unwrap_or(0)
}

/// Whether Windows keeps one keyboard for all windows: the default, unless
/// "Let me use a different input method for each app window" is on.
pub fn one_keyboard_for_all() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETTHREADLOCALINPUTSETTINGS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut per_thread = windows_core::BOOL::default();
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETTHREADLOCALINPUTSETTINGS,
            0,
            Some((&raw mut per_thread).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && !per_thread.as_bool()
}

/// A DWORD from HKCU\Software\NgoSen, where the settings window saves.
pub fn dword(name: PCWSTR) -> Option<u32> {
    dword_at(HKEY_CURRENT_USER, OURS, name)
}

/// `state::starts_at_sign_in`, from the Run entry the installer wrote and Windows' record beside it.
pub fn starts_at_sign_in() -> bool {
    use windows::Win32::System::Registry::RRF_RT_REG_BINARY;
    const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
    let mut record = [0u8; 32];
    let first = read(HKEY_CURRENT_USER, APPROVED, w!("NgoSen"), RRF_RT_REG_BINARY, &mut record).filter(|n| *n > 0).map(|_| record[0]);
    // DisableCurrentUserRun, for the user or the machine.
    const POLICY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Policies\\Explorer");
    let barred = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().any(|root| dword_at(root, POLICY, w!("DisableCurrentUserRun")).is_some_and(|v| v != 0));
    crate::state::starts_at_sign_in(string_at(HKEY_CURRENT_USER, RUN, w!("NgoSen")).is_some(), first, barred)
}

/// A string from HKCU\Software\NgoSen.
pub fn string(name: PCWSTR) -> Option<String> {
    string_at(HKEY_CURRENT_USER, OURS, name)
}

/// Calls `changed` on a thread of its own once the watch is set and after
/// each value written under HKCU\Software\NgoSen: the settings window saves
/// there and tells only the input method, not this program.
pub fn watch_settings(changed: impl Fn() + Send + 'static) {
    watch(OURS, false, changed);
}

/// The same for the user's language list and the keyboards under each
/// language.
pub fn watch_languages(changed: impl Fn() + Send + 'static) {
    watch(USER_PROFILE, true, changed);
}

/// The same for Windows' own switch keys.
pub fn watch_switch_keys(changed: impl Fn() + Send + 'static) {
    watch(TOGGLE, false, changed);
}

fn watch(path: PCWSTR, subkeys: bool, changed: impl Fn() + Send + 'static) {
    use windows::Win32::System::Registry::{
        KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME, REG_OPTION_NON_VOLATILE, RegCloseKey, RegCreateKeyExW,
        RegNotifyChangeKeyValue,
    };
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
    // A pointer to a static string: usable from any thread.
    let path = path.0 as usize;
    let what = if subkeys { REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME } else { REG_NOTIFY_CHANGE_LAST_SET };
    std::thread::spawn(move || loop {
        let mut key = HKEY::default();
        let opened = unsafe {
            RegCreateKeyExW(HKEY_CURRENT_USER, PCWSTR(path as *const u16), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_NOTIFY, None, &mut key, None)
        };
        if opened.is_err() {
            log(&format!("tray: registry not watched: {opened:?}"));
            return;
        }
        let Ok(event) = (unsafe { CreateEventW(None, false, false, PCWSTR::null()) }) else {
            let _ = unsafe { RegCloseKey(key) };
            return;
        };
        // The watch fires once: it is set again before each read, so a save
        // between a change and the next watch is read too. Ends with the
        // process.
        while unsafe { RegNotifyChangeKeyValue(key, subkeys, what, Some(event), true) }.is_ok() {
            changed();
            if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
                break;
            }
        }
        let _ = unsafe { CloseHandle(event) };
        let _ = unsafe { RegCloseKey(key) };
        // The key was deleted (settings reset by hand): watch the new one.
        std::thread::sleep(std::time::Duration::from_secs(1));
    });
}

/// Whether the taskbar is light, so plain letters are drawn black. Unset on
/// Windows 10 before 1903, whose taskbar is dark.
pub fn light_taskbar() -> bool {
    dword_at(
        HKEY_CURRENT_USER,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        w!("SystemUsesLightTheme"),
    ) == Some(1)
}

/// Whether this is Windows 10 (build below 22000). Read from the registry:
/// GetVersionEx answers for the version a manifest names.
pub fn windows_10() -> bool {
    string_at(HKEY_LOCAL_MACHINE, w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"), w!("CurrentBuildNumber"))
        .and_then(|b| b.trim().parse::<u32>().ok())
        .is_some_and(|b| b < 22000)
}

/// Whether the taskbar shows the input indicator, which holds the input method's button. The desktop
/// language bar takes its place, and may itself be hidden. Windows 10 also lets the user turn it off;
/// there its windows are looked at, as Windows 11 has none. A taskbar not there yet counts as
/// showing it. A program that stands in for the taskbar shows icons, but not that button (#384).
pub fn input_indicator() -> bool {
    if taskbar_replaced() {
        return false;
    }
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, FindWindowW, IsWindowVisible, SPI_GETSYSTEMLANGUAGEBAR, SystemParametersInfoW,
    };
    let mut bar = windows_core::BOOL::default();
    let read = unsafe {
        SystemParametersInfoW(SPI_GETSYSTEMLANGUAGEBAR, 0, Some((&mut bar as *mut windows_core::BOOL).cast()), Default::default())
    };
    if read.is_ok() && bar.as_bool() {
        return false;
    }
    let find = |parent, class| unsafe { FindWindowExW(Some(parent), None, class, PCWSTR::null()) }.ok();
    let Some(notify) = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok().and_then(|bar| find(bar, w!("TrayNotifyWnd")))
    else {
        return true;
    };
    if find(notify, w!("TrayClockWClass")).is_none() && find(notify, w!("TrayInputIndicatorWClass")).is_none() {
        return true;
    }
    find(notify, w!("TrayInputIndicatorWClass")).is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd) }.as_bool())
}

/// Whether another program has a window of the taskbar's class, to get the icons that programs send
/// to the taskbar. All of them are looked at: which one is in front changes.
fn taskbar_replaced() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId};
    let mut last = None;
    // The order can change on the way, so the walk has an end.
    for _ in 0..16 {
        let Ok(bar) = (unsafe { FindWindowExW(None, last, w!("Shell_TrayWnd"), PCWSTR::null()) }) else { return false };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(bar, Some(&mut pid)) };
        if process_name(pid).is_some_and(|name| !name.eq_ignore_ascii_case("explorer.exe")) {
            return true;
        }
        last = Some(bar);
    }
    false
}

/// The Windows version for a saved typing log: "Windows 11 build
/// 22631.4602 (23H2)". ProductName still says Windows 10 on 11.
pub fn windows_version() -> String {
    let key = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let build = string_at(HKEY_LOCAL_MACHINE, key, w!("CurrentBuildNumber")).unwrap_or_default();
    let major = if build.trim().parse::<u32>().is_ok_and(|b| b < 22000) { 10 } else { 11 };
    let mut text = format!("Windows {major} build {}", build.trim());
    if let Some(ubr) = dword_at(HKEY_LOCAL_MACHINE, key, w!("UBR")) {
        text.push_str(&format!(".{ubr}"));
    }
    if let Some(name) = string_at(HKEY_LOCAL_MACHINE, key, w!("DisplayVersion")) {
        text.push_str(&format!(" ({name})"));
    }
    text
}

static CAP_CHECK: std::sync::Mutex<wingosen_typing::typing_log::CapCheck> =
    std::sync::Mutex::new(wingosen_typing::typing_log::CapCheck::new());

/// Keeps the line in the in-memory ring that "Lưu nhật ký gõ" saves, and
/// when HKCU\Software\NgoSen\Log >= 1 writes it to the debugger and to
/// %LOCALAPPDATA%\NgoSen\ime.log beside the DLL's lines (set aside as
/// ime.old.log past 5 MB). Never holds typed text: this program sees none.
pub fn log(msg: &str) {
    let line = format!("[ngosen-tray.exe:{}] {msg}", std::process::id());
    if matches!(dword(w!("Log")), Some(1..=2)) {
        let file_line = format!("{line}\n");
        unsafe { OutputDebugStringW(&HSTRING::from(file_line.as_str())) };
        if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
            let dir = std::path::Path::new(&dir).join("NgoSen");
            let mut check = CAP_CHECK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            wingosen_typing::typing_log::append_line(
                &dir,
                &file_line,
                &mut check,
                wingosen_typing::typing_log::LOG_CAP_BYTES,
                RotateLock::take,
            );
        }
    }
    wingosen_typing::typing_log::record(line);
}

/// Held while ime.log is set aside, by every process that writes it. Must
/// match the other writer's name (wingosen-tsf config.rs, ngosen-tray sys.rs).
struct RotateLock(windows::Win32::Foundation::HANDLE);

impl RotateLock {
    /// Waits a moment at most: the log never holds up typing.
    fn take() -> Option<RotateLock> {
        use windows::Win32::Foundation::{CloseHandle, WAIT_ABANDONED_0, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
        let h = unsafe { CreateMutexW(None, false, windows_core::w!("Local\\NgoSenLogRotate")) }.ok()?;
        let got = unsafe { WaitForSingleObject(h, 100) };
        if got == WAIT_OBJECT_0 || got == WAIT_ABANDONED_0 {
            Some(RotateLock(h))
        } else {
            let _ = unsafe { CloseHandle(h) };
            None
        }
    }
}

impl Drop for RotateLock {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::System::Threading::ReleaseMutex(self.0);
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

/// Gives back the memory pages not in use; they come back from the page
/// file when needed. Called after start-up and after a menu or a message,
/// whose code and fonts are not needed again soon.
pub fn trim_memory() {
    let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}

/// Copies `s` into a fixed UTF-16 field, cut to fit, with its final zero.
pub fn fill<const N: usize>(field: &mut [u16; N], s: &str) {
    let mut i = 0;
    for c in s.encode_utf16() {
        if i + 1 >= N {
            break;
        }
        field[i] = c;
        i += 1;
    }
    field[i] = 0;
}

/// The file name of a process's program; None when it may not be asked.
pub fn process_name(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let read = unsafe {
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows_core::PWSTR(buf.as_mut_ptr()), &mut len)
    };
    unsafe {
        let _ = CloseHandle(process);
    }
    read.ok()?;
    String::from_utf16_lossy(&buf[..len as usize]).rsplit('\\').next().map(str::to_string)
}

const TOGGLE: PCWSTR = w!("Keyboard Layout\\Toggle");
/// Windows' key between the keyboards of one language.
const LAYOUT_KEY: PCWSTR = w!("Layout Hotkey");

/// Windows' value for that key; Ctrl+Shift when it was never set.
pub fn windows_layout_key() -> String {
    string_at(HKEY_CURRENT_USER, TOGGLE, LAYOUT_KEY).unwrap_or("2".into())
}

/// Writes that key; the session and the apps already open follow at once.
pub fn set_windows_layout_key(value: &str) -> bool {
    use windows::Win32::System::Registry::{REG_SZ, RegSetKeyValueW};
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_SETLANGTOGGLE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let written = unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, TOGGLE, LAYOUT_KEY, REG_SZ.0, Some(wide.as_ptr().cast()), (wide.len() * 2) as u32)
    };
    let _ = unsafe { SystemParametersInfoW(SPI_SETLANGTOGGLE, 0, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    written.is_ok()
}

/// Whether this program has administrator rights. Taken as yes when Windows does not say.
pub fn elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows::Win32::System::Threading::OpenProcessToken;
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return true;
    }
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
    let read = unsafe { GetTokenInformation(token, TokenElevation, Some((&raw mut elevation).cast()), size, &mut size) };
    let _ = unsafe { CloseHandle(token) };
    read.is_err() || elevation.TokenIsElevated != 0
}
