//! Hears Ctrl+Shift or Alt+Shift in every app for the UniKey style, as raw input: Windows' own key
//! would move to another keyboard, and RegisterHotKey takes no modifiers alone. Keys are only
//! matched against the tap, never kept or logged.

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RMENU,
    VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICE_FLAGS, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::RI_KEY_BREAK;
use wingosen_typing::own_mode::{Held, SwitchKey, SwitchTap};

const MOUSE: u16 = 2;
const KEYBOARD: u16 = 6;
/// Any button down or wheel turn; plain moves have none of these.
const CLICKS: u16 = 0x0001 | 0x0004 | 0x0010 | 0x0040 | 0x0100 | 0x0400 | 0x0800;
/// Assigned to no key, sent so that Alt let go after a tap does not open the app's menu.
const NO_KEY: u16 = 0xE8;
/// Raw input's mark for keys that are part of another key's sequence.
const FAKE_KEY: u16 = 0xFF;

pub struct KeyWatch {
    hwnd: HWND,
    key: SwitchKey,
    tap: SwitchTap,
    /// The mouse is listened to only while a tap may be under way: it tells every move.
    mouse: bool,
}

fn register(usage: u16, flags: RAWINPUTDEVICE_FLAGS, hwnd: HWND) -> bool {
    let device = RAWINPUTDEVICE { usUsagePage: 1, usUsage: usage, dwFlags: flags, hwndTarget: hwnd };
    unsafe { RegisterRawInputDevices(&[device], std::mem::size_of::<RAWINPUTDEVICE>() as u32) }.is_ok()
}

fn held(vk: u16) -> Option<Held> {
    match VIRTUAL_KEY(vk) {
        VK_CONTROL | VK_LCONTROL | VK_RCONTROL => Some(Held::Ctrl),
        VK_MENU | VK_LMENU | VK_RMENU => Some(Held::Alt),
        VK_SHIFT | VK_LSHIFT | VK_RSHIFT => Some(Held::Shift),
        VK_LWIN | VK_RWIN => Some(Held::Win),
        _ => None,
    }
}

fn is_down(key: Held) -> bool {
    let down = |vk: VIRTUAL_KEY| (unsafe { GetAsyncKeyState(vk.0 as i32) }) < 0;
    let vk = match key {
        Held::Win => return down(VK_LWIN) || down(VK_RWIN),
        Held::Ctrl => VK_CONTROL,
        Held::Alt => VK_MENU,
        Held::Shift => VK_SHIFT,
    };
    down(vk)
}

fn send_no_key() {
    let input = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(NO_KEY), dwFlags: flags, ..Default::default() } },
    };
    let inputs = [input(KEYBD_EVENT_FLAGS(0)), input(KEYEVENTF_KEYUP)];
    let _ = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
}

impl KeyWatch {
    /// None when Windows does not let this program listen.
    pub fn start(hwnd: HWND, key: SwitchKey) -> Option<Self> {
        register(KEYBOARD, RIDEV_INPUTSINK, hwnd).then(|| Self { hwnd, key, tap: SwitchTap::new(key), mouse: false })
    }

    pub fn key(&self) -> SwitchKey {
        self.key
    }

    fn listen_to_mouse(&mut self, on: bool) {
        if on != self.mouse {
            // Removing takes no window.
            let done = if on { register(MOUSE, RIDEV_INPUTSINK, self.hwnd) } else { register(MOUSE, RIDEV_REMOVE, HWND::default()) };
            self.mouse = on && done;
        }
    }

    /// WM_INPUT: whether it completed a tap.
    pub fn input(&mut self, lparam: LPARAM, now_ms: u64) -> bool {
        let mut raw = RAWINPUT::default();
        let mut size = std::mem::size_of::<RAWINPUT>() as u32;
        let header = std::mem::size_of::<RAWINPUTHEADER>() as u32;
        let got = unsafe { GetRawInputData(HRAWINPUT(lparam.0 as *mut _), RID_INPUT, Some((&raw mut raw).cast()), &mut size, header) };
        if got == 0 || got == u32::MAX {
            return false;
        }
        let done = if raw.header.dwType == RIM_TYPEMOUSE.0 {
            if unsafe { raw.data.mouse.Anonymous.Anonymous.usButtonFlags } & CLICKS != 0 {
                self.tap.other();
            }
            false
        } else if raw.header.dwType == RIM_TYPEKEYBOARD.0 {
            let (vk, up) = unsafe { (raw.data.keyboard.VKey, raw.data.keyboard.Flags & RI_KEY_BREAK as u16 != 0) };
            self.key_moved(vk, up, now_ms)
        } else {
            false
        };
        self.listen_to_mouse(self.tap.open());
        done
    }

    fn key_moved(&mut self, vk: u16, up: bool, now_ms: u64) -> bool {
        if vk == FAKE_KEY || vk == NO_KEY {
            return false;
        }
        match held(vk) {
            Some(key) if up => self.tap.up(key, now_ms),
            Some(key) => {
                self.tap.check(now_ms, |k| k == key || is_down(k));
                let armed = self.tap.armed();
                self.tap.down(key, now_ms);
                if self.key == SwitchKey::AltShift && self.tap.armed() && !armed {
                    send_no_key();
                }
                false
            }
            None => {
                if !up {
                    self.tap.other();
                }
                false
            }
        }
    }
}

impl Drop for KeyWatch {
    fn drop(&mut self) {
        self.listen_to_mouse(false);
        register(KEYBOARD, RIDEV_REMOVE, HWND::default());
    }
}
