//! How this machine is set up for Ngó Sen, asked of Windows; the changes to its keyboard list the
//! check page offers; and the report to send with a problem.

use crate::keys;
use crate::machine::{AppLines, Check, ExtraKeyboards, NGO_SEN, PLAIN, same};
use crate::registry::{self, User, machine_text, user_value};
use crate::store::{self, Area, Value};
use crate::switching::{self, Key, Style, TIP_SUFFIX};
use crate::{dll, startup, sys};
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::TextServices::{CLSID_TF_InputProcessorProfiles, ITfInputProcessorProfiles};
use windows_core::GUID;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, GetCurrentProcessId};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayoutList, UnloadKeyboardLayout};
use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_SETLANGTOGGLE, SystemParametersInfoW};
use wingosen_typing::hotkey::Hotkey;
use wingosen_typing::language_list::KEEP_FORMATS;
use wingosen_typing::own_mode;

// Same as $Clsid and $ProfileId in installer/common.ps1.
const CLSID: GUID = GUID::from_u128(0xfef335c1_45c7_4881_bd3f_eff4de739b68);
const PROFILE: GUID = GUID::from_u128(0x4c471a3c_972c_4da5_ab01_cc2f39195df6);
const USER_PROFILE: &str = r"Control Panel\International\User Profile";
const TOGGLE: &str = r"Keyboard Layout\Toggle";
const NGOSEN: &str = r"Software\NgoSen";
/// The installer's note that Windows' own Vietnamese layout is still loaded (Update-SignInPending in
/// installer/common.ps1), in a
/// volatile key that goes at sign-out.
const SIGN_IN: &str = r"Software\NgoSen\SignInPending";

/// 1 from a first install until the user has said how to switch (Update-SettingsVersion in
/// installer/common.ps1); the tray program opens the question while it is there.
const ASKED: &str = "AskSwitching";

/// Windows keeps the keyboard of the language it is displayed in.
pub fn vietnamese_windows() -> bool {
    let language = unsafe { GetUserDefaultUILanguage() };
    language & 0x3FF == 0x2A
}

pub fn sign_in_pending() -> bool {
    registry::user_key_exists(SIGN_IN)
}

/// Whether the question is still open. A style chosen in the settings since answers it.
pub fn to_ask() -> bool {
    if user_value(NGOSEN, ASKED).and_then(|v| v.as_dword()) != Some(1) {
        return false;
    }
    match switching().0 {
        Some(Style::Windows) => true,
        // Off the list there is nothing to switch yet: asked once it is back.
        None => false,
        Some(_) => {
            set_asked();
            false
        }
    }
}

pub fn set_asked() {
    let _ = registry::set_user_value(NGOSEN, ASKED, &Value::dword(0));
}

/// Whether US English is all the user types besides Ngó Sen.
pub fn english_only() -> bool {
    let put_away = user_value(&format!(r"{NGOSEN}\WindowsInputMethods"), "Removed").and_then(|v| v.as_list());
    // The installer's own English, for a list of Vietnamese alone.
    let added = user_value(NGOSEN, "AddedEnglish").is_some();
    put_away.is_none_or(|l| l.is_empty()) && !added && switching::english_only(&languages())
}

/// Whether one language would be left with Ngó Sen alone, so that Windows shows none next to the clock.
/// The Vietnamese keyboards the installer put away do not come back for it.
pub fn one_language_alone() -> bool {
    !vietnamese_windows() && switching::english_only(&languages())
}

pub fn all() -> Vec<Check> {
    let registered = registered();
    let listed = in_keyboard_list(registered.ok);
    let works = registered.ok && listed.ok;
    let mut all = vec![registered, listed, switch_key(), tray(), app_containers(), Check::other_apps(&typing_apps())];
    // Under English, a Vietnamese keyboard of Windows is another language and not in the way.
    if !switching::style(&languages()).is_some_and(Style::own_mode) {
        let at = all.len() - 1;
        all.insert(at, no_other_keyboard(works));
    }
    if sign_in_pending() {
        all.insert(0, Check::sign_in());
    }
    all
}

fn registered() -> Check {
    let there = |p: &Option<String>| p.as_ref().is_some_and(|p| Path::new(p).is_file());
    let (x64, x86) = (dll::path(false), dll::path(true));
    let (ok, detail, report) = match (there(&x64), there(&x86)) {
        (true, true) => (true, "Cho cả app 64-bit và app 32-bit.", "registered, 64-bit and 32-bit"),
        (true, false) => (
            false,
            "Thiếu cho app 32-bit như WPS Office: ở đó không gõ được tiếng Việt.",
            if x86.is_none() { "32-bit not registered" } else { "32-bit file missing" },
        ),
        _ => (
            false,
            "Windows không tìm thấy bộ gõ: app không gõ được tiếng Việt.",
            if x64.is_none() { "64-bit not registered" } else { "64-bit file missing" },
        ),
    };
    Check::new("Bộ gõ đã cài vào Windows", ok, detail, report)
}

/// The languages in the user's list, each with its keyboards among other names. Only those in the
/// list: a removed one can leave its key behind.
fn languages() -> Vec<(String, Vec<String>)> {
    let names = user_value(USER_PROFILE, "Languages").and_then(|v| v.as_list()).unwrap_or_default();
    names
        .into_iter()
        .map(|name| {
            let tips = registry::user_value_names(&format!(r"{USER_PROFILE}\{name}"));
            (name, tips)
        })
        .collect()
}

/// Whether a language in the user's list, what Windows' Settings shows, holds Ngó Sen.
fn in_user_list() -> bool {
    switching::style(&languages()).is_some()
}

/// The language whose keyboards hold Ngó Sen: Vietnamese, or the English one of the other style.
fn listed_language() -> Option<u16> {
    let all = languages();
    let style = switching::style(&all)?;
    let ids = all.iter().filter_map(|l| switching::our_tip(&l.1)).filter_map(|t| u16::from_str_radix(&t[..4], 16).ok());
    ids.clone().find(|id| (*id == 0x042A) == (style == Style::Windows))
}

/// The two keys of Windows in effect, between languages and between keyboards of one, as
/// Get-EffectiveHotkey in installer/common.ps1 reads them. The second one is off in Windows while the
/// tray program switches with it.
fn toggles() -> (String, String) {
    let get = |name| user_value(TOGGLE, name).and_then(|v| v.as_text());
    // Before SwitchTapTaken, which the tray program writes first.
    let layout = get("Layout Hotkey").unwrap_or("2".into());
    let taken = user_value(NGOSEN, "SwitchTapTaken").and_then(|v| v.as_text());
    let layout = own_mode::users_key(&layout, taken.as_deref()).map_or(layout, |k| k.windows().into());
    (get("Language Hotkey").or_else(|| get("Hotkey")).unwrap_or("1".into()), layout)
}

/// Where the keyboard is listed and the key that switches, for the first page.
pub fn switching() -> (Option<Style>, Key) {
    let style = switching::style(&languages());
    let (language, layout) = toggles();
    (style, switching::key(style.unwrap_or(Style::Windows), &language, &layout))
}

/// Whether the profile is on for this user; None when TSF cannot be asked.
fn profile_enabled() -> Option<bool> {
    unsafe {
        let profiles: ITfInputProcessorProfiles =
            CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER).ok()?;
        profiles.IsEnabledLanguageProfile(&CLSID, listed_language()?, &PROFILE).ok().map(|on| on.as_bool())
    }
}

/// `installed`: the input method is registered, so adding it to the list is all that is missing.
fn in_keyboard_list(installed: bool) -> Check {
    // An install that failed halfway can leave the list and TSF's flag for the profile apart.
    let listed = in_user_list();
    let on = if listed { profile_enabled() } else { Some(false) };
    let (detail, report) = match on {
        Some(true) if switching::style(&languages()) == Some(Style::Alone) => {
            ("Là bàn phím duy nhất cho tiếng Anh và tiếng Việt.", "in the keyboard list, alone")
        }
        Some(true) => ("Chọn được bằng Win+Space hoặc ở thanh tác vụ.", "in the keyboard list"),
        Some(false) if !listed => (
            "Đã bị gỡ khỏi danh sách bàn phím của Windows, nên không chọn được. Mục Vietnamese của Windows chứa cả Ngó Sen: bỏ mục đó là mất Ngó Sen.",
            "not in the keyboard list",
        ),
        Some(false) => {
            ("Windows đang tắt Ngó Sen trong danh sách bàn phím, nên không chọn được.", "not in the keyboard list")
        }
        None => ("Windows không cho biết.", "keyboard list unknown"),
    };
    let addable = installed && !listed;
    let check = Check::new("Ngó Sen có trong danh sách bàn phím", on == Some(true), detail, report);
    Check { addable, by_hand: addable, ..check }
}

/// Which key of Windows switches. Every choice is the user's own, so this only says it.
/// The user's own switch key as saved, and whether the tray program runs but
/// says Windows did not give it the chord.
pub fn own_key() -> (Option<Hotkey>, bool) {
    let text = |name| user_value(NGOSEN, name).and_then(|v| v.as_text()).unwrap_or_default();
    let saved = text("SwitchHotkey");
    let key = Hotkey::parse(&saved);
    let lost = key.is_some() && !sys::tray_window().is_null() && text("SwitchHotkeyHeld") != saved;
    (key, lost)
}

/// Saves the user's own switch key, or takes it away; the tray program follows.
pub fn set_own_key(key: Option<Hotkey>) -> bool {
    let text = key.and_then(|k| k.saved()).unwrap_or_default();
    registry::set_user_value(NGOSEN, "SwitchHotkey", &Value::text(&text)).is_ok()
}

/// While the tray program is gone.
fn ctrl_shift_stands_in() -> bool {
    let get = |name| user_value(TOGGLE, name).and_then(|v| v.as_text());
    let (language, layout) = (get("Language Hotkey").or_else(|| get("Hotkey")), get("Layout Hotkey"));
    let taken = user_value(NGOSEN, "SwitchTapTaken").and_then(|v| v.as_text());
    own_mode::stands_in(language.as_deref(), layout.as_deref(), taken.as_deref())
}

fn switch_key() -> Check {
    let (style, key) = switching();
    let detail = match (key, style) {
        _ if own_key().0.is_some() => {
            let (own, lost) = own_key();
            let own = own.map(|k| k.label()).unwrap_or_default();
            if lost {
                format!(
                    "{own} đang bị một chương trình khác giữ nên chưa chạy. Chọn tổ hợp khác ở trang Gõ chữ.{}",
                    if style == Some(Style::Alone) { "" } else { " Win+Space vẫn đổi được." }
                )
            } else if style.is_some_and(Style::own_mode) {
                format!("Bấm {own} để đổi V / E khi biểu tượng Ngó Sen đang chạy.")
            } else {
                format!(
                    "Bấm {own} để đổi giữa tiếng Anh và Ngó Sen khi biểu tượng Ngó Sen đang chạy. Win+Space cũng được."
                )
            }
        }
        (Key::None, Some(Style::Alone)) => {
            "Bấm biểu tượng V / E cạnh đồng hồ để đổi. Chọn thêm phím ở trang Gõ chữ.".to_string()
        }
        (key, Some(Style::Alone)) if sys::tray_window().is_null() => {
            let other = match key {
                Key::CtrlShift => "",
                _ => " Phím đã chọn cần biểu tượng Ngó Sen đang chạy.",
            };
            format!("Bấm Ctrl+Shift để đổi V / E.{other}")
        }
        (key, Some(Style::Alone)) => format!("Bấm {} để đổi V / E.", key.name()),
        (Key::None, _) => "Chỉ Win+Space đổi giữa tiếng Anh và Ngó Sen. Chọn thêm phím ở trang Gõ chữ.".to_string(),
        (_, Some(Style::English)) if sys::tray_window().is_null() && ctrl_shift_stands_in() => {
            "Khi đang ở Ngó Sen, bấm Ctrl+Shift để đổi V / E. Win+Space đổi sang bàn phím khác của Windows.".to_string()
        }
        // Without the tray program Windows has its key back, and moves between keyboards with it.
        (key, Some(Style::English)) if sys::tray_window().is_null() => {
            format!("Bấm {} để đổi giữa bàn phím tiếng Anh và Ngó Sen. Win+Space cũng được.", key.name())
        }
        (key, Some(Style::English)) => {
            format!("Bấm {} để đổi V / E. Win+Space đổi sang bàn phím khác của Windows.", key.name())
        }
        (key, _) => format!("Bấm {} để đổi giữa tiếng Anh và Ngó Sen. Win+Space cũng được.", key.name()),
    };
    // Windows 10 lists the plain keyboard under Vietnamese as its own entry beside Ngó Sen; Windows 11 hides it.
    let detail = if !style.is_some_and(Style::own_mode) && sys::windows10() {
        detail + " Trên Windows 10, Win+Space có thể dừng ở “Vietnamese – US keyboard”; Ngó Sen tự đưa về ngay."
    } else {
        detail
    };
    let style = match style {
        Some(Style::Alone) => "the own mode, no other English keyboard",
        Some(Style::English) => "keyboards of one language",
        _ => "languages",
    };
    Check::new("Phím đổi tiếng Anh và tiếng Việt", true, detail, format!("{} switches {style}", key.name()))
}

fn tray() -> Check {
    let title = "Chương trình nền của Ngó Sen đang chạy";
    let exited = user_value(r"Software\NgoSen", "TrayExited").and_then(|v| v.as_dword()) == Some(1);
    if !sys::tray_window().is_null() {
        Check::new(
            title,
            true,
            "Nó báo khi một bộ gõ khác (UniKey, EVKey…) cùng chạy, và trên Windows 10 đưa Win+Space về Ngó Sen.",
            "tray running",
        )
    } else if exited {
        let detail = "Bạn đã thoát Ngó Sen từ biểu tượng trên khay. Mở lại Ngó Sen từ menu Start để chạy tiếp.";
        Check { by_hand: true, ..Check::new(title, false, detail, "tray exited by the user") }
    } else if !startup::read() {
        let detail = "Bạn đã tắt Khởi động cùng Windows nên chương trình nền không tự chạy khi mở máy. Bật lại ở trang Gõ chữ, hoặc mở Ngó Sen từ menu Start khi cần.";
        Check { by_hand: true, ..Check::new(title, false, detail, "tray not started at sign-in") }
    } else {
        // Without it the input method itself switches, with Ctrl+Shift only.
        let detail = if ctrl_shift_stands_in() && switching::style(&languages()).is_some_and(Style::own_mode) {
            "Chương trình nền chưa chạy. Mở Ngó Sen từ menu Start để chạy lại; nếu không được thì cài lại Ngó Sen. Trong lúc đó, khi đang ở Ngó Sen, Ctrl+Shift vẫn đổi được V / E trong hầu hết app."
        } else {
            "Chương trình nền chưa chạy. Mở Ngó Sen từ menu Start để chạy lại; nếu không được thì cài lại Ngó Sen."
        };
        Check::new(title, false, detail, "tray not running")
    }
}

fn app_containers() -> Check {
    let title = "Ô tìm kiếm của Start được đọc cài đặt";
    if registry::app_containers_read() {
        let detail = "Cùng kiểu gõ như các app khác. Gõ tắt thì không có ở đó.";
        Check::new(title, true, detail, "app containers granted read")
    } else {
        let detail = "Ô tìm kiếm của Start và vài app khác đang gõ theo cài đặt mặc định.";
        Check::new(title, false, detail, "app containers not granted read")
    }
}

/// Windows' own Telex or Number Key, its Vietnamese layout: the installer takes them off, but Windows'
/// Settings can add them back. `works`: Ngó Sen itself does, so taking them off leaves a Vietnamese keyboard.
fn no_other_keyboard(works: bool) -> Check {
    let others = ExtraKeyboards::new(&languages());
    let (ok, report) = (others.found.is_empty(), others.report());
    let detail = others.detail(works && !others.removable.is_empty());
    let removable = if works { others.removable } else { vec![] };
    Check { by_hand: true, removable, ..Check::new("Không có bàn phím tiếng Việt khác", ok, detail, report) }
}

/// Vietnamese typing programs that hook every key: with Ngó Sen on, a word gets its marks twice.
const TYPING_APPS: [&str; 10] = [
    "UniKeyNT.exe",
    "UniKey.exe",
    "EVKey64.exe",
    "EVKey32.exe",
    "EVKey.exe",
    "OpenKey64.exe",
    "OpenKey32.exe",
    "OpenKey.exe",
    "GoTiengViet.exe",
    "GoTiengViet64.exe",
];

/// Only this session's: a hook in another user's session cannot reach it.
fn typing_apps() -> Vec<&'static str> {
    let session = |pid| {
        let mut n = 0;
        (unsafe { ProcessIdToSessionId(pid, &mut n) } != 0).then_some(n)
    };
    let mut found = vec![];
    unsafe {
        let own = session(GetCurrentProcessId());
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if all == INVALID_HANDLE_VALUE {
            return found;
        }
        let all = sys::Handle(all);
        let mut p: PROCESSENTRY32W = std::mem::zeroed();
        p.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(all.0, &mut p);
        while more != 0 {
            let exe = String::from_utf16_lossy(p.szExeFile.split(|c| *c == 0).next().unwrap_or(&[]));
            if let Some(app) = TYPING_APPS.iter().find(|a| same(a, &exe))
                && !found.contains(app)
                && session(p.th32ProcessID) == own
            {
                found.push(*app);
            }
            more = Process32NextW(all.0, &mut p);
        }
    }
    found
}

/// The exit code of a script for the user's language list; None when PowerShell did not start. Waits
/// for as long as it takes, not for the window's thread: stopped halfway it could leave the default on
/// a keyboard no longer in the list.
fn run_script(script: &str) -> Option<i32> {
    let exe = sys::windows_folder().join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let script = format!("{KEEP_FORMATS}{script}");
    let args = ["-NoProfile", "-NonInteractive", "-Command", &script];
    std::process::Command::new(exe).args(args).creation_flags(CREATE_NO_WINDOW).status().ok()?.code()
}

/// As Add-TipToUser in installer/common.ps1 where Vietnamese is gone: the keyboards saved for the
/// uninstaller went with it, unless Ngo Sen alone took it off, and a new language comes with Windows' own keyboard. That one is listed and
/// taken off again, or it could stay loaded; when that fails the list goes back to what it was, or the
/// next repair would take that keyboard for the user's own. Other keyboards stay as they are, unlike at
/// install. No double quotes: it goes on a command line.
const ADD: &str = r"
$ErrorActionPreference = 'Stop'
try {
    $ours = '{ours}'
    $saveKey = 'HKCU:\Software\NgoSen\WindowsInputMethods'
    $code = 0
    $list = Get-WinUserLanguageList
    if ('{lost}' -and ($list | ForEach-Object { $_.InputMethodTips } | Where-Object { $_ -like '*{suffix}' })) { exit 0 }
    $vi = $list | Where-Object { $_.LanguageTag -eq 'vi' } | Select-Object -First 1
    if (-not $vi) {
        $place = (Get-ItemProperty 'HKCU:\Software\NgoSen' -ErrorAction SilentlyContinue).RemovedVietnamese
        if (-not '{lost}' -and $null -eq $place -and (Test-Path $saveKey)) { Remove-Item $saveKey -Recurse -Force }
        $vi = (New-WinUserLanguageList 'vi')[0]
        $list.Insert($(if ($null -ne $place) { [Math]::Min([int]$place, $list.Count) } else { $list.Count }), $vi)
        $vi.InputMethodTips.Clear()
        $code = 3
    }
    if ($vi.InputMethodTips -inotcontains $ours) { $vi.InputMethodTips.Add($ours) }
    if ($code -eq 3) {
        $vi.InputMethodTips.Add('042A:0000042A')
        $was = Get-WinUserLanguageList
        try {
            Set-WinUserLanguageList $list -Force
            [void]$vi.InputMethodTips.Remove('042A:0000042A')
            Set-WinUserLanguageList $list -Force
        } catch { Set-WinUserLanguageList $was -Force; throw }
    } else { Set-WinUserLanguageList $list -Force }
    if (@(Get-WinUserLanguageList | ForEach-Object { $_.InputMethodTips }) -icontains $ours) {
        Remove-ItemProperty 'HKCU:\Software\NgoSen' 'RemovedVietnamese' -ErrorAction SilentlyContinue
    }
    exit $code
} catch { exit 1 }";
const ADDED_VIETNAMESE: i32 = 3;
/// `SWITCH` took the last Vietnamese keyboard off and the US layout under it with it.
const REMOVED_VIETNAMESE: i32 = 4;

/// Moves the keyboard to the other place and writes Windows' two keys. The keyboard comes off every
/// language first; a Vietnamese left empty goes, an English one gets its own keyboard back. English is
/// the first of the user's languages the input method is registered under, or English (United States)
/// added last, which the uninstaller takes away again. Back under Vietnamese is as ADD above. The list
/// is read back: Windows 11 can drop an entry written with other changes. Alone, the plain
/// keyboards of that English go off too and are saved for the way back and the uninstaller, and so does
/// Vietnamese: left without a keyboard it gets Windows' own Telex, which the switch key would not
/// reach Ngo Sen from. It stays where Windows itself is in Vietnamese. Another
/// English keeps its own: Windows puts one back into a language left with none. No double quotes.
const SWITCH: &str = r"
$ErrorActionPreference = 'Stop'
$was = $null
$added = $false
try {
    $suffix = '{suffix}'
    $to = '{to}'
    $settings = 'HKCU:\Software\NgoSen'
    $saveKey = 'HKCU:\Software\NgoSen\WindowsInputMethods'
    $plain = '^[0-9A-Fa-f]{4}:[0-9A-Fa-f]{8}$'
    $kept = @()
    $want = @()
    $off = @()
    $restored = $false
    $marked = $false
    $viDefault = ''
    $code = 0
    if ($to -ne 'keep') {
        $was = Get-WinUserLanguageList
        $list = Get-WinUserLanguageList
        # The English keyboards taken off for Ngo Sen alone, back in their languages.
        $kept = @((Get-ItemProperty $settings -ErrorAction SilentlyContinue).RemovedEnglish | Where-Object { $_ })
        $before = [string](Get-ItemProperty $settings -ErrorAction SilentlyContinue).RemovedEnglishDefault
        foreach ($k in $kept) {
            $tag, $t, $at = $k.Split('=')
            $lang = $list | Where-Object { $_.LanguageTag -eq $tag } | Select-Object -First 1
            # A layout uninstalled since would not be taken.
            if (-not $lang -or -not (Test-Path ('HKLM:\SYSTEM\CurrentControlSet\Control\Keyboard Layouts\' + $t.Split(':')[1]))) { continue }
            # Where it was: the first one is the language's own.
            if ($lang.InputMethodTips -inotcontains $t) { $lang.InputMethodTips.Insert([Math]::Min([int]$at, $lang.InputMethodTips.Count), $t) }
            $want += $t
        }
        # The Vietnamese keyboards the installer took off, or a move to Ngo Sen alone.
        $saved = @((Get-ItemProperty $saveKey -ErrorAction SilentlyContinue).Removed | Where-Object { $_ })
        $back = @($saved | Where-Object {
            if ($_ -match '^[0-9A-Fa-f]{4}:([0-9A-Fa-f]{8})$') {
                Test-Path ('HKLM:\SYSTEM\CurrentControlSet\Control\Keyboard Layouts\' + $Matches[1])
            } elseif ($_ -match '^([0-9A-Fa-f]{4}):(\{[0-9A-Fa-f-]{36}\})(\{[0-9A-Fa-f-]{36}\})$') {
                Test-Path ('HKLM:\SOFTWARE\Microsoft\CTF\TIP\' + $Matches[2] + '\LanguageProfile\0x0000' + $Matches[1] + '\' + $Matches[3])
            } else { $false }
        })
        # Where Vietnamese was in the list before Ngo Sen was alone.
        $place = (Get-ItemProperty $settings -ErrorAction SilentlyContinue).RemovedVietnamese
        $vi = $list | Where-Object { $_.LanguageTag -eq 'vi' } | Select-Object -First 1
        $display = (Get-UICulture).Name -match '^vi(-|$)'
        if ($display -and $back.Count -eq 0) { $back = @((New-WinUserLanguageList 'vi')[0].InputMethodTips) }
        if ($to -eq 'alone' -and $vi -and -not $display) {
            $default = [string](Get-ItemProperty 'HKCU:\Control Panel\International\User Profile').InputMethodOverride
            # Windows adds the US layout beside Ngo Sen by itself.
            $beside = @($vi.InputMethodTips | Where-Object { $_ -ilike ('*' + $suffix) }).Count -gt 0
            $theirs = @($vi.InputMethodTips | Where-Object { $_ -ilike '042A:*' -and $_ -inotlike ('*' + $suffix) -and (-not $beside -or $_ -ine '042A:00000409' -or $_ -ieq $default) })
            $all = $saved + @($theirs | Where-Object { $saved -inotcontains $_ })
            foreach ($o in @($vi.InputMethodTips | Where-Object { $_ -ilike '042A:*' })) { [void]$vi.InputMethodTips.Remove($o) }
            if ($all.Count -gt 0) {
                if (-not (Test-Path $saveKey)) { New-Item $saveKey -Force | Out-Null }
                Set-ItemProperty $saveKey 'Removed' ([string[]]$all) -Type MultiString
                if ($theirs -icontains $default) { Set-ItemProperty $saveKey 'Default' $default -Type String }
            }
            if ($vi.InputMethodTips.Count -eq 0) {
                Set-ItemProperty $settings 'RemovedVietnamese' ([Array]::IndexOf(@($list | ForEach-Object { $_.LanguageTag }), 'vi')) -Type DWord
                $marked = $true
                [void]$list.Remove($vi)
            }
        } elseif ($to -eq 'en' -and $null -ne $place -and $back.Count -gt 0) {
            if (-not $vi) {
                $vi = (New-WinUserLanguageList 'vi')[0]
                $vi.InputMethodTips.Clear()
                $list.Insert([Math]::Min([int]$place, $list.Count), $vi)
            }
            foreach ($b in $back) { if ($vi.InputMethodTips -inotcontains $b) { $vi.InputMethodTips.Add($b) } }
            $viDefault = [string](Get-ItemProperty $saveKey -ErrorAction SilentlyContinue).Default
            $want += $back
            $restored = $true
        }
        foreach ($lang in @($list)) {
            $ours = @($lang.InputMethodTips | Where-Object { $_ -ilike ('*' + $suffix) })
            if ($ours.Count -eq 0) { continue }
            foreach ($o in $ours) { [void]$lang.InputMethodTips.Remove($o) }
            if ($lang.InputMethodTips.Count -gt 0) { continue }
            $id = $ours[0].Substring(0, 4)
            if ($id -ine '042A') {
                # Its own layout where Windows has one (0809), the US one otherwise (0C09).
                $own = '0000' + $id
                if (-not (Test-Path ('HKLM:\SYSTEM\CurrentControlSet\Control\Keyboard Layouts\' + $own))) { $own = '00000409' }
                $lang.InputMethodTips.Add($id + ':' + $own)
                continue
            }
            # The Vietnamese keyboards the installer took off come back, as at
            # an uninstall: without Vietnamese in the list there is nowhere to
            # put them later. With none saved, the language goes.
            if ($back.Count -eq 0) { [void]$list.Remove($lang); continue }
            foreach ($b in $back) { $lang.InputMethodTips.Add($b) }
            $want += $back
            $restored = $true
        }
        if ($to -ne 'vi') {
            $id = $null
            $en = $null
            foreach ($lang in $list) {
                $lcid = '{0:X4}' -f [Globalization.CultureInfo]::GetCultureInfo($lang.LanguageTag).LCID
                if ('{english}'.Split(' ') -icontains $lcid) { $en = $lang; $id = $lcid; break }
            }
            if (-not $en) {
                $list.Add('en-US')
                $en = $list | Where-Object { $_.LanguageTag -eq 'en-US' } | Select-Object -First 1
                $id = '0409'
                if (-not (Test-Path 'HKCU:\Software\NgoSen')) { New-Item 'HKCU:\Software\NgoSen' -Force | Out-Null }
                Set-ItemProperty 'HKCU:\Software\NgoSen' 'AddedEnglish' 1 -Type DWord
                $added = $true
            }
            $tip = $id + $suffix
            if ($to -eq 'en' -and @($en.InputMethodTips | Where-Object { $_ -match $plain }).Count -eq 0) {
                # Another input method kept this language from getting one above.
                $own = '0000' + $id
                if (-not (Test-Path ('HKLM:\SYSTEM\CurrentControlSet\Control\Keyboard Layouts\' + $own))) { $own = '00000409' }
                $en.InputMethodTips.Add($id + ':' + $own)
            }
            $en.InputMethodTips.Add($tip)
            if ($to -eq 'alone') {
                $all = @($en.InputMethodTips)
                foreach ($t in @($all | Where-Object { $_ -match $plain })) {
                    [void]$en.InputMethodTips.Remove($t)
                    $off += $en.LanguageTag + '=' + $t + '=' + [Array]::IndexOf($all, $t)
                }
                # Before the list changes, or they could be lost.
                Set-ItemProperty $settings 'RemovedEnglish' ([string[]]$off) -Type MultiString
            }
            Set-WinUserLanguageList $list -Force
        } else {
            $tip = '042A' + $suffix
            $vi = $list | Where-Object { $_.LanguageTag -eq 'vi' } | Select-Object -First 1
            if ($vi) {
                # Other Vietnamese keyboards go off and are saved for the
                # uninstaller, as at an install: beside Ngo Sen, Windows'
                # switch would stop at them.
                $others = @($vi.InputMethodTips | Where-Object { $_ -ilike '042A:*' })
                if ($others.Count -gt 0) {
                    if (-not (Test-Path $saveKey)) { New-Item $saveKey -Force | Out-Null }
                    $kept = @((Get-ItemProperty $saveKey).Removed | Where-Object { $_ })
                    $all = $kept + @($others | Where-Object { $kept -inotcontains $_ })
                    Set-ItemProperty $saveKey 'Removed' ([string[]]$all) -Type MultiString
                    foreach ($o in $others) { [void]$vi.InputMethodTips.Remove($o) }
                }
                $vi.InputMethodTips.Add($tip)
                Set-WinUserLanguageList $list -Force
            } else {
                $vi = (New-WinUserLanguageList 'vi')[0]
                $list.Insert($(if ($null -ne $place) { [Math]::Min([int]$place, $list.Count) } else { $list.Count }), $vi)
                $vi.InputMethodTips.Clear()
                $vi.InputMethodTips.Add($tip)
                $vi.InputMethodTips.Add('042A:0000042A')
                Set-WinUserLanguageList $list -Force
                [void]$vi.InputMethodTips.Remove('042A:0000042A')
                Set-WinUserLanguageList $list -Force
                $code = 3
            }
        }
        $dropped = @($was | ForEach-Object { $_.LanguageTag } | Where-Object { @($list | ForEach-Object { $_.LanguageTag }) -inotcontains $_ })
        foreach ($try in 1..3) {
            if ($dropped.Count -gt 0) { Start-Sleep -Milliseconds 700 }
            $now = Get-WinUserLanguageList
            $there = @($now | ForEach-Object { $_.InputMethodTips } | Where-Object { $_ -ieq $tip }).Count -gt 0
            $left = @($now | Where-Object { $_.InputMethodTips -icontains $tip } | ForEach-Object { $_.InputMethodTips } | Where-Object { $_ -match $plain })
            $all = @($now | ForEach-Object { $_.InputMethodTips })
            $lost = @($want | Where-Object { $all -inotcontains $_ })
            $listed = $there -and $(if ($to -eq 'alone') { $left.Count -eq 0 } else { $lost.Count -eq 0 })
            # Vietnamese left behind empty gets Windows' Telex later.
            $stayed = @($now | Where-Object { $dropped -icontains $_.LanguageTag })
            if ($listed -and $stayed.Count -eq 0) { break }
            if ($try -eq 3) { throw 'not kept' }
            Set-WinUserLanguageList $list -Force
        }
        $added = $false
        if ($to -ne 'vi') {
            # The US layout Ngo Sen typed on stays behind as the entry Vietnamese - US: as
            # Remove-LeftoverLayout and Hide-DummyLayout in installer/common.ps1.
            $layouts = 'HKCU:\Keyboard Layout'
            $hidden = 'HKCU:\Software\Microsoft\CTF\HiddenDummyLayouts'
            $substitutes = Get-Item ($layouts + '\Substitutes') -ErrorAction SilentlyContinue
            $left = @($now | Where-Object { $_.LanguageTag -match '^vi(-|$)' })
            if ($substitutes -and $substitutes.GetValue('0000042a') -eq '00000409') {
                if ($left.Count -eq 0) {
                    $preload = Get-Item ($layouts + '\Preload') -ErrorAction SilentlyContinue
                    $names = @($preload | Where-Object { $_ } | ForEach-Object { $_.GetValueNames() } | Where-Object { $_ -match '^\d+$' } | Sort-Object { [int]$_ })
                    $keep = @($names | ForEach-Object { $preload.GetValue($_) } | Where-Object { $_ -ne '0000042a' })
                    if ($keep.Count -gt 0) {
                        for ($i = 0; $i -lt $names.Count; $i++) {
                            if ($i -lt $keep.Count) { Set-ItemProperty ($layouts + '\Preload') $names[$i] $keep[$i] -Type String }
                            else { Remove-ItemProperty ($layouts + '\Preload') $names[$i] }
                        }
                        Remove-ItemProperty ($layouts + '\Substitutes') '0000042a'
                        Remove-ItemProperty $hidden '0000042a' -ErrorAction SilentlyContinue
                        $code = 4
                    }
                } elseif (@($left | ForEach-Object { $_.InputMethodTips }) -icontains '042A:00000409') {
                    # The user's own, back from the saved ones: shown again.
                    Remove-ItemProperty $hidden '0000042a' -ErrorAction SilentlyContinue
                } else {
                    if (-not (Test-Path $hidden)) { New-Item $hidden -Force | Out-Null }
                    Set-ItemProperty $hidden '0000042a' '00000409' -Type String
                }
            }
        }
        $default = [string](Get-ItemProperty 'HKCU:\Control Panel\International\User Profile').InputMethodOverride
        $gone = $to -eq 'vi' -and $default -ilike '042A:*' -and $default -ine $tip
        if ($to -eq 'alone') {
            if ($marked -and $default -ilike '042A:*') { $gone = $true }
            if ($default -and @($off -ilike ('*=' + $default + '=*')).Count -gt 0) {
                Set-ItemProperty $settings 'RemovedEnglishDefault' $default -Type String
                $gone = $true
            }
        } elseif ($viDefault -and $default -ilike ('*' + $suffix) -and @($now | ForEach-Object { $_.InputMethodTips }) -icontains $viDefault) {
            Set-WinDefaultInputMethodOverride -InputTip $viDefault
            $default = ''
        } elseif ($before -and $default -ilike ('*' + $suffix) -and @($now | ForEach-Object { $_.InputMethodTips }) -icontains $before) {
            # The default from before Ngo Sen was alone, unless the user picked one since.
            Set-WinDefaultInputMethodOverride -InputTip $before
            $default = ''
        }
        if ($gone -or ($default -ilike ('*' + $suffix) -and $default -ine $tip)) { Set-WinDefaultInputMethodOverride -InputTip $tip }
    }
    $toggle = 'HKCU:\Keyboard Layout\Toggle'
    if (-not (Test-Path $toggle)) { New-Item $toggle -Force | Out-Null }
    # What was there before the first change, for the uninstaller to put back
    # (Restore-WindowsCtrlShift in installer/common.ps1); empty is no value.
    $savedKey = 'HKCU:\Software\NgoSen\WindowsHotkeys'
    if (-not (Test-Path $savedKey)) { New-Item $savedKey -Force | Out-Null }
    $saved = Get-ItemProperty $savedKey
    # The key the tray program holds is the user's; it takes the new one next.
    $taken = [string](Get-ItemProperty 'HKCU:\Software\NgoSen' -Name 'SwitchTapTaken' -ErrorAction SilentlyContinue).SwitchTapTaken
    foreach ($name in 'Language Hotkey', 'Hotkey', 'Layout Hotkey') {
        if ($saved.PSObject.Properties[$name]) { continue }
        $old = (Get-ItemProperty $toggle -Name $name -ErrorAction SilentlyContinue).$name
        if ($name -eq 'Layout Hotkey' -and $old -eq '3' -and $taken) { $old = @{ 'alt-shift' = '1'; 'ctrl-shift' = '2' }[$taken] }
        if ($null -eq $old) { $old = '' }
        Set-ItemProperty $savedKey $name ([string]$old) -Type String
    }
    # Written over, not removed first: the tray program watches it, and would give the key back.
    if ('{taken}') { Set-ItemProperty 'HKCU:\Software\NgoSen' 'SwitchTapTaken' '{taken}' -Type String }
    else { Remove-ItemProperty 'HKCU:\Software\NgoSen' 'SwitchTapTaken' -ErrorAction SilentlyContinue }
    Set-ItemProperty $toggle 'Language Hotkey' '{language}' -Type String
    Set-ItemProperty $toggle 'Hotkey' '{language}' -Type String
    Set-ItemProperty $toggle 'Layout Hotkey' '{layout}' -Type String
    # The installer leaves the keys alone from now on.
    if (-not (Test-Path 'HKCU:\Software\NgoSen')) { New-Item 'HKCU:\Software\NgoSen' -Force | Out-Null }
    Set-ItemProperty 'HKCU:\Software\NgoSen' 'SwitchKeyChosen' 1 -Type DWord
    # Last: a failure above puts the old list back, which still needs these.
    # Back in the list now: the uninstaller has nothing left to restore.
    if ($restored -and (Test-Path $saveKey)) { Remove-Item $saveKey -Recurse -Force }
    if ($to -ne 'keep' -and $to -ne 'alone') { Remove-ItemProperty $settings 'RemovedEnglish', 'RemovedEnglishDefault', 'RemovedVietnamese' -ErrorAction SilentlyContinue }
    exit $code
} catch {
    try { if ($was) { Set-WinUserLanguageList $was -Force } } catch {}
    # Kept when Windows did not take the old list back: Vietnamese is still to be restored.
    $tags = @(try { Get-WinUserLanguageList | ForEach-Object { $_.LanguageTag } } catch {})
    if ($marked -and $tags -icontains 'vi') { Remove-ItemProperty $settings 'RemovedVietnamese' -ErrorAction SilentlyContinue }
    # English that did not get into the list is not ours to remove later.
    if ($added) { Remove-ItemProperty 'HKCU:\Software\NgoSen' 'AddedEnglish' -ErrorAction SilentlyContinue }
    if ($off.Count -gt 0) {
        Remove-ItemProperty $settings 'RemovedEnglish', 'RemovedEnglishDefault' -ErrorAction SilentlyContinue
        # The list put back above still lacks the ones taken off before, and any Windows did not take.
        $now = @(try { Get-WinUserLanguageList | ForEach-Object { $_.InputMethodTips } } catch {})
        $kept = @($kept) + @($off | Where-Object { $kept -inotcontains $_ -and $now -inotcontains $_.Split('=')[1] })
        if ($kept.Count -gt 0) { Set-ItemProperty $settings 'RemovedEnglish' ([string[]]$kept) -Type MultiString }
        if ($before) { Set-ItemProperty $settings 'RemovedEnglishDefault' $before -Type String }
    }
    exit 1
}";

/// Lists the keyboard under `to`, when that is another place than now, and makes `key` the key of
/// Windows that switches there. Whether Windows now has both.
pub fn set_switching(now: Style, to: Option<Style>, key: Key) -> bool {
    let style = to.unwrap_or(now);
    let (language, layout) = toggles();
    let (language, layout) = switching::values(style, key, &language, &layout);
    let (layout, taken) = if style == Style::Alone { (own_mode::NO_KEY, key.taken()) } else { (layout, "") };
    let to = match to {
        Some(Style::Windows) => "vi",
        Some(Style::English) => "en",
        Some(Style::Alone) => "alone",
        None => "keep",
    };
    let english = wingosen_typing::ENGLISH_PROFILE_LANGUAGES.map(|id| format!("{id:04X}")).join(" ");
    let script = SWITCH
        .replace("{suffix}", TIP_SUFFIX)
        .replace("{to}", to)
        .replace("{english}", &english)
        .replace("{language}", language)
        .replace("{layout}", layout)
        .replace("{taken}", taken);
    let code = run_script(&script);
    if code == Some(ADDED_VIETNAMESE) && stock_layout_loaded() {
        registry::create_volatile(SIGN_IN);
    }
    if code == Some(REMOVED_VIETNAMESE) {
        // The registry counts from the next sign-in; this is for the running session.
        unsafe { UnloadKeyboardLayout(0x0409_042A as _) };
    }
    // The layout may have left with Vietnamese: nothing is left to restart for.
    if style.own_mode() && matches!(code, Some(0 | REMOVED_VIETNAMESE)) && !stock_layout_loaded() {
        registry::delete_user_key(SIGN_IN);
    }
    // The running session reads the keys again.
    unsafe { SystemParametersInfoW(SPI_SETLANGTOGGLE, 0, std::ptr::null_mut(), 0) };
    matches!(code, Some(0 | ADDED_VIETNAMESE | REMOVED_VIETNAMESE)) && switching() == (Some(style), key)
}

/// Whether the session has Windows' own Vietnamese layout, whose number row types Vietnamese letters.
fn stock_layout_loaded() -> bool {
    let mut layouts = [std::ptr::null_mut(); 64];
    let count = unsafe { GetKeyboardLayoutList(layouts.len() as i32, layouts.as_mut_ptr()) };
    layouts.iter().take(count.max(0) as usize).any(|l| *l as usize as u32 == 0x042A_042A)
}

/// Puts Ngó Sen back on the language list after the user, or Windows, took it off. Whether it is back.
pub fn add_keyboard() -> bool {
    add("")
}

/// The same when a program wrote over the list: what the installer saved is kept for the uninstaller,
/// and nothing changes when Ngó Sen is back already, also under English.
pub fn put_keyboard_back() -> bool {
    add("lost")
}

/// The same under English, in the style it was in: only `Alone` has the user's plain keyboards saved.
/// Moves a keyboard list left in the style that is no longer offered, beside Windows' US keyboard, to
/// Ngó Sen alone. Left as it is beside another layout, which the user types with. Whether nothing is
/// left to do.
pub fn merge_styles() -> bool {
    let languages = languages();
    let said = |n| registry::set_user_value(NGOSEN, "OneStyle", &Value::dword(n)).is_ok();
    if switching::style(&languages) != Some(Style::English) || !switching::merges(&languages) {
        return said(1);
    }
    let (language, layout) = toggles();
    let key = switching::key(Style::English, &language, &layout);
    // As when the user picks it: Win+Space alone would leave no key. A key of the user's own that
    // another program holds is no key.
    let (own, lost) = own_key();
    let key = switching::key_after(Style::English, Style::Alone, key, own.is_some() && !lost);
    // 2 before the list changes: the tray tells of the move as soon as it sees it.
    let done = said(2) && set_switching(Style::English, Some(Style::Alone), key);
    if !done {
        // 0: the next sign-in tries again.
        said(0);
    }
    done
}

pub fn put_back_under_english() -> bool {
    if in_user_list() {
        return true;
    }
    let saved = user_value(NGOSEN, "RemovedEnglish").and_then(|v| v.as_list()).unwrap_or_default();
    let style = if saved.iter().any(|k| !k.is_empty()) { Style::Alone } else { Style::English };
    let (language, layout) = toggles();
    set_switching(style, Some(style), switching::key(style, &language, &layout))
}

fn add(lost: &str) -> bool {
    let code = run_script(&ADD.replace("{ours}", NGO_SEN).replace("{lost}", lost).replace("{suffix}", TIP_SUFFIX));
    // At once: whatever fails later must not hide the restart.
    if code == Some(ADDED_VIETNAMESE) && stock_layout_loaded() {
        registry::create_volatile(SIGN_IN);
    }
    // Windows' own record, not the script's word.
    matches!(code, Some(0 | ADDED_VIETNAMESE)) && in_user_list()
}

/// The list is read again here and decides: the page may be old. Saved before the list changes, added
/// to what the installer saved, so that uninstalling brings back all of them. The plain US entry comes
/// from Windows and is saved only when the user made it the default. No double quotes, as above.
const REMOVE: &str = r"
$ErrorActionPreference = 'Stop'
try {
    $ours = '{ours}'
    $plain = '{plain}'
    $saveKey = 'HKCU:\Software\NgoSen\WindowsInputMethods'
    $list = Get-WinUserLanguageList
    $vi = $list | Where-Object { $_.LanguageTag -eq 'vi' } | Select-Object -First 1
    if (-not $vi -or $vi.InputMethodTips -inotcontains $ours) { exit 2 }
    if (-not ($list | Where-Object { $_.LanguageTag -ne 'vi' -and $_.InputMethodTips.Count -gt 0 })) { exit 2 }
    $others = @($vi.InputMethodTips | Where-Object { $_ -ilike '042A:*' -and $_ -ine $ours })
    $default = [string](Get-ItemProperty 'HKCU:\Control Panel\International\User Profile').InputMethodOverride
    $keep = @($others | Where-Object { $_ -ine $plain -or $_ -ieq $default })
    if ($keep.Count -gt 0) {
        if (-not (Test-Path $saveKey)) { New-Item $saveKey -Force | Out-Null }
        $saved = @((Get-ItemProperty $saveKey).Removed | Where-Object { $_ })
        $all = $saved + @($keep | Where-Object { $saved -inotcontains $_ })
        Set-ItemProperty $saveKey 'Removed' ([string[]]$all) -Type MultiString
        if ($keep -icontains $default) { Set-ItemProperty $saveKey 'Default' $default -Type String }
    }
    foreach ($o in $others) { [void]$vi.InputMethodTips.Remove($o) }
    if ($others.Count -gt 0) { Set-WinUserLanguageList $list -Force }
    if ($default -and $others -icontains $default) { Set-WinDefaultInputMethodOverride -InputTip $ours }
    exit 0
} catch { exit 1 }";

/// Takes other Vietnamese keyboards off the language list, as the installer does. Whether `tips` are gone.
pub fn remove_keyboards(tips: &[String]) -> bool {
    if run_script(&REMOVE.replace("{ours}", NGO_SEN).replace("{plain}", PLAIN)) != Some(0) {
        return false;
    }
    let default = user_value(USER_PROFILE, "InputMethodOverride").and_then(|v| v.as_text());
    let left = ExtraKeyboards::new(&languages()).found.into_iter().filter(|f| same(&f.0, "vi")).map(|f| f.1);
    !left.chain(default).any(|l| tips.iter().any(|t| same(t, &l)))
}

/// Not tsf.log: the first test builds wrote words into that one.
fn log_file() -> PathBuf {
    sys::data_file("ime.log")
}
/// ime.log set aside past 5 MB by the input method and the tray.
fn old_log_file() -> PathBuf {
    sys::data_file("ime.old.log")
}

/// Logs that Store apps keep in their own folders: one that made the file before the shared one existed
/// keeps writing there. The set-aside one comes first: its lines are older.
fn private_logs() -> Vec<PathBuf> {
    let packages = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Packages");
    let mut files = vec![];
    for dir in std::fs::read_dir(packages).into_iter().flatten().flatten() {
        for sub in [r"LocalCache\Local\NgoSen", r"LocalState\NgoSen"] {
            let folder = dir.path().join(sub);
            files.extend(["ime.old.log", "ime.log"].map(|n| folder.join(n)).into_iter().filter(|f| f.is_file()));
        }
    }
    files
}

/// The line under "Thư mục nhật ký", and whether there is such a folder.
pub fn log_folder() -> (String, bool) {
    let mut own: Vec<PathBuf> = private_logs().iter().filter_map(|f| f.parent()).map(PathBuf::from).collect();
    own.dedup();
    let file = std::fs::metadata(log_file()).ok();
    let there = sys::data_file("").is_dir();
    if file.is_none() && own.is_empty() {
        return ("Chưa có nhật ký liên tục. Nhật ký gõ đã lưu cũng nằm trong thư mục này.".into(), there);
    }
    let apart = match own.len() {
        0 => String::new(),
        n => format!(" · {n} app từ Store ghi riêng trong thư mục của app đó"),
    };
    (format!(r"%LOCALAPPDATA%\NgoSen · {}{apart}", crate::machine::size(file.map_or(0, |f| f.len()))), there)
}

/// Starts logging from an empty shared file, made before an app writes so a Store app joins it.
pub fn fresh_log() {
    for file in [old_log_file(), log_file()].into_iter().chain(private_logs()) {
        let _ = std::fs::remove_file(file);
    }
    sys::ensure_folder();
    let _ = File::options().create(true).append(true).open(log_file());
}

/// Read at most this much from the end of each log.
const LOG_READ: u64 = 64 * 1024 * 1024;

/// None when there is no log to read.
fn app_lines() -> Option<Vec<String>> {
    let shared = [old_log_file(), log_file()].map(|f| (f, false));
    let mut apps = AppLines::default();
    let mut any = false;
    // Key decisions can fill megabytes between two focus events: all of it is read.
    for (file, own) in shared.into_iter().chain(private_logs().into_iter().map(|f| (f, true))) {
        let Ok(mut f) = File::open(file) else { continue };
        any = true;
        let len = f.metadata().map_or(0, |m| m.len());
        if f.seek(SeekFrom::Start(len.saturating_sub(LOG_READ))).is_err() {
            continue;
        }
        let (mut r, mut line) = (BufReader::new(f), vec![]);
        while r.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            apps.add(String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']), own);
            line.clear();
        }
    }
    any.then(|| apps.lines())
}

fn windows_line() -> String {
    const PATH: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build = machine_text(PATH, "CurrentBuild").unwrap_or("?".into());
    let ubr =
        registry::machine_value(PATH, "UBR").and_then(|v| v.as_dword()).map_or(String::new(), |n| format!(".{n}"));
    let display = machine_text(PATH, "DisplayVersion").map_or(String::new(), |d| format!(" {d}"));
    let name = if build.parse::<u32>().is_ok_and(|b| b >= 22000) { "Windows 11" } else { "Windows 10" };
    let mut language = [0u16; 85];
    let n =
        unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, language.as_mut_ptr(), language.len() as i32, 0) };
    let language = String::from_utf16_lossy(&language[..(n - 1).max(0) as usize]);
    format!("{name}{display} build {build}{ubr}, 64-bit, {language}")
}

/// What "Chép thông tin máy" copies: versions, checks, settings, counts and how each app's field is
/// seen. Never typed text, never the macro table's lines.
pub fn report() -> String {
    let (version, stamp) = dll::version();
    let build = stamp.map_or(" (no input method registered)".into(), |s| format!(" (build {s})"));
    let mut lines = vec![format!("Ngó Sen for Windows {version}{build}"), windows_line(), "[Checks]".into()];
    lines.extend(all().iter().map(|c| format!("  {}: {}", if c.ok { "ok" } else { "FAIL" }, c.report)));
    lines.push("[Settings]".into());
    lines.extend(keys::ALL.iter().map(|s| format!("  {}: {}", s.name, store::get(&User, s.name))));
    // The macro key may be unreadable (a profile restored under another account); the rest still helps.
    let macros = crate::store::macro_table(&User).map(|t| (t.len(), t.iter().filter(|p| p.1.contains('\n')).count()));
    let count = macros.map_or("unreadable".into(), |(all, long)| format!("{all}, {long} of several lines"));
    lines.push(format!("  Macros: {count}"));
    let own = crate::store::list(&User, Area::Main, crate::apps::NAME);
    lines.extend(crate::apps::rules(&own).iter().map(|r| {
        let or_all = |v: Option<&'static str>| v.unwrap_or("as all apps");
        format!("  {}: off {}, method {}, charset {}", r.exe, r.off, or_all(r.method), or_all(r.charset))
    }));
    // What the switch key check goes by: enough to tell a wrong state from a report.
    lines.push("[Keyboards]".into());
    let get = |name| user_value(TOGGLE, name).and_then(|v| v.as_text()).unwrap_or_else(|| "-".into());
    lines.push(format!("  Windows keys: language {}, layout {}, old {}", get("Language Hotkey"), get("Layout Hotkey"), get("Hotkey")));
    let ours = |name| user_value(NGOSEN, name).and_then(|v| v.as_text()).filter(|v| !v.is_empty()).unwrap_or_else(|| "-".into());
    lines.push(format!("  Ngó Sen keys: taken {}, own {}", ours("SwitchTapTaken"), ours("SwitchHotkey")));
    for (language, tips) in languages() {
        let tips: Vec<String> = tips.iter().map(|t| if switching::our_tip(&[t.clone()]).is_some() { format!("{}:Ngó Sen", &t[..4]) } else { t.clone() }).collect();
        lines.push(format!("  {language}: {}", tips.join(", ")));
    }
    lines.push("[Apps, from the log]".into());
    match app_lines() {
        None => lines.push("  (no log)".into()),
        Some(apps) if apps.is_empty() => lines.push("  (no focus events in the log)".into()),
        Some(apps) => lines.extend(apps),
    }
    lines.join("\r\n") + "\r\n"
}
