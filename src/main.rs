#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg_attr(not(windows), allow(dead_code))]
mod history;
#[cfg_attr(not(windows), allow(dead_code))]
mod storage;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod dialogs;
#[cfg(windows)]
mod startup;

#[cfg(windows)]
fn main() {
    if let Err(error) = app::run() {
        app::show_error(&error);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("rust-clipboard-tool 仅支持 Windows；核心逻辑测试可在当前平台运行。");
}
