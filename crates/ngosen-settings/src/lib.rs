//! Ngó Sen's settings: what each page holds, what a save writes, backups and macro files. The window
//! on Windows is drawn here too, on plain Windows calls; the binary only starts it.
//!
//! What needs no Windows (the table, the pages, the words, backups, the colours) is public, tested
//! on Linux, and used by the settings window of Ngó Sen on macOS.
#![cfg_attr(not(windows), allow(dead_code))]

pub mod apps;
pub mod backup;
pub mod chat;
pub mod json;
pub mod keys;
pub mod linux_backup;
pub mod machine;
pub mod macros;
pub mod mine;
pub mod motion;
pub mod pages;
pub mod savings;
pub mod startup;
pub mod store;
pub mod switching;
pub mod templates;
pub mod theme;
pub mod update;
pub mod words;

#[cfg(windows)]
mod checks;
#[cfg(windows)]
mod commands;
#[cfg(windows)]
mod dll;
#[cfg(windows)]
mod registry;
#[cfg(windows)]
mod sys;
#[cfg(windows)]
mod tsf;
#[cfg(windows)]
mod ui;

/// Runs a command given on the command line, or opens the window.
#[cfg(windows)]
pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match commands::run(&args) {
        Some(done) => std::process::exit(if done { 0 } else { 1 }),
        None => ui::open(match args.first().map(String::as_str) {
            Some("--check") => ui::Open::Check,
            // From the tray program, after a first install.
            Some("--welcome") => ui::Open::Welcome,
            _ => ui::Open::Settings,
        }),
    }
}
