//! HKCU\Software\NgoSen.

use crate::store::{Area, Registry, Value};
use crate::sys::{USER, text_at, wide};
use std::io::{Error, Result};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Registry::*;

const MAIN: &str = r"Software\NgoSen";
const MACROS: &str = r"Software\NgoSen\Macros";
/// The right to change who may open a key.
const WRITE_DAC: u32 = 0x40000;

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

fn check(code: WIN32_ERROR) -> Result<()> {
    if code == ERROR_SUCCESS { Ok(()) } else { Err(Error::from_raw_os_error(code as i32)) }
}

fn open(root: HKEY, path: &str) -> Result<Option<Key>> {
    let mut k = null_mut();
    match unsafe { RegOpenKeyExW(root, wide(path).as_ptr(), 0, KEY_READ, &mut k) } {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
        code => check(code).map(|()| Some(Key(k))),
    }
}

fn query(k: &Key, name: &str) -> Result<Option<Value>> {
    let name = wide(name);
    let mut data = vec![0u8; 256];
    loop {
        let (mut kind, mut n) = (0, data.len() as u32);
        match unsafe { RegQueryValueExW(k.0, name.as_ptr(), null_mut(), &mut kind, data.as_mut_ptr(), &mut n) } {
            ERROR_FILE_NOT_FOUND => return Ok(None),
            // It may grow again before the next try.
            ERROR_MORE_DATA => data.resize(n as usize + 256, 0),
            code => {
                check(code)?;
                data.truncate(n as usize);
                return Ok(Some(Value { kind, data }));
            }
        }
    }
}

fn create(path: &str, access: REG_SAM_FLAGS, rules: *const SECURITY_ATTRIBUTES) -> Result<Key> {
    let mut k = null_mut();
    let made = unsafe {
        RegCreateKeyExW(HKEY_CURRENT_USER, wide(path).as_ptr(), 0, null(), 0, access, rules, &mut k, null_mut())
    };
    check(made).map(|()| Key(k))
}

/// A value of the machine's, as Windows' own version number.
pub fn machine_value(path: &str, name: &str) -> Option<Value> {
    query(&open(HKEY_LOCAL_MACHINE, path).ok()??, name).ok()?
}
pub fn machine_text(path: &str, name: &str) -> Option<String> {
    machine_value(path, name)?.as_text()
}

/// A value of the user's outside Ngó Sen's own settings, as Windows' keyboard list.
pub fn user_value(path: &str, name: &str) -> Option<Value> {
    query(&open(HKEY_CURRENT_USER, path).ok()??, name).ok()?
}
pub fn user_key_exists(path: &str) -> bool {
    matches!(open(HKEY_CURRENT_USER, path), Ok(Some(_)))
}
pub fn user_value_names(path: &str) -> Vec<String> {
    let mut names = vec![];
    let Ok(Some(k)) = open(HKEY_CURRENT_USER, path) else { return names };
    // The longest name Windows allows.
    let mut name = vec![0u16; 16384];
    loop {
        let mut n = name.len() as u32;
        let (at, to) = (names.len() as u32, name.as_mut_ptr());
        let code = unsafe { RegEnumValueW(k.0, at, to, &mut n, null_mut(), null_mut(), null_mut(), null_mut()) };
        if code != ERROR_SUCCESS {
            return names;
        }
        names.push(String::from_utf16_lossy(&name[..n as usize]));
    }
}
/// Writes a value of the user's outside Ngó Sen's own settings.
pub fn set_user_value(path: &str, name: &str, value: &Value) -> Result<()> {
    let k = create(path, KEY_WRITE, null())?;
    let (name, data) = (wide(name), &value.data);
    check(unsafe { RegSetValueExW(k.0, name.as_ptr(), 0, value.kind, data.as_ptr(), data.len() as u32) })
}
pub fn delete_user_key(path: &str) {
    unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wide(path).as_ptr()) };
}
/// Makes a key of the user's that goes at sign-out.
pub fn create_volatile(path: &str) {
    let mut k = null_mut();
    let (path, options) = (wide(path), REG_OPTION_VOLATILE);
    let access = KEY_WRITE;
    if unsafe {
        RegCreateKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, null(), options, access, null(), &mut k, null_mut())
    } == ERROR_SUCCESS
    {
        drop(Key(k));
    }
}

/// The user's settings.
pub struct User;

impl Registry for User {
    fn read(&self, area: Area, name: &str) -> Result<Option<Value>> {
        let path = if area == Area::Macros { MACROS } else { MAIN };
        open(HKEY_CURRENT_USER, path)?.map_or(Ok(None), |k| query(&k, name))
    }

    fn write(&mut self, area: Area, name: &str, value: Option<&Value>) -> Result<()> {
        let k = if area == Area::Macros { macros_key()? } else { create(MAIN, KEY_WRITE, null())? };
        let name = wide(name);
        match value {
            Some(v) => {
                check(unsafe { RegSetValueExW(k.0, name.as_ptr(), 0, v.kind, v.data.as_ptr(), v.data.len() as u32) })
            }
            None => match unsafe { RegDeleteValueW(k.0, name.as_ptr()) } {
                ERROR_FILE_NOT_FOUND => Ok(()),
                code => check(code),
            },
        }
    }
}

/// Memory Windows gave, freed with this.
struct Local(*mut core::ffi::c_void);
impl Drop for Local {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

/// The macro key for writing. Only the user, the system and administrators may open it: macros may
/// hold addresses or account numbers, so it does not inherit the read the installer gives app
/// containers on the key above. Start search then types without them.
fn macros_key() -> Result<Key> {
    if USER.is_empty() {
        return Err(Error::other("this account's SID is unknown"));
    }
    create(MAIN, KEY_WRITE, null())?;
    let own = format!("D:P(A;CI;KA;;;{})(A;CI;KA;;;SY)(A;CI;KA;;;BA)", *USER);
    unsafe {
        let mut rules = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(&own).as_ptr(),
            SDDL_REVISION_1,
            &mut rules,
            null_mut(),
        ) == 0
        {
            return Err(Error::last_os_error());
        }
        let rules = Local(rules);
        let with = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: rules.0,
            bInheritHandle: 0,
        };
        // Made with its own rules: one that inherits for a moment can be opened in that moment.
        let k = create(MACROS, KEY_READ | KEY_WRITE | WRITE_DAC, &with)?;
        // One made otherwise (by hand, or by an early build) gets the same rules.
        if !is_private(&k)? {
            check(RegSetKeySecurity(k.0, DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, rules.0))?;
        }
        Ok(k)
    }
}

/// The rules on who may open a key, with the memory that holds them.
fn rules_of(k: &Key) -> Result<(*mut ACL, Local)> {
    let (mut acl, mut sd) = (null_mut::<ACL>(), null_mut());
    let (kind, what, none) = (SE_REGISTRY_KEY, DACL_SECURITY_INFORMATION, null_mut());
    check(unsafe { GetSecurityInfo(k.0, kind, what, none, null_mut(), &mut acl, null_mut(), &mut sd) })?;
    Ok((acl, Local(sd)))
}

/// Whether every app container may read the settings, as the installer grants; a rule for one app alone
/// is not looked at.
pub fn app_containers_read() -> bool {
    // ALL APPLICATION PACKAGES.
    const EVERY: &str = "S-1-15-2-1";
    let Ok(Some(k)) = open(HKEY_CURRENT_USER, MAIN) else { return false };
    let Ok((acl, _sd)) = rules_of(&k) else { return false };
    if acl.is_null() {
        return false;
    }
    let (mut granted, mut denied) = (0, 0);
    unsafe {
        for i in 0..(*acl).AceCount as u32 {
            let (mut ace, mut sid) = (null_mut(), null_mut());
            if GetAce(acl, i, &mut ace) == 0 {
                return false;
            }
            let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
            let (kind, flags) = ((*ace).Header.AceType, (*ace).Header.AceFlags);
            // 0 allows, 1 denies; the others are laid out differently. One only for keys below does not count.
            if kind > 1
                || flags as u32 & INHERIT_ONLY_ACE != 0
                || ConvertSidToStringSidW((&raw mut (*ace).SidStart).cast(), &mut sid) == 0
            {
                continue;
            }
            let sid = Local(sid.cast());
            if text_at(sid.0.cast()) != EVERY {
                continue;
            }
            // In the list's order, as Windows walks it: the first rule to settle a right wins.
            if kind == 0 { granted |= (*ace).Mask & !denied } else { denied |= (*ace).Mask & !granted }
        }
    }
    granted & KEY_READ == KEY_READ
}

/// Whether nobody but the three above has rights on the key, and it inherits none.
fn is_private(k: &Key) -> Result<bool> {
    unsafe {
        let (acl, sd) = rules_of(k)?;
        let (mut control, mut revision) = (0, 0);
        if GetSecurityDescriptorControl(sd.0, &mut control, &mut revision) == 0 {
            return Err(Error::last_os_error());
        }
        if control & SE_DACL_PROTECTED == 0 || acl.is_null() {
            return Ok(false);
        }
        for i in 0..(*acl).AceCount as u32 {
            let (mut ace, mut sid) = (null_mut(), null_mut());
            if GetAce(acl, i, &mut ace) == 0 {
                return Err(Error::last_os_error());
            }
            let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
            // 0: an entry that allows. The others are laid out differently.
            if (*ace).Header.AceType != 0 || ConvertSidToStringSidW((&raw mut (*ace).SidStart).cast(), &mut sid) == 0 {
                return Ok(false);
            }
            let sid = Local(sid.cast());
            let text = text_at(sid.0.cast());
            if ![USER.as_str(), "S-1-5-18", "S-1-5-32-544"].contains(&text.as_str()) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
