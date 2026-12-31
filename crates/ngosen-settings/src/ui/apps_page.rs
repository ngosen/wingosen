//! What Theo từng app does: the open apps and the saved rules.
use super::*;
use crate::apps::{self, App as Program};
use crate::store::{Area, Registry};
use crate::sys::text_at;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use wingosen_typing::{AppRule, app_exe, app_rule, without_app_rule};

fn saved() -> Vec<String> {
    store::list(&User, Area::Main, apps::NAME)
}

/// The saved rules and the open apps, read again.
pub fn read() {
    read_rules();
    // An open list keeps its rows: a click must pick what it shows.
    let open = with(|a| a.popup.is_none()).unwrap_or(false).then(open_apps);
    with(|a| {
        if let Some(open) = open {
            a.state.apps = open;
        }
    });
}

/// The saved rules alone, which other pages go by too.
pub fn read_rules() {
    let mut lines = saved();
    let consoles = User.read(Area::Main, "ConsoleProcs").ok().flatten().and_then(|v| v.as_text());
    with(|a| {
        a.state.consoles = consoles;
        if let Some(app) = a.state.added_app.as_ref().filter(|app| app_rule(&lines, &app.exe).is_none()) {
            lines.push(AppRule { exe: app.exe.clone(), ..AppRule::default() }.named(&app.name).line());
        }
        a.state.rules = apps::rules(&lines);
        if a.state.open_rule().is_none() {
            a.state.open_app = None;
        }
    });
}

/// A pick in one of the open app's boxes, saved at once.
pub fn pick(hwnd: HWND, id: Id, row: usize) {
    let Some(Some(app)) = with(|a| a.state.open_rule().map(|r| Program { exe: r.exe.clone(), name: r.name.clone() }))
    else {
        return;
    };
    // It stays on the page when nothing of its own is left, or after Undo.
    with(|a| a.state.added_app = Some(app.clone()));
    let next = |all: &[String]| apps::with_pick(all, &app, id, row);
    let now = app_rule(&next(&saved()), &app.exe).unwrap_or_default();
    let console = with(|a| a.state.is_console(&app.exe)).unwrap_or(false);
    write(hwnd, next, &format!("Đã lưu cho {}: {}.", app.name, apps::summary(&now, console)));
}

/// A pick in the list of apps to add; its last item looks for a file.
pub fn add(hwnd: HWND, row: usize) {
    match with(|a| a.state.apps.get(row).cloned()).flatten() {
        Some(app) => show(hwnd, app),
        None => choose_file(hwnd),
    }
}

fn choose_file(hwnd: HWND) {
    let kinds = "App (*.exe)|*.exe";
    let Some((path, _)) = macros_page::pick_file(hwnd, "Chọn tệp của app", kinds, None) else { return };
    let Some(exe) = path.file_name().and_then(|n| n.to_str()).and_then(app_exe).filter(|e| e.ends_with(".exe")) else {
        return macros_page::tell(hwnd, "Hãy chọn tệp .exe của app.");
    };
    let name = description(&path).unwrap_or_else(|| exe.clone());
    show(hwnd, Program { exe, name });
}

/// Opens an app's row, a new one if it has none. Nothing is saved until something is picked for it.
fn show(hwnd: HWND, app: Program) {
    let exe = app.exe.clone();
    let refused = with(|a| {
        if a.state.rules.iter().any(|r| r.exe == app.exe) {
            return None;
        }
        let full = apps::full(&a.state.rules);
        if full.is_none() {
            a.state.added_app = Some(app);
        }
        full
    });
    if let Some(Some(why)) = refused {
        return message(hwnd, &why, false);
    }
    with(|a| a.state.open_app = Some(exe));
    read();
    refresh(hwnd);
    // To the bottom of what opened, then back to its name if both do not fit.
    let row = with(|a| a.state.rules.iter().position(|r| Some(&r.exe) == a.state.open_app.as_ref())).flatten();
    for act in [push("app-delete"), Act { kind: Kind::Group, id: apps::ROW, row: row.unwrap_or(0) as u32 }] {
        reveal(act);
        refresh(hwnd);
    }
    access::changed(hwnd);
    let ring = with(|a| a.ring) == Some(true);
    focus(hwnd, Act { kind: Kind::Choice, id: apps::VIETNAMESE, row: 0 }, ring);
}

/// Opens an app's row, closing the other one, or closes it.
pub fn toggle(hwnd: HWND, act: Act) {
    let top = |a: &mut App| a.hits.iter().find(|h| h.act == act).map(|h| h.rect.top);
    let was = with(top).flatten();
    with(|a| {
        let exe = a.state.rules.get(act.row as usize).map(|r| r.exe.clone());
        a.state.open_app = if a.is_open(act) { None } else { exe };
    });
    refresh(hwnd);
    // The row stays under the pointer when one above it closed.
    if let (Some(was), Some(now)) = (was, with(top).flatten()) {
        with(|a| a.scroll = (a.scroll + now - was).max(0));
        refresh(hwnd);
    }
    access::expanded(hwnd, act);
    access::changed(hwnd);
}

fn write(hwnd: HWND, next: impl FnOnce(&[String]) -> Vec<String>, done: &str) -> bool {
    // Read in the turn: another window may have saved since this one looked.
    let kept = in_turn(|| store::save_list(&mut User, Area::Main, apps::NAME, &next(&saved())));
    show_saved(hwnd, kept, done, "Không lưu được cài đặt theo từng app: Windows không cho ghi cài đặt.")
}

/// Removes what the open app has of its own.
pub fn delete(hwnd: HWND) {
    let Some(Some((exe, name))) = with(|a| a.state.open_rule().map(|r| (r.exe.clone(), r.name.clone()))) else {
        return;
    };
    let added = with(|a| a.state.added_app.take()).flatten();
    if !write(hwnd, |all| without_app_rule(all, &exe), &format!("Đã xoá cài đặt riêng của {name}.")) {
        with(|a| a.state.added_app = added);
        return reload(hwnd);
    }
    let ring = with(|a| a.ring) == Some(true);
    focus(hwnd, Act { kind: Kind::Choice, id: apps::APP, row: 0 }, ring);
}

/// The apps with a window, by name. A window's own process is not always the one typed in: Windows
/// shows consoles as the program in them, and Store apps inside a frame of its own.
fn open_apps() -> Vec<Program> {
    unsafe extern "system" fn each(hwnd: HWND, all: LPARAM) -> i32 {
        unsafe { (*(all as *mut Vec<HWND>)).push(hwnd) };
        1
    }
    let mut windows: Vec<HWND> = vec![];
    unsafe { EnumWindows(Some(each), &mut windows as *mut _ as LPARAM) };
    let mut all: Vec<Program> = vec![];
    for app in windows.into_iter().filter_map(program) {
        if !all.iter().any(|a| a.exe == app.exe) {
            all.push(app);
        }
    }
    all.sort_by_cached_key(|a| a.name.to_lowercase());
    all
}

fn class(hwnd: HWND) -> String {
    let mut s = [0u16; 256];
    let n = unsafe { GetClassNameW(hwnd, s.as_mut_ptr(), s.len() as i32) };
    String::from_utf16_lossy(&s[..n.max(0) as usize])
}

fn pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

fn program(hwnd: HWND) -> Option<Program> {
    let mut title = [0u16; 128];
    let (n, owned, style) = unsafe {
        if IsWindowVisible(hwnd) == 0 {
            return None;
        }
        // Not GetWindowText on a hung app's window: this reads the copy Windows keeps.
        let n = InternalGetWindowText(hwnd, title.as_mut_ptr(), title.len() as i32);
        (n, !GetWindow(hwnd, GW_OWNER).is_null(), GetWindowLongW(hwnd, GWL_EXSTYLE) as u32)
    };
    if n <= 0 || owned || style & WS_EX_TOOLWINDOW != 0 {
        return None;
    }
    let title = String::from_utf16_lossy(&title[..n as usize]);
    let (mut from, mut framed) = (pid(hwnd), false);
    if from == unsafe { GetCurrentProcessId() } {
        return None;
    }
    match class(hwnd).as_str() {
        "Progman" => return None,
        "ConsoleWindowClass" => {
            return Some(Program { exe: "conhost.exe".into(), name: "Cửa sổ dòng lệnh".into() });
        }
        frame @ ("ApplicationFrameWindow" | "Windows.UI.Core.CoreWindow") => {
            // Kept hidden by Windows while the app sleeps or, as Start, is closed.
            let mut cloaked = 0u32;
            unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, &mut cloaked as *mut _ as _, 4) };
            if cloaked != 0 {
                return None;
            }
            if frame == "ApplicationFrameWindow" {
                let core = w!("Windows.UI.Core.CoreWindow");
                let mut inner = unsafe { FindWindowExW(hwnd, null_mut(), core, null()) };
                if inner.is_null() {
                    // Taken out of the frame while that is minimized; the title is the same.
                    inner = unsafe { FindWindowExW(null_mut(), null_mut(), core, wide(&title).as_ptr()) };
                }
                if inner.is_null() {
                    return None;
                }
                (from, framed) = (pid(inner), true);
            }
        }
        _ => {}
    }
    let path = program_path(from)?;
    let exe = app_exe(path.file_name()?.to_str()?)?;
    // Some Store apps name themselves nowhere but in the title.
    let name = description(&path).unwrap_or_else(|| if framed { title } else { exe.clone() });
    Some(Program { exe, name })
}

fn program_path(pid: u32) -> Option<PathBuf> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let process = sys::Handle(process);
    let mut path = vec![0u16; 32768];
    let mut n = path.len() as u32;
    let read = unsafe { QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut n) };
    (read != 0).then(|| String::from_utf16_lossy(&path[..n as usize]).into())
}

/// What the program calls itself: its description, as in Task Manager, or else its product. Kept, as
/// the open apps are listed at each return to the window.
fn description(path: &Path) -> Option<String> {
    thread_local!(static KNOWN: RefCell<BTreeMap<PathBuf, Option<String>>> = const { RefCell::new(BTreeMap::new()) });
    KNOWN.with_borrow_mut(|known| known.entry(path.into()).or_insert_with(|| read_description(path)).clone())
}

fn read_description(path: &Path) -> Option<String> {
    let file = wide(path.to_str()?);
    unsafe {
        let size = GetFileVersionInfoSizeW(file.as_ptr(), null_mut());
        if size == 0 {
            return None;
        }
        // u32 for the alignment of what is in it.
        let mut info = vec![0u32; size as usize / 4 + 1];
        if GetFileVersionInfoW(file.as_ptr(), 0, size, info.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let find = |what: &str| {
            let (mut at, mut n) = (null_mut(), 0);
            let there = VerQueryValueW(info.as_ptr().cast(), wide(what).as_ptr(), &mut at, &mut n) != 0;
            (there && n > 0 && !at.is_null()).then_some((at, n))
        };
        let (at, n) = find(r"\VarFileInfo\Translation")?;
        if n < 4 {
            return None;
        }
        let [language, page] = *at.cast::<[u16; 2]>();
        let text = |what: &str| {
            // Notepad and Paint on Windows 11 declare no language but keep their texts under US English.
            let (at, _) = [(language, page), (0x0409, 0x04b0), (0x0409, 0x04e4)]
                .into_iter()
                .find_map(|(l, p)| find(&format!(r"\StringFileInfo\{l:04x}{p:04x}\{what}")))?;
            Some(text_at(at.cast()))
        };
        apps::own_name(path.file_name()?.to_str()?, [text("FileDescription"), text("ProductName")])
    }
}
