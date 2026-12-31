//! What the program does without its window: saves from the tray menu, and for the VM tests.

use crate::registry::User;
use crate::store::{self, Change};
use crate::words::label;
use crate::{checks, macros, sys, tsf, ui};
use std::io::Result;

/// Runs a command and says whether it worked; None when the window is wanted.
pub fn run(args: &[String]) -> Option<bool> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["--menu-set", name, value, ..] => Some(menu(name, Some(value))),
        ["--menu-toggle", name, ..] => Some(menu(name, None)),
        ["--set", name, value, ref result @ ..] => Some(report(store::save(&mut User, &[(name, value)]), result)),
        ["--set-macros", file, ref result @ ..] => {
            let saved = std::fs::read_to_string(file).and_then(|text| {
                let lines: Vec<String> = text.trim_start_matches('\u{feff}').lines().map(macros::from_file).collect();
                store::save_macros(&mut User, &macros::from_lines(&lines))
            });
            Some(report(saved, result))
        }
        // From the tray, when something wrote over Windows' keyboard list.
        ["--put-keyboard-back", "en"] => Some(checks::put_back_under_english()),
        ["--put-keyboard-back", ..] => Some(checks::put_keyboard_back()),
        // From the tray, once after an update.
        ["--one-style", ..] => Some(checks::merge_styles()),
        ["--report", file, ..] => {
            ui::start_com();
            Some(std::fs::write(file, checks::report()).is_ok())
        }
        _ => None,
    }
}

fn report(saved: Result<Vec<Change>>, result: &[&str]) -> bool {
    let text = match &saved {
        Ok(changes) => {
            if !changes.is_empty() {
                ui::start_com();
                tsf::settings_changed();
            }
            "saved".to_string()
        }
        Err(e) => format!("failed: {e}"),
    };
    if let Some(file) = result.first() {
        let _ = std::fs::write(file, text);
    }
    saved.is_ok()
}

/// Saves a choice from the tray menu, and says so only when it did not go as it should.
fn menu(name: &str, value: Option<&str>) -> bool {
    let label = label(name);
    if sys::has_package() {
        sys::say(&format!("Không lưu được “{label}” từ ứng dụng này. Hãy đổi trong cửa sổ Cài đặt của Ngó Sen."), true);
        return false;
    }
    ui::start_com();
    // Quick clicks save one after another, each reading what the one before wrote. Messages wait
    // until the turn is given back.
    let done = sys::in_turn(10_000, || {
        let changes = store::menu(&mut User, name, value)?;
        let told = changes.is_empty() || tsf::settings_changed();
        if !changes.is_empty() {
            sys::signal(&sys::changed_name());
        }
        Ok::<bool, std::io::Error>(told)
    });
    match done {
        Some(Ok(true)) => true,
        Some(Ok(false)) => {
            sys::say(&format!("Đã lưu “{label}”. Các ứng dụng đang mở sẽ dùng nó khi mở lại."), false);
            true
        }
        Some(Err(_)) => {
            sys::say(&format!("Không lưu được “{label}”: Windows không cho ghi cài đặt."), true);
            false
        }
        None => {
            sys::say(&format!("Không lưu được “{label}”: một lần lưu trước chưa xong. Hãy thử lại."), true);
            false
        }
    }
}
