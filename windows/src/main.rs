// No console window on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;

#[cfg(windows)]
fn main() {
    app::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("claude-usage-bar is a Windows tray app; build it for Windows.");
    std::process::exit(1);
}
